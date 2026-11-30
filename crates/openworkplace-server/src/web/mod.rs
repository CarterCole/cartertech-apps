//! The web listener (`docs/design.md`, "Web app and JMAP"): health checks, the web
//! client's files under a strict Content-Security-Policy and, with the embedded hub,
//! sign-in, the mail API and the hub's own pages. `docs/web-api.md` describes the API.

#[cfg(feature = "embedded-hub")]
pub mod app;
pub mod limits;
pub mod listen;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Json, Response};
use axum::routing::get;
use openworkplace_store::{CrossTenant, PgStore};
use serde::Serialize;
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};

use crate::config::{PublicUrl, WebConfig};
use limits::{Class, Limiter, Who};

/// How long a readiness probe waits for the database.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// For every page and file of the app. Not for the hub's pages, which set their own
/// with a nonce for their inline scripts.
const CONTENT_SECURITY_POLICY: &str = "default-src 'none'; \
     script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; \
     img-src 'self' data:; connect-src 'self'; font-src 'self'; manifest-src 'self'; \
     worker-src 'self'; frame-src 'self'; object-src 'none'; base-uri 'none'; \
     form-action 'self'; frame-ancestors 'none'";

/// Where the web client keeps the PDF preview's frame and the vendored PDF.js it runs
/// (`docs/files.md`, "PDF preview"). Only files of the build are here.
const ISLAND: &str = "/pdfjs/";
/// The document of that frame: the one page of the app that may be framed, by itself.
const ISLAND_FRAME: &str = "/pdfjs/frame.html";

/// The policy of the PDF frame of the app at `origin`. Its own origin is opaque, however
/// it is reached; it runs the files under [`ISLAND`], in itself and in workers it makes
/// from blobs, fetches only those, and can send nothing anywhere.
fn island_policy(origin: &str) -> String {
    let files = format!("{origin}{ISLAND}");
    format!(
        "sandbox allow-scripts; default-src 'none'; script-src {files}; worker-src blob:; \
         connect-src {files}; style-src {files}frame.css; base-uri 'none'; form-action 'none'; \
         frame-ancestors 'self'"
    )
}

/// What a file under [`ISLAND`] needs besides the headers every response has. The frame
/// may be framed by the app. Its scripts, style, fonts and character maps are fetched by
/// a document of an opaque origin (`Origin: null`), which needs CORS; they are the same
/// public files for anyone, and no credentials are allowed with them. Nothing else of the
/// app gets either header.
fn island_headers(origin: &str, path: &str, headers: &mut HeaderMap) {
    if path == ISLAND_FRAME {
        // An origin is checked to be a header value; were it not, the app's own policy,
        // which lets no one frame the page, would apply.
        if let Ok(policy) = HeaderValue::from_str(&island_policy(origin)) {
            headers.insert(header::CONTENT_SECURITY_POLICY, policy);
            headers.insert(
                header::X_FRAME_OPTIONS,
                HeaderValue::from_static("SAMEORIGIN"),
            );
        }
    } else if path.starts_with(ISLAND) {
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("*"),
        );
    }
}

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
/// `index.html`, so the client may route on the path; not under [`ISLAND`].
async fn file(files: Option<PathBuf>, origin: &str, request: Request) -> Response {
    let Some(dir) = files else {
        return (StatusCode::NOT_FOUND, "no web client is installed\n").into_response();
    };
    let page = matches!(*request.method(), Method::GET | Method::HEAD)
        && !request.uri().path().starts_with(ISLAND)
        && !request
            .uri()
            .path()
            .rsplit('/')
            .next()
            .is_some_and(|last| last.contains('.'));
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let Ok(response) = ServeDir::new(&dir).oneshot(request).await;
    if response.status() != StatusCode::NOT_FOUND || !page {
        let mut response = response.into_response();
        // A "not modified" answer renews the headers of what the browser kept.
        if response.status().is_success() || response.status() == StatusCode::NOT_MODIFIED {
            island_headers(origin, &path, response.headers_mut());
        }
        return response;
    }
    let mut index = Request::new(axum::body::Body::empty());
    *index.method_mut() = method;
    let Ok(response) = ServeFile::new(dir.join("index.html")).oneshot(index).await;
    response.into_response()
}

