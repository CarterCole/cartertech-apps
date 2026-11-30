#!/usr/bin/env node
// The web client in a real headless Chrome with a virtual passkey: open the web app, make
// an account, approve this browser as a device, receive mail (the sample button and SMTP),
// read it in the page and see the tracking pixel listed as blocked. Then, with a second
// account in a second browser profile: compose, reply, reply all and forward, by keyboard
// and by button; send in sandbox mode, see the delivery states and a bounce; save a draft
// with an attachment, take it up after a reload, send it, download and forward what arrived;
// check that what was written is stored only sealed. Over the DevTools
// Network domain it checks that no browser asked any host but the app's own for
// anything. The two accounts also share a mailbox: the first creates it and adds the
// second with its history and the right to send; both read it; the second sends as it and
// on its behalf; a third browser, the second person's other device, is sent the keys; the
// second is removed, mail waits until the key is replaced, and it can then neither read new
// mail nor send as the address.
//
// Then files: folders and uploads by button and drag and drop (one in several parts),
// previews of an image and text in a frame that loads nothing, and of PDFs in the sandboxed
// PDF.js frame (pixels and text, pages and zoom by button and key, light and dark; a PDF
// with scripts and links does nothing, a corrupt one and one that never finishes show an
// error and leave the app usable; the frame can reach nothing but its own files),
// download, versions and restore, rename, move, trash; and a folder shared with the first
// account, which writes in it and is removed.
//
//   scripts/web-smoke.mjs      needs Node 22 or later (no packages), Google Chrome, cargo,
//                              the wasm-bindgen command (scripts/build-web.sh) and Docker
//
// Uses the throwaway Postgres of scripts/test-db.sh in a database of its own, and stops
// the container afterwards unless it was already running. Respects CARGO_TARGET_DIR.
// CHROME names another browser binary. WEB_SMOKE_SHOT is where the screenshot of the
// message view goes (default: web-smoke/web-message.png in cargo's target directory);
// the screens of sending go beside it.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { generateKeyPairSync, randomBytes } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { connect, createServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const CHROME = process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const PG = "openworkplace-test-pg";
const TIMEOUT = 45_000;
const step = (text) => console.log(`web-smoke: ${text}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// Everything to undo, newest first.
const cleanups = [];
let cleaned = false;
async function cleanup() {
  if (cleaned) return;
  cleaned = true;
  for (const undo of cleanups.reverse()) {
    try {
      await undo();
    } catch (e) {
      console.error(`web-smoke: cleanup: ${e.message}`);
    }
  }
}
for (const signal of ["SIGINT", "SIGTERM"]) {
  process.on(signal, () => cleanup().finally(() => process.exit(130)));
}

const run = (command, args, options = {}) =>
  execFileSync(command, args, { cwd: ROOT, encoding: "utf8", stdio: ["pipe", "pipe", "inherit"], ...options });

/** End a child process, forcibly if it does not go. */
async function stop(child) {
  if (child.exitCode !== null || child.signalCode !== null) return;
  const gone = new Promise((r) => child.once("exit", r));
  child.kill("SIGTERM");
  const forced = setTimeout(() => child.kill("SIGKILL"), 5000);
  await gone;
  clearTimeout(forced);
}

function freePort() {
  return new Promise((done, failed) => {
    const server = createServer();
    server.once("error", failed);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => done(port));
    });
  });
}

// ------------------------------------------------------------------ the server

function build() {
  step("building the server and the web client");
  run("cargo", ["build", "--quiet", "--locked", "-p", "openworkplace-server", "--features", "embedded-hub"]);
  const target = JSON.parse(run("cargo", ["metadata", "--format-version", "1", "--no-deps"])).target_directory;
  const web = join(target, "web-dist");
  process.stdout.write(run(join(ROOT, "scripts/build-web.sh"), [web]));
  return { bin: join(target, "debug/openworkplace"), web, target };
}

function database(tmp) {
  step("starting Postgres");
  const running = run("docker", ["ps", "--quiet", "--filter", `name=^${PG}$`]).trim();
  if (!running) {
    run(join(ROOT, "scripts/test-db.sh"), ["start"]);
    cleanups.push(() => run(join(ROOT, "scripts/test-db.sh"), ["stop"]));
  }
  const db = `websmoke_${process.pid}_${Math.floor(Date.now() / 1000)}`;
  const [owner, app] = [`${db}_owner`, `${db}_app`];
  const password = randomBytes(16).toString("hex");
  const psql = (sql) =>
    run("docker", ["exec", "-i", PG, "psql", "-q", "-v", "ON_ERROR_STOP=1", "-U", "postgres"], { input: sql });
  cleanups.push(() => {
    psql(`DROP DATABASE IF EXISTS ${db} WITH (FORCE);\nDROP ROLE IF EXISTS ${app}, ${owner};\n`);
  });
  // On standard input, so the password is in no argument list.
  psql(`CREATE ROLE ${owner} LOGIN NOSUPERUSER NOBYPASSRLS PASSWORD '${password}';
CREATE ROLE ${app} LOGIN NOSUPERUSER NOBYPASSRLS PASSWORD '${password}';
CREATE DATABASE ${db} OWNER ${owner};
`);
  const url = new URL(run(join(ROOT, "scripts/test-db.sh"), ["url"]).trim());
  const files = {};
  for (const [name, role] of [["database-url", app], ["owner-database-url", owner]]) {
    files[name] = join(tmp, name);
    writeFileSync(files[name], `postgres://${role}:${password}@${url.host}/${db}\n`, { mode: 0o600 });
  }
  return { ...files, db };
}

async function server(tmp, { bin, web }) {
  const files = database(tmp);
  const port = await freePort();
  const origin = `http://localhost:${port}`;
  // Only these settings reach the binary.
  const env = {
    PATH: process.env.PATH,
    RUST_LOG: "info",
    OPENWORKPLACE_DATABASE_URL_FILE: files["database-url"],
    OPENWORKPLACE_BLOB_DIR: join(tmp, "blobs"),
    OPENWORKPLACE_BINDING_KEY_FILE: join(tmp, "binding.key"),
    // Sandbox mode, the default: submission is offered and nothing leaves the machine.
    OPENWORKPLACE_OUTBOUND_KEY_FILE: join(tmp, "outbound.key"),
    OPENWORKPLACE_HOSTNAME: "mx.example.net",
    OPENWORKPLACE_SMTP_LISTEN: "127.0.0.1:0",
    OPENWORKPLACE_SMTP_AUTH: "none",
    OPENWORKPLACE_APP_LISTEN: `127.0.0.1:${port}`,
    OPENWORKPLACE_PUBLIC_URL: origin,
    OPENWORKPLACE_WEB_DIR: web,
    OPENWORKPLACE_HUB_DATA_DIR: join(tmp, "hub"),
    OPENWORKPLACE_TRIAL: "true",
    OPENWORKPLACE_TRIAL_DOMAIN: "openworkplace.test",
  };
  run(bin, ["binding-key", "new", env.OPENWORKPLACE_BINDING_KEY_FILE], { env });
  run(bin, ["outbound-key", "new", env.OPENWORKPLACE_OUTBOUND_KEY_FILE], { env });
  run(bin, ["migrate"], { env: { ...env, OPENWORKPLACE_DATABASE_OWNER_URL_FILE: files["owner-database-url"] } });
  step("starting the server");
  const child = spawn(bin, ["serve"], { env, stdio: ["ignore", "ignore", "pipe"] });
  let log = "";
  child.stderr.on("data", (d) => (log += d));
  cleanups.push(() => stop(child));
  for (let i = 0; i < 300; i++) {
    const listening = log.match(/ listening smtp=127\.0\.0\.1:(\d+) /);
    if (listening) {
      return { origin, smtp: Number(listening[1]), log: () => log, db: files.db, blobs: env.OPENWORKPLACE_BLOB_DIR };
    }
    assert.equal(child.exitCode, null, `the server exited:\n${log}`);
    await sleep(100);
  }
  throw new Error(`the server did not start listening:\n${log}`);
}

/**
 * Send one message over SMTP, as another server does. With `deferred`, the recipient or
 * the data is to be answered 451: the sender keeps the message.
 */
async function sendMail(port, to, message, { deferred = false } = {}) {
  const socket = connect({ host: "127.0.0.1", port });
  socket.setEncoding("utf8");
  socket.setTimeout(30_000, () => socket.destroy(new Error("SMTP timed out")));
  let buffer = "";
  let wake = () => {};
  let failure;
  socket.on("data", (d) => ((buffer += d), wake()));
  socket.on("error", (e) => ((failure = e), wake()));
  const expect = async (code, mayDefer = false) => {
    for (;;) {
      const last = buffer.match(/(?:^|\n)(\d{3}) [^\n]*\n/);
      if (last) {
        if (mayDefer && last[1] === "451") return true;
        assert.equal(last[1], code, `SMTP said: ${buffer}`);
        buffer = buffer.slice(last.index + last[0].length);
        return false;
      }
      if (failure) throw failure;
      await new Promise((r) => (wake = r));
    }
  };
  await expect("220");
  for (const [command, code] of [
    ["EHLO client.example.com", "250"],
    ["MAIL FROM:<sender@sender.example>", "250"],
    [`RCPT TO:<${to}>`, "250"],
    ["DATA", "354"],
    [`${message}\r\n.`, "250"],
    ["QUIT", "221"],
  ]) {
    socket.write(`${command}\r\n`);
    if (await expect(code, deferred)) {
      socket.end();
      return;
    }
    assert.ok(!(deferred && command.endsWith("\r\n.")), "the message was to be deferred");
  }
  socket.end();
}

// ------------------------------------------------------------------ the browser

/** The DevTools Protocol over one WebSocket, with flattened sessions. */
class Cdp {
  #next = 0;
  #waiting = new Map();
  #listeners = [];
  constructor(socket) {
    this.socket = socket;
    socket.addEventListener("message", ({ data }) => {
      const message = JSON.parse(data);
      if (message.id === undefined) {
        for (const listener of this.#listeners) listener(message);
        return;
      }
      const waiting = this.#waiting.get(message.id);
      this.#waiting.delete(message.id);
      if (message.error) waiting?.failed(new Error(`${waiting.method}: ${message.error.message}`));
      else waiting?.done(message.result);
    });
    socket.addEventListener("close", () => {
      for (const { failed, method } of this.#waiting.values()) failed(new Error(`${method}: the browser closed`));
      this.#waiting.clear();
    });
  }
  static async connect(url) {
    const socket = new WebSocket(url);
    await new Promise((done, failed) => {
      socket.addEventListener("open", done, { once: true });
      socket.addEventListener("error", () => failed(new Error("cannot reach the browser")), { once: true });
    });
    return new Cdp(socket);
  }
  on(listener) {
    this.#listeners.push(listener);
  }
  send(method, params = {}, sessionId) {
    const id = ++this.#next;
    return new Promise((done, failed) => {
      const timer = setTimeout(() => failed(new Error(`${method}: no answer`)), TIMEOUT);
      this.#waiting.set(id, {
        method,
        done: (v) => (clearTimeout(timer), done(v)),
        failed: (e) => (clearTimeout(timer), failed(e)),
      });
      this.socket.send(JSON.stringify({ id, method, params, sessionId }));
    });
  }
}

class Page {
  constructor(cdp, sessionId, targetId) {
    Object.assign(this, { cdp, sessionId, targetId });
  }
  send(method, params) {
    return this.cdp.send(method, params, this.sessionId);
  }
  async eval(expression) {
    const { result, exceptionDetails } = await this.send("Runtime.evaluate", {
      expression,
      // A frame's, when this stands for a frame.
      contextId: this.contextId,
      returnByValue: true,
      awaitPromise: true,
      userGesture: true,
    });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  }
  /** Press a key as a person does: the page's listeners and the focused field see it. */
  async press(key, { control = false } = {}) {
    const enter = key === "Enter";
    const event = {
      key,
      code: enter ? "Enter" : `Key${key.toUpperCase()}`,
      windowsVirtualKeyCode: enter ? 13 : key.toUpperCase().charCodeAt(0),
      modifiers: control ? 2 : 0,
    };
    const text = control || enter ? undefined : key;
    await this.send("Input.dispatchKeyEvent", { ...event, type: text ? "keyDown" : "rawKeyDown", text });
    await this.send("Input.dispatchKeyEvent", { ...event, type: "keyUp" });
  }
  /** Put `value` into a field, as typing it would. */
  async fill(selector, value) {
    await this.shown(selector);
    await this.eval(`(() => { const e = document.querySelector(${JSON.stringify(selector)});
      e.focus(); e.value = ${JSON.stringify(value)};
      e.dispatchEvent(new Event("input", { bubbles: true })); })()`);
  }
  value(selector) {
    return this.eval(`document.querySelector(${JSON.stringify(selector)})?.value ?? ""`);
  }
  /** Wait until `expression` is truthy, across navigations. */
  async wait(expression, what = expression) {
    const until = Date.now() + TIMEOUT;
    let last;
    while (Date.now() < until) {
      try {
        const value = await this.eval(expression);
        if (value) return value;
      } catch (e) {
        last = e;
      }
      await sleep(100);
    }
    const seen = await this.eval("location.href + '\\n' + document.body?.innerText").catch((e) => e.message);
    throw new Error(`timed out waiting for ${what}${last ? ` (${last.message})` : ""}\nthe page: ${seen}`);
  }
  shown(selector) {
    return this.wait(
      `(() => { const e = document.querySelector(${JSON.stringify(selector)});
        return !!e && !e.matches(":disabled") && e.getClientRects().length > 0; })()`,
      `${selector} to be usable`,
    );
  }
  async click(selector) {
    await this.shown(selector);
    await this.eval(`document.querySelector(${JSON.stringify(selector)}).click()`);
  }
  /** Reload, and be done only once the old document is gone. */
  async reload() {
    await this.eval(`window.__before = true`);
    await this.send("Page.reload");
    await this.wait(`!window.__before && !!document.body`, "the page to reload");
  }
  text(selector) {
    return this.eval(`document.querySelector(${JSON.stringify(selector)})?.textContent ?? ""`);
  }
  async screenshot(path) {
    const { data } = await this.send("Page.captureScreenshot", { format: "png" });
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, Buffer.from(data, "base64"));
  }
}

