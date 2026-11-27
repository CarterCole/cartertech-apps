//! The web listener (`docs/design.md`, "Web app and JMAP"): health checks, the web
//! client's files under a strict Content-Security-Policy and, with the embedded hub,
//! sign-in, the mail API and the hub's own pages. `docs/web-api.md` describes the API.

#[cfg(feature = "embedded-hub")]
pub mod app;

use std::path::PathBuf;
use std::time::Duration;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::get;
use openworkplace_store::{CrossTenant, PgStore};
use serde::Serialize;
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};

use crate::config::WebConfig;

/// How long a readiness probe waits for the database.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// For every page and file of the app. Not for the hub's pages, which set their own
/// with a nonce for their inline scripts.
const CONTENT_SECURITY_POLICY: &str = "default-src 'none'; \
     script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; \
     img-src 'self' data:; connect-src 'self'; font-src 'self'; manifest-src 'self'; \
     worker-src 'self'; frame-src 'self'; object-src 'none'; base-uri 'none'; \
     form-action 'self'; frame-ancestors 'none'";

/// What the health endpoints look at.
#[derive(Clone)]
pub struct Health {
    store: PgStore,
    blob_dir: PathBuf,
    starttls: bool,
}

impl Health {
    pub fn new(store: PgStore, blob_dir: PathBuf, starttls: bool) -> Self {
        Health {
            store,
            blob_dir,
            starttls,
        }
    }
}

#[derive(Serialize)]
struct Readiness {
    database: bool,
    blobs: bool,
    /// Whether row-level security still binds the database role. False too when the
    /// database does not answer.
    isolation: bool,
    /// Whether SMTP offers STARTTLS. Not a dependency: it does not change the status.
    starttls: bool,
}

