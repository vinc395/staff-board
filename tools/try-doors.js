// The other ways in: AI assistants (MCP), the internet (Cloudflare), other computers, boards from
// Trello, backups and the command line: node tools/try-doors.js
"use strict";
const fs = require("fs");
const http = require("http");
const path = require("path");
const crypto = require("crypto");
const { spawn } = require("child_process");
const { cli, wait, until, check, same, trial, team, command, serve, Person, closing, PASSWORD, env } = require("./trial.js");

/** An AI app: starts the program's assistant and speaks MCP with it. */
function assistant(dir) {
  const p = spawn(cli, ["mcp"], { env: env(dir), windowsHide: true, stdio: ["pipe", "pipe", "pipe"] }), waiting = new Map();
  let t = "", n = 0;
  p.stdout.on("data", (d) => { t += d; for (let i; (i = t.indexOf("\n")) >= 0; t = t.slice(i + 1)) { const m = JSON.parse(t.slice(0, i)); if (waiting.has(m.id)) { waiting.get(m.id)(m); waiting.delete(m.id); } } });
  closing.push(() => p.kill());
  const ask = (method, params) => new Promise((ok, no) => { const id = ++n; waiting.set(id, ok); setTimeout(() => no(new Error(`${method}: no answer`)), 8000).unref(); p.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n"); });
  return { ask, tell: (method) => p.stdin.write(JSON.stringify({ jsonrpc: "2.0", method }) + "\n"), use: async (name, args = {}) => { const r = await ask("tools/call", { name, arguments: args }); return { bad: !!(r.error || (r.result && r.result.isError)), text: r.error ? r.error.message : r.result.content.map((c) => c.text).join("\n"), r }; } };
}
/** Ask the way Cloudflare's tunnel does: from this computer, with the visitor's address in a header. */
const outside = (s, host) => (p, body, cookie, more = {}) => new Promise((ok, no) => {
  const q = http.request({ host: "127.0.0.1", port: s.port, path: p, method: body === undefined ? "GET" : "POST", headers: { Host: host, "cf-connecting-ip": "203.0.113.9", "cf-ray": "1-TEST", "x-forwarded-proto": "https", ...(body === undefined ? {} : { "Content-Type": "application/json", Origin: `https://${host}` }), ...(cookie ? { Cookie: cookie } : {}), ...more } }, (r) => { let t = ""; r.on("data", (d) => { t += d; }); r.on("end", () => { let a = {}; try { a = JSON.parse(t); } catch (_) { /* a page */ } ok({ status: r.statusCode, a, text: t, cookie: (r.headers["set-cookie"] || []).join("; "), headers: r.headers }); }); });
  q.on("error", no); q.end(body === undefined ? undefined : JSON.stringify(body));
});
/** The six digits an authenticator app shows for a key. */
function digits(key, at = Date.now()) {
  const abc = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567", bits = [...key.replace(/[^A-Z2-7]/g, "")].map((c) => abc.indexOf(c).toString(2).padStart(5, "0")).join(""), raw = Buffer.from(bits.match(/.{8}/g).map((b) => parseInt(b, 2)));
  const n = Buffer.alloc(8); n.writeBigUInt64BE(BigInt(Math.floor(at / 30000)));
  const h = crypto.createHmac("sha1", raw).update(n).digest(), o = h[19] & 15;
  return String((h.readUInt32BE(o) & 0x7fffffff) % 1e6).padStart(6, "0");
}

trial("The doors", async (dir) => {
  process.env.STAFF_BOARD_PORT = "18775";
  const s = await team(dir, 18775, ["--https-port", "18785", "--https-on", "127.0.0.1"]), { aina, ben } = s;
  const { id: board } = await aina.ask("/api/boards", { name: "Yard", colour: "blue", open_to_all: true, lists: ["To do", "Done"] }), lists = (await aina.ask(`/api/boards/${board}`)).lists;

  // ----- the assistant
  let key;
  await check("the assistant is connected with a key, and lists its tools", async () => {
    key = (await ben.ask("/api/ai", { name: "Claude here", may_change: true, password: PASSWORD })).key;
    const c = await command(dir, ["connect-ai", key]);
    if (c.code) throw new Error(c.err || c.out);
    const a = assistant(dir), hello = await a.ask("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "trial", version: "1" } });
    a.tell("notifications/initialized");
    same([hello.result.serverInfo.name.length > 3, !!hello.result.capabilities.tools], [true, true]);
    const tools = (await a.ask("tools/list")).result.tools;
    same(tools.length, 21); same(tools.filter((t) => !t.description || t.inputSchema.type !== "object" || typeof t.annotations.readOnlyHint !== "boolean").map((t) => t.name), []);
    const made = await a.use("create_card", { list: lists[0].id, title: "Ask for three quotes", description: "For the **crane**.", people: ["ben"], due: "2030-05-06" });
    if (made.bad) throw new Error(made.text);
    const k = (await aina.ask(`/api/boards/${board}`)).cards.find((x) => x.title === "Ask for three quotes");
    same([k.due, k.people], ["2030-05-06", [ben.id]]);
    const c1 = await a.use("add_comment", { card: k.id, text: "Two came in." }), m = await a.use("move_card", { card: k.id, list: lists[1].id }), d = await a.use("complete_card", { card: k.id });
    if (c1.bad || m.bad || d.bad) throw new Error([c1.text, m.text, d.text].join("\n"));
    const full = await aina.ask(`/api/cards/${k.id}`);
    same([full.comments[0].via, full.comments[0].who, full.list_name, full.done, full.activity.every((x) => x.via === "assistant")], ["assistant", "Ben Trial", "Done", true, true]);
    for (const [t, q] of [["list_boards", {}], ["get_board", { board }], ["search_cards", { words: "quotes" }], ["get_card", { card: k.id }], ["my_work", {}], ["recent_activity", { board }], ["list_people", { board }], ["my_notifications", {}]]) { const r = await a.use(t, q); if (r.bad || !r.text) throw new Error(`${t}: ${r.text}`); }
    const wrong = await a.use("move_card", { card: k.id, list: 9999 }); same(wrong.bad, true);
  });
  await check("a key only for looking changes nothing, and an ended key opens nothing", async () => {
    const look = await ben.ask("/api/ai", { name: "Only looks", may_change: false, password: PASSWORD }), say = (k, method, params) => ben.raw("/mcp", { jsonrpc: "2.0", id: 1, method, params }, { Authorization: `Bearer ${k}`, Accept: "application/json, text/event-stream" });
    const tools = (await (await say(look.key, "tools/list")).json()).result.tools;
    same(tools.every((t) => t.annotations.readOnlyHint), true);
    const r = await (await say(look.key, "tools/call", { name: "create_card", arguments: { list: lists[0].id, title: "No" } })).json();
    same(!!(r.error || r.result.isError), true);
    same((await aina.ask(`/api/boards/${board}`)).cards.some((k) => k.title === "No"), false);
    await ben.ask(`/api/ai/${look.id}/remove`, {});
    same([(await say(look.key, "tools/list")).status, (await say("sb-ai-nothing", "tools/list")).status], [401, 401]);
  });
  await check("the assistant sees only what its person sees", async () => {
    const { id } = await aina.ask("/api/boards", { name: "Wages", colour: "rose", open_to_all: false, lists: ["Now"] }), a = assistant(dir);
    await a.ask("initialize", { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "trial", version: "1" } });
    const all = await a.use("list_boards"), one = await a.use("get_board", { board: id });
    same([all.text.includes("Yard"), all.text.includes("Wages"), one.bad, id > 0], [true, false, true, true]);
  });

  // ----- other sites, and the internet
  await check("another website can't use someone's sign-in", async () => {
    const r = await aina.raw(`/api/boards/${board}`, { name: "Taken" }, { Origin: "https://example.com" }); same(r.status, 403);
    same((await aina.raw("/api/boards", undefined, { Host: "example.com" })).status < 500, true);
  });
  await check("from the internet nothing is answered until an owner says so, and only at that address", async () => {
    const at = outside(s, "board.example.com");
    same([(await at("/")).status, (await at("/api/start")).status, (await at("/api/login", { username: "aina", password: PASSWORD })).status], [403, 403, 403]);
    await aina.ask("/api/settings", { outside_host: "https://board.example.com/", outside_on: true, outside_needs_second_step: false });
    same([(await at("/")).status, (await outside(s, "other.example.com")("/")).status], [200, 403]);
    const r = await at("/api/login", { username: "ben", password: PASSWORD }); same(r.status, 200); same([/Secure/.test(r.cookie), /HttpOnly/.test(r.cookie), /SameSite=Lax/i.test(r.cookie)], [true, true, true]);
    const own = await at("/api/login", { username: "aina", password: PASSWORD });
    same([(await at("/api/settings", undefined, own.cookie.split(";")[0])).status, (await at("/api/boards", undefined, own.cookie.split(";")[0])).status], [403, 200], "settings and boards for an owner outside");
    same((await at("/mcp", { jsonrpc: "2.0", id: 1, method: "tools/list" }, null, { Authorization: `Bearer ${key}` })).status, 403);
    await aina.ask("/api/settings", { outside_ai: true });
    same((await at("/mcp", { jsonrpc: "2.0", id: 1, method: "tools/list" }, null, { Authorization: `Bearer ${key}`, Accept: "application/json, text/event-stream" })).status, 200);
  });
  await check("with a second step wanted, a password alone isn't enough from outside", async () => {
    const at = outside(s, "board.example.com");
    await aina.ask("/api/settings", { outside_needs_second_step: true });
    const no = await at("/api/login", { username: "ben", password: PASSWORD }); if (no.status === 200 && no.a.ok) throw new Error("it was enough");
    const got = await ben.ask("/api/me/second-step/start", { password: PASSWORD }), on = await ben.ask("/api/me/second-step/on", { code: digits(got.key) });
    const t = (await at("/api/login", { username: "ben", password: PASSWORD })).a; same(t.code, true);
    same((await at("/api/login/code", { ticket: t.ticket, code: digits(got.key) })).status !== 200, true, "a code used before is refused");
    const r = await at("/api/login/code", { ticket: t.ticket, code: on.codes[0] }); same([r.status, r.a.ok], [200, true]);
    const u = (await at("/api/login", { username: "ben", password: PASSWORD })).a; same((await at("/api/login/code", { ticket: u.ticket, code: on.codes[0] })).status === 200, false, "a recovery code works once");
  });
  await check("guessing passwords is stopped", async () => {
    const at = outside(s, "board.example.com"); let n = 0, r;
    do { r = await at("/api/login", { username: "aina", password: `wrong ${n}` }); } while (r.status !== 429 && ++n < 30);
    same([r.status, n <= 20], [429, true]);
    same((await new Person(s.at).ask("/api/login", { username: "aina", password: PASSWORD })).ok, true, "the office isn't locked out");
  });

  // ----- the office
  await check("other computers: https with the office's own certificate, known by its code", async () => {
    const tls = require("tls"), c = (await aina.ask("/api/settings")).computers;
    const chain = await new Promise((ok, no) => { const t = tls.connect({ host: "127.0.0.1", port: 18785, rejectUnauthorized: false }, () => { const x = t.getPeerCertificate(true); t.end(); ok(x); }); t.on("error", no); });
    const der = chain.issuerCertificate.raw, sum = crypto.pbkdf2Sync(der, "staff-board connection code", 100000, 8, "sha256");
    same(/^[A-Z2-9]{4}-[A-Z2-9]{4}-[A-Z2-9]{4}$/.test(c.code), true, c.code); same(sum.length, 8);
    fs.writeFileSync(path.join(dir, "code.json"), JSON.stringify({ code: c.code, der: der.toString("base64") }));
    if (process.env.KEEP_CODE) fs.copyFileSync(path.join(dir, "code.json"), process.env.KEEP_CODE);
  });

  await check("a phone gets the app here, and what it needs to connect", async () => {
    // (Outside access is on here: that address works everywhere, so it is the one a phone gets.)
    const p = (await aina.ask("/api/settings")).phone;
    same([p.address, p.code, p.connect.includes("<svg")], ["board.example.com", null, true]);
    await aina.ask("/api/settings", { outside_on: false });
    const c = (await aina.ask("/api/settings")).computers, q = (await aina.ask("/api/settings")).phone;
    if (c.addresses.length) same([q.address, q.code], [c.addresses[0], c.code]);
    const a = await fetch(`http://127.0.0.1:${s.port}/app/android`);
    if (p && p.app) { same(a.status, 200); same(a.headers.get("content-type"), "application/vnd.android.package-archive"); same(Buffer.from(await a.arrayBuffer()).subarray(0, 2).toString(), "PK"); } else same(a.status, 404);
  });

  // ----- Trello
  await check("a board from Trello comes over: looked at first, then with who is who", async () => {
    const T = { id: "5f0000000000000000000001", name: "Old site board", members: [{ id: "m1", fullName: "Ben Trial", username: "bent" }, { id: "m2", fullName: "Someone Else", username: "else" }],
      lists: [{ id: "l2", name: "Later", pos: 2, closed: false }, { id: "l1", name: "Now", pos: 1, closed: false }], labels: [{ id: "x1", name: "Urgent", color: "red" }],
      checklists: [{ id: "c1", idCard: "k1", name: "Steps", pos: 1, checkItems: [{ id: "i1", name: "First", state: "complete", pos: 1 }, { id: "i2", name: "Second", state: "incomplete", pos: 2 }] }],
      cards: [{ id: "k1", idList: "l1", name: "Dig", desc: "Mind the <pipe>", pos: 1, closed: false, due: "2030-01-02T03:04:00.000Z", dueComplete: false, idMembers: ["m1", "m2"], idLabels: ["x1"], attachments: [{ id: "a1", name: "Plan", url: "https://trello.com/1/plan.pdf", isUpload: true }, { id: "a2", name: "Trick", url: "javascript:alert(1)", isUpload: false }] }, { id: "k2", idList: "l1", name: "Old one", desc: "", pos: 2, closed: true, idMembers: [], idLabels: [], attachments: [] }],
      actions: [{ id: "n1", type: "commentCard", date: "2024-01-02T03:04:05.000Z", data: { text: "As agreed", card: { id: "k1" } }, memberCreator: { id: "m2", fullName: "Someone Else" } }] };
    const f = new FormData(); f.append("file", new Blob([JSON.stringify(T)]), "board.json");
    const look = await aina.ask("/api/import/look", f); same([look.boards[0].cards, look.boards[0].files, look.people[0].here], [2, 2, ben.id]);
    const done = (await aina.ask("/api/import/go", { ticket: look.ticket, boards: [T.id], people: { m1: ben.id } })).boards[0]; same([done.cards, done.comments, done.links], [2, 1, 1]);
    const b = await aina.ask(`/api/boards/${done.board}`), k = await aina.ask(`/api/cards/${b.cards.find((x) => x.title === "Dig").id}`);
    same([b.lists.map((l) => l.name), k.description, k.people.map((p) => p.name), k.labels[0].name, k.checklists[0].items.map((i) => i.done), k.comments[0].who, k.comments[0].created.slice(0, 10), k.files.map((x) => x.name)], [["Now", "Later"], "Mind the <pipe>\n\nOn this card in Trello: Someone Else", ["Ben Trial"], "Urgent", [true, false], "Someone Else", "2024-01-02", ["Plan"]]);
    await ben.refused("/api/import/look", new FormData(), 403);
  });
  await check("the samples of the earlier program come over", async () => {
    const from = process.env.SAMPLES; if (!from) return console.log("       (SAMPLES isn't set: left out)");
    for (const name of fs.readdirSync(from).filter((n) => /\.zip$/.test(n))) {
      const f = new FormData(); f.append("file", new Blob([fs.readFileSync(path.join(from, name))]), name);
      const look = await aina.ask("/api/import/look", f), done = await aina.ask("/api/import/go", { ticket: look.ticket, boards: look.boards.map((b) => b.id), people: {} });
      same(done.boards.map((b) => b.cards + b.already_here), look.boards.map((b) => b.cards), name);
      console.log(`       ${name}: ${done.boards.map((b) => `${b.cards} cards, ${b.already_here} already here, ${b.comments} comments, ${b.files} files, ${b.links} links`).join("; ")}`);
    }
  });

  // ----- safe keeping
  await check("a backup, brought back into an empty place, has everything", async () => {
    const f = new FormData(); f.append("file", new Blob(["inside a file"]), "note.txt");
    const id = (await aina.ask(`/api/boards/${board}`)).cards[0].id; await aina.ask(`/api/cards/${id}/files`, f);
    await aina.ask("/api/settings/backup", { folder: path.join(dir, "elsewhere") }); await aina.ask("/api/settings/backup", { now: true });
    const nights = (await aina.ask("/api/settings")).backup; same([nights.nights.length, nights.trouble], [1, null]);
    const r = await command(dir, ["restore", path.join(dir, "elsewhere"), "--data-dir", path.join(dir, "again")]); if (r.code) throw new Error(r.err || r.out);
    const c = await command(dir, ["check", "--data-dir", path.join(dir, "again")]); if (c.code) throw new Error(c.err || c.out);
    const back = await serve(dir, 18776, ["--only-here"], path.join(dir, "again"));
    const a2 = new Person(back.at); await a2.ask("/api/login", { username: "aina", password: PASSWORD });
    const k = await a2.ask(`/api/cards/${id}`); same(await (await a2.raw(`/files/${k.files.at(-1).id}`)).text(), "inside a file");
  });
  await check("an owner who forgot their password gets a new one on this computer", async () => {
    const r = await command(dir, ["reset-password", "aina", "--data-dir", path.join(dir, "data")]); if (r.code) throw new Error(r.err || r.out);
    const again = r.out.split(/\s+/).find((w) => /^[a-z0-9]+(-[a-z0-9]+){2,}$/i.test(w)); if (!again) throw new Error(r.out);
    await aina.refused("/api/boards", undefined, 401);
    same((await new Person(s.at).ask("/api/login", { username: "aina", password: again })).ok, true);
  });
  await wait(50); await until("still running", () => fetch(`${s.at}/hello`).then((r) => r.ok));
});