async function browser(tmp, name = "chrome-profile") {
  const profile = join(tmp, name);
  const child = spawn(
    CHROME,
    [
      "--headless=new",
      `--user-data-dir=${profile}`,
      "--remote-debugging-port=0",
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-background-networking",
      "--disable-component-update",
      "--disable-default-apps",
      "--disable-sync",
      "--password-store=basic",
      "--use-mock-keychain",
      // Keep the sandboxed message frame in its page's process. In a process of its own,
      // Chrome attaches the debugger too late to report the frame's first requests; the
      // control at the end of this script checks that they are seen.
      "--disable-features=IsolateSandboxedIframes",
      // Whatever the page did ask of another host would go nowhere.
      "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost",
      "about:blank",
    ],
    { stdio: "ignore" },
  );
  cleanups.push(() => stop(child));
  const portFile = join(profile, "DevToolsActivePort");
  let address;
  for (let i = 0; i < 300 && !address; i++) {
    if (existsSync(portFile)) {
      const [port, path] = readFileSync(portFile, "utf8").split("\n");
      if (path) address = `ws://127.0.0.1:${port}${path}`;
    }
    assert.equal(child.exitCode, null, "Chrome exited during start");
    if (!address) await sleep(100);
  }
  assert.ok(address, "Chrome did not say where its DevTools are");
  const cdp = await Cdp.connect(address);

  // `worlds`: each frame's own script context, by frame.
  const seen = { requests: [], problems: [], pages: [], failures: [], dialogs: [], worlds: new Map() };
  // Every target, frames included, is watched before it runs its first line.
  const autoAttach = { autoAttach: true, waitForDebuggerOnStart: true, flatten: true };
  async function attached({ sessionId, targetInfo, waitingForDebugger }) {
    const send = (method, params) => cdp.send(method, params, sessionId);
    // Queued in this order and not awaited one by one: some are answered only once the
    // target runs.
    const first = [
      // A worker that cannot be watched would be a hole in the check of requests, which
      // asserts that the PDF workers' own fetches were seen.
      targetInfo.type.endsWith("worker") ? send("Network.enable").catch(() => {}) : send("Network.enable"),
      send("Runtime.enable"),
      send("Log.enable").catch(() => {}),
      send("Target.setAutoAttach", autoAttach),
      targetInfo.type === "page" ? send("Page.enable") : null,
      waitingForDebugger ? send("Runtime.runIfWaitingForDebugger") : null,
    ];
    await Promise.all(first);
    if (targetInfo.type === "page") {
      await send("Emulation.setDeviceMetricsOverride", {
        width: 1280,
        height: 860,
        deviceScaleFactor: 1,
        mobile: false,
      });
      await send("WebAuthn.enable");
      const { authenticatorId } = await send("WebAuthn.addVirtualAuthenticator", {
        options: {
          protocol: "ctap2",
          transport: "internal",
          hasResidentKey: true,
          hasUserVerification: true,
          isUserVerified: true,
          automaticPresenceSimulation: true,
        },
      });
      const page = new Page(cdp, sessionId, targetInfo.targetId);
      page.authenticatorId = authenticatorId;
      // A new tab gets the passkeys of the first, as one person's browser would.
      const original = seen.pages[0];
      if (original) {
        const { credentials } = await original.send("WebAuthn.getCredentials", {
          authenticatorId: original.authenticatorId,
        });
        for (const credential of credentials) {
          await send("WebAuthn.addCredential", { authenticatorId, credential });
        }
      }
      seen.pages.push(page);
    }
  }
  cdp.on(({ method, params, sessionId }) => {
    if (method === "Target.attachedToTarget") {
      attached(params).catch((e) => seen.failures.push(`attaching to ${params.targetInfo.type}: ${e.message}`));
    } else if (method === "Network.requestWillBeSent") {
      const { url, method, postData } = params.request;
      seen.requests.push({ url, method, body: postData, sessionId });
    } else if (method === "Runtime.executionContextCreated" && params.context.auxData?.isDefault) {
      seen.worlds.set(params.context.auxData.frameId, params.context.id);
    } else if (method === "Page.javascriptDialogOpening") {
      seen.dialogs.push(params.message);
    } else if (method === "Network.webSocketCreated") {
      seen.requests.push({ url: params.url, method: "WEBSOCKET", sessionId });
    } else if (method === "Runtime.exceptionThrown") {
      const detail = params.exceptionDetails;
      seen.problems.push(`exception: ${detail.exception?.description ?? detail.text} (${detail.url ?? ""})`);
    } else if (method === "Runtime.consoleAPICalled" && params.type === "error") {
      seen.problems.push(`console: ${params.args.map((a) => a.value ?? a.description).join(" ")}`);
    } else if (method === "Log.entryAdded" && params.entry.level === "error") {
      if (params.entry.source === "network" && params.entry.url) {
        seen.requests.push({ url: params.entry.url, method: "FAILED", sessionId });
      }
      // A refused request (401 before sign-in) is logged as a network error.
      if (params.entry.source !== "network") {
        seen.problems.push(`${params.entry.source}: ${params.entry.text} (${params.entry.url ?? ""})`);
      }
    }
  });
  await cdp.send("Target.setAutoAttach", autoAttach);
  for (let i = 0; i < 300 && !seen.pages.length; i++) await sleep(100);
  assert.ok(seen.pages.length, `no page to drive ${seen.failures.join("; ")}`);
  return { cdp, seen, page: seen.pages[0] };
}

// ------------------------------------------------------------------ the person

const BASE58 = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
/** An Ed25519 public key as a did:key, to give sign-up as the recovery key. */
function recoveryKey() {
  const { x } = generateKeyPairSync("ed25519").publicKey.export({ format: "jwk" });
  const bytes = Buffer.concat([Buffer.from([0xed, 0x01]), Buffer.from(x, "base64url")]);
  let n = BigInt(`0x${bytes.toString("hex")}`);
  let out = "";
  for (; n > 0n; n /= 58n) out = BASE58[Number(n % 58n)] + out;
  return `did:key:z${out}`;
}

async function signUpAndIn(page, origin) {
  step("opening the app and creating an account with a virtual passkey");
  await page.send("Page.navigate", { url: `${origin}/` });
  await page.click("#sign-in");
  await page.click("#signup-link");
  await page.click("#start");
  await page.click('input[value="own"]');
  await page.shown("#own");
  await page.eval(`document.querySelector("#own").value = ${JSON.stringify(recoveryKey())}`);
  await page.click("#check-own");
  await page.click("#saved");
  await page.click("#create");
  await page.click("#continue");
  await page.click("#passkey");
}

async function approveDevice({ seen, page, cdp }) {
  step("adding this browser as a device, approved on the hub's page");
  await page.shown("#join-code");
  const code = (await page.text("#join-code")).trim();
  assert.match(code, /^[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}$/);
  const before = seen.pages.length;
  await page.click("#approval-link");
  for (let i = 0; i < 300 && seen.pages.length === before; i++) await sleep(100);
  const hub = seen.pages[before];
  assert.ok(hub, `the approval page did not open ${seen.failures.join("; ")}`);
  await hub.wait(
    `["signin", "claim"].some((id) => document.getElementById(id)?.getClientRects().length)`,
    "the approval page",
  );
  if (await hub.eval(`!!document.getElementById("signin")?.getClientRects().length`)) {
    await hub.click("#signin");
  }
  await hub.shown("#claim");
  assert.ok((await hub.text("#items")).includes(code), "both pages show the same code");
  await hub.click("#claim");
  await hub.click("#approve");
  await hub.wait(`document.getElementById("title")?.textContent === "Device added"`, "the device to be added");
  await cdp.send("Target.closeTarget", { targetId: hub.targetId });
}

const row = (text) =>
  `[...document.querySelectorAll("#messages button")].find((b) => b.textContent.includes(${JSON.stringify(text)}))`;

async function open(page, subject) {
  await page.wait(`!!${row(subject)}`, `a row with "${subject}"`);
  await page.eval(`${row(subject)}.click()`);
  await page.wait(
    `document.querySelector("#message-title")?.textContent.includes(${JSON.stringify(subject)}) &&
      !!document.querySelector("#message-frame")`,
    `"${subject}" to open`,
  );
}

/** The text of the message frame as rendered, which the page itself cannot read. */
async function renderedText(page) {
  const { root } = await page.send("DOM.getDocument", { depth: -1, pierce: true });
  const texts = [];
  const walk = (node, inFrame) => {
    if (inFrame && node.nodeType === 3) texts.push(node.nodeValue);
    for (const child of node.children ?? []) walk(child, inFrame);
    if (node.contentDocument) walk(node.contentDocument, true);
  };
  walk(root, false);
  return texts.join(" ");
}

async function checkBlocked(page) {
  const pixel = await page.eval(
    `[...document.querySelectorAll("#blocked li")]
      .filter((li) => li.querySelector(".label.pixel")?.textContent === "Tracking pixel")
      .map((li) => li.textContent).join("\\n")`,
  );
  assert.match(pixel, /pixel\.tracker\.example/, "the tracking pixel is listed as blocked");
  assert.match(await page.text("#blocked-summary"), /tracking pixels: 1\. Nothing was loaded\./);
  const frame = await page.eval(
    `(() => { const f = document.querySelector("#message-frame");
      return { sandbox: f.getAttribute("sandbox"), reachable: !!f.contentDocument, srcdoc: f.srcdoc }; })()`,
  );
  assert.equal(frame.sandbox, "", "the frame is sandboxed with nothing allowed");
  assert.equal(frame.reachable, false, "the frame has an origin of its own");
  assert.doesNotMatch(frame.srcdoc, /tracker\.example|\.sender\.example|images\.sample|href=|<script/i);
  return frame.srcdoc;
}

// ------------------------------------------------------------------ the keys kept in the browser

/** Page code: the app's key database, and one request in it, as promises. */
const IDB = `
  const ask = (r) => new Promise((done, failed) => {
    r.onsuccess = () => done(r.result); r.onerror = () => failed(r.error); });
  const open = (version, upgrade) => { const r = indexedDB.open("openworkplace", version);
    if (upgrade) r.onupgradeneeded = () => upgrade(r.result); return ask(r); };
  const bound = (name) => new TextEncoder().encode("openworkplace browser keys v1\\0" + name);`;

/** How the browser keeps its secrets: every record, and the key they are sealed under. */
const keyStorage = (page) =>
  page.eval(`(async () => { ${IDB}
    const db = await open();
    const store = (name) => db.transaction(name).objectStore(name);
    const names = await ask(store("devices").getAllKeys());
    const records = [];
    for (const name of names) {
      const value = await ask(store("devices").get(name));
      records.push({ name, sealed: typeof value === "object" && value.v === 1 && value.iv?.length === 12
          && value.data instanceof ArrayBuffer,
        readable: /signing|receive|rings|heads/.test(typeof value === "string" ? value
          : new TextDecoder().decode(value.data ?? new ArrayBuffer(0))) });
    }
    const key = db.objectStoreNames.contains("wrapping") ? await ask(store("wrapping").get("key")) : undefined;
    let exported = "";
    if (key) await crypto.subtle.exportKey("raw", key).then(() => (exported = "raw"), (e) => (exported = e.name));
    db.close();
    return { version: db.version, records, exported,
      key: key && { extractable: key.extractable, algorithm: key.algorithm.name, usages: [...key.usages].sort() } };
  })()`);

