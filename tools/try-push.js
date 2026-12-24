// Push notifications, from a change on a board to the device: node tools/try-push.js
//
// A push service of our own takes the place of Google's, and opens the messages the way a browser
// does (RFC 8291), with its own code. (Only a debug build sends to it.) The Android app's line is
// listened to as the app does, and a browser's service worker is given a message.
"use strict";
const http = require("http");
const crypto = require("crypto");
const { wait, until, check, same, trial, team, browser, closing } = require("./trial.js");

const b64 = (b) => Buffer.from(b).toString("base64url");
/** A browser's subscription, and how it opens a message. */
function subscription(at, name) {
  const e = crypto.createECDH("prime256v1"), auth = crypto.randomBytes(16);
  e.generateKeys();
  const hmac = (k, ...p) => { const h = crypto.createHmac("sha256", k); p.forEach((x) => h.update(x)); return h.digest(); };
  return {
    given: { kind: "browser", address: `${at}/${name}`, p256dh: b64(e.getPublicKey()), auth: b64(auth) },
    open: (body) => {
      const salt = body.subarray(0, 16), len = body[20], key = body.subarray(21, 21 + len), locked = body.subarray(21 + len);
      const ikm = hmac(hmac(auth, e.computeSecret(key)), "WebPush: info\0", e.getPublicKey(), key, Buffer.from([1])), prk = hmac(salt, ikm);
      const d = crypto.createDecipheriv("aes-128-gcm", hmac(prk, "Content-Encoding: aes128gcm\0", Buffer.from([1])).subarray(0, 16), hmac(prk, "Content-Encoding: nonce\0", Buffer.from([1])).subarray(0, 12));
      d.setAuthTag(locked.subarray(-16));
      const text = Buffer.concat([d.update(locked.subarray(0, -16)), d.final()]);
      if (text[text.length - 1] !== 2) throw new Error("the last record isn't marked");
      return JSON.parse(text.subarray(0, -1));
    },
  };
}
/** The Android app's line. */
async function line(s, key) {
  const stop = new AbortController(), r = await fetch(`${s.at}/push/stream`, { headers: { Authorization: `Bearer ${key}`, Accept: "text/event-stream" }, signal: stop.signal }), got = [];
  if (!r.ok) return { status: r.status };
  const me = { status: 200, got, open: true, stop: () => stop.abort() };
  (async () => { let t = ""; try { for await (const c of r.body.pipeThrough(new TextDecoderStream())) { t += c; for (let n; (n = t.indexOf("\n\n")) >= 0; t = t.slice(n + 2)) { const f = Object.fromEntries(t.slice(0, n).split("\n").map((l) => [l.slice(0, l.indexOf(":")), l.slice(l.indexOf(":") + 1).trim()])); if (f.event) got.push([f.event, JSON.parse(f.data)]); } } } catch (_) { /* closed */ } me.open = false; })();
  return me;
}

