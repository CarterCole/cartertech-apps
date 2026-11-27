// The few browser calls that are plainer in JavaScript than through bindings: fetch,
// IndexedDB, a cross-tab lock and some small things. No logic of the app is here.

export async function request(method, url, body) {
  const headers = {};
  if (method === "POST") headers["X-OpenWorkplace-Request"] = "1";
  if (body !== undefined) headers["Content-Type"] = "application/json";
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