async function checkKeysSealed(page, kinds) {
  const found = await keyStorage(page);
  assert.equal(found.version, 2, "a version that earlier clients cannot open");
  assert.deepEqual(found.key, { extractable: false, algorithm: "AES-GCM", usages: ["decrypt", "encrypt"] });
  assert.equal(found.exported, "InvalidAccessError", "the wrapping key cannot be exported");
  for (const kind of kinds) {
    assert.ok(found.records.some((r) => r.name.startsWith(kind)), `a ${kind} record`);
  }
  for (const record of found.records) {
    assert.ok(record.sealed && !record.readable, `${record.name} is stored only sealed`);
  }
}

/**
 * Put the browser back as an earlier version of the app left it: version 1 of the
 * database, the keys as text. Run on a same-origin page without the app.
 */
const asEarlierVersion = (page) =>
  page.eval(`(async () => { ${IDB}
    let db = await open();
    const key = await ask(db.transaction("wrapping").objectStore("wrapping").get("key"));
    const names = await ask(db.transaction("devices").objectStore("devices").getAllKeys());
    const texts = [];
    for (const name of names) {
      const { iv, data } = await ask(db.transaction("devices").objectStore("devices").get(name));
      const plain = await crypto.subtle.decrypt({ name: "AES-GCM", iv, additionalData: bound(name) }, key, data);
      texts.push([name, new TextDecoder().decode(plain)]);
    }
    db.close();
    await ask(indexedDB.deleteDatabase("openworkplace"));
    db = await open(1, (d) => d.createObjectStore("devices"));
    const tx = db.transaction("devices", "readwrite");
    for (const [name, text] of texts) tx.objectStore("devices").put(text, name);
    await new Promise((done, failed) => { tx.oncomplete = done; tx.onabort = () => failed(tx.error); });
    db.close();
    return texts.length;
  })()`);

// ------------------------------------------------------------------ writing and sending

const mailbox = (name) =>
  `[...document.querySelectorAll(".mailboxes button")]
    .find((b) => b.querySelector(".name").textContent === ${JSON.stringify(name)})`;

async function chooseMailbox(page, name) {
  await page.wait(`!!${mailbox(name)}`, `the ${name} mailbox`);
  await page.eval(`${mailbox(name)}.click()`);
  await page.wait(`${mailbox(name)}.getAttribute("aria-current") === "true" &&
    document.querySelector(".list").getAttribute("aria-busy") === "false"`);
}

/** Ask for new mail until `expression` holds. */
async function refreshUntil(page, expression, what) {
  for (let i = 0; i < 60; i++) {
    await page.click("#refresh");
    await sleep(500);
    if (await page.eval(expression)) return;
  }
  await page.wait(expression, what);
}

const composing = (title) =>
  `document.querySelector("#compose-title")?.textContent === ${JSON.stringify(title)}`;
const composeClosed = `!document.querySelector("#compose-title")`;
const uploads = (seen) =>
  seen.requests.filter((r) => r.method === "POST" && new URL(r.url).pathname.startsWith("/jmap/upload/"));

