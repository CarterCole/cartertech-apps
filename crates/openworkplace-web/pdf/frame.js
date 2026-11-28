// The PDF preview, inside its sandboxed frame (docs/files.md, "PDF preview"). The frame
// has an opaque origin: it cannot reach the app's page, storage or session, and its
// policy lets it fetch nothing but these files. The app sends one document's octets; all
// that goes back is "ready", the number of pages, or one of a few error codes.
//
// A document is parsed in one worker and drawn in another, so that neither blocks the
// frame, which stops both when a document or a page takes too long. Nothing of a
// document runs: PDF.js's scripting sandbox is not vendored, XFA is off, and no
// annotation layer is made, so no link or button of a document can be pressed.

import { AnnotationMode, GlobalWorkerOptions, TextLayer, getDocument } from "./pdf.min.mjs";

const files = new URL("./", import.meta.url);
const app = files.origin;
// Opening a document and drawing its first page, and drawing any later page.
const OPEN_MS = 20_000;
const PAGE_MS = 20_000;
// The most pixels of a drawn page, its longest side, and the longest side on screen.
const MAX_PIXELS = 1 << 24;
const MAX_SIDE = 8192;
const MAX_SHOWN = 20_000;
// Points to CSS pixels, and the zoom steps.
const UNITS = 96 / 72;
const STEPS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 2, 3, 4];

const $ = (id) => document.getElementById(id);
const workers = [];
let opened = false;
let failed = false;
let timer;
let pdf;
let number = 1;
// "fit", or a factor of the page's own size.
let zoom = "fit";
let shownScale = 1;
// One more for every drawing: an earlier one then stops.
let latest = 0;
let task;
let layer;
let page;

function fail(code) {
  if (failed) return;
  failed = true;
  clearTimeout(timer);
  for (const worker of workers) worker.terminate();
  $("bar").hidden = true;
  $("sheet").replaceChildren();
  parent.postMessage({ t: "error", code }, app);
}

const limit = (milliseconds) => {
  clearTimeout(timer);
  timer = setTimeout(() => fail("timeout"), milliseconds);
};

// A worker of this opaque origin cannot be made from the app's URL, so it is a blob that
// imports the file. A classic one: Chrome refuses a module worker of a blob here. It
// says it is there once the file has run, and is not spoken to before that.
function start(name) {
  const file = JSON.stringify(new URL(name, files).href);
  const source = `import(${file}).then(() => postMessage({ loaded: true }), (e) => setTimeout(() => { throw e; }));`;
  const url = URL.createObjectURL(new Blob([source], { type: "text/javascript" }));
  const worker = new Worker(url);
  workers.push(worker);
  return new Promise((done, broken) => {
    worker.addEventListener("error", () => broken(new Error(name)), { once: true });
    worker.addEventListener("message", () => done(worker), { once: true });
  });
}

async function open(data) {
  limit(OPEN_MS);
  const [parser, drawer] = await Promise.all([
    start("pdf.worker.min.mjs"),
    start("pdf.renderer.min.mjs"),
  ]);
  parser.addEventListener("error", () => fail("failed"));
  GlobalWorkerOptions.workerPort = parser;
  // Without `OffscreenCanvas` PDF.js draws in the frame instead, in short slices.
  GlobalWorkerOptions.rendererPorts = [drawer];
  const loading = getDocument({
    data: new Uint8Array(data),
    cMapUrl: new URL("cmaps/", files).href,
    cMapPacked: true,
    standardFontDataUrl: new URL("standard_fonts/", files).href,
    // Image decoders in JavaScript: the frame's policy allows no WebAssembly.
    wasmUrl: new URL("wasm/", files).href,
    useWasm: false,
    useWorkerFetch: true,
    useSystemFonts: false,
    enableXfa: false,
    maxImageSize: MAX_PIXELS * 2,
    canvasMaxAreaInBytes: MAX_PIXELS * 4,
    verbosity: 0,
  });
  try {
    pdf = await loading.promise;
  } catch (error) {
    fail(error?.name === "PasswordException" ? "password" : "unreadable");
    return;
  }
  if (failed) return;
  $("count").textContent = `of ${pdf.numPages}`;
  $("page").max = pdf.numPages;
  $("bar").hidden = false;
  await draw();
  if (failed) return;
  parent.postMessage({ t: "pages", pages: pdf.numPages }, app);
  watchWidth();
}

// How large a page of `width` by `height` points is shown, in CSS pixels per point.
function scaleFor(width, height) {
  const room = $("scroll").clientWidth - 24;
  const wanted = zoom === "fit" ? Math.min(Math.max(room, 50) / width, STEPS.at(-1) * UNITS) : zoom * UNITS;
  return Math.min(wanted, MAX_SHOWN / Math.max(width, height));
}

function controls() {
  $("page").value = number;
  $("previous").setAttribute("aria-disabled", String(number <= 1));
  $("next").setAttribute("aria-disabled", String(number >= pdf.numPages));
  $("fit").setAttribute("aria-pressed", String(zoom === "fit"));
}

