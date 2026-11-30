//! The bindings of `js/glue.js` and `js/pdf-host.js`.

use js_sys::{Array, Function, Uint8Array};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/js/glue.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = request)]
    async fn js_request(
        method: &str,
        url: &str,
        body: Option<String>,
        content_type: &str,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = listenKeys)]
    fn js_listen_keys(handler: &Closure<KeyHandler>) -> Function;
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
    /// Focus a text field with the cursor at its start, once it is shown.
    #[wasm_bindgen(js_name = focusStart)]
    pub fn focus_start(id: &str);
    /// Whether the browser asks before the page is left.
    #[wasm_bindgen(js_name = guardUnload)]
    pub fn guard_unload(on: bool);
    /// A preference kept by this browser.
    pub fn preference(name: &str) -> Option<String>;
    /// Keep a preference.
    #[wasm_bindgen(js_name = setPreference)]
    pub fn set_preference(name: &str, value: &str);
    /// Remove an element of `index.html`.
    #[wasm_bindgen(js_name = removeElement)]
    pub fn remove_element(id: &str);
    /// Say that the program stopped.
    pub fn fatal(message: &str);

    /// The files chosen in the file field of that id, which is cleared.
    #[wasm_bindgen(js_name = inputFiles)]
    pub fn input_files(id: &str) -> Array;
    /// The files of a drop event.
    #[wasm_bindgen(js_name = droppedFiles)]
    pub fn dropped_files(event: &JsValue) -> Array;
    /// A time in Unix seconds as the browser writes it.
    #[wasm_bindgen(js_name = localTimeOf)]
    pub fn js_local_time_of(seconds: f64) -> String;
    /// A file's name.
    #[wasm_bindgen(js_name = fileName)]
    pub fn file_name(file: &JsValue) -> String;
    /// A file's length.
    #[wasm_bindgen(js_name = fileSize)]
    pub fn file_size(file: &JsValue) -> f64;
    /// What the browser takes a file to be.
    #[wasm_bindgen(js_name = fileType)]
    pub fn file_type(file: &JsValue) -> String;
    /// When a file last changed, in Unix seconds.
    #[wasm_bindgen(js_name = fileModified)]
    pub fn file_modified(file: &JsValue) -> f64;
    #[wasm_bindgen(catch, js_name = readSlice)]
    async fn js_read_slice(file: &JsValue, start: f64, end: f64) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = putBytes)]
    async fn js_put_bytes(url: &str, bytes: &[u8]) -> Result<JsValue, JsValue>;
    /// Where a download is gathered.
    #[wasm_bindgen(js_name = newPieces)]
    pub fn new_pieces() -> Array;
    /// Add to a download.
    #[wasm_bindgen(js_name = addPiece)]
    pub fn add_piece(pieces: &Array, bytes: &[u8]);
    /// Offer a download to be saved.
    #[wasm_bindgen(js_name = saveFile)]
    pub fn save_file(pieces: &Array, name: &str);
}

#[wasm_bindgen(module = "/js/pdf-host.js")]
extern "C" {
    /// Show a PDF, in its sandboxed frame, in the element of that id once it is there.
    #[wasm_bindgen(js_name = showPdf)]
    pub fn show_pdf(id: &str, bytes: &[u8]);
}

/// A time in Unix seconds as the browser writes it.
pub fn local_time_of(seconds: i64) -> String {
    // Times are held exactly.
    js_local_time_of(seconds as f64)
}

/// The octets of a file from `start` to `end`.
pub async fn read_slice(file: &JsValue, start: u64, end: u64) -> Result<Vec<u8>, String> {
    // Lengths of files are held exactly.
    js_read_slice(file, start as f64, end as f64)
        .await
        .map(|v| Uint8Array::new(&v).to_vec())
        .map_err(|e| message(&e))
}

/// A same-origin `PUT` of octets: the status and the body.
pub async fn put_bytes(url: &str, bytes: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let answer = js_put_bytes(url, bytes).await.map_err(|e| message(&e))?;
    let answer = Array::from(&answer);
    let status = answer.get(0).as_f64().ok_or("no status")? as u16;
    Ok((status, Uint8Array::new(&answer.get(1)).to_vec()))
}

fn message(error: &JsValue) -> String {
    error
        .dyn_ref::<js_sys::Error>()
        .map(|e| String::from(e.message()))
        .or_else(|| error.as_string())
        .unwrap_or_else(|| format!("{error:?}"))
}

/// A key handler: the key, whether Control or Command is held, whether Alt is, whether
/// the focus takes text, and whether the key repeats. Answers whether it used the key.
type KeyHandler = dyn FnMut(String, bool, bool, bool, bool) -> bool;

/// Listening for keys, until dropped.
pub struct Keys {
    stop: Function,
    // Held as long as the listener may call it.
    _handler: Closure<KeyHandler>,
}

impl Drop for Keys {
    fn drop(&mut self) {
        // Removing a listener cannot fail in a way anyone could act on.
        let _ = self.stop.call0(&JsValue::NULL);
    }
}

/// Call `handler` for every key pressed on the page.
pub fn listen_keys(handler: impl FnMut(String, bool, bool, bool, bool) -> bool + 'static) -> Keys {
    let handler = Closure::new(handler);
    Keys {
        stop: js_listen_keys(&handler),
        _handler: handler,
    }
}

/// A same-origin request: the status and the body.
pub async fn request(
    method: &str,
    url: &str,
    body: Option<String>,
    content_type: &str,
) -> Result<(u16, Vec<u8>), String> {
    let answer = js_request(method, url, body, content_type)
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