/** Everything the recipient of a quotation could load or follow. */
const REMOTE = /https?:|tracker\.example|css\.sender|images\.sender|script\.sender|refresh\.sender|<img|<a |cid:|url\(/i;

/** Wait for the delivery section of the open message to show these states. */
async function delivery(page, wanted) {
  for (const [address, state] of Object.entries(wanted)) {
    await page.wait(
      `[...document.querySelectorAll("#delivery li")].some((li) =>
        li.dataset.state === ${JSON.stringify(state)} && li.textContent.includes(${JSON.stringify(address)}))`,
      `${address} to be ${state}`,
    );
  }
}

/** Whether anything this origin stores in the browser holds `text`, sealed or not. */
const stored = (page, text) =>
  page.eval(`(async () => { ${IDB}
    const kept = [JSON.stringify({ ...localStorage }), JSON.stringify({ ...sessionStorage }), document.cookie];
    for (const { name } of await indexedDB.databases()) {
      const db = await new Promise((done, failed) => { const r = indexedDB.open(name);
        r.onsuccess = () => done(r.result); r.onerror = () => failed(r.error); });
      for (const store of db.objectStoreNames) {
        const all = await new Promise((done, failed) => {
          const r = db.transaction(store).objectStore(store).getAll();
          r.onsuccess = () => done(r.result); r.onerror = () => failed(r.error); });
        kept.push(JSON.stringify(all));
        if (name !== "openworkplace" || store !== "devices") continue;
        // The app's records are sealed; open them with the key the page may use.
        const key = await ask(db.transaction("wrapping").objectStore("wrapping").get("key"));
        const names = await ask(db.transaction(store).objectStore(store).getAllKeys());
        for (const [i, { iv, data }] of all.entries()) {
          const plain = await crypto.subtle.decrypt(
            { name: "AES-GCM", iv, additionalData: bound(names[i]) }, key, data);
          kept.push(new TextDecoder().decode(plain));
        }
      }
      db.close();
    }
    for (const name of await caches.keys()) kept.push(name, (await (await caches.open(name)).keys()).join());
    return kept.some((k) => k.includes(${JSON.stringify(text)}));
  })()`);

const leaveAsks = (page) =>
  page.eval(`!window.dispatchEvent(new Event("beforeunload", { cancelable: true }))`);

async function sending({ first, second, app, address, canary, shot }) {
  const { page, seen } = first;
  const other = second.page;
  step("a second account, in a second browser profile");
  await signUpAndIn(other, app.origin);
  await approveDevice(second);
  await other.shown("#compose");
  const friend = (await other.text("#address")).trim();
  assert.notEqual(friend, address);

  step("compose (c): single keys are text while typing; bad addresses are named");
  const secret = `secret-${randomBytes(8).toString("hex")}`;
  const subject = `Grüße ${secret}`;
  await page.shown("#compose");
  await page.press("c");
  await page.wait(composing("New message"));
  await page.wait(`document.activeElement?.id === "compose-to"`, "the focus in To");
  assert.match(await page.text("#sandbox"), /not sent/);
  await page.shown("#compose-subject");
  await page.eval(`document.querySelector("#compose-subject").focus()`);
  for (const key of ["c", "r", "a", "f"]) await page.press(key);
  assert.equal(await page.value("#compose-subject"), "craf");
  assert.ok(await page.eval(composing("New message")), "typing started nothing else");
  await page.fill("#compose-to", "not an address");
  await page.click("#send");
  await page.wait(`document.querySelector("#compose-to").getAttribute("aria-invalid") === "true"`);
  assert.match(await page.text("#compose-to-error"), /not an address/);
  assert.equal(uploads(seen).length, 0, "nothing was uploaded");
  await page.fill("#compose-to", `Bö Friend <${friend}>`);
  assert.equal(await page.text("#compose-to-error"), "", "the complaint goes when the field changes");
  await page.fill("#compose-subject", subject);
  const body = `Hallo Bö,\nthe word is ${secret} — ünïcode 😀\n.\nFrom here = done`;
  await page.fill("#compose-body", body);
  await page.screenshot(shot("compose"));

  step("send it with Ctrl+Enter; Sent shows it delivered");
  await page.press("Enter", { control: true });
  await page.wait(composeClosed, "the draft to be sent");
  assert.equal(uploads(seen).length, 1);
  const upload = uploads(seen)[0].body;
  assert.ok(upload, "the monitor saw the uploaded message");
  assert.match(upload, /^From: /);
  assert.match(upload, /\r\nSubject: =\?utf-8\?B\?/);
  assert.match(upload, /Content-Transfer-Encoding: quoted-printable\r\n/);
  assert.ok(!/[^\x00-\x7f]/.test(upload), "the message is ASCII");
  await chooseMailbox(page, "Sent");
  await open(page, subject);
  await delivery(page, { [friend]: "Delivered" });

  step("the second account reads it and replies (r)");
  await refreshUntil(other, `!!${row(subject)}`, "the message to arrive");
  await open(other, subject);
  assert.ok((await other.text(".reader")).includes(address), "from the first account");
  await sleep(500);
  const read = await renderedText(other);
  for (const line of body.split("\n")) assert.ok(read.includes(line), `the body holds ${line}`);
  await other.press("r");
  await other.wait(composing("Reply"));
  assert.equal(await other.value("#compose-to"), address);
  assert.equal(await other.value("#compose-subject"), `Re: ${subject}`);
  const quoted = await other.value("#compose-body");
  assert.ok(quoted.includes(`> the word is ${secret}`), quoted);
  const answer = `answer-${randomBytes(8).toString("hex")}`;
  await other.fill("#compose-body", `${answer}${quoted}`);
  await other.click("#send");
  await other.wait(composeClosed, "the reply to be sent");
  const replied = uploads(second.seen)[0].body;
  assert.match(replied, /\r\nIn-Reply-To: <[^<>\s]+@openworkplace\.test>\r\n/);
  assert.match(replied, /\r\nReferences: <[^<>\s]+@openworkplace\.test>\r\n/);

  await chooseMailbox(page, "Inbox");
  await refreshUntil(page, `!!${row(`Re: ${subject}`)}`, "the reply to arrive");
  await open(page, `Re: ${subject}`);
  await sleep(500);
  assert.ok((await renderedText(page)).includes(answer));

  step("reply all and forward quote text only, with nothing a reader could load");
  await open(page, `Over SMTP ${canary}`);
  await page.press("a");
  await page.wait(composing("Reply to all"));
  assert.equal(await page.value("#compose-to"), "Ann Sender <ann@sender.example>");
  assert.equal(await page.value("#compose-cc"), "", "the account is not copied in");
  const all = await page.value("#compose-body");
  assert.ok(all.includes(canary) && all.includes("> An offer"), all);
  assert.doesNotMatch(all, REMOTE);
  // Untouched, so another may take its place.
  assert.equal(await leaveAsks(page), false);
  await open(page, `Over SMTP ${canary}`);
  await page.press("f");
  await page.wait(composing("Forward"));
  assert.equal(await page.value("#compose-subject"), `Fwd: Over SMTP ${canary}`);
  const forwarded = await page.value("#compose-body");
  assert.ok(forwarded.includes("Forwarded message") && forwarded.includes(canary), forwarded);
  assert.doesNotMatch(forwarded, REMOTE);

  step("the forward to another server is captured by the sandbox; an unknown address bounces");
  const external = "friend@remote.example";
  const nobody = "nobody-here@openworkplace.test";
  await page.fill("#compose-to", external);
  await page.fill("#compose-bcc", nobody);
  await page.click("#send");
  await page.wait(composeClosed, "the forward to be sent");
  const sentForward = uploads(seen).at(-1).body;
  assert.doesNotMatch(sentForward, REMOTE);
  assert.match(sentForward, /\r\nReferences: <web-smoke@sender\.example>\r\n/);
  await chooseMailbox(page, "Sent");
  await open(page, `Fwd: Over SMTP ${canary}`);
  await delivery(page, { [external]: "Captured", [nobody]: "Failed" });
  assert.match(await page.text("#delivery"), /Sandbox mode: not sent/);
  await page.wait(
    `${row(`Fwd: Over SMTP ${canary}`)}?.querySelector(".label.delivery")?.textContent === "Failed"`,
    "the row to say it failed",
  );
  await page.shown(".show-report");
  await page.screenshot(shot("sent"));
  await page.click(".show-report");
  await page.wait(
    `document.querySelector("#message-title")?.textContent.includes("Undelivered Mail") &&
      !!document.querySelector("#delivery-report") && !!document.querySelector("#message-frame")`,
    "the bounce",
  );
  await sleep(500);
  assert.ok((await renderedText(page)).includes(nobody));
  await chooseMailbox(page, "Inbox");
  await page.wait(
    `${row("Undelivered Mail")}?.querySelector(".label.report")?.textContent === "Delivery report"`,
    "the bounce to be marked in the Inbox",
  );

  step("a draft is saved sealed, with its attachment, and survives a reload");
  const unsent = `unsent-${randomBytes(8).toString("hex")}`;
  const folder = mkdtempSync(join(tmpdir(), "openworkplace-attach."));
  const name = "Anhang ünïcode report.txt";
  const attached = Buffer.from(`attached ${unsent}\r\n\u0000ÿ`.repeat(2000));
  writeFileSync(join(folder, name), attached);
  await page.click("#compose");
  await page.wait(composing("New message"));
  assert.equal(await leaveAsks(page), false);
  await page.fill("#compose-body", unsent);
  await page.fill("#compose-subject", unsent);
  assert.equal(await leaveAsks(page), true, "until it is saved");
  await pickFiles(page, "#compose-files", [join(folder, name)]);
  await page.wait(`document.querySelector("#compose-attachments").textContent.includes(${JSON.stringify(name)})`);
  const saved = `document.querySelector("#draft-saved").textContent.startsWith("Saved")`;
  await page.wait(saved, "the draft to be saved");
  assert.equal(await leaveAsks(page), false);
  assert.equal(await stored(page, unsent), false, "no browser storage holds the draft");
  assert.ok(await stored(page, "did:kith:"), "the check sees what is stored");
  const listing = await page.eval(`(async () => (await fetch("/api/drafts")).text())()`);
  assert.ok(listing.includes('"revision"') && !listing.includes(unsent) && !listing.includes("report"), listing);

  // Another message may be written meanwhile.
  await open(page, `Re: ${subject}`);
  await page.press("r");
  await page.wait(composing("Reply"));
  await page.reload();
  await page.shown("#compose");
  await chooseMailbox(page, "Drafts");
  const draft = `[...document.querySelectorAll("#drafts .draft")]
    .find((r) => r.querySelector(".subject").textContent === ${JSON.stringify(unsent)})`;
  await page.wait(`!!${draft}`, "the saved draft");
  assert.equal(await page.eval(`document.querySelectorAll("#drafts li").length`), 1, "an untouched reply is not saved");
  await page.eval(`${draft}.click()`);
  await page.wait(composing("New message"));
  assert.equal(await page.value("#compose-body"), unsent);
  await page.wait(`document.querySelector("#compose-attachments").textContent.includes(${JSON.stringify(name)})`);
  await page.screenshot(shot("draft"));

  step("sending it removes the draft; the attachment arrives as it was");
  await page.fill("#compose-to", friend);
  await page.click("#send");
  await page.wait(composeClosed, "the draft to be sent");
  await page.wait(`!document.querySelector("#drafts li")`, "the draft to be gone");
  await chooseMailbox(other, "Inbox");
  await refreshUntil(other, `!!${row(unsent)}`, "the message with the attachment");
  await open(other, unsent);
  await other.wait(`document.querySelector("#attachments")?.textContent.includes(${JSON.stringify(name)})`);
  const downloads = join(folder, "downloads");
  mkdirSync(downloads);
  await second.cdp.send("Browser.setDownloadBehavior", { behavior: "allow", downloadPath: downloads });
  await other.click(".save-attachment");
  let got;
  for (let i = 0; i < 200 && !got?.equals(attached); i++) {
    await sleep(100);
    if (existsSync(join(downloads, name))) got = readFileSync(join(downloads, name));
  }
  assert.ok(got?.equals(attached), "the download is the file that was attached");
  await other.press("f");
  await other.wait(composing("Forward"));
  await other.wait(`document.querySelector("#compose-attachments").textContent.includes(${JSON.stringify(name)})`,
    "the forward to take the attachment");
  await other.click("#compose-attachments .remove-attachment");
  await other.wait(`!document.querySelector("#compose-attachments li")`);
  await other.wait(saved, "the forward to be saved");
  await other.click("#discard");
  await other.click("#discard");
  await other.wait(composeClosed);
  rmSync(folder, { recursive: true, force: true });

  step("discarding takes two steps and removes the saved draft");
  await page.click("#compose");
  await page.wait(composing("New message"));
  await page.fill("#compose-subject", "to be discarded");
  await page.wait(saved, "the draft to be saved");
  await page.wait(`!!document.querySelector("#drafts li")`, "the list to show it");
  await page.click("#discard");
  assert.match(await page.text("#discard"), /for good/);
  await page.click("#discard");
  await page.wait(composeClosed);
  await page.wait(`!document.querySelector("#drafts li")`);
  assert.equal(await leaveAsks(page), false);
  await chooseMailbox(page, "Inbox");

  step("shortcuts can be turned off, and stay off after a reload");
  await page.eval(`document.querySelector(".shortcuts").open = true`);
  await page.click("#shortcuts-on");
  await page.press("c");
  await sleep(300);
  assert.ok(await page.eval(composeClosed), "c does nothing");
  await page.reload();
  await page.shown("#compose");
  assert.equal(await page.eval(`document.querySelector("#shortcuts-on").checked`), false);
  await page.press("c");
  await sleep(300);
  assert.ok(await page.eval(composeClosed));
  await page.eval(`document.querySelector(".shortcuts").open = true`);
  await page.click("#shortcuts-on");
  await page.eval(`document.querySelector(".shortcuts").open = false; document.activeElement.blur()`);
  await page.press("c");
  await page.wait(composing("New message"));
  await page.click("#discard");

  step("Sent holds sealed copies that this browser opens");
  await chooseMailbox(page, "Sent");
  await open(page, subject);
  await sleep(500);
  assert.ok((await renderedText(page)).includes(secret));
  const copies = await page.eval(`(async () => {
    const jmap = await (await fetch("/.well-known/jmap")).json();
    const account = Object.keys(jmap.accounts)[0];
    const call = async (calls) => (await (await fetch(jmap.apiUrl, { method: "POST",
      headers: { "Content-Type": "application/json", "X-OpenWorkplace-Request": "1" },
      body: JSON.stringify({ using: ["urn:ietf:params:jmap:core", "https://apps.cartercole.net/ns/jmap/sealed"],
        methodCalls: calls }) })).json()).methodResponses;
    const [[, boxes]] = await call([["Mailbox/get", { accountId: account, ids: null }, "m"]]);
    const sent = boxes.list.find((m) => m.role === "sent").id;
    const [, [, emails]] = await call([
      ["Email/query", { accountId: account, filter: { inMailbox: sent } }, "q"],
      ["Email/get", { accountId: account, "#ids": { resultOf: "q", name: "Email/query", path: "/ids" } }, "g"]]);
    return emails.list;
  })()`);
  assert.equal(copies.length, 3);
  for (const copy of copies) {
    assert.equal(copy.sealed.wraps.length, 3, "wrapped to this device");
    assert.ok(!("subject" in copy) && !("from" in copy));
  }
  assert.ok(!JSON.stringify(copies).includes(secret));
  if (app.db) {
    // What the server keeps: no row, file or log line holds what was written.
    const dump = run("docker", ["exec", PG, "pg_dump", "-U", "postgres", app.db], { maxBuffer: 1 << 28 });
    assert.ok(dump.includes(friend), "the dump holds the accounts");
    for (const word of [secret, answer, unsent]) {
      assert.ok(!dump.includes(word), "no text in the database");
      assert.ok(!dump.includes(Buffer.from(word).toString("hex")), "no octets in the database");
      assert.ok(!app.log().includes(word), "nothing in the log");
      for (const entry of readdirSync(app.blobs, { recursive: true, withFileTypes: true })) {
        if (!entry.isFile()) continue;
        assert.ok(!readFileSync(join(entry.parentPath, entry.name)).includes(word), "no text in the blobs");
      }
    }
  }
  await chooseMailbox(page, "Inbox");
}

// ------------------------------------------------------------------ shared mailboxes

/** Choose an option of a select, by value or by what it says. */
async function choose(page, selector, wanted) {
  await page.shown(selector);
  await page.wait(
    `(() => { const s = document.querySelector(${JSON.stringify(selector)});
      const all = [...s.options];
      const o = all.find((o) => o.value === ${JSON.stringify(wanted)}) ??
        all.find((o) => o.textContent.includes(${JSON.stringify(wanted)}));
      if (!o) return false;
      s.value = o.value; s.dispatchEvent(new Event("change", { bubbles: true })); return true; })()`,
    `an option "${wanted}" of ${selector}`,
  );
}

const selectedText = (page, selector) =>
  page.eval(`document.querySelector(${JSON.stringify(selector)})?.selectedOptions[0]?.textContent ?? ""`);

const account = (name) =>
  `[...document.querySelectorAll(".accounts button")]
    .find((b) => b.querySelector(".name").textContent === ${JSON.stringify(name)})`;

/** List the mail of an account, once the session has it. */
async function chooseAccount(page, name) {
  await refreshUntil(page, `!!${account(name)}`, `the account ${name}`);
  await page.eval(`${account(name)}.click()`);
  await page.wait(`${account(name)}?.getAttribute("aria-current") === "true" &&
    !!${mailbox("Inbox")} && document.querySelector(".list").getAttribute("aria-busy") === "false"`);
}

async function openSharing(page) {
  await page.click("#open-sharing");
  await page.wait(
    `!!document.querySelector("#sharing fieldset") && !document.querySelector("#sharing fieldset").disabled`,
    "the shared mailboxes screen",
  );
}

/** Wait until the last change is done, and fail on what the screen complains of. */
async function changed(page, condition, what) {
  await page.wait(
    `(() => { const problem = document.querySelector("#sharing-problem:not(.hidden)")?.textContent;
      if (problem) return true;
      const f = document.querySelector("#sharing fieldset");
      return !!f && !f.disabled && (${condition}); })()`,
    what,
  );
  assert.equal(
    await page.eval(`document.querySelector("#sharing-problem:not(.hidden)")?.textContent ?? ""`),
    "",
    what,
  );
}

const message = (to, subject, text) =>
  [
    "From: Sender <sender@sender.example>",
    `To: <${to}>`,
    `Subject: ${subject}`,
    "Date: Fri, 27 Nov 2026 10:00:00 +0000",
    `Message-ID: <${randomBytes(8).toString("hex")}@sender.example>`,
    "",
    text,
  ].join("\r\n");

/** What a JMAP Email/query on `id` answers this browser's session. */
const queried = (page, id) =>
  page.eval(`(async () => {
    const answer = await (await fetch("/jmap/api", { method: "POST",
      headers: { "Content-Type": "application/json", "X-OpenWorkplace-Request": "1" },
      body: JSON.stringify({ using: ["urn:ietf:params:jmap:core", "https://apps.cartercole.net/ns/jmap/sealed"],
        methodCalls: [["Email/query", { accountId: ${JSON.stringify(id)} }, "q"]] }) })).json();
    const [name, result] = answer.methodResponses[0];
    return name === "error" ? result.type : name;
  })()`);

/** Read the open message's frame and check it holds `text`. */
async function reads(page, subject, text) {
  await open(page, subject);
  await sleep(500);
  assert.ok((await renderedText(page)).includes(text), `"${subject}" holds its text`);
}

async function addMember(page, card, { address, fingerprint, history, send }) {
  await page.fill(`${card} .member-address`, address);
  await page.click(`${card} .member-lookup`);
  await page.shown(`${card} .found .confirm-fingerprint`);
  assert.equal(
    (await page.text(`${card} .found .fingerprint`)).trim(),
    fingerprint,
    "both screens show the same fingerprint",
  );
  assert.ok(
    await page.eval(`document.querySelector(${JSON.stringify(`${card} .member-add`)}).disabled`),
    "nobody is added before the fingerprint is confirmed",
  );
  await page.click(`${card} .found .confirm-fingerprint`);
  await choose(page, `${card} .history`, history);
  if (send) await choose(page, `${card} select.send`, send);
  await page.click(`${card} .member-add`);
  await changed(page, `!!document.querySelector('li.member[data-member="${address}"]')`, "the member to be added");
}

async function sharedMailboxes({ first, second, tmp, app, address, shot }) {
  const { page } = first;
  const other = second.page;
  const friend = (await other.text("#address")).trim();
  const secret = randomBytes(6).toString("hex");
  const shared = `support-${secret}@openworkplace.test`;
  const card = `section[data-account="${shared}"]`;
  const subject = (name) => `Shared ${name} ${secret}`;
  const arrive = (name, options) =>
    sendMail(app.smtp, shared, message(shared, subject(name), `The ${name} word is ${secret}-${name}.`), options);

  step("A creates the organisation, after its warning, and a shared mailbox");
  await openSharing(page);
  await page.shown('#org-create input[value="admins_only"]');
  assert.match(await page.text("#org-create"), /Warning: .*server holds the organisation keys/s);
  assert.ok(await page.eval(`document.querySelector("#org-submit").disabled`));
  await page.click('#org-create input[value="admins_only"]');
  await page.click("#org-accept");
  await page.click("#org-submit");
  await changed(page, `!!document.querySelector("#new-shared-address")`, "the organisation");
  await page.fill("#new-shared-address", shared);
  await page.click("#new-shared-create");
  await changed(page, `!!document.querySelector(${JSON.stringify(card)})`, "the shared mailbox");
  assert.equal(await page.eval(`document.querySelectorAll(${JSON.stringify(`${card} .keys`)}).length`), 0);
  assert.match(await page.text(`${card} .thin`), /Only one person/);
  await arrive("first");

  step("A adds B with all history and send-as, after comparing fingerprints");
  await openSharing(other);
  const fingerprint = (await other.text("#my-fingerprint")).trim();
  assert.match(fingerprint, /^([0-9a-f]{4} ){7}[0-9a-f]{4}$/);
  await openSharing(page);
  await addMember(page, card, { address: friend, fingerprint, history: "all", send: "as" });
  assert.equal(await page.eval(`!!document.querySelector(${JSON.stringify(`${card} .thin`)})`), false);
  for (const [scheme, name] of [["dark", "sharing-dark"], ["light", "sharing"]]) {
    await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: scheme }] });
    await sleep(300);
    await page.screenshot(shot(name));
  }
  await page.send("Emulation.setEmulatedMedia", { features: [] });

  step("mail arrives and both read it, B with what came before it was added");
  await arrive("second");
  await chooseAccount(page, shared);
  await refreshUntil(page, `!!${row(subject("second"))}`, "the shared mail");
  await reads(page, subject("second"), `${secret}-second`);
  await chooseAccount(other, shared);
  await reads(other, subject("first"), `${secret}-first`);
  await reads(other, subject("second"), `${secret}-second`);
  await other.screenshot(shot("shared"));
  const sharedId = await other.eval(`fetch("/.well-known/jmap").then((r) => r.json())
    .then((s) => Object.entries(s.accounts).find(([, a]) => a.name === ${JSON.stringify(shared)})[0])`);
  assert.equal(await queried(other, sharedId), "Email/query");

  step("B sends as the shared address; the copy is the mailbox's");
  const sendFrom = async (way, name) => {
    await other.click("#compose");
    await other.wait(composing("New message"));
    if (way === "(send as)") {
      assert.equal(await selectedText(other, "#compose-from"), `${shared} (send as)`);
    } else {
      await choose(other, "#compose-from", way);
    }
    await other.fill("#compose-to", address);
    await other.fill("#compose-subject", subject(name));
    await other.fill("#compose-body", `The ${name} word is ${secret}-${name}.`);
    const before = uploads(second.seen).length;
    await other.click("#send");
    await other.wait(composeClosed, `the message ${way} to be sent`);
    const upload = uploads(second.seen)[before];
    assert.ok(new URL(upload.url).pathname.includes(sharedId), "uploaded to the shared account");
    return upload.body;
  };
  const sentAs = await sendFrom("(send as)", "as");
  assert.ok(sentAs.startsWith(`From: ${shared}\r\n`), sentAs);
  assert.doesNotMatch(sentAs, /\r\nSender:/);
  await chooseMailbox(other, "Sent");
  await reads(other, subject("as"), `${secret}-as`);
  await delivery(other, { [address]: "Delivered" });
  await openSharing(page);
  await chooseAccount(page, address);
  await chooseMailbox(page, "Inbox");
  await refreshUntil(page, `!!${row(subject("as"))}`, "the message sent as the mailbox");
  await reads(page, subject("as"), `${secret}-as`);
  // In one's own mail a reply goes to the shared address, from oneself.
  await page.click("#reply");
  await page.wait(composing("Reply"));
  assert.equal(await page.value("#compose-to"), shared);
  assert.equal(await selectedText(page, "#compose-from"), address);
  await page.click("#discard");
  await chooseAccount(page, shared);
  await chooseMailbox(page, "Sent");
  await reads(page, subject("as"), `${secret}-as`);

  step("allowed to send on its behalf too, B does, with its own address in Sender");
  await openSharing(page);
  const member = `li.member[data-member="${friend}"]`;
  await choose(page, `${member} .member-send`, "both");
  await page.click(`${member} .member-send-save`);
  await changed(page, `document.querySelector(${JSON.stringify(`${member} .member-send`)}).value === "both" &&
    document.querySelector(${JSON.stringify(`${member} .member-send-save`)}).disabled`, "both ways");
  await chooseAccount(other, shared);
  await other.wait(`document.querySelector(".list").getAttribute("aria-busy") === "false"`);
  await other.click("#refresh");
  await sleep(1000);
  const behalf = await sendFrom("on behalf", "behalf");
  assert.ok(behalf.startsWith(`From: ${shared}\r\nSender: ${friend}\r\n`), behalf);
  await chooseMailbox(other, "Sent");
  await open(other, subject("behalf"));
  await delivery(other, { [address]: "Delivered" });

  step("B's other browser waits for the key, and B's first one sends it with the history");
  const third = await browser(tmp, "chrome-profile-3");
  const { credentials } = await other.send("WebAuthn.getCredentials", { authenticatorId: other.authenticatorId });
  for (const credential of credentials) {
    await third.page.send("WebAuthn.addCredential", { authenticatorId: third.page.authenticatorId, credential });
  }
  await third.page.send("Page.navigate", { url: `${app.origin}/` });
  await third.page.click("#sign-in");
  await third.page.click("#passkey");
  await approveDevice(third);
  await chooseAccount(third.page, shared);
  await third.page.wait(`!!${row("Waiting for the key")}`, "the mail to wait for the key");
  assert.match(await third.page.text(".list .keys"), /has no key for this mailbox yet/);
  await openSharing(other);
  await other.shown("#waiting .send-keys");
  assert.match(await other.text("#waiting"), /Another browser of yours/);
  await choose(other, "#waiting .history", "all");
  await other.click("#waiting .send-keys");
  await changed(other, `!document.querySelector("#waiting")`, "the keys to be sent");
  await chooseAccount(third.page, shared);
  await refreshUntil(third.page, `!!${row(subject("first"))}`, "the other browser to read");
  await reads(third.page, subject("first"), `${secret}-first`);

  step("A removes B's access: mail is deferred, and B cannot send as the address");
  await chooseAccount(other, shared);
  await other.click("#compose");
  await other.wait(composing("New message"));
  assert.match(await selectedText(other, "#compose-from"), /send as/);
  await other.fill("#compose-to", address);
  await other.fill("#compose-subject", subject("too-late"));
  await openSharing(page);
  await page.click(`${member} .member-remove`);
  await page.click(`${member} .remove-only`);
  await changed(page, `!!document.querySelector(${JSON.stringify(`${card} .rekey-due`)})`, "a new key to be due");
  assert.match(await page.text(`${card} .rekey-due`), /access was removed/);
  await arrive("deferred", { deferred: true });
  await other.click("#send");
  await other.wait(
    `document.querySelector("#compose-problem")?.textContent.includes("you may not send as ${shared}")`,
    "why it was not sent",
  );
  await other.wait(
    `document.querySelector(".alert").textContent.includes("no longer have access to ${shared}")`,
    "B to be told",
  );
  await other.wait(`!${account(shared)}`, "the account to go");
  // The identities are read again after the accounts: the list follows.
  await other.wait(
    `document.querySelector("#compose-from")?.selectedOptions[0]?.textContent.includes("no longer send from")`,
    "From to say the address is gone",
  );
  await other.click("#send");
  await other.wait(
    `document.querySelector("#compose-from-error").textContent.includes("no longer send")`,
    "the From field to say why",
  );

  step("the manager sees the key is due, replaces it, and mail flows");
  await chooseAccount(page, shared);
  await page.shown(".list .rekey-due .rekey-now");
  await page.screenshot(shot("rekey-due"));
  await page.click(".list .rekey-due .rekey-now");
  await page.wait(`!document.querySelector(".list .rekey-due")`, "the key to be replaced");
  await arrive("after");
  await refreshUntil(page, `!!${row(subject("after"))}`, "mail to flow again");
  await reads(page, subject("after"), `${secret}-after`);
  await reads(page, subject("first"), `${secret}-first`);

  step("B reads no new mail, by the app or by asking");
  await other.click("#discard");
  await other.click("#discard");
  await other.wait(composeClosed);
  await other.click("#refresh");
  await sleep(1000);
  assert.equal(await queried(other, sharedId), "accountNotFound");
  assert.equal(await queried(third.page, sharedId), "accountNotFound");
  assert.equal(await other.eval(`document.body.innerText.includes(${JSON.stringify(subject("after"))})`), false);
  assert.equal(await other.eval(`fetch("/api/shared/${sharedId}/state").then((r) => r.status)`), 404);

  step("added again without history, B reads only new mail; removed with a new key at once");
  await openSharing(page);
  await addMember(page, card, { address: friend, fingerprint, history: "none" });
  await arrive("again");
  await chooseAccount(other, shared);
  await refreshUntil(other, `!!${row(subject("again"))}`, "B to read new mail");
  await reads(other, subject("again"), `${secret}-again`);
  await other.wait(`!!${row("Sent before your access")}`, "earlier mail to be named so");
  await other.eval(`${row("Sent before your access")}.click()`);
  await other.wait(`document.querySelector(".reader").textContent.includes("start later than this message")`);
  assert.equal(await other.eval(`document.body.innerText.includes("${secret}-after")`), false);
  await openSharing(page);
  await page.click(`${member} .member-remove`);
  await page.click(`${member} .remove-rekey`);
  await changed(page, `!document.querySelector(${JSON.stringify(member)})`, "B to be removed");
  assert.equal(await page.eval(`!!document.querySelector(".rekey-due")`), false);
  await arrive("final");
  await chooseAccount(page, shared);
  await refreshUntil(page, `!!${row(subject("final"))}`, "mail without a wait");
  await reads(page, subject("final"), `${secret}-final`);
  assert.equal(await queried(other, sharedId), "accountNotFound");

  if (app.db) {
    const dump = run("docker", ["exec", PG, "pg_dump", "-U", "postgres", app.db], { maxBuffer: 1 << 28 });
    assert.ok(dump.includes(shared), "the dump holds the mailbox");
    for (const word of [`${secret}-first`, subject("after"), `${secret}-behalf`]) {
      assert.ok(!dump.includes(word) && !app.log().includes(word), "no shared mail in the clear");
      for (const entry of readdirSync(app.blobs, { recursive: true, withFileTypes: true })) {
        if (entry.isFile()) assert.ok(!readFileSync(join(entry.parentPath, entry.name)).includes(word));
      }
    }
  }
  await chooseAccount(page, address);
  return third;
}

