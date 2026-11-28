// The app's side of the PDF preview. The frame (pdf/frame.js) is sandboxed with scripts
// and nothing else, so its origin is opaque; never add `allow-same-origin`, which with
// scripts is no sandbox. It is sent one document's octets and believed only so far as
// the three messages below, each of exactly that shape.

// What the frame may say went wrong. The words are the app's own.
const PROBLEMS = {
  unreadable: "This PDF cannot be read here.",
  password: "This PDF is protected by a password, which the preview does not take.",
  timeout: "This PDF took too long to draw, so the preview was stopped.",
  draw: "A page of this PDF cannot be drawn.",
  failed: "The PDF preview stopped working.",
};
// For the frame to load and show a first page; it allows itself less.
const OPEN_MS = 30_000;
const MAX_PAGES = 1_000_000;

// Ends the preview there is.
let stop = () => {};

function mount(host, data) {
  stop();
  const status = document.createElement("p");
  status.className = "small";
  status.setAttribute("role", "status");
  status.textContent = "Opening the PDF…";
  const frame = document.createElement("iframe");
  frame.id = "file-preview-frame";
  frame.title = "PDF preview";
  frame.setAttribute("sandbox", "allow-scripts");
  frame.setAttribute("allow", "");
  frame.referrerPolicy = "no-referrer";
  frame.src = "/pdfjs/frame.html";

  let unsent = data;
  let pages;
  const end = () => {
    clearTimeout(timer);
    removeEventListener("message", heard);
  };
  const problem = (code) => {
    end();
    const said = document.createElement("p");
    said.id = "pdf-problem";
    said.className = "notice";
    said.setAttribute("role", "alert");
    said.textContent = `${PROBLEMS[code]} Download the file instead.`;
    // Removing the frame ends everything in it, its workers included.
    host.replaceChildren(said);
  };
  const heard = (event) => {
    // The view that held the frame is gone.
    if (!frame.isConnected) return end();
    if (event.source !== frame.contentWindow || event.origin !== "null") return;
    const said = event.data;
    if (typeof said !== "object" || said === null) return;
    const fields = Object.keys(said).length;
    if (said.t === "ready" && fields === 1 && unsent) {
      // "*": an opaque origin can be named no other way. The frame is the one made here,
      // and its document can load no other.
      frame.contentWindow.postMessage({ t: "open", data: unsent }, "*", [unsent]);
      unsent = undefined;
    } else if (said.t === "pages" && fields === 2 && !pages && !unsent &&
        Number.isInteger(said.pages) && said.pages >= 1 && said.pages <= MAX_PAGES) {
      pages = said.pages;
      clearTimeout(timer);
      status.textContent = pages === 1 ? "1 page." : `${pages} pages.`;
      status.dataset.pages = pages;
    } else if (said.t === "error" && fields === 2 && typeof said.code === "string" &&
        Object.hasOwn(PROBLEMS, said.code)) {
      problem(said.code);
    }
  };
  const timer = setTimeout(() => (frame.isConnected ? problem("timeout") : end()), OPEN_MS);
  addEventListener("message", heard);
  stop = end;
  host.replaceChildren(status, frame);
}

// Show a PDF in the element of that id, once it is there. `bytes` is a view of the
// module's memory, so it is copied before anything is awaited.
export function showPdf(id, bytes) {
  const data = bytes.slice().buffer;
  requestAnimationFrame(() => {
    const host = document.getElementById(id);
    if (host) mount(host, data);
  });
}
