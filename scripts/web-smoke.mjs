#!/usr/bin/env node
// The "done" condition of docs/design.md's second slice, in a real headless Chrome with a
// virtual passkey: open the web app, make an account, approve this browser as a device,
// receive mail (the sample button and SMTP), read it in the page, see the tracking pixel
// listed as blocked, and check over the DevTools Network domain that the browser asked no
// host but the app's own for anything.
//
//   scripts/web-smoke.mjs      needs Node 22 or later (no packages), Google Chrome, cargo,
//                              the wasm-bindgen command (scripts/build-web.sh) and Docker
//
// Uses the throwaway Postgres of scripts/test-db.sh in a database of its own, and stops
// the container afterwards unless it was already running. Respects CARGO_TARGET_DIR.
// CHROME names another browser binary. WEB_SMOKE_SHOT is where the screenshot of the
// message view goes (default: web-smoke/web-message.png in cargo's target directory).
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { generateKeyPairSync, randomBytes } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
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
  return files;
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
    if (listening) return { origin, smtp: Number(listening[1]), log: () => log };
    assert.equal(child.exitCode, null, `the server exited:\n${log}`);
    await sleep(100);
  }
  throw new Error(`the server did not start listening:\n${log}`);
}

/** Send one message over SMTP, as another server does. */
async function sendMail(port, to, message) {
  const socket = connect({ host: "127.0.0.1", port });
  socket.setEncoding("utf8");
  socket.setTimeout(30_000, () => socket.destroy(new Error("SMTP timed out")));
  let buffer = "";
  let wake = () => {};
  let failure;
  socket.on("data", (d) => ((buffer += d), wake()));
  socket.on("error", (e) => ((failure = e), wake()));
  const expect = async (code) => {
    for (;;) {
      const last = buffer.match(/(?:^|\n)(\d{3}) [^\n]*\n/);
      if (last) {
        assert.equal(last[1], code, `SMTP said: ${buffer}`);
        buffer = buffer.slice(last.index + last[0].length);
        return;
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
    await expect(code);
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
      returnByValue: true,
      awaitPromise: true,
      userGesture: true,
    });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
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
        return !!e && !e.disabled && e.getClientRects().length > 0; })()`,
      `${selector} to be usable`,
    );
  }
  async click(selector) {
    await this.shown(selector);
    await this.eval(`document.querySelector(${JSON.stringify(selector)}).click()`);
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

async function browser(tmp) {
  const profile = join(tmp, "chrome-profile");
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

  const seen = { requests: [], problems: [], pages: [], failures: [] };
  // Every target, frames included, is watched before it runs its first line.
  const autoAttach = { autoAttach: true, waitForDebuggerOnStart: true, flatten: true };
  async function attached({ sessionId, targetInfo, waitingForDebugger }) {
    const send = (method, params) => cdp.send(method, params, sessionId);
    // Queued in this order and not awaited one by one: some are answered only once the
    // target runs.
    const first = [
      send("Network.enable"),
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
      seen.requests.push({ url: params.request.url, method: params.request.method, sessionId });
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
  try {
    await signUpAndIn(page, app.origin);
    await approveDevice(chrome);

    await page.shown("#sample");
    const address = (await page.text("#address")).trim();
    assert.match(address, /^u[0-9a-f]{12}@openworkplace\.test$/);
    step(`signed in as ${address}; the browser is a device`);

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

    step("a reload keeps the device and reads the same mail");
    await page.send("Page.reload");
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

    step("a browser that lost its keys joins again, and cannot read the earlier mail");
    await page.eval(`new Promise((done, failed) => { const r = indexedDB.deleteDatabase("openworkplace");
      r.onsuccess = () => done(true); r.onerror = () => failed(r.error); })`);
    await page.send("Page.reload");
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

    // What the browser asked for.
    assert.deepEqual(seen.failures, []);
    const network = seen.requests.filter((r) => /^(https?|wss?|ftp):/i.test(r.url));
    const foreign = network.filter((r) => new URL(r.url).origin !== app.origin).map((r) => r.url);
    assert.deepEqual(foreign, [], "no request went to any host but the app's origin");
    for (const path of ["/openworkplace_web_bg.wasm", "/jmap/api", "/api/session/device"]) {
      assert.ok(network.some((r) => new URL(r.url).pathname === path), `the monitor saw ${path}`);
    }
    assert.deepEqual(seen.problems, [], "no script errors and no policy violations");
    step(`${network.length} requests, all to ${app.origin}`);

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
    console.error(`web-smoke: browser problems: ${JSON.stringify([...seen.failures, ...seen.problems], null, 1)}`);
    console.error(`web-smoke: last lines of the server log:\n${app.log().split("\n").slice(-30).join("\n")}`);
    throw e;
  } finally {
    chrome.cdp.socket.close();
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