// ------------------------------------------------------------------ files

const fileRow = (name) =>
  `[...document.querySelectorAll("#files .file-row")].find((r) => r.dataset.name === ${JSON.stringify(name)})`;

/** Wait until the Files screen is idle and `condition` holds, failing on a complaint. */
async function filed(page, condition, what) {
  const problem = `(document.querySelector("#files-problem:not(.hidden)")?.textContent ?? "")`;
  await page.wait(
    `(() => { if (${problem}) return true;
      const busy = document.querySelector("#files .files-bar fieldset:disabled, #files .file-detail fieldset:disabled");
      const loading = document.querySelector('#drop-zone[aria-busy="true"]');
      return !busy && !loading && (${condition}); })()`,
    what,
  );
  assert.equal(await page.eval(problem), "", what);
}

async function openFiles(page) {
  await page.click("#open-files");
  await filed(page, `!!document.querySelector("#files .file-account.own")`, "the Files screen");
}

async function chooseRow(page, name, part = "button.row") {
  await page.wait(`!!${fileRow(name)}`, `a row "${name}"`);
  await page.eval(`${fileRow(name)}.querySelector(${JSON.stringify(part)}).click()`);
}

/** Open a folder from the list. */
async function enter(page, name) {
  await chooseRow(page, name);
  await page.wait(
    `[...document.querySelectorAll("#files .crumb")].at(-1)?.textContent.trim() === ${JSON.stringify(name)}`,
    `to be in ${name}`,
  );
}

/** The side panel of a file, or of a folder ("Details"). */
async function details(page, name, folder = false) {
  await chooseRow(page, name, folder ? "button.more" : "button.row");
  await page.wait(`document.querySelector("#file-title")?.textContent === ${JSON.stringify(name)}`, `${name}'s panel`);
}

async function pickFiles(page, selector, paths) {
  await page.wait(`!!document.querySelector(${JSON.stringify(selector)})`, selector);
  const { result } = await page.send("Runtime.evaluate", {
    expression: `document.querySelector(${JSON.stringify(selector)})`,
  });
  await page.send("DOM.setFileInputFiles", { files: paths, objectId: result.objectId });
}

async function dropFiles(page, paths) {
  const { x, y } = await page.eval(`(() => { const r = document.querySelector("#drop-zone").getBoundingClientRect();
    // A banner above the app can push the list's end out of view.
    return { x: r.left + r.width / 2, y: Math.min(r.bottom, innerHeight) - 20 }; })()`);
  const data = { items: [], files: paths, dragOperationsMask: 1 };
  for (const type of ["dragEnter", "dragOver", "drop"]) {
    await page.send("Input.dispatchDragEvent", { type, x, y, data });
  }
}

/** Download what `selector` offers and answer its octets. */
async function downloaded(browser, selector, directory, name) {
  rmSync(directory, { recursive: true, force: true });
  mkdirSync(directory, { recursive: true });
  await browser.cdp.send("Browser.setDownloadBehavior", { behavior: "allow", downloadPath: directory });
  await browser.page.click(selector);
  const path = join(directory, name);
  for (let i = 0; i < 400; i++) {
    if (existsSync(path)) {
      // The app reads the files again before it takes the next change.
      await filed(browser.page, "true", `the download of ${name} to end`);
      return readFileSync(path);
    }
    await sleep(100);
  }
  throw new Error(`${name} was not downloaded: ${readdirSync(directory)}`);
}

/** A PDF of these objects, numbered from 1, the first its catalog. ASCII only. */
function pdfOf(objects) {
  let out = "%PDF-1.7\n";
  const offsets = objects.map((object, i) => {
    const at = out.length;
    out += `${i + 1} 0 obj\n${object}\nendobj\n`;
    return at;
  });
  const xref = out.length;
  out += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n`;
  out += offsets.map((o) => `${String(o).padStart(10, "0")} 00000 n \n`).join("");
  return `${out}trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
}

