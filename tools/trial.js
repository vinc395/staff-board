// What the trials share: a Staff Board of its own in a new folder, someone to ask it things, and a
// browser nobody sees (Microsoft Edge). Nothing here touches the real boards.
"use strict";
const { spawn } = require("child_process");
const fs = require("fs");
const os = require("os");
const path = require("path");

const root = path.join(__dirname, "..");
const target = process.env.CARGO_TARGET_DIR || path.join(root, "target");
const cli = process.env.STAFF_BOARD_CLI || path.join(target, "debug", "staff-board-cli.exe");
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
/** Ask until it is so. */
async function until(what, ask, most = 4000) {
  const end = Date.now() + most;
  let last;
  for (;;) {
    try { last = await ask(); if (last) return last; } catch (e) { last = e.message; }
    if (Date.now() > end) throw new Error(`${what}: not within ${most / 1000} s (${typeof last === "string" ? last : JSON.stringify(last)})`);
    await wait(60);
  }
}
let passed = 0;
const failed = [];
/** One check: said in a line, and counted. */
let onBad = null;
const whenBad = (f) => { onBad = f; };
async function check(words, act) {
  try { const r = await act(); if (r === false) throw new Error("not so"); passed++; console.log(`  ok   ${words}`); } catch (e) { failed.push(words); console.log(`  BAD  ${words}\n       ${String((e && e.stack) || e).split("\n").slice(0, 4).join("\n       ")}`); if (onBad) await onBad(failed.length).catch(() => {}); }
}
const same = (got, want, what = "") => { const [a, b] = [JSON.stringify(got), JSON.stringify(want)]; if (a !== b) throw new Error(`${what} is ${a}, not ${b}`); return true; };
const closing = [];
/** Run the trial, close everything it started, and end with an error when something wasn't so. */
async function trial(name, act) {
  console.log(name);
  const start = Date.now(), dir = fs.mkdtempSync(path.join(os.tmpdir(), "staff-board trial "));
  try { await act(dir); } catch (e) { failed.push(name); console.log(`  BAD  the trial stopped: ${(e && e.stack) || e}`); }
  for (const c of closing.reverse()) try { await c(); } catch (_) { /* gone already */ }
  await wait(300);
  try { fs.rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }); } catch (e) { console.log(`  (the folder stays: ${dir})`); }
  console.log(`${name}: ${passed} passed, ${failed.length} not, in ${Math.round((Date.now() - start) / 1000)} s`);
  process.exit(failed.length ? 1 : 0);
}
const env = (dir) => ({ ...process.env, STAFF_BOARD_LOCAL: dir });
/** Run a command of the program to its end. */
const command = (dir, args, input) => new Promise((done) => {
  const p = spawn(cli, args, { env: env(dir), windowsHide: true, stdio: ["pipe", "pipe", "pipe"] });
  let out = "", err = "";
  p.stdout.on("data", (d) => { out += d; }); p.stderr.on("data", (d) => { err += d; });
  p.on("close", (code) => done({ code, out, err }));
  p.stdin.end(input || "");
});
async function serve(dir, port, more = ["--only-here"], data = path.join(dir, "data")) {
  const p = spawn(cli, ["serve", "--data-dir", data, "--port", String(port), ...more], { env: env(dir), windowsHide: true, stdio: ["ignore", "pipe", "pipe"] });
  let said = "";
  p.stdout.on("data", (d) => { said += d; }); p.stderr.on("data", (d) => { said += d; });
  const ended = new Promise((r) => p.on("close", r));
  const stop = async () => { if (p.exitCode === null) { p.kill(); await ended; } };
  closing.push(stop);
  await until("the server starts", async () => { if (p.exitCode !== null) throw new Error(`it ended: ${said}`); return (await fetch(`http://127.0.0.1:${port}/hello`)).ok; }, 20000);
  return { at: `http://127.0.0.1:${port}`, port, stop, said: () => said };
}
/** Someone who asks the server things, with a cookie of their own. */
class Person {
  constructor(at, headers = {}) { this.at = at; this.headers = { Origin: at, ...headers }; this.cookie = ""; }
  async raw(p, body, headers = {}) {
    const r = await fetch(this.at + p, { method: body === undefined ? "GET" : "POST", redirect: "manual", headers: { ...(body instanceof FormData || body === undefined ? {} : { "Content-Type": "application/json" }), ...(this.cookie ? { Cookie: this.cookie } : {}), ...this.headers, ...headers }, body: body === undefined ? undefined : body instanceof FormData ? body : JSON.stringify(body) });
    for (const c of r.headers.getSetCookie()) this.cookie = c.split(";")[0];
    return r;
  }
  async ask(p, body) { const r = await this.raw(p, body), a = await r.json().catch(() => ({})); if (!r.ok) throw Object.assign(new Error(`${p}: ${r.status} ${a.error || ""}`), { status: r.status, said: a.error }); return a; }
  async refused(p, body, status) { try { await this.ask(p, body); } catch (e) { return !status || e.status === status || Promise.reject(new Error(`${p}: ${e.status} (${e.said}), not ${status}`)); } throw new Error(`${p} was let through`); }
}
const PASSWORD = "seven green boats";
/** A server with Aina, its owner, and Ben, who has chosen a password. */
async function team(dir, port, more) {
  const s = await serve(dir, port, more), aina = new Person(s.at), ben = new Person(s.at);
  await aina.ask("/api/setup", { team: "Trial team", name: "Aina Trial", username: "aina", password: PASSWORD });
  const first = await aina.ask("/api/people", { username: "ben", name: "Ben Trial", owner: false });
  await ben.ask("/api/login", { username: "ben", password: first.password });
  await ben.ask("/api/me/password", { old: first.password, new: PASSWORD });
  aina.id = 1; ben.id = first.id;
  return { ...s, aina, ben };
}