/// Add the headers every response of the app carries, keeping what a handler set.
pub fn secure(headers: &mut HeaderMap, https: bool) {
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
fn own(routes: Router, files: Option<PathBuf>, public: &PublicUrl) -> Router {
    let https = public.is_https();
    let origin: Arc<str> = public.origin().into();
    routes
        .fallback(move |request: Request| {
            let (files, origin) = (files.clone(), origin.clone());
            async move { file(files, &origin, request).await }
        })
        .layer(axum::middleware::map_response(
            move |mut response: Response| async move {
                secure(response.headers_mut(), https);
                response
            },
        ))
}

/// What the guard in front of every route works with.
#[derive(Clone)]
struct Guard {
    limiter: Limiter,
    behind_proxy: bool,
}

/// Who a request came from, for the limits further in.
#[derive(Debug, Clone, Copy)]
#[cfg_attr(not(feature = "embedded-hub"), allow(dead_code))]
pub struct Client(pub IpAddr);

/// A refusal as problem details (RFC 9457), outside the app's own routes.
pub fn refusal(status: StatusCode, code: &str, detail: &str) -> Response {
    let body = serde_json::json!({
        "type": "about:blank", "status": status.as_u16(), "code": code, "detail": detail,
    });
    let headers = [
        (header::CONTENT_TYPE, "application/problem+json"),
        (header::CACHE_CONTROL, "no-store"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    (status, headers, body.to_string()).into_response()
}

/// The refusal of a request that is one too many, to be tried again after `wait`.
pub fn too_many(wait: Duration) -> Response {
    let mut response = refusal(
        StatusCode::TOO_MANY_REQUESTS,
        "rate_limited",
        "too many requests; wait and try again",
    );
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, retry_after(wait));
    response
}

/// Whole seconds, rounded up.
pub fn retry_after(wait: Duration) -> HeaderValue {
    HeaderValue::from(wait.as_millis().div_ceil(1000).max(1) as u64)
}

/// Count the request against its client, and give it so long.
async fn guard(State(guard): State<Guard>, mut request: Request, next: Next) -> Response {
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |c| c.0.ip());
    let client = limits::client_address(request.headers(), peer, guard.behind_proxy);
    let path = request.uri().path();
    let classes = [
        Some(Class::Request),
        limits::class_of(request.method(), path),
    ];
    for class in classes.into_iter().flatten() {
        if let Err(wait) = guard.limiter.take(class, Who::Client(client)) {
            return too_many(wait);
        }
    }
    // Uploads and file parts may be slow; everything else is short.
    let time = if path.starts_with("/jmap/upload/")
        || path.starts_with("/jmap/files/")
        || path.starts_with("/api/drafts/attachments/")
    {
        guard.limiter.limits.upload_timeout
    } else {
        guard.limiter.limits.request_timeout
    };
    request.extensions_mut().insert(Client(client));
    tokio::time::timeout(time, next.run(request))
        .await
        .unwrap_or_else(|_| {
            let mut response = refusal(
                StatusCode::REQUEST_TIMEOUT,
                "request_timeout",
                "the request took too long",
            );
            // What is left of its body is not read.
            response
                .headers_mut()
                .insert(header::CONNECTION, HeaderValue::from_static("close"));
            response
        })
}

/// Everything the web listener answers. With an app, paths of the hub go to the hub,
/// whose responses are passed on as they are.
pub fn router(
    config: &WebConfig,
    health: Health,
    limiter: Limiter,
    #[cfg(feature = "embedded-hub")] app: Option<app::App>,
) -> Router {
    let guarded = |router: Router| {
        let with = Guard {
            limiter,
            behind_proxy: config.behind_proxy,
        };
        router.layer(axum::middleware::from_fn_with_state(with, guard))
    };
    let routes = health_router(health);
    #[cfg(feature = "embedded-hub")]
    if let Some(app) = app {
        let front = app.front();
        let ours = own(
            routes.merge(app.routes()),
            config.files.clone(),
            &config.public,
        );
        return guarded(Router::new().fallback(move |request: Request| {
            let (front, ours) = (front.clone(), ours.clone());
            async move {
                match app::hub_route(request.method(), request.uri().path()) {
                    Some(route) => front.serve(route, request).await,
                    None => {
                        let Ok(response) = ours.oneshot(request).await;
                        response
                    }
                }
            }
        }));
    }
    guarded(own(routes, config.files.clone(), &config.public))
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
        let http = PublicUrl::parse("http://localhost:8080").unwrap();
        let app = own(Router::new(), Some(dir.clone()), &http);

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

        let public = PublicUrl::parse("https://mail.example.com").unwrap();
        let https = own(Router::new(), None, &public);
        let (status, headers, _) = ask(&https, Method::GET, "/").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(headers.contains_key(header::STRICT_TRANSPORT_SECURITY));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn only_the_pdf_frame_s_files_are_opened_to_its_opaque_origin() {
        let root = std::env::temp_dir().join(format!("ow-web-pdf-{}", std::process::id()));
        let island = root.join("pdfjs");
        std::fs::create_dir_all(island.join("cmaps")).unwrap();
        for (name, _) in ISLAND_TYPES {
            std::fs::write(island.join(name), "x").unwrap();
        }
        for name in ["index.html", "app.js", "pdfjs.js"] {
            std::fs::write(root.join(name), "x").unwrap();
        }
        let public = PublicUrl::parse("https://mail.example.com").unwrap();
        let app = own(Router::new(), Some(root.clone()), &public);

        for (name, media) in ISLAND_TYPES {
            let path = format!("/pdfjs/{name}");
            let (status, headers, _) = ask(&app, Method::GET, &path).await;
            assert_eq!(status, StatusCode::OK, "{path}");
            assert_eq!(headers[header::CONTENT_TYPE], *media, "{path}");
            assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
            assert_eq!(headers["cross-origin-resource-policy"], "same-origin");
            assert!(!headers.contains_key(header::ACCESS_CONTROL_ALLOW_CREDENTIALS));
            let csp = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
            if path == ISLAND_FRAME {
                assert_eq!(
                    csp,
                    "sandbox allow-scripts; default-src 'none'; \
                     script-src https://mail.example.com/pdfjs/; worker-src blob:; \
                     connect-src https://mail.example.com/pdfjs/; \
                     style-src https://mail.example.com/pdfjs/frame.css; base-uri 'none'; \
                     form-action 'none'; frame-ancestors 'self'"
                );
                assert_eq!(headers[header::X_FRAME_OPTIONS], "SAMEORIGIN");
                assert!(!headers.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
            } else {
                assert_eq!(csp, CONTENT_SECURITY_POLICY, "{path}");
                assert_eq!(headers[header::X_FRAME_OPTIONS], "DENY");
                assert_eq!(headers[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
            }
        }
        // An answer of "not modified" renews the same headers, not the app's own.
        for path in [ISLAND_FRAME, "/pdfjs/frame.js"] {
            let mut request = Request::new(Body::empty());
            *request.uri_mut() = path.parse().unwrap();
            request.headers_mut().insert(
                header::IF_MODIFIED_SINCE,
                HeaderValue::from_static("Fri, 01 Jan 2100 00:00:00 GMT"),
            );
            let Ok(response) = app.clone().oneshot(request).await;
            assert_eq!(response.status(), StatusCode::NOT_MODIFIED, "{path}");
            let headers = response.headers();
            if path == ISLAND_FRAME {
                assert_eq!(headers[header::X_FRAME_OPTIONS], "SAMEORIGIN");
                assert_ne!(
                    headers[header::CONTENT_SECURITY_POLICY],
                    CONTENT_SECURITY_POLICY
                );
            } else {
                assert_eq!(headers[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
            }
        }
        // Nothing else: not other files, a file that is not there (which is not given the
        // app's page either), a way round, or a spelling the rules do not know.
        for (path, found) in [
            ("/", true),
            ("/app.js", true),
            ("/pdfjs.js", true),
            ("/pdfjs", false),
            ("/pdfjs/missing", false),
            ("/pdfjs/missing.mjs", false),
            ("/pdfjs/../app.js", false),
            ("/pdfjs/%2e%2e/app.js", false),
            ("/pdfjs/..%2fapp.js", false),
            ("/%70dfjs/pdf.min.mjs", true),
            ("/pdfjs/%66rame.html", true),
        ] {
            let (status, headers, _) = ask(&app, Method::GET, path).await;
            assert_eq!(status == StatusCode::OK, found, "{path} {status}");
            let framed = headers[header::X_FRAME_OPTIONS] != "DENY";
            assert!(!framed, "{path}");
            // An encoded name under the path is still one of the frame's public files.
            let open = headers.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN);
            assert_eq!(open, path == "/pdfjs/%66rame.html", "{path}");
            assert_eq!(
                headers[header::CONTENT_SECURITY_POLICY],
                CONTENT_SECURITY_POLICY
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A file of each kind the PDF frame fetches, and the type it is served as.
    const ISLAND_TYPES: &[(&str, &str)] = &[
        ("frame.html", "text/html"),
        ("frame.js", "text/javascript"),
        ("frame.css", "text/css"),
        ("pdf.min.mjs", "application/javascript"),
        ("cmaps/90ms-RKSJ-H.bcmap", "application/octet-stream"),
        ("LiberationSans-Regular.ttf", "font/ttf"),
        ("FoxitSerif.pfb", "application/octet-stream"),
    ];
}