const stream = (content, dictionary = "") =>
  `<< ${dictionary} /Length ${content.length} >>\nstream\n${content}\nendstream`;
const pageOf = (content, more = "") =>
  `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 140] /Contents ${content} 0 R ${more} >>`;

/**
 * Three pages of 200 by 140 points, each with a rectangle of its own colour from (20, 20)
 * to (180, 80) and a line of text in a font the file leaves out. The second also has a
 * fax-coded black image at (150, 100) and Japanese text through a predefined CMap.
 */
function drawing() {
  const text = (words) => `BT /F1 14 Tf 20 110 Td (${words}) Tj ET`;
  const fill = (colour) => `${colour} rg 20 20 160 60 re f`;
  return pdfOf([
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R 5 0 R 7 0 R] /Count 3 /Resources << /Font << /F1 9 0 R /F2 10 0 R >> /XObject << /Fax 13 0 R >> >> >>",
    pageOf(4),
    stream(`${fill("0 0 1")} ${text("Alpha page")}`),
    pageOf(6),
    stream(`${fill("1 0 0")} ${text("Beta page")} BT /F2 14 Tf 20 90 Td <65E5672C> Tj ET q 30 0 0 30 150 100 cm /Fax Do Q`),
    pageOf(8),
    stream(`${fill("0 1 0")} ${text("Gamma page")}`),
    "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    "<< /Type /Font /Subtype /Type0 /BaseFont /HeiseiMin-W3 /Encoding /UniJIS-UCS2-H /DescendantFonts [11 0 R] >>",
    "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /HeiseiMin-W3 /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 2 >> /FontDescriptor 12 0 R >>",
    "<< /Type /FontDescriptor /FontName /HeiseiMin-W3 /Flags 4 /FontBBox [0 -200 1000 900] /ItalicAngle 0 /Ascent 900 /Descent -200 /CapHeight 700 /StemV 80 >>",
    // Eight white rows of Group 4 fax code, read with black as 1.
    stream("FFFFFFFFFFFFFFFF>", "/Type /XObject /Subtype /Image /Width 8 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 1 /Filter [/ASCIIHexDecode /CCITTFaxDecode] /DecodeParms [null << /K -1 /Columns 8 /Rows 8 /BlackIs1 true >>]"),
  ]);
}

const TRAP = "https://pdf.tracker.example";

/**
 * A page that tries what a PDF can: scripts on opening the document and the page, a link
 * over the whole page, links out of the file, a button with a script, an XFA form and an
 * image kept at a URL. It draws a green rectangle.
 */
function hostilePdf() {
  const script = `app.alert('pdf'); app.launchURL('${TRAP}/js', true); this.submitForm('${TRAP}/form');`;
  const link = (action, rect = "0 0 200 140") => `<< /Type /Annot /Subtype /Link /Rect [${rect}] /A ${action} >>`;
  return pdfOf([
    "<< /Type /Catalog /Pages 2 0 R /OpenAction 5 0 R /AA << /WC 5 0 R >> /Names << /JavaScript << /Names [(a) 5 0 R] >> >> /AcroForm << /Fields [9 0 R] /XFA 10 0 R >> /NeedsRendering true >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    pageOf(4, "/Annots [6 0 R 7 0 R 8 0 R 9 0 R] /AA << /O 5 0 R /C 5 0 R >> /Resources << /XObject << /Far 11 0 R >> >>"),
    stream("0 1 0 rg 20 20 160 100 re f q 10 0 0 10 0 0 cm /Far Do Q"),
    `<< /S /JavaScript /JS (${script.replaceAll("(", "\\(").replaceAll(")", "\\)")}) >>`,
    link(`<< /S /URI /URI (${TRAP}/link) >>`),
    link(`<< /S /GoToR /F (${TRAP}/other.pdf) /D [0 /Fit] /NewWindow true >>`),
    link(`<< /S /Launch /F (${TRAP}/launch) >>`),
    `<< /Type /Annot /Subtype /Widget /FT /Btn /Ff 65536 /T (go) /Rect [0 0 200 140] /A 5 0 R /AA << /E 5 0 R /D 5 0 R /U 5 0 R >> >>`,
    stream(`<xdp:xdp xmlns:xdp="http://ns.adobe.com/xdp/"><template xmlns="http://www.xfa.org/schema/xfa-template/3.0/"/></xdp:xdp>`),
    stream("", `/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /F (${TRAP}/image) /FFilter /FlateDecode`),
  ]);
}

/** A small file whose page draws a form that draws ten more, ten deep: it never ends. */
function endlessPdf() {
  const depth = 10;
  const form = (i) =>
    stream(i === depth - 1 ? "0 0 1 1 re f" : "/Next Do ".repeat(10),
      `/Type /XObject /Subtype /Form /BBox [0 0 200 140] ${i === depth - 1 ? "" : `/Resources << /XObject << /Next ${6 + i} 0 R >> >>`}`);
  return pdfOf([
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
    pageOf(4, "/Resources << /XObject << /Next 5 0 R >> >>"),
    stream("/Next Do"),
    ...Array.from({ length: depth }, (_, i) => form(i)),
  ]);
}

/** The PDF frame of a page, to look into: a script world of the test's own inside it. */
async function pdfFrame({ page }) {
  const { frameTree } = await page.send("Page.getFrameTree");
  const frames = (frameTree.childFrames ?? []).map((c) => c.frame)
    .filter((f) => f.url.endsWith("/pdfjs/frame.html"));
  assert.equal(frames.length, 1, "one PDF frame");
  const { executionContextId } = await page.send("Page.createIsolatedWorld", { frameId: frames[0].id });
  const frame = new Page(page.cdp, page.sessionId, page.targetId);
  frame.contextId = executionContextId;
  frame.id = frames[0].id;
  return frame;
}

/** Preview a PDF: the frame, once it says how many pages there are and shows the first. */
async function previewPdf(browser, name, pages) {
  const { page } = browser;
  await details(page, name);
  await page.click("#file-preview");
  await filed(page, `document.querySelector("#pdf-preview [data-pages]")?.dataset.pages === "${pages}"`,
    `${name} to be drawn`);
  const outer = await page.eval(`(() => { const f = document.querySelector("#file-preview-frame");
    return { sandbox: f.getAttribute("sandbox"), allow: f.getAttribute("allow"), src: f.getAttribute("src"),
      reachable: !!f.contentDocument, srcdoc: f.hasAttribute("srcdoc") }; })()`);
  assert.deepEqual(outer,
    { sandbox: "allow-scripts", allow: "", src: "/pdfjs/frame.html", reachable: false, srcdoc: false },
    "the PDF frame runs scripts in an origin of its own, and nothing else");
  const frame = await pdfFrame(browser);
  await frame.wait(`document.querySelector("#sheet")?.dataset.page === "1"`, "the first page");
  assert.equal(await frame.eval("self.origin"), "null", "an opaque origin");
  return frame;
}

/** The colour drawn at a point of the shown page, given in the page's points (200 by 140). */
const colourAt = (frame, x, y) =>
  frame.eval(`(() => { const c = document.querySelector("#sheet canvas");
    const copy = new OffscreenCanvas(c.width, c.height).getContext("2d");
    copy.drawImage(c, 0, 0);
    return [...copy.getImageData(Math.floor(c.width * ${x} / 200), Math.floor(c.height * (140 - ${y}) / 140), 1, 1).data]; })()`);

const shownPage = (frame, n, text) =>
  frame.wait(`document.querySelector("#sheet").dataset.page === "${n}" &&
    document.querySelector(".textLayer")?.textContent.includes(${JSON.stringify(text)})`, `page ${n}`);

/** A key that types nothing, as a person presses it. */
async function pressNamed(page, key, code, shift = false) {
  const event = { key, code: key, windowsVirtualKeyCode: code, modifiers: shift ? 8 : 0 };
  await page.send("Input.dispatchKeyEvent", { ...event, type: "rawKeyDown" });
  await page.send("Input.dispatchKeyEvent", { ...event, type: "keyUp" });
}

async function clickAt(page, x, y) {
  for (const type of ["mousePressed", "mouseReleased"]) {
    await page.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
  }
}