// Draw the chosen page, and only that one: pages are read as they are looked at.
async function draw() {
  const ticket = ++latest;
  task?.cancel();
  layer?.cancel();
  controls();
  // The first page has what is left of the time to open the document.
  if (page) limit(PAGE_MS);
  try {
    const next = await pdf.getPage(number);
    if (ticket !== latest) return;
    const plain = next.getViewport({ scale: 1 });
    if (!(plain.width > 0 && plain.height > 0)) throw new Error("empty page");
    const scale = scaleFor(plain.width, plain.height);
    const viewport = next.getViewport({ scale });
    const ratio = Math.min(
      globalThis.devicePixelRatio || 1,
      Math.sqrt(MAX_PIXELS / (viewport.width * viewport.height)),
      MAX_SIDE / Math.max(viewport.width, viewport.height),
    );
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.floor(viewport.width * ratio));
    canvas.height = Math.max(1, Math.floor(viewport.height * ratio));
    canvas.style.width = `${Math.floor(viewport.width)}px`;
    canvas.style.height = `${Math.floor(viewport.height)}px`;
    canvas.setAttribute("role", "img");
    canvas.setAttribute("aria-label", `Page ${number} as drawn`);
    task = next.render({
      canvas,
      viewport,
      transform: [canvas.width / viewport.width, 0, 0, canvas.height / viewport.height, 0, 0],
      // Annotations are painted as part of the page, and are nothing else.
      annotationMode: AnnotationMode.ENABLE,
      background: "#ffffff",
    });
    await task.promise;
    if (ticket !== latest) return;
    const text = document.createElement("div");
    text.className = "textLayer";
    const sheet = $("sheet");
    sheet.style.setProperty("--total-scale-factor", viewport.scale * next.userUnit);
    sheet.replaceChildren(canvas, text);
    layer = new TextLayer({ textContentSource: next.streamTextContent(), container: text, viewport });
    await layer.render();
    if (ticket !== latest) return;
    if (page && page !== next) page.cleanup();
    page = next;
    shownScale = scale / UNITS;
    clearTimeout(timer);
    $("zoom").textContent = `${Math.round(shownScale * 100)}%`;
    sheet.dataset.page = number;
    sheet.dataset.width = canvas.width;
    $("says").textContent = `Page ${number} of ${pdf.numPages}, ${$("zoom").textContent}`;
  } catch (error) {
    if (ticket === latest && error?.name !== "RenderingCancelledException") fail("draw");
  }
}

function goTo(wanted) {
  if (!pdf || failed) return;
  const next = Math.min(Math.max(Math.trunc(wanted) || number, 1), pdf.numPages);
  if (next === number) return controls();
  number = next;
  $("scroll").scrollTo(0, 0);
  draw();
}

function zoomTo(wanted) {
  if (!pdf || failed || wanted === undefined || wanted === zoom) return;
  zoom = wanted;
  draw();
}

const larger = () => zoomTo(STEPS.find((s) => s > shownScale * 1.01));
const smaller = () => zoomTo(STEPS.findLast((s) => s < shownScale * 0.99));

// A page fitted to the width is drawn again when the width changes.
function watchWidth() {
  let width = $("scroll").clientWidth;
  let wait;
  new ResizeObserver(() => {
    clearTimeout(wait);
    wait = setTimeout(() => {
      const now = $("scroll").clientWidth;
      if (Math.abs(now - width) < 2) return;
      width = now;
      if (zoom === "fit" && !failed) draw();
    }, 150);
  }).observe($("scroll"));
}

$("previous").addEventListener("click", () => goTo(number - 1));
$("next").addEventListener("click", () => goTo(number + 1));
$("page").addEventListener("change", () => goTo(Number($("page").value)));
$("smaller").addEventListener("click", smaller);
$("larger").addEventListener("click", larger);
$("fit").addEventListener("click", () => zoomTo("fit"));
addEventListener("keydown", (event) => {
  if (event.ctrlKey || event.metaKey || event.altKey) return;
  const typing = event.target === $("page");
  const act = {
    PageUp: () => goTo(number - 1),
    PageDown: () => goTo(number + 1),
    "+": typing ? undefined : larger,
    "=": typing ? undefined : larger,
    "-": typing ? undefined : smaller,
    0: typing ? undefined : () => zoomTo("fit"),
  }[event.key];
  if (!act) return;
  event.preventDefault();
  act();
});

// Only inside the app's page, in an opaque origin: never as a page of the app's origin.
if (self.origin === "null" && parent !== self) {
  addEventListener("message", (event) => {
    if (event.source !== parent || event.origin !== app || opened) return;
    if (event.data?.t !== "open" || !(event.data.data instanceof ArrayBuffer)) return;
    opened = true;
    open(event.data.data).catch(() => fail("failed"));
  });
  parent.postMessage({ t: "ready" }, app);
}
