// The few browser calls that are plainer in JavaScript than through bindings: fetch,
// IndexedDB, a cross-tab lock and some small things. No logic of the app is here.

export async function request(method, url, body, type) {
  const headers = {};
  if (method !== "GET") headers["X-OpenWorkplace-Request"] = "1";
  if (body !== undefined) headers["Content-Type"] = type;
  const response = await fetch(url, { method, headers, body, credentials: "same-origin", cache: "no-store" });
  return [response.status, new Uint8Array(await response.arrayBuffer())];
}

// The browser's keys. Every record is stored sealed (AES-GCM) under a key that the
// browser holds and never gives out: it is made non-extractable, so no code, this
// included, can read its bytes. The record's name is bound in, so records cannot be
// swapped. What is opened is still plain bytes in this page: Kith's vault signs and
// agrees on keys synchronously, which WebCrypto keys cannot (docs/design.md, "Keys").
const STORE = "devices";
const WRAPPING = "wrapping";
const WRAPPING_KEY = "key";
// Version 1 stored text. Version 2 also keeps an earlier client, which would not know
// what it reads, from opening the database.
const VERSION = 2;

const asked = (request) =>
  new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });

function database() {
  const open = indexedDB.open("openworkplace", VERSION);
  open.onupgradeneeded = () => {
    for (const name of [STORE, WRAPPING]) {
      if (!open.result.objectStoreNames.contains(name)) open.result.createObjectStore(name);
    }
  };
  return asked(open);
}

// Resolves, with what `run` returns holds then, once the transaction has committed.
async function transaction(store, mode, run) {
  const db = await database();
  try {
    return await new Promise((resolve, reject) => {
      const tx = db.transaction(store, mode, { durability: "strict" });
      const result = run(tx.objectStore(store));
      tx.oncomplete = () => resolve(result.result);
      tx.onabort = () => reject(tx.error);
    });
  } finally {
    db.close();
  }
}

// The wrapping key, made on first use. Of two tabs that make one, the first to store
// it wins, within one transaction.
async function wrappingKey() {
  const held = await transaction(WRAPPING, "readonly", (s) => s.get(WRAPPING_KEY));
  if (held) return held;
  const made = await crypto.subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
  return transaction(WRAPPING, "readwrite", (s) => {
    const kept = {};
    const get = s.get(WRAPPING_KEY);
    get.onsuccess = () => {
      kept.result = get.result ?? made;
      if (!get.result) s.add(made, WRAPPING_KEY);
    };
    return kept;
  });
}

const bound = (name) => new TextEncoder().encode("openworkplace browser keys v1\0" + name);

async function seal(name, text) {
  const key = await wrappingKey();
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const data = await crypto.subtle.encrypt(
    { name: "AES-GCM", iv, additionalData: bound(name) }, key, new TextEncoder().encode(text));
  return { v: 1, iv, data };
}

// The text of a stored record. One that does not open comes back as "", which nothing
// can read, so the app says so and offers to start again; it is not changed here.
async function unseal(name, record) {
  try {
    const key = await wrappingKey();
    const plain = await crypto.subtle.decrypt(
      { name: "AES-GCM", iv: record.iv, additionalData: bound(name) }, key, record.data);
    return new TextDecoder().decode(plain);
  } catch (error) {
    if (error?.name === "OperationError" || error instanceof TypeError) return "";
    throw error;
  }
}

// Seal every record still stored as text, as version 1 left them. A record that
// changed meanwhile is left for the next time.
async function sealStored() {
  const names = await transaction(STORE, "readonly", (s) => s.getAllKeys());
  for (const name of names) {
    const text = await transaction(STORE, "readonly", (s) => s.get(name));
    if (typeof text !== "string") continue;
    const record = await seal(name, text);
    await transaction(STORE, "readwrite", (s) => {
      const get = s.get(name);
      get.onsuccess = () => {
        if (get.result === text) s.put(record, name);
      };
      return get;
    });
  }
}

let migrated;
// Once per page, before the first use; tried again if it failed.
const ready = () =>
  (migrated ??= sealStored().catch((error) => {
    migrated = undefined;
    throw error;
  }));

export async function dbGet(name) {
  await ready();
  const record = await transaction(STORE, "readonly", (s) => s.get(name));
  if (record === undefined) return undefined;
  return typeof record === "string" ? record : unseal(name, record);
}

export async function dbPut(name, text) {
  await ready();
  const record = await seal(name, text);
  await transaction(STORE, "readwrite", (s) => s.put(record, name));
}

export async function dbDelete(name) {
  await ready();
  await transaction(STORE, "readwrite", (s) => s.delete(name));
}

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

export const localTimeOf = (seconds) => localTime(seconds * 1000);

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

// Files. A file chosen or dropped stays a `File`: it is read one slice at a time.
export function inputFiles(id) {
  const input = document.getElementById(id);
  const files = Array.from(input?.files ?? []);
  // The same file can then be chosen again.
  if (input) input.value = "";
  return files;
}

export function droppedFiles(event) {
  const items = Array.from(event.dataTransfer?.items ?? []).filter((i) => i.kind === "file");
  // Folders are not taken.
  return items
    .filter((i) => !i.webkitGetAsEntry?.()?.isDirectory)
    .map((i) => i.getAsFile())
    .filter(Boolean);
}

// A file dropped beside the drop zone would otherwise replace the app with it.
for (const type of ["dragover", "drop"]) {
  addEventListener(type, (event) => {
    if (event.dataTransfer?.types?.includes("Files")) event.preventDefault();
  });
}

export const fileName = (file) => file.name;
export const fileSize = (file) => file.size;
export const fileType = (file) => file.type;
export const fileModified = (file) => Math.floor(file.lastModified / 1000);
export const readSlice = async (file, start, end) => new Uint8Array(await file.slice(start, end).arrayBuffer());

// `bytes` is a view of the module's memory, so it is copied before anything is awaited.
export async function putBytes(url, bytes) {
  const response = await fetch(url, {
    method: "PUT",
    headers: { "X-OpenWorkplace-Request": "1", "Content-Type": "application/octet-stream" },
    body: new Blob([bytes]),
    credentials: "same-origin",
    cache: "no-store",
  });
  return [response.status, new Uint8Array(await response.arrayBuffer())];
}

// A download is gathered as blobs, which the browser may keep on disk, and offered only
// once every part has verified.
export const newPieces = () => [];
export const addPiece = (pieces, bytes) => void pieces.push(new Blob([bytes]));
export function saveFile(pieces, name) {
  const url = URL.createObjectURL(new Blob(pieces, { type: "application/octet-stream" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}