const middleOfFrame = (page) =>
  page.eval(`(() => { const f = document.querySelector("#file-preview-frame");
    f.scrollIntoView({ block: "center" }); const r = f.getBoundingClientRect();
    return { left: r.left, top: r.top, x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);

/** Pages, zoom, keyboard, light and dark, and what the frame itself may do. */
async function checkPdfViewer(browser, shot) {
  const { page, seen } = browser;
  const frame = await previewPdf(browser, "drawing.pdf", 3);
  assert.equal(await page.text("#pdf-preview [role=status]"), "3 pages.");
  await shownPage(frame, 1, "Alpha page");
  assert.deepEqual(await colourAt(frame, 100, 50), [0, 0, 255, 255], "the first page's rectangle is drawn");
  assert.deepEqual(await colourAt(frame, 195, 5), [255, 255, 255, 255], "on white");

  // By button, then by key, then by number.
  await frame.click("#next");
  await shownPage(frame, 2, "Beta page");
  await frame.wait(`document.querySelector(".textLayer").textContent.includes("日本")`,
    "the text read through a CMap");
  assert.deepEqual(await colourAt(frame, 100, 50), [255, 0, 0, 255]);
  assert.deepEqual(await colourAt(frame, 165, 115), [0, 0, 0, 255], "the fax-coded image is drawn");
  const at = await middleOfFrame(page);
  await clickAt(page, at.x, at.y);
  await pressNamed(page, "PageDown", 34);
  await shownPage(frame, 3, "Gamma page");
  assert.equal(await frame.eval(`document.querySelector("#next").getAttribute("aria-disabled")`), "true");
  await pressNamed(page, "PageUp", 33);
  await shownPage(frame, 2, "Beta page");
  await frame.eval(`(() => { const e = document.querySelector("#page"); e.value = "1";
    e.dispatchEvent(new Event("change", { bubbles: true })); })()`);
  await shownPage(frame, 1, "Alpha page");

  // Tab goes through the controls.
  await frame.eval(`document.querySelector("#scroll").focus()`);
  await pressNamed(page, "Tab", 9, true);
  assert.equal(await frame.eval("document.activeElement.id"), "fit", "the controls are reached by Tab");

  const width = () => frame.eval(`Number(document.querySelector("#sheet").dataset.width)`);
  const fitted = await width();
  await frame.click("#smaller");
  await frame.wait(`Number(document.querySelector("#sheet").dataset.width) < ${fitted}`, "a smaller page");
  assert.equal(await frame.eval(`document.querySelector("#fit").getAttribute("aria-pressed")`), "false");
  const smaller = await width();
  await pressNamed(page, "+", 187);
  await frame.wait(`Number(document.querySelector("#sheet").dataset.width) > ${smaller}`, "a larger page");
  await frame.click("#fit");
  await frame.wait(`Number(document.querySelector("#sheet").dataset.width) === ${fitted}`, "the page fitted again");

  for (const scheme of ["dark", "light"]) {
    await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: scheme }] });
    await frame.wait(`matchMedia("(prefers-color-scheme: ${scheme})").matches`, `the frame to be ${scheme}`);
    const back = await frame.eval("getComputedStyle(document.body).backgroundColor");
    assert.equal(back, scheme === "dark" ? "rgb(15, 19, 26)" : "rgb(236, 238, 242)");
    await sleep(300);
    await page.screenshot(shot(`files-pdf-${scheme}`));
  }
  await page.send("Emulation.setEmulatedMedia", { features: [] });

  // Only the frame's three messages, from the frame, are heard.
  await frame.eval(`for (const said of [{ t: "error", code: "nothing" }, { t: "error", code: "failed", extra: 1 },
    { t: "error", code: "toString" }, { t: "pages", pages: "<b>" }, { t: "pages", pages: 9 }, "error", null,
    { t: "open" }]) parent.postMessage(said, "*")`);
  await page.eval(`postMessage({ t: "error", code: "failed" }, "*")`);
  await sleep(500);
  assert.equal(await page.text("#pdf-preview"), "3 pages.");
  assert.ok(await page.eval(`!!document.querySelector("#file-preview-frame")`));

  // Pressed faster than pages are drawn, the last choice wins.
  await frame.eval(`for (const id of ["next", "next", "previous", "next", "previous", "previous"]) {
    document.getElementById(id).click(); }`);
  await shownPage(frame, 1, "Alpha page");
  assert.deepEqual(await colourAt(frame, 100, 50), [0, 0, 255, 255]);

  // The files read again, the frame keeps its place.
  await frame.click("#next");
  await shownPage(frame, 2, "Beta page");
  await page.click("#files-refresh");
  await filed(page, "true", "the files to be read again");
  assert.equal(await frame.eval(`document.querySelector("#sheet").dataset.page`), "2");

  // The frame's own scripts, under the frame's policy, can do none of this.
  const before = seen.problems.length;
  const { result, exceptionDetails } = await page.send("Runtime.evaluate", {
    contextId: seen.worlds.get(frame.id),
    allowUnsafeEvalBlockedByCSP: false,
    awaitPromise: true,
    returnByValue: true,
    expression: `(async () => {
      const refused = async (f) => { try { await f(); return false; } catch { return true; } };
      return {
        eval: await refused(() => eval("1")),
        function: await refused(() => new Function("return 1")()),
        wasm: await refused(() => WebAssembly.instantiate(new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]))),
        api: await refused(() => fetch("/jmap/api")),
        session: await refused(() => fetch("/api/session")),
        app: await refused(() => import("/openworkplace_web.js")),
        parent: await refused(() => parent.document.body),
        storage: await refused(() => localStorage.length),
        database: await refused(() => new Promise((done, failed) => {
          const r = indexedDB.open("openworkplace"); r.onsuccess = done; r.onerror = failed; })),
        cookies: await refused(() => document.cookie),
        top: await refused(() => { top.location.href = "/livez"; }),
        popup: window.open("/livez") === null,
      };
    })()`,
  });
  assert.equal(exceptionDetails, undefined, exceptionDetails?.exception?.description);
  for (const [what, refused] of Object.entries(result.value)) assert.ok(refused, `the frame is refused: ${what}`);
  await sleep(500);
  // The refusals are reported as policy violations; they were asked for.
  seen.problems.splice(before);
}

/** A PDF that tries to act, one that is broken and one that never ends. */
async function checkHostilePdfs(browser, notes, holds) {
  const { page, seen } = browser;
  const pages = seen.pages.length;
  const here = await page.eval("location.href");
  const frame = await previewPdf(browser, "scripted.pdf", 1);
  assert.deepEqual(await colourAt(frame, 100, 70), [0, 255, 0, 255], "its page is drawn");
  const at = await middleOfFrame(page);
  await clickAt(page, at.x, at.y);
  await clickAt(page, at.x, at.y + 20);
  await sleep(1500);
  assert.equal(await frame.eval(`document.querySelectorAll("a, area, form, .annotationLayer, #xfaLayer").length`), 0,
    "nothing to press");
  assert.equal(await frame.eval("location.pathname"), "/pdfjs/frame.html");
  assert.equal(await page.eval("location.href"), here);
  assert.equal(seen.pages.length, pages, "no window was opened");
  assert.deepEqual(seen.dialogs, [], "no script of the PDF ran");
  assert.deepEqual(seen.requests.filter((r) => r.url.includes("tracker.example")), []);

  const failed = async (name, words) => {
    await details(page, name);
    await page.click("#file-preview");
    const started = Date.now();
    let slowest = 0;
    // The app answers all the while.
    while (!(await page.eval(`!!document.querySelector("#pdf-problem")`))) {
      const asked = Date.now();
      await page.eval(`new Promise((done) => setTimeout(done, 0))`);
      slowest = Math.max(slowest, Date.now() - asked);
      assert.ok(Date.now() - started < TIMEOUT, `no error for ${name}`);
      await sleep(200);
    }
    assert.ok((await page.text("#pdf-problem")).includes(words), await page.text("#pdf-problem"));
    assert.ok(!(await page.eval(`!!document.querySelector("#file-preview-frame")`)), "the frame is gone");
    assert.ok(slowest < 3000, `the app was held up for ${slowest} ms by ${name}`);
    return Date.now() - started;
  };
  await failed("corrupt.pdf", "cannot be read");
  await preview(page, notes, holds);
  const took = await failed("endless.pdf", "took too long");
  step(`the endless PDF was stopped after ${Math.round(took / 1000)} s`);
  await previewPdf(browser, "drawing.pdf", 3);
}

async function preview(page, name, holds) {
  await details(page, name);
  await page.click("#file-preview");
  await filed(page, `!!document.querySelector("#file-preview-frame")`, `a preview of ${name}`);
  const frame = await page.eval(`(() => { const f = document.querySelector("#file-preview-frame");
    return { sandbox: f.getAttribute("sandbox"), doc: f.srcdoc }; })()`);
  assert.equal(frame.sandbox, "", "the preview runs nothing");
  assert.ok(frame.doc.includes("default-src 'none'; img-src data:"), "the preview loads nothing");
  assert.ok(frame.doc.includes(holds), `the preview of ${name} holds ${holds.slice(0, 40)}`);
  return frame.doc;
}

const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhWMGfAAAAABJRU5ErkJggg==",
  "base64",
);

/**
 * B keeps files and shares a folder with A, who writes in it and is then removed.
 */
async function files({ owner, member, tmp, app, address, shot }) {
  const { page } = owner;
  const other = member.page;
  const friend = (await page.text("#address")).trim();
  const secret = `filesecret${randomBytes(6).toString("hex")}`;
  const local = join(tmp, "local");
  const saved = join(tmp, "downloads");
  mkdirSync(local, { recursive: true });
  const write = (name, bytes, directory = local) => {
    mkdirSync(directory, { recursive: true });
    const path = join(directory, name);
    writeFileSync(path, bytes);
    return path;
  };
  const folder = `Plans ${secret}`;
  const notes = `notes-${secret}.txt`;
  const first = `The first ${secret} text.`;
  const large = randomBytes(9 * 1024 * 1024 + 123);

  step("B makes a folder and uploads text, an image, a PDF and 9 MB by the button");
  await openFiles(page);
  await page.fill("#new-folder-name", folder);
  await page.click("#new-folder");
  await filed(page, `!!${fileRow(folder)}`, "the folder");
  await enter(page, folder);
  await pickFiles(page, "#upload", [
    write(notes, first),
    write("dot.png", PNG),
    write("drawing.pdf", drawing()),
    write("large.bin", large),
  ]);
  await filed(page, `["dot.png", "drawing.pdf", "large.bin", ${JSON.stringify(notes)}].every((n) =>
    [...document.querySelectorAll("#files .file-row")].some((r) => r.dataset.name === n))`, "four uploads");
  const parts = owner.seen.requests.filter((r) => r.method === "PUT" && r.url.includes("/jmap/files/"));
  assert.equal(parts.length, 6, "the large file went in three parts");

  step("a PDF is drawn by PDF.js in its own frame: pages, zoom, keys, light and dark");
  await checkPdfViewer(owner, shot);

  step("image and text previews are drawn in a frame that loads nothing; a hostile file stays text");
  await preview(page, "dot.png", 'src="data:image/png;base64,iVBOR');
  await preview(page, notes, secret);
  await pickFiles(page, "#upload", [
    write("hostile.html", '<img src="https://files.tracker.example/p.gif"><script>alert(1)</script>'),
  ]);
  await filed(page, `!!${fileRow("hostile.html")}`, "the hostile file");
  const hostile = await preview(page, "hostile.html", "&lt;img src=");
  assert.ok(!hostile.includes("<img src=") && !hostile.includes("<script>"));

  step("a PDF's scripts and links do nothing; a broken and an endless PDF only show an error");
  await pickFiles(page, "#upload", [
    write("scripted.pdf", hostilePdf()),
    write("corrupt.pdf", `%PDF-1.7\n${"nothing of a PDF ".repeat(20)}`),
    write("endless.pdf", endlessPdf()),
  ]);
  await filed(page, `["scripted.pdf", "corrupt.pdf", "endless.pdf"].every((n) =>
    [...document.querySelectorAll("#files .file-row")].some((r) => r.dataset.name === n))`, "three PDFs");
  await checkHostilePdfs(owner, notes, secret);
  // What the frame and its two workers fetched was seen, and was the app's.
  const fetched = new Set(owner.seen.requests.map((r) => r.url.replace(app.origin, "")));
  for (const path of ["frame.html", "frame.css", "frame.js", "pdf.min.mjs", "pdf.worker.min.mjs",
    "pdf.renderer.min.mjs", "cmaps/UniJIS-UCS2-H.bcmap", "standard_fonts/LiberationSans-Regular.ttf",
    "wasm/jbig2_nowasm_fallback.js"]) {
    assert.ok(fetched.has(`/pdfjs/${path}`), `the monitor saw /pdfjs/${path}`);
  }

  step("the large file downloads as it was uploaded");
  await details(page, "large.bin");
  assert.ok(large.equals(await downloaded(owner, "#file-download", saved, "large.bin")));

  step("dropped on the list, a file of the same name is its next version; the first is restored");
  const second = `The second ${secret} text.`;
  await dropFiles(page, [write(notes, second, join(local, "again"))]);
  await filed(page, `${fileRow(notes)}?.textContent.includes("${Buffer.byteLength(second)} bytes")`, "the new version");
  await details(page, notes);
  await page.click("#file-versions");
  await filed(page, `document.querySelectorAll("#versions .version").length === 2`, "two versions");
  assert.equal(
    String(await downloaded(owner, '.version[data-version="1"] .version-download', saved, notes)),
    first,
  );
  await page.click('.version[data-version="1"] .version-restore');
  await filed(page, `document.querySelector("#file-title")?.parentElement.textContent.includes("version 3")`,
    "the first version to be restored");
  assert.equal(String(await downloaded(owner, "#file-download", saved, notes)), first);

  step("rename, move into a folder, trash, restore and delete for good");
  await details(page, "dot.png");
  await page.fill("#file-name", "point.png");
  await page.click("#file-rename");
  await filed(page, `!!${fileRow("point.png")} && !${fileRow("dot.png")}`, "the new name");
  await page.fill("#new-folder-name", "Pictures");
  await page.click("#new-folder");
  await filed(page, `!!${fileRow("Pictures")}`, "a folder inside");
  await details(page, "point.png");
  await choose(page, "#file-move-to", `${folder} / Pictures`);
  await page.click("#file-move");
  await filed(page, `!${fileRow("point.png")}`, "the file to move");
  await enter(page, "Pictures");
  await details(page, "point.png");
  await page.click("#file-trash");
  await filed(page, `!${fileRow("point.png")}`, "the file to go to the trash");
  await page.click("#files-trash");
  await details(page, "point.png");
  await page.click(".file-detail .restore");
  await filed(page, `!${fileRow("point.png")}`, "the file to be restored");
  await openCrumb(page, folder);
  await enter(page, "Pictures");
  await details(page, "point.png");
  await page.click("#file-trash");
  await page.click("#files-trash");
  await details(page, "point.png");
  await page.click(".file-detail .destroy");
  assert.ok(await page.eval(`!!${fileRow("point.png")}`), "removing for good asks twice");
  await page.click(".file-detail .destroy");
  await filed(page, `!${fileRow("point.png")}`, "the file to be removed for good");

  step("B sets up an organisation and shares the folder with A, after comparing fingerprints");
  await openCrumb(page, "My files");
  await details(page, folder, true);
  await page.click("#file-share");
  await page.click('.org-choice[value="admins_only"]');
  await page.click("#org-accept");
  await page.click("#org-create");
  await filed(page, `!!document.querySelector("#share-folder")`, "the organisation");
  await page.click("#share-folder");
  await filed(page, `!!document.querySelector("#share-address")`, "the folder to be shared");
  await other.click("#open-mail").catch(() => {});
  await openSharing(other);
  const fingerprint = (await other.text("#my-fingerprint")).trim();
  await page.fill("#share-address", address);
  await page.click("#share-lookup");
  await page.shown(".file-detail .found .confirm-fingerprint");
  assert.equal((await page.text(".file-detail .found .fingerprint")).trim(), fingerprint);
  assert.ok(await page.eval(`document.querySelector("#share-add").disabled`));
  await page.click(".file-detail .found .confirm-fingerprint");
  await choose(page, "#share-role", "editor");
  await page.click("#share-add");
  const memberRow = `.share-member[data-address="${address}"]`;
  await filed(page, `!!document.querySelector(${JSON.stringify(memberRow)})`, "A to be added");
  await page.screenshot(shot("files-sharing"));

  step("A reads the shared folder, history included, and adds a file; B reads it");
  const theirs = `[...document.querySelectorAll("#files .file-account.theirs")]
    .find((b) => b.textContent.includes(${JSON.stringify(friend)}))`;
  await openFiles(other);
  await filed(other, `!!${theirs}`, "the folder shared by B");
  await other.eval(`${theirs}.click()`);
  await filed(other, `!!${fileRow(notes)}`, "B's files");
  await preview(other, notes, secret);
  await shownPage(await previewPdf(member, "drawing.pdf", 3), 1, "Alpha page");
  await details(other, "large.bin");
  assert.ok(large.equals(await downloaded(member, "#file-download", saved, "large.bin")));
  const from = `from-a-${secret}.txt`;
  await dropFiles(other, [write(from, `A wrote ${secret}-from-a.`)]);
  await filed(other, `!!${fileRow(from)}`, "A's upload");
  await other.screenshot(shot("files-shared"));
  await page.click("#files-refresh");
  await openCrumb(page, "My files");
  await enter(page, folder);
  await filed(page, `!!${fileRow(from)}`, "B to see A's file");
  await preview(page, from, `${secret}-from-a`);
  const sharedId = await other.eval(`fetch("/.well-known/jmap").then((r) => r.json()).then((s) =>
    Object.entries(s.accounts).find(([, a]) => a.name === ${JSON.stringify(friend)} &&
      a.accountCapabilities["https://apps.cartercole.net/ns/jmap/sealed/files"])[0])`);
  assert.equal(await filesQuery(other, sharedId), "FileNode/get");

  step("removed, A sees the folder no more; what B writes next has a new key");
  await openCrumb(page, "My files");
  await details(page, folder, true);
  await page.click("#file-share");
  await filed(page, `!!document.querySelector(${JSON.stringify(memberRow)})`, "the members");
  await page.click(`${memberRow} .share-remove`);
  await page.click(`${memberRow} .share-remove`);
  await filed(page, `!document.querySelector(${JSON.stringify(memberRow)})`, "A to be removed");
  assert.equal(await page.eval(`!!document.querySelector("#share-rekey")`), false);
  assert.equal(await filesQuery(other, sharedId), "accountNotFound");
  await other.click("#files-refresh");
  await other.wait(`!${theirs} && document.querySelector("#files-problem")?.textContent.includes("no longer have access")`,
    "A to be told");
  await enter(page, folder);
  const after = `after-${secret}.txt`;
  await pickFiles(page, "#upload", [write(after, `Without A: ${secret}-after.`)]);
  await filed(page, `!!${fileRow(after)}`, "an upload after the removal");
  await preview(page, after, `${secret}-after`);

  step("after a reload the files are there; the server holds none of it readable");
  await page.reload();
  await openFiles(page);
  await enter(page, folder);
  await preview(page, notes, secret);
  await page.screenshot(shot("files"));
  if (app.db) {
    const dump = run("docker", ["exec", PG, "pg_dump", "-U", "postgres", app.db], { maxBuffer: 1 << 28 });
    const sample = large.subarray(1000, 1048);
    assert.ok(!dump.includes(secret) && !app.log().includes(secret), "no name or text in the clear");
    assert.ok(!dump.includes(Buffer.from(secret).toString("hex")));
    for (const entry of readdirSync(app.blobs, { recursive: true, withFileTypes: true })) {
      if (!entry.isFile()) continue;
      const bytes = readFileSync(join(entry.parentPath, entry.name));
      assert.ok(!bytes.includes(secret) && !bytes.includes(sample), "no content in the blobs");
    }
  }
  await page.click("#open-mail");
  await other.click("#open-mail");
}

/** Go back to a folder named in the breadcrumbs, leaving the trash if it is shown. */
async function openCrumb(page, name) {
  const crumb = `[...document.querySelectorAll("#files .crumb")].find((b) => b.textContent.trim() === ${JSON.stringify(name)})`;
  if (await page.eval(`document.querySelector("#files-trash")?.getAttribute("aria-current") === "true"`)) {
    await page.click("#files .file-account.own");
    await filed(page, `!!document.querySelector("#files .file-row")`, "my files");
  }
  if (name !== "My files" && !(await page.eval(`!!${crumb}`))) await enter(page, name);
  await page.wait(`!!${crumb}`, `the crumb ${name}`);
  await page.eval(`${crumb}.click()`);
}

/** What a JMAP FileNode/get on `id` answers this browser's session. */
const filesQuery = (page, id) =>
  page.eval(`(async () => {
    const answer = await (await fetch("/jmap/api", { method: "POST",
      headers: { "Content-Type": "application/json", "X-OpenWorkplace-Request": "1" },
      body: JSON.stringify({ using: ["urn:ietf:params:jmap:core", "https://apps.cartercole.net/ns/jmap/sealed/files"],
        methodCalls: [["FileNode/get", { accountId: ${JSON.stringify(id)} }, "f"]] }) })).json();
    const [name, result] = answer.methodResponses[0];
    return name === "error" ? result.type : name;
  })()`);

/** What a browser asked for: nothing of any host but the app's origin. */
function onlyOwnOrigin(seen, origin) {
  assert.deepEqual(seen.failures, []);
  const network = seen.requests.filter((r) => /^(https?|wss?|ftp):/i.test(r.url));
  const foreign = network.filter((r) => new URL(r.url).origin !== origin).map((r) => r.url);
  assert.deepEqual(foreign, [], "no request went to any host but the app's origin");
  for (const path of ["/openworkplace_web_bg.wasm", "/jmap/api", "/api/session/device"]) {
    assert.ok(network.some((r) => new URL(r.url).pathname === path), `the monitor saw ${path}`);
  }
  assert.deepEqual(seen.problems, [], "no script errors and no policy violations");
  return network.length;
}

async function main() {
  const tmp = mkdtempSync(join(tmpdir(), "openworkplace-web-smoke."));
  cleanups.push(() => rmSync(tmp, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }));
  // WEB_SMOKE_URL (with WEB_SMOKE_SMTP) tests a server already running, such as the
  // Compose trial, instead of building and starting one.
  const external = process.env.WEB_SMOKE_URL;
  if (external) assert.ok(process.env.WEB_SMOKE_SMTP, "WEB_SMOKE_SMTP names its SMTP port");
  const built = external ? undefined : build();
  const shot = resolve(
    process.env.WEB_SMOKE_SHOT ?? join(built?.target ?? tmp, "web-smoke/web-message.png"),
  );
  const app = external
    ? { origin: new URL(external).origin, smtp: Number(process.env.WEB_SMOKE_SMTP), log: () => "(external server)" }
    : await server(tmp, built);
  const chrome = await browser(tmp);
  const { page, seen } = chrome;
  let second;
  let third;
  try {
    await signUpAndIn(page, app.origin);
    await approveDevice(chrome);

    await page.shown("#sample");
    const address = (await page.text("#address")).trim();
    assert.match(address, /^u[0-9a-f]{12}@openworkplace\.test$/);
    step(`signed in as ${address}; the browser is a device`);

    step("its keys are stored only sealed, under a key that cannot be exported");
    await checkKeysSealed(page, ["device:"]);

    step("the sample message");
    await page.click("#sample");
    await open(page, "Welcome to OpenWorkplace (sample)");
    const sample = await checkBlocked(page);
    assert.match(sample, /This is a sample message/);

    step("a message over SMTP with a canary and a tracking pixel");
    const canary = `canary-${randomBytes(8).toString("hex")}`;
    await sendMail(
      app.smtp,
      address,
      [
        "From: Ann Sender <ann@sender.example>",
        `To: <${address}>`,
        `Subject: Over SMTP ${canary}`,
        "Date: Fri, 27 Nov 2026 10:00:00 +0000",
        "Message-ID: <web-smoke@sender.example>",
        "MIME-Version: 1.0",
        "Content-Type: text/html; charset=utf-8",
        "",
        `<h1>Quarterly canary</h1><p>The secret word is <b>${canary}</b>.</p>`,
        '<style>body{background:url("https://css.sender.example/bg.png")}</style>',
        '<link rel="stylesheet" href="https://css.sender.example/mail.css">',
        '<script src="https://script.sender.example/x.js"></script>',
        '<meta http-equiv="refresh" content="0;url=https://refresh.sender.example/">',
        '<p><a href="https://www.sender.example/offer">An offer</a></p>',
        '<img src="https://images.sender.example/photo.png" width="400" height="200" alt="A photo">',
        `<img src="https://pixel.tracker.example/o/${canary}.gif" width="1" height="1" alt="">`,
      ].join("\r\n"),
    );
    await page.click("#refresh");
    await open(page, `Over SMTP ${canary}`);
    const srcdoc = await checkBlocked(page);
    assert.ok(srcdoc.includes(canary), "the canary is in the shown message");
    assert.ok((await page.text("#blocked")).includes("images.sender.example"));
    assert.ok((await page.text(".reader")).includes("Ann Sender <ann@sender.example>"));
    await sleep(500);
    assert.ok((await renderedText(page)).includes(canary), "the frame renders the canary");
    for (const [scheme, path] of [["dark", shot.replace(/\.png$/, "-dark.png")], ["light", shot]]) {
      await page.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: scheme }] });
      await sleep(300);
      await page.screenshot(path);
    }
    await page.send("Emulation.setEmulatedMedia", { features: [] });
    step(`screenshot: ${shot}`);

    second = await browser(tmp, "chrome-profile-2");
    await sending({
      first: chrome,
      second,
      app,
      address,
      canary,
      shot: (name) => shot.replace(/\.png$/, `-${name}.png`),
    });

    third = await sharedMailboxes({
      first: chrome,
      second,
      tmp,
      app,
      address,
      shot: (name) => shot.replace(/\.png$/, `-${name}.png`),
    });

    await files({
      owner: second,
      member: chrome,
      tmp,
      app,
      address,
      shot: (name) => shot.replace(/\.png$/, `-${name}.png`),
    });

    step("a reload keeps the device and reads the same mail");
    await page.reload();
    await open(page, `Over SMTP ${canary}`);
    assert.ok((await page.eval(`document.querySelector("#message-frame").srcdoc`)).includes(canary));

    step("sign out, sign in again: the stored device is bound without joining again");
    await page.click("#sign-out");
    // By way of the hub's logout, back to the app, signed out there too.
    await page.wait(`!!document.querySelector("#sign-in") && !document.querySelector("#sample")`);
    await sleep(500);
    assert.equal(await page.eval(`fetch("/api/session").then((r) => r.status)`), 401);
    const joins = () => seen.requests.filter((r) => r.method === "POST" && new URL(r.url).pathname === "/v1/join");
    await page.click("#sign-in");
    await page.click("#passkey");
    await open(page, `Over SMTP ${canary}`);
    assert.equal(joins().length, 1, "one join request in all");

    step("keys an earlier version left as text are sealed on the next visit, and still work");
    await checkKeysSealed(page, ["device:", "shared:"]);
    await page.send("Page.navigate", { url: `${app.origin}/livez` });
    await page.wait(`location.pathname === "/livez" && document.body.innerText.startsWith("ok")`);
    assert.ok((await asEarlierVersion(page)) >= 2);
    await page.send("Page.navigate", { url: `${app.origin}/` });
    await open(page, `Over SMTP ${canary}`);
    assert.equal(joins().length, 1, "still the same device");
    await checkKeysSealed(page, ["device:", "shared:"]);

    step("a browser that lost its keys joins again, and cannot read the earlier mail");
    await page.eval(`new Promise((done, failed) => { const r = indexedDB.deleteDatabase("openworkplace");
      r.onsuccess = () => done(true); r.onerror = () => failed(r.error); })`);
    await page.reload();
    await approveDevice(chrome);
    await page.wait(`!!${row("Cannot be read on this device")}`, "the earlier mail to be listed as unreadable");
    await page.eval(`${row("Cannot be read on this device")}.click()`);
    await page.wait(
      `document.querySelector(".reader")?.textContent.includes("before this browser had a key")`,
      "the reason",
    );
    assert.ok(!(await page.eval("document.body.innerText")).includes(canary));
    await page.click("#sample");
    await open(page, "Welcome to OpenWorkplace (sample)");
    await checkBlocked(page);
    assert.equal(joins().length, 2);

    // What the browsers asked for.
    const requests = [chrome, second, third].reduce((n, b) => n + onlyOwnOrigin(b.seen, app.origin), 0);
    step(`${requests} requests, all to ${app.origin}`);

    // The check checks something: on a page without the app's policy, a sandboxed frame
    // that does load a remote image is seen.
    const sawControl = () => seen.requests.some((r) => r.url.includes("control.invalid"));
    await page.send("Page.navigate", { url: "about:blank" });
    await page.wait(`location.href === "about:blank" && !!document.body`);
    await page.eval(`(() => { const f = document.createElement("iframe"); f.setAttribute("sandbox", "");
      f.srcdoc = '<img src="http://control.invalid/pixel.gif">'; document.body.append(f); })()`);
    for (let i = 0; i < 100 && !sawControl(); i++) await sleep(100);
    assert.ok(sawControl(), "the monitor sees a request made by a sandboxed frame");
  } catch (e) {
    await page.screenshot(shot.replace(/\.png$/, "-failure.png")).catch(() => {});
    await second?.page.screenshot(shot.replace(/\.png$/, "-failure-2.png")).catch(() => {});
    await third?.page.screenshot(shot.replace(/\.png$/, "-failure-3.png")).catch(() => {});
    console.error(`web-smoke: browser problems: ${JSON.stringify([...seen.failures, ...seen.problems, ...(second?.seen.problems ?? [])], null, 1)}`);
    console.error(`web-smoke: last lines of the server log:\n${app.log().split("\n").slice(-30).join("\n")}`);
    throw e;
  } finally {
    chrome.cdp.socket.close();
    second?.cdp.socket.close();
    third?.cdp.socket.close();
  }
}

try {
  await main();
  await cleanup();
  console.log("web-smoke: PASS");
  process.exit(0);
} catch (e) {
  console.error(e);
  await cleanup();
  console.error("web-smoke: FAIL");
  process.exit(1);
}
