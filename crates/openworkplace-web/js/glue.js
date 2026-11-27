// The few browser calls that are plainer in JavaScript than through bindings: fetch,
// IndexedDB, a cross-tab lock and some small things. No logic of the app is here.

export async function request(method, url, body, type) {
  const headers = {};
  if (method === "POST") headers["X-OpenWorkplace-Request"] = "1";
  if (body !== undefined) headers["Content-Type"] = type;
  const response = await fetch(url, { method, headers, body, credentials: "same-origin", cache: "no-store" });
  return [response.status, new Uint8Array(await response.arrayBuffer())];
}

const STORE = "devices";

function database() {
  return new Promise((resolve, reject) => {
    const open = indexedDB.open("openworkplace", 1);
    open.onupgradeneeded = () => open.result.createObjectStore(STORE);
    open.onsuccess = () => resolve(open.result);
    open.onerror = () => reject(open.error);
  });
}

// Resolves once the transaction has committed.
async function transaction(mode, run) {
  const db = await database();
  try {
    return await new Promise((resolve, reject) => {
      const tx = db.transaction(STORE, mode, { durability: "strict" });
      const request = run(tx.objectStore(STORE));
      tx.oncomplete = () => resolve(request.result);
      tx.onabort = () => reject(tx.error);
    });
  } finally {
    db.close();
  }
}

export const dbGet = (key) => transaction("readonly", (s) => s.get(key));
export const dbPut = async (key, value) => void (await transaction("readwrite", (s) => s.put(value, key)));
export const dbDelete = async (key) => void (await transaction("readwrite", (s) => s.delete(key)));

// Resolves, once this tab holds the lock, to the function that releases it.
export function lock(name) {
  if (!navigator.locks) return Promise.resolve(() => {});
  return new Promise((held, failed) => {
    navigator.locks.request(name, () => new Promise((release) => held(release))).catch(failed);
  });
}

export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
export const origin = () => location.origin;
export const query = () => location.search;
export const forgetQuery = () => history.replaceState(null, "", location.pathname);
export const go = (url) => location.assign(url);
export const userAgent = () => navigator.userAgent;
export const now = () => Math.floor(Date.now() / 1000);

export function localTime(text) {
  const date = new Date(text);
  return Number.isNaN(date.getTime()) ? text : date.toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
}

// After the next render, so that the element is there.
export function focusLater(id) {
  requestAnimationFrame(() => document.getElementById(id)?.focus());
}

// A text field, with the cursor before what is already in it.
export function focusStart(id) {
  requestAnimationFrame(() => {
    const field = document.getElementById(id);
    field?.focus();
    field?.setSelectionRange?.(0, 0);
    if (field) field.scrollTop = 0;
  });
}

// While set, the browser asks before the page is left (an unsent draft is only in memory).
let unsaved = false;
addEventListener("beforeunload", (event) => {
  if (!unsaved) return;
  event.preventDefault();
  event.returnValue = true;
});
export const guardUnload = (on) => void (unsaved = on);

// Keys pressed on the page. `handler` answers whether it used the key. Returns the
// function that stops listening.
export function listenKeys(handler) {
  const listener = (event) => {
    if (event.defaultPrevented) return;
    const typing = !!event.target?.closest?.(
      'textarea, select, [contenteditable]:not([contenteditable="false"]), input:not([type="checkbox"], [type="radio"], [type="button"], [type="submit"])',
    );
    const held = event.repeat || event.isComposing;
    if (handler(event.key, event.ctrlKey || event.metaKey, event.altKey, typing, held)) event.preventDefault();
  };
  document.addEventListener("keydown", listener);
  return () => document.removeEventListener("keydown", listener);
}

// A preference of this browser. Never content: storage may be missing or refuse.
export function preference(name) {
  try {
    return localStorage.getItem("openworkplace." + name) ?? undefined;
  } catch {
    return undefined;
  }
}
export function setPreference(name, value) {
  try {
    localStorage.setItem("openworkplace." + name, value);
  } catch {
    // The choice then lasts as long as the page.
  }
}

export function removeElement(id) {
  document.getElementById(id)?.remove();
}

export function fatal(message) {
  const box = document.createElement("div");
  box.className = "fatal";
  box.setAttribute("role", "alert");
  box.textContent = "OpenWorkplace stopped working. Reload the page. " + message;
  document.body.prepend(box);
}
