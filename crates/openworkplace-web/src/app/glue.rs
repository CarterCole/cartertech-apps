//! The bindings of `js/glue.js`.

use js_sys::{Array, Function, Uint8Array};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/js/glue.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = request)]
    async fn js_request(method: &str, url: &str, body: Option<String>) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = dbGet)]
    async fn js_db_get(key: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = dbPut)]
    async fn js_db_put(key: &str, value: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = dbDelete)]
    async fn js_db_delete(key: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = lock)]
    async fn js_lock(name: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = sleep)]
    async fn js_sleep(milliseconds: u32);

    /// `location.origin`.
    pub fn origin() -> String;
    /// `location.search`.
    pub fn query() -> String;
    /// Drop the query from the address bar.
    #[wasm_bindgen(js_name = forgetQuery)]
    pub fn forget_query();
    /// Leave for `url`.
    pub fn go(url: &str);
    /// `navigator.userAgent`.
    #[wasm_bindgen(js_name = userAgent)]
    pub fn user_agent() -> String;
    #[wasm_bindgen(js_name = now)]
    fn js_now() -> f64;
    /// An RFC 3339 time as this person writes it.
    #[wasm_bindgen(js_name = localTime)]
    pub fn local_time(text: &str) -> String;
    /// Move the keyboard focus to the element once it is shown.
    #[wasm_bindgen(js_name = focusLater)]
    pub fn focus_later(id: &str);
    /// Remove an element of `index.html`.
    #[wasm_bindgen(js_name = removeElement)]
    pub fn remove_element(id: &str);
    /// Say that the program stopped.
    pub fn fatal(message: &str);
}

fn message(error: &JsValue) -> String {
    error
        .dyn_ref::<js_sys::Error>()
        .map(|e| String::from(e.message()))
        .or_else(|| error.as_string())
        .unwrap_or_else(|| format!("{error:?}"))
}

/// A same-origin request: the status and the body.
pub async fn request(
    method: &str,
    url: &str,
    body: Option<String>,
) -> Result<(u16, Vec<u8>), String> {
    let answer = js_request(method, url, body)
        .await
        .map_err(|e| message(&e))?;
    let answer = Array::from(&answer);
    let status = answer.get(0).as_f64().ok_or("no status")?;
    // A status is a small whole number.
    let status = status as u16;
    Ok((status, Uint8Array::new(&answer.get(1)).to_vec()))
}

/// A stored string.
pub async fn db_get(key: &str) -> Result<Option<String>, String> {
    js_db_get(key)
        .await
        .map(|v| v.as_string())
        .map_err(|e| message(&e))
}

/// Store a string; done once it is committed.
pub async fn db_put(key: &str, value: &str) -> Result<(), String> {
    js_db_put(key, value)
        .await
        .map(drop)
        .map_err(|e| message(&e))
}

/// Remove what is stored under `key`.
pub async fn db_delete(key: &str) -> Result<(), String> {
    js_db_delete(key).await.map(drop).map_err(|e| message(&e))
}

/// A lock shared by the tabs of this origin, held until dropped.
pub struct Lock(Function);

impl Drop for Lock {
    fn drop(&mut self) {
        // Releasing cannot fail in a way anyone could act on.
        let _ = self.0.call0(&JsValue::NULL);
    }
}

/// Wait for the lock `name`.
pub async fn lock(name: &str) -> Result<Lock, String> {
    js_lock(name)
        .await
        .map_err(|e| message(&e))?
        .dyn_into::<Function>()
        .map(Lock)
        .map_err(|_| "no lock".to_owned())
}

/// Wait.
pub async fn sleep(milliseconds: u32) {
    js_sleep(milliseconds).await;
}

/// Unix seconds.
pub fn now() -> i64 {
    // Whole seconds, far inside what both types hold exactly.
    js_now() as i64
}