/// One boolean per dependency. Never writes.
async fn readyz(State(health): State<Health>) -> (StatusCode, Json<Readiness>) {
    let probe = health.store.hosts_domain("readyz.invalid");
    let database = matches!(tokio::time::timeout(PROBE_TIMEOUT, probe).await, Ok(Ok(_)));
    let blobs = tokio::fs::metadata(&health.blob_dir)
        .await
        .is_ok_and(|m| m.is_dir());
    let isolation = match tokio::time::timeout(PROBE_TIMEOUT, health.store.verify_isolation()).await
    {
        Ok(Ok(())) => true,
        Ok(Err(e)) => {
            // Role and table names, nothing secret.
            tracing::error!(code = e.code(), "tenant isolation check failed: {e}");
            false
        }
        Err(_) => false,
    };
    let status = if database && blobs && isolation {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    let body = Readiness {
        database,
        blobs,
        isolation,
        starttls: health.starttls,
    };
    (status, Json(body))
}

/// `/livez` and `/readyz`.
pub fn health_router(health: Health) -> Router {
    Router::new()
        // Touches nothing.
        .route("/livez", get(|| async { "ok\n" }))
        .route("/readyz", get(readyz))
        .with_state(health)
}

/// The web client's built files. A path that names no file and has no extension gets
/// `index.html`, so the client may route on the path.
async fn file(files: Option<PathBuf>, request: Request) -> Response {
    let Some(dir) = files else {
        return (StatusCode::NOT_FOUND, "no web client is installed\n").into_response();
    };
    let page = matches!(*request.method(), Method::GET | Method::HEAD)
        && !request
            .uri()
            .path()
            .rsplit('/')
            .next()
            .is_some_and(|last| last.contains('.'));
    let method = request.method().clone();
    let Ok(response) = ServeDir::new(&dir).oneshot(request).await;
    if response.status() != StatusCode::NOT_FOUND || !page {
        return response.into_response();
    }
    let mut index = Request::new(axum::body::Body::empty());
    *index.method_mut() = method;
    let Ok(response) = ServeFile::new(dir.join("index.html")).oneshot(index).await;
    response.into_response()
}

/// Add the headers every response of the app carries, keeping what a handler set.
fn secure(headers: &mut HeaderMap, https: bool) {
    let mut add = |name: HeaderName, value: &'static str| {
        headers
            .entry(name)
            .or_insert(HeaderValue::from_static(value));
    };
    add(header::CONTENT_SECURITY_POLICY, CONTENT_SECURITY_POLICY);
    add(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    add(header::REFERRER_POLICY, "no-referrer");
    add(header::X_FRAME_OPTIONS, "DENY");
    add(
        HeaderName::from_static("cross-origin-opener-policy"),
        "same-origin-allow-popups",
    );
    add(
        HeaderName::from_static("cross-origin-resource-policy"),
        "same-origin",
    );
    // Revalidate files; handlers of the API say `no-store`.
    add(header::CACHE_CONTROL, "no-cache");
    if https {
        add(header::STRICT_TRANSPORT_SECURITY, "max-age=31536000");
    }
}

/// The app's own routes and files, under its security headers.
fn own(routes: Router, files: Option<PathBuf>, https: bool) -> Router {
    routes
        .fallback(move |request: Request| file(files.clone(), request))
        .layer(axum::middleware::map_response(
            move |mut response: Response| async move {
                secure(response.headers_mut(), https);
                response
            },
        ))
}

/// Everything the web listener answers. With an app, paths of the hub go to the hub,
/// whose responses are passed on as they are.
pub fn router(
    config: &WebConfig,
    health: Health,
    #[cfg(feature = "embedded-hub")] app: Option<app::App>,
) -> Router {
    let routes = health_router(health);
    let https = config.public.is_https();
    #[cfg(feature = "embedded-hub")]
    if let Some(app) = app {
        let hub = app.hub_router();
        let ours = own(routes.merge(app.routes()), config.files.clone(), https);
        return Router::new().fallback(move |request: Request| {
            let to = if app::is_hub_path(request.uri().path()) {
                hub.clone()
            } else {
                ours.clone()
            };
            async move {
                let Ok(response) = to.oneshot(request).await;
                response
            }
        });
    }
    own(routes, config.files.clone(), https)
}

#[cfg(test)]
mod tests {
    use axum::body::{Body, to_bytes};

    use super::*;

    async fn ask(router: &Router, method: Method, path: &str) -> (StatusCode, HeaderMap, String) {
        let mut request = Request::new(Body::empty());
        *request.method_mut() = method;
        *request.uri_mut() = path.parse().unwrap();
        let Ok(response) = router.clone().oneshot(request).await;
        let (parts, body) = response.into_parts();
        let body = to_bytes(body, 1 << 20).await.unwrap();
        (
            parts.status,
            parts.headers,
            String::from_utf8_lossy(&body).into_owned(),
        )
    }

    #[tokio::test]
    async fn files_are_served_under_the_policy_and_nothing_outside_their_directory() {
        let root = std::env::temp_dir().join(format!("ow-web-{}", std::process::id()));
        let dir = root.join("web");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.html"), "<p>index</p>").unwrap();
        std::fs::write(dir.join("app_bg.wasm"), "wasm").unwrap();
        std::fs::write(root.join("secret.txt"), "outside").unwrap();
        let app = own(Router::new(), Some(dir.clone()), false);

        for path in ["/", "/mail/inbox"] {
            let (status, headers, body) = ask(&app, Method::GET, path).await;
            assert_eq!((status, body.as_str()), (StatusCode::OK, "<p>index</p>"));
            let csp = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
            for directive in [
                "script-src 'self' 'wasm-unsafe-eval';",
                "style-src 'self' 'unsafe-inline';",
                "img-src 'self' data:;",
                "connect-src 'self';",
                "frame-ancestors 'none'",
            ] {
                assert!(csp.contains(directive), "{directive}");
            }
            assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
            assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
            assert_eq!(headers[header::CACHE_CONTROL], "no-cache");
            assert!(!headers.contains_key(header::STRICT_TRANSPORT_SECURITY));
        }
        let (status, headers, _) = ask(&app, Method::GET, "/app_bg.wasm").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[header::CONTENT_TYPE], "application/wasm");
        for path in [
            "/missing.js",
            "/../secret.txt",
            "/%2e%2e/secret.txt",
            "/..%2fsecret.txt",
        ] {
            let (status, headers, body) = ask(&app, Method::GET, path).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
            assert!(!body.contains("outside"), "{path}");
            assert!(headers.contains_key(header::CONTENT_SECURITY_POLICY));
        }
        let (status, _, _) = ask(&app, Method::POST, "/").await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);

        let https = own(Router::new(), None, true);
        let (status, headers, _) = ask(&https, Method::GET, "/").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(headers.contains_key(header::STRICT_TRANSPORT_SECURITY));
        std::fs::remove_dir_all(root).unwrap();
    }
}
