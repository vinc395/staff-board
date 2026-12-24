// The program's own window (Microsoft Edge WebView2), tried by pressing its buttons:
// node tools/try-window.js
//
// Three times from the first start: as another computer that works with a main copy, with boards of
// its own, and with the demonstration. The windows are seen on the screen for a moment. An installed
// Staff Board is left alone, but close its window first: there is one window for each Windows user.
// TRIAL_PICTURES: a folder for a picture of each step.
"use strict";
const { spawn, spawnSync } = require("child_process");
const fs = require("fs");
const path = require("path");
const { cli, wait, until, check, same, trial, command, team, Person, PASSWORD, closing } = require("./trial.js");

const app = cli.replace(/staff-board-cli(\.exe)?$/, "staff-board$1");
trial("The window", async (dir) => {
  /** Start the window program, and the page in it over WebView2's debugging connection. */
  const start = (local, port) => {
    fs.mkdirSync(local, { recursive: true });
    const p = spawn(app, [], { env: { ...process.env, STAFF_BOARD_LOCAL: local, STAFF_BOARD_PORT: String(port), WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--no-proxy-server --remote-debugging-port=0" }, stdio: "ignore" });
    closing.push(async () => { if (p.exitCode === null) { p.kill(); await wait(300); } });
    return p;
  };
  const inside = async (at) => {
    const file = path.join(at, "WebView2", "EBWebView", "DevToolsActivePort");
    const target = await until("the window opens", async () => { const port = fs.readFileSync(file, "utf8").split("\n")[0].trim(); return (await (await fetch(`http://127.0.0.1:${port}/json`)).json()).find((t) => t.type === "page"); }, 25000);
    const ws = new WebSocket(target.webSocketDebuggerUrl), waiting = new Map();
    await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no; });
    let n = 0;
    ws.onmessage = (e) => { const m = JSON.parse(e.data), w = waiting.get(m.id); if (w) { waiting.delete(m.id); m.error ? w.no(new Error(m.error.message)) : w.ok(m.result); } };
    const send = (method, params = {}) => new Promise((ok, no) => { waiting.set(++n, { ok, no }); ws.send(JSON.stringify({ id: n, method, params })); });
    const w = {
      run: async (f, ...a) => { const r = await send("Runtime.evaluate", { expression: `(${f})(${a.map((x) => JSON.stringify(x)).join(",")})`, awaitPromise: true, returnByValue: true, userGesture: true }); if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception ? r.exceptionDetails.exception.description : r.exceptionDetails.text); return r.result.value; },
      so: (what, f, ...a) => until(what, () => w.run(f, ...a), 20000),
      says: (t) => w.so(`“${t}” shows`, (t) => document.body && document.body.innerText.includes(t), t),
      fill: (v) => w.run((v) => { for (const [k, x] of Object.entries(v)) { const e = document.querySelector(`input[name="${k}"]`); e.value = x; e.dispatchEvent(new Event("input", { bubbles: true })); } }, v),
      press: async (t) => { await w.so(`the button “${t}”`, (t) => [...document.querySelectorAll("button,a.btn")].some((b) => b.textContent.includes(t)), t); await w.run((t) => { [...document.querySelectorAll("button,a.btn")].find((b) => b.textContent.includes(t)).click(); }, t); },
      picture: async (name) => { if (!process.env.TRIAL_PICTURES) return; await wait(300); const r = await send("Page.captureScreenshot", { format: "png" }); fs.mkdirSync(process.env.TRIAL_PICTURES, { recursive: true }); fs.writeFileSync(path.join(process.env.TRIAL_PICTURES, `window-${name}.png`), Buffer.from(r.data, "base64")); },
      close: () => ws.close(),
    };
    return w;
  };
  const ends = (p) => until("the window closes", () => p.exitCode !== null, 20000);
  const boards = (at) => fs.readdirSync(at, { recursive: true }).filter((f) => /staff-board\.db$/.test(f)).length;

  const s = await team(path.join(dir, "server"), 18779, ["--https-port", "18789", "--https-on", "127.0.0.1"]), code = (await s.aina.ask("/api/settings")).computers.code;
  const other = path.join(dir, "other");
  fs.mkdirSync(path.join(other, "Claude"), { recursive: true });
  let p = start(other, 18781), w = await inside(path.join(other, "window"));
  await check("the first time, it asks what this computer is; a wrong code is refused", async () => {
    await w.says("What is this computer?");
    await w.picture("1-first");
    await w.fill({ address: "127.0.0.1:18789", code: "ABCD-EFGH-2345" }); await w.press("Connect");
    await w.so("it says why", () => { const b = document.querySelector(".alert.bad"); return b && !b.hidden && b.textContent; });
  });
  await check("with the right code the main copy opens, and someone signs in", async () => {
    await w.fill({ code }); await w.press("Connect");
    await w.so("the sign-in page", () => location.protocol === "https:" && !!document.querySelector("input[name=password]"));
    await w.fill({ username: "ben", password: PASSWORD }); await w.press("Sign in");
    await w.so("the boards", () => !!document.querySelector(".head h1"));
    await w.picture("2-signed-in");
  });
  await check("notifications of Windows are allowed for the boards, and one is shown", async () => {
    await w.so("allowed", () => Notification.permission === "granted");
    // (The page shows one by itself only when nobody looks at it; whether Windows takes one is asked here.)
    same(await w.run(() => new Promise((r) => { const n = new Notification("Staff Board", { body: "A trial: this can be ignored.", icon: "/static/icon-192.png", tag: "trial" }); n.onshow = () => { setTimeout(() => n.close(), 1200); r("shown"); }; n.onerror = () => r("refused"); setTimeout(() => r("nothing"), 6000); })), "shown");
  });
  await check("one press connects the assistant on this computer, and it answers", async () => {
    await w.run(() => { SB.follow("/settings/ai"); });
    await w.so("the password is asked for", () => !!document.querySelector("form input[name=password]"));
    await w.fill({ password: PASSWORD }); await w.press("Connect");
    const told = path.join(other, "Claude", "claude_desktop_config.json");
    await until("Claude's settings", () => fs.existsSync(told) || w.run(() => { const d = document.querySelector("dialog[open] .btn.primary"); if (d) d.click(); return false; }), 8000);
    const e = JSON.parse(fs.readFileSync(told, "utf8")).mcpServers["staff-board"];
    const r = spawnSync(e.command, e.args, { env: { ...process.env, STAFF_BOARD_LOCAL: other }, input: [{ jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "trial", version: "1" } } }, { jsonrpc: "2.0", id: 2, method: "tools/call", params: { name: "list_boards", arguments: {} } }].map((m) => JSON.stringify(m)).join("\n") + "\n", encoding: "utf8", timeout: 20000, windowsHide: true });
    same(r.stdout.trim().split("\n").length >= 2 && !/isError":true/.test(r.stdout), true, r.stdout + r.stderr);
    await w.picture("3-assistant");
  });
  await check("while the main copy is off it waits, and goes on by itself", async () => {
    await s.stop();
    await w.run(() => { setTimeout(() => { location.href = "/calendar"; }, 0); });
    await w.says("Waiting for the main copy");
    const again = spawn(cli, ["serve", "--data-dir", path.join(dir, "server", "data"), "--port", "18779", "--https-port", "18789", "--https-on", "127.0.0.1"], { env: { ...process.env, STAFF_BOARD_LOCAL: path.join(dir, "server") }, stdio: "ignore", windowsHide: true });
    closing.push(async () => { again.kill(); await wait(500); });
    await w.so("the boards again", () => location.protocol === "https:" && !!document.querySelector(".head h1"));
    same(boards(other), 0, "boards kept on the other computer");
  });
  await check("it closes when the installer asks it to", async () => { w.close(); await command(other, ["quit"]); await ends(p); });

  const own = path.join(dir, "own");
  p = start(own, 18782); w = await inside(path.join(own, "window"));
  await check("boards of its own: set up in the window, and there again the next time", async () => {
    await w.press("Keep the boards on this computer");
    await w.so("the set-up page", () => !!document.querySelector("input[name=team]"));
    await w.fill({ team: "Own team", name: "Farid Trial", username: "farid", password: PASSWORD, twice: PASSWORD }); await w.press("Start");
    await w.so("the boards", () => !!document.querySelector(".head h1"));
    await w.picture("4-own");
    w.close(); await command(own, ["quit"]); await ends(p);
    p = start(own, 18782); await wait(700); w = await inside(path.join(own, "window"));
    await w.so("it goes straight to them", () => location.port === "18782" && !!document.querySelector(".head h1, input[name=password]"));
    const aina = new Person("http://127.0.0.1:18782"); await aina.ask("/api/login", { username: "farid", password: PASSWORD });
    w.close(); await command(own, ["quit"]); await ends(p);
  });

  const show = path.join(dir, "show");
  p = start(show, 18783); const first = await inside(path.join(show, "window"));
  await check("the demonstration opens in a window of its own, and is removed in one step", async () => {
    await first.press("Open the demonstration");
    const d = await inside(path.join(show, "window-demo"));
    await d.so("its people", () => document.querySelectorAll(".who-list button").length > 2);
    await d.run(() => { document.querySelector(".who-list button").click(); });
    await d.so("its boards", () => !!document.querySelector(".ribbon"));
    await d.picture("5-demonstration");
    await d.run(() => { document.querySelector(".ribbon button").click(); });
    await d.so("it asks first", () => !!document.querySelector("dialog[open] .btn.primary, dialog[open] .btn.bad, dialog[open] .btn.danger"));
    d.run(() => { [...document.querySelectorAll("dialog[open] button")].find((b) => /^Remove/.test(b.textContent)).click(); }).catch(() => {});
    await until("it is gone", () => boards(show) === 0, 25000);
    first.close(); d.close(); await command(show, ["quit"]); await ends(p);
  });
  await check("nothing of it stays behind", async () => {
    const left = () => { const r = spawnSync("powershell", ["-NoProfile", "-Command", `@(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" | Where-Object { $_.CommandLine -like '*${path.basename(dir)}*' }).Count`], { encoding: "utf8", windowsHide: true, timeout: 20000 }); return Number(r.stdout.trim() || NaN); };
    await until("WebView2 has ended", () => left() === 0, 12000);
  });
  // What this trial started and is still there, such as the message that the demonstration is gone.
  spawnSync("powershell", ["-NoProfile", "-Command", `Get-CimInstance Win32_Process -Filter "Name='staff-board.exe'" | Where-Object { $_.ExecutablePath -eq '${app.replace(/\//g, "\\")}' } | ForEach-Object { Stop-Process -Id $_.ProcessId -Force }`], { windowsHide: true, timeout: 20000 });
});