trial("Push notifications", async (dir) => {
  const taken = [], answers = {};
  const service = http.createServer((q, r) => { const parts = []; q.on("data", (d) => parts.push(d)); q.on("end", () => { taken.push({ to: q.url.slice(1), at: Date.now(), headers: q.headers, body: Buffer.concat(parts) }); r.statusCode = answers[q.url.slice(1)] || 201; r.end(); }); });
  await new Promise((ok) => service.listen(0, "127.0.0.1", ok));
  closing.push(() => service.close());
  const at = `http://127.0.0.1:${service.address().port}`;
  process.env.STAFF_BOARD_APPLE = at;
  const [s, b] = await Promise.all([team(dir, 18790), browser(dir)]), { aina, ben } = s, vapid = (await ben.ask("/api/start")).vapid;
  const { id: board } = await aina.ask("/api/boards", { name: "Yard", colour: "blue", open_to_all: true, lists: ["To do", "Done"] }), lists = (await aina.ask(`/api/boards/${board}`)).lists;
  const card = async (title, more = {}) => (await aina.ask(`/api/lists/${lists[0].id}/cards`, { title, ...more })).id;
  const laptop = subscription(at, "laptop"), got = (to) => taken.filter((t) => t.to === to);

  await check("being given a card reaches the browser, locked, within a second", async () => {
    await ben.ask("/api/devices", laptop.given);
    const id = await card("Order cones"), t = Date.now();
    await aina.ask(`/api/cards/${id}`, { people: [ben.id] });
    const m = await until("it arrives", () => got("laptop")[0], 3000), said = laptop.open(m.body);
    same([said.title, said.kind, said.link, said.unread, m.body.includes("cones")], ["Order cones", "assigned", `/b/${board}/c/${id}`, 1, false]);
    if (m.at - t > 1000) throw new Error(`${m.at - t} ms`);
    same([m.headers["content-encoding"], m.headers.urgency, +m.headers.ttl > 3600], ["aes128gcm", "high", true]);
  });
  await check("it is signed with this server's key, for that push service", async () => {
    const [, jwt, k] = /^vapid t=([^,]+), ?k=(.+)$/.exec(got("laptop")[0].headers.authorization), [h, c, sig] = jwt.split("."), raw = Buffer.from(k, "base64url");
    const key = crypto.createPublicKey({ format: "jwk", key: { kty: "EC", crv: "P-256", x: b64(raw.subarray(1, 33)), y: b64(raw.subarray(33)) } }), claims = JSON.parse(Buffer.from(c, "base64url"));
    same([k, crypto.verify("sha256", Buffer.from(`${h}.${c}`), { key, dsaEncoding: "ieee-p1363" }, Buffer.from(sig, "base64url")), claims.aud, claims.exp > Date.now() / 1000 && claims.exp < Date.now() / 1000 + 86400], [vapid, true, at, true]);
  });
  await check("nobody is told of what they did themselves", async () => {
    const id = await card("Sweep the yard"), n = got("laptop").length;
    await ben.ask(`/api/cards/${id}`, { people: [ben.id] });
    await wait(500); same(got("laptop").length, n);
  });
  await check("a kind that is turned off isn't sent, and stays in the list", async () => {
    await ben.ask("/api/me", { prefs: { off: ["comment"] } });
    const n = got("laptop").length, id = (await ben.ask("/api/mine")).open[0].id;
    await aina.ask(`/api/cards/${id}/comments`, { text: "Just so you know" });
    await wait(500); same(got("laptop").length, n);
    await aina.ask(`/api/cards/${id}/comments`, { text: "Look at this, @ben" });
    same(laptop.open((await until("the mention arrives", () => got("laptop")[n])).body).kind, "mention");
    await ben.ask("/api/me", { prefs: { off: [] } });
  });
  await check("quiet hours hold it back, until they end", async () => {
    const hm = (min) => { const d = new Date(Date.now() + min * 60000); return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`; };
    await ben.ask("/api/me", { prefs: { quiet: { from: hm(-60), to: hm(60) } } });
    const n = got("laptop").length, id = await card("Night work", { people: [ben.id] });
    await wait(700); same(got("laptop").length, n, "sent in quiet hours");
    same((await ben.ask("/api/devices")).devices[0].waiting, 1);
    await ben.ask("/api/me", { prefs: { quiet: null } });
    same(id > 0 && laptop.open((await until("it is sent then", () => got("laptop")[n], 5000)).body).title, "Night work");
  });
  await check("a service that has trouble is asked again, and its trouble shown", async () => {
    answers.laptop = 503;
    const n = got("laptop").length;
    await card("Try again", { people: [ben.id] });
    await until("it was tried", () => got("laptop").length > n);
    await until("the page says it", async () => /503/.test((await ben.ask("/api/devices")).devices[0].trouble || ""));
    delete answers.laptop;
    const m = await until("it is tried again", () => got("laptop")[n + 1], 40000);
    same(laptop.open(m.body).title, "Try again"); same((await until("nothing waits", async () => { const d = (await ben.ask("/api/devices")).devices[0]; return !d.waiting && d; })).trouble, null);
  });
  await check("a browser that has gone is forgotten", async () => {
    answers.old = 410;
    await ben.ask("/api/devices", subscription(at, "old").given);
    await ben.ask("/api/devices/test", {});
    await until("it is gone", async () => (await ben.ask("/api/devices")).devices.length === 1);
  });
  await check("addresses that aren't push services are refused", async () => {
    for (const address of ["https://example.com/x", "https://fcm.googleapis.com.example.com/x", "https://fcm.googleapis.com:8443/x", "http://fcm.googleapis.com/x", "https://a@fcm.googleapis.com/x", "file:///c:/x"]) await ben.refused("/api/devices", { ...laptop.given, address }, 400);
  });

  // ----- the Android app
  let phone, l;
  await check("the phone's line: what happens comes at once, and only until the phone says it has it", async () => {
    phone = (await ben.ask("/api/devices", { kind: "android", name: "Ben's phone" })).key;
    l = await line(s, phone);
    await until("it says hello", () => l.got.some(([e]) => e === "hello"));
    const t = Date.now();
    await card("For the phone", { people: [ben.id] });
    const [, m] = await until("it comes", () => l.got.find(([e]) => e === "notice"));
    if (Date.now() - t > 1000) throw new Error("it took longer than a second");
    same(m.title, "For the phone");
    l.stop(); l = await line(s, phone);
    await until("without a word it comes again", () => l.got.some(([e, x]) => e === "notice" && x.id === m.id));
    await ben.raw("/push/ack", { ids: [m.id] }, { Authorization: `Bearer ${phone}` });
    l.stop(); l = await line(s, phone); await until("it says hello", () => l.got.length); await wait(300);
    same(l.got.filter(([e]) => e === "notice").length, 0);
  });
  await check("what happens while the phone has no connection comes when it is back", async () => {
    l.stop(); await wait(100);
    await card("While away", { people: [ben.id] }); await wait(200);
    l = await line(s, phone);
    await until("it comes", () => l.got.some(([e, x]) => e === "notice" && x.title === "While away"));
  });
  await check("read on the computer: the phone takes its notifications away", async () => {
    const all = await ben.ask("/api/notices");
    await ben.ask("/api/notices/read", { up_to: all.notices[0].id });
    await until("the phone is told", () => l.got.some(([e]) => e === "read"));
  });
  await check("signing out on the phone ends its line, and a wrong key gets none", async () => {
    await ben.ask("/api/devices", { kind: "android", name: "Another" });
    const mine = (await ben.ask("/api/devices")).devices.find((d) => d.name === "Ben's phone");
    await ben.ask(`/api/devices/${mine.id}/remove`, {});
    await until("it ends", () => l.got.some(([e]) => e === "gone") || !l.open);
    same([(await line(s, phone)).status, (await line(s, "0".repeat(64))).status], [401, 401]);
  });

  // ----- the iPhone app
  await check("an iPhone: signed with the owner's Apple key, and a device Apple doesn't know is forgotten", async () => {
    const { privateKey, publicKey } = crypto.generateKeyPairSync("ec", { namedCurve: "P-256" }), token = crypto.randomBytes(32).toString("hex");
    await aina.refused("/api/settings/apple", { key: "not a key", key_id: "ABC1234567", team_id: "TEAM123456", bundle_id: "com.example.staffboard", sandbox: true }, 400);
    await aina.ask("/api/settings/apple", { key: privateKey.export({ type: "pkcs8", format: "pem" }), key_id: "ABC1234567", team_id: "TEAM123456", bundle_id: "com.example.staffboard", sandbox: true });
    same(JSON.stringify(await aina.ask("/api/settings")).includes("PRIVATE KEY"), false, "the key on the page");
    answers[`3/device/${token}`] = 200;
    await ben.ask("/api/devices", { kind: "ios", address: token, name: "iPhone" });
    const id = await card("Call the crane firm");
    await aina.ask(`/api/cards/${id}`, { people: [ben.id] });
    const m = await until("it arrives", () => got(`3/device/${token}`)[0]), said = JSON.parse(m.body), [h, c, sig] = m.headers.authorization.replace(/^bearer /, "").split(".");
    same([said.aps.alert.title, said.link, said.kind, m.headers["apns-topic"], m.headers["apns-push-type"], m.headers["apns-priority"]], ["Call the crane firm", `/b/${board}/c/${id}`, "assigned", "com.example.staffboard", "alert", "10"]);
    same([JSON.parse(Buffer.from(h, "base64url")), JSON.parse(Buffer.from(c, "base64url")).iss, crypto.verify("sha256", Buffer.from(`${h}.${c}`), { key: publicKey, dsaEncoding: "ieee-p1363" }, Buffer.from(sig, "base64url"))], [{ alg: "ES256", kid: "ABC1234567" }, "TEAM123456", true]);
    answers[`3/device/${token}`] = 410;
    await aina.ask(`/api/cards/${id}/comments`, { text: "Today, @ben" });
    await until("it is forgotten", async () => !(await ben.ask("/api/devices")).devices.some((d) => d.kind === "ios"));
  });

  // ----- the page's own part
  await check("a browser: the page registers its worker, and a message becomes a notification", async () => {
    const B = await b.page(s.at);
    await B.grant(s.at, ["notifications"]);
    await B.enter("ben");
    await until("the worker is ready", () => B.run(async () => { const r = await navigator.serviceWorker.getRegistration("/"); return !!(r && r.active); }));
    const seen = {};
    await B.cdp("ServiceWorker.enable");
    const scope = `${s.at}/`;
    seen.id = await B.run(() => navigator.serviceWorker.ready.then(() => 1));
    // (The browser numbers its registrations from 0.)
    const say = (n) => B.cdp("ServiceWorker.deliverPushMessage", { origin: s.at, registrationId: String(n), data: JSON.stringify({ id: 7, kind: "test", title: "It works", body: "From the trial", link: "/news", unread: 3 }) });
    let shown = [];
    for (let n = 0; n < 4 && !shown.length; n++) { await say(n).catch(() => {}); await wait(400); shown = await B.run(async () => (await (await navigator.serviceWorker.ready).getNotifications()).map((x) => [x.title, x.body, x.data.link])); }
    same([scope.length > 1, shown], [true, [["It works", "From the trial", "/news"]]]);
    if (B.problems.length) throw new Error(B.problems.join("\n"));
  });
});