// ----- a browser ------------------------------------------------------------------------------------------
async function browser(dir) {
  const exe = [process.env["ProgramFiles(x86)"], process.env.ProgramFiles].map((d) => path.join(d || "", "Microsoft", "Edge", "Application", "msedge.exe")).find((p) => fs.existsSync(p));
  if (!exe) throw new Error("Microsoft Edge isn't here");
  const own = path.join(dir, "edge");
  const p = spawn(exe, ["--headless=new", `--user-data-dir=${own}`, "--remote-debugging-port=0", "--proxy-server=direct://", "--no-first-run", "--no-default-browser-check", "--disable-extensions", "--window-size=1360,860", "about:blank"], { stdio: "ignore", windowsHide: true });
  const port = await until("the browser starts", () => { const f = path.join(own, "DevToolsActivePort"); return fs.existsSync(f) && fs.readFileSync(f, "utf8").split("\n").length > 1 && fs.readFileSync(f, "utf8").split("\n"); }, 20000);
  const ws = new WebSocket(`ws://127.0.0.1:${port[0]}${port[1]}`);
  await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = () => no(new Error("the browser doesn't answer")); });
  const waiting = new Map(), hears = new Map();
  let n = 0;
  ws.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.id) { const w = waiting.get(m.id); waiting.delete(m.id); if (w) m.error ? w.no(new Error(`${w.method}: ${m.error.message}`)) : w.ok(m.result); } else if (m.sessionId && hears.has(m.sessionId)) hears.get(m.sessionId)(m.method, m.params);
  };
  const send = (method, params = {}, sessionId) => new Promise((ok, no) => { const id = ++n; waiting.set(id, { ok, no, method }); ws.send(JSON.stringify({ id, method, params, sessionId })); });
  closing.push(async () => { const gone = new Promise((r) => p.on("close", r)); await Promise.race([send("Browser.close").catch(() => {}), wait(1500)]); await Promise.race([gone, wait(3000)]); });
  /** A page of its own person: cookies aren't shared with the others. (`usual`: the browser's own profile, since a private one gets no push.) */
  const page = async (at, size = { width: 1360, height: 860 }, usual = false) => {
    const { browserContextId } = usual ? {} : await send("Target.createBrowserContext"), { targetId } = await send("Target.createTarget", { url: "about:blank", browserContextId }), { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
    const cdp = (m, q) => send(m, q, sessionId), problems = [];
    hears.set(sessionId, (m, q) => {
      if (m === "Runtime.exceptionThrown") problems.push(q.exceptionDetails.exception ? q.exceptionDetails.exception.description : q.exceptionDetails.text);
      if (m === "Log.entryAdded" && q.entry.level === "error") problems.push(`${q.entry.text} ${q.entry.url || ""}`);
      if (m === "Runtime.consoleAPICalled" && q.type === "error") problems.push(q.args.map((a) => a.value || a.description).join(" "));
    });
    await Promise.all([cdp("Page.enable"), cdp("Runtime.enable"), cdp("Log.enable")]);
    const me = {
      cdp, problems, browserContextId,
      size: async (width, height, phone = false) => { await cdp("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: phone }); await cdp("Emulation.setTouchEmulationEnabled", { enabled: phone, maxTouchPoints: 5 }); },
      run: async (what, ...args) => { const r = await cdp("Runtime.evaluate", { expression: typeof what === "function" ? `(${what})(${args.map((a) => JSON.stringify(a)).join(",")})` : what, awaitPromise: true, returnByValue: true, userGesture: true }); if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception ? r.exceptionDetails.exception.description : r.exceptionDetails.text); return r.result.value; },
      go: async (p) => { await cdp("Page.navigate", { url: at + p }); await until(`${p} shows`, () => me.run(() => document.readyState === "complete" && !!document.querySelector(".here > *, .door .panel"))); await wait(120); },
      see: (sel, text, most) => until(`${sel}${text ? ` with “${text}”` : ""} shows`, () => me.run((s, t) => [...document.querySelectorAll(s)].some((e) => e.getClientRects().length && (!t || e.textContent.includes(t))), sel, text || ""), most),
      gone: (sel, text) => until(`${sel} ${text || ""} goes`, () => me.run((s, t) => ![...document.querySelectorAll(s)].some((e) => e.getClientRects().length && (!t || e.textContent.includes(t))), sel, text || "")),
      spot: async (sel, text) => { await me.see(sel, text); const r = await me.run((s, t) => { const e = [...document.querySelectorAll(s)].find((x) => x.getClientRects().length && (!t || x.textContent.includes(t))); e.scrollIntoView({ block: "nearest", inline: "nearest" }); const b = e.getBoundingClientRect(); return { x: b.x + b.width / 2, y: b.y + b.height / 2, left: b.x, top: b.y, width: b.width, height: b.height }; }, sel, text || ""); return r; },
      mouse: (type, x, y, buttons = 0) => cdp("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" ? "none" : "left", buttons, clickCount: type === "mouseMoved" ? 0 : 1 }),
      click: async (sel, text) => { const s = await me.spot(sel, text); await me.mouse("mouseMoved", s.x, s.y); await me.mouse("mousePressed", s.x, s.y, 1); await me.mouse("mouseReleased", s.x, s.y); },
      type: (text) => cdp("Input.insertText", { text }),
      key: async (key, modifiers = 0) => { const code = { Enter: 13, Escape: 27, Tab: 9, ArrowDown: 40, ArrowRight: 39 }[key] || key.toUpperCase().charCodeAt(0), q = { key, code: key.length > 1 ? key : `Key${key.toUpperCase()}`, windowsVirtualKeyCode: code, modifiers }; await cdp("Input.dispatchKeyEvent", { type: "keyDown", ...q, ...(key === "Enter" ? { text: "\r" } : {}) }); await cdp("Input.dispatchKeyEvent", { type: "keyUp", ...q }); },
      drag: async (from, to, steps = 12) => { await me.mouse("mouseMoved", from.x, from.y); await me.mouse("mousePressed", from.x, from.y, 1); for (let i = 1; i <= steps; i++) { await me.mouse("mouseMoved", from.x + ((to.x - from.x) * i) / steps, from.y + ((to.y - from.y) * i) / steps, 1); await wait(12); } await wait(60); await me.mouse("mouseReleased", to.x, to.y); },
      touch: (type, x, y) => cdp("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y }] }),
      picture: async (file) => { const r = await cdp("Page.captureScreenshot", { format: "png" }); fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, Buffer.from(r.data, "base64")); },
      close: () => send("Target.disposeBrowserContext", { browserContextId }),
      enter: async (name) => { await me.go("/"); await me.click("input[name=username]"); await me.type(name); await me.click("input[name=password]"); await me.type(PASSWORD); await me.click(".door button", "Sign in"); await me.see(".head h1", "Boards"); },
      /** Signed in already, with the cookie of someone who did. */
      cookie: (c) => cdp("Network.setCookie", { url: at, name: c.slice(0, c.indexOf("=")), value: c.slice(c.indexOf("=") + 1), httpOnly: true }),
      grant: (origin, permissions) => send("Browser.grantPermissions", { origin, permissions, browserContextId }),
    };
    await me.size(size.width, size.height);
    return me;
  };
  return { page };
}
module.exports = { root, cli, wait, until, check, whenBad, same, trial, command, serve, Person, team, browser, closing, PASSWORD, env };
