// Settings: one's own account, devices and assistant; and for owners, people, access from outside,
// iPhones, bringing boards over, backups, other computers and what went wrong.
"use strict";
(function () {
  const { h, icon, btn, iconBtn, field } = SB;
  const win = window.StaffBoardWindow, phone = window.StaffBoardPhone;
  const PLACES = [
    ["account", "Your account", "person"], ["notifications", "Notifications", "bell"], ["calendar", "Calendar", "calendar"], ["ai", "AI assistant", "robot"], null,
    ["people", "People", "people", 1], ["import", "Bring over from Trello", "import", 1], ["outside", "Outside access", "globe", 2], ["iphone", "iPhone app", "phone", 2], ["computers", "Other computers", "computer", 2], ["backup", "Backup", "save", 2], ["security", "Security record", "shield", 2], ["problems", "Problems", "alert", 2], null,
    ["about", "About", "info"],
  ];
  const DRAW = {};

  SB.pages.settings = async (which) => {
    const S = SB.S, small = innerWidth <= 640, box = h("div", {}), mine = PLACES.filter((p) => !p || !p[3] || S.me.owner);
    const nav = h("nav", { class: "nav", "aria-label": "Settings" }, mine.map((p) => (p ? h("a", { href: `/settings/${p[0]}`, "data-nav": `s-${p[0]}` }, icon(p[2]), h("span", {}, p[1])) : h("hr"))));
    if (small && !which) return { el: h("div", { class: "scroll" }, h("div", { class: "page" }, h("div", { class: "head" }, h("h1", {}, "Settings")), h("div", { class: "rows" }, mine.filter(Boolean).map((p) => h("a", { href: `/settings/${p[0]}` }, icon(p[2]), h("span", { class: "grow" }, p[1]), icon("right", "s")))))), title: "Settings" };
    const place = mine.find((p) => p && p[0] === (which || "account")) || mine[0];
    // (What someone typed and didn't save yet isn't drawn over by itself: again(true) is such a drawing.)
    let dirty = false;
    box.addEventListener("input", () => { dirty = true; });
    const busy = () => dirty || !SB.calm() || document.hidden || box.contains(document.activeElement);
    const again = async (soft) => { if (soft !== true || !busy()) await draw(); };
    const draw = async () => {
      try {
        if (place[3] === 2 && !S.office) throw new Error("This can only be seen and changed inside the office, not over the internet.");
        const parts = await DRAW[place[0]](again);
        dirty = false;
        SB.redraw(box, small && h("p", {}, h("a", { href: "/settings" }, "All settings")), h("h1", {}, place[1]), parts);
      } catch (e) { if (e.status === undefined && !/inside the office/.test(e.message)) SB.problem(e, "settings"); box.replaceChildren(h("h1", {}, place[1]), h("p", { class: "alert bad" }, e.message)); }
    };
    await draw();
    nav.querySelectorAll("a").forEach((a) => a.classList.toggle("on", a.dataset.nav === `s-${place[0]}`));
    let clock = null;
    if (DRAW[place[0]].every) clock = setInterval(() => again(true), DRAW[place[0]].every);
    return { el: h("div", { class: "scroll" }, h("div", { class: "settings" }, small ? null : nav, box)), title: place[1], leave: () => clearInterval(clock) };
  };
  const panel = (title, ...kids) => h("section", { class: "panel" }, title && h("h2", {}, title), kids);
  /** A form in a panel: `act` gets what was typed. */
  const form = (fields, label, act, more) => h("form", { onsubmit: (e) => { e.preventDefault(); SB.try(() => act(Object.fromEntries(new FormData(e.target)), e.target), e.submitter); } }, fields, h("div", { class: "actions" }, h("button", { class: "btn primary" }, label), more));
  const secret = (name, label, more, attrs) => field(label, h("input", Object.assign({ type: "password", name, required: true, maxlength: 200, autocomplete: "current-password" }, attrs)), more);
  const saved = (words = "Saved") => SB.toast(words);

  // ----- your account ------------------------------------------------------------------------------------
  DRAW.account = async (again) => {
    const S = SB.S, me = S.me, sec = await SB.api("/api/me/security"), theme = (me.prefs && me.prefs.theme) || "auto";
    const seg = [["auto", "Like the device"], ["light", "Light"], ["dark", "Dark"]].map(([v, w]) => h("button", { type: "button", class: theme === v ? "on" : "", "aria-pressed": String(theme === v), onclick: () => SB.try(async () => { me.prefs = (await SB.api("/api/me", { prefs: { theme: v } })).prefs; SB.theme(v); again(); }) }, w));
    return [
      panel("You", form(field("Name", h("input", { name: "name", value: me.name, required: true, maxlength: 80 }), `You sign in as ${me.username}, and people mention you as @${me.username}.`), "Save", async (f) => { me.name = (await SB.api("/api/me", { name: f.name })).name; saved(); }), h("div", { class: "field" }, h("span", {}, "Colours"), h("div", { class: "seg" }, seg))),
      panel("Password", h("p", { class: "muted" }, "A new password also ends your AI assistants, the address of your calendar and the notifications on your other devices: connect them again afterwards."), form([secret("old", "Your password now"), secret("new", "New password", "At least 10 characters. A few unrelated words are easy to remember.", { minlength: 10, autocomplete: "new-password" }), secret("twice", "The same again", null, { autocomplete: "new-password" })], "Change the password", async (f, el) => { if (f.new !== f.twice) throw Object.assign(new Error("The two new passwords aren't the same."), { status: 400 }); await SB.api("/api/me/password", { old: f.old, new: f.new }); el.reset(); saved("Your password is changed. Other devices are signed out."); await SB.phoneReady(); again(); })),
      panel("Second step when signing in", h("p", { class: "muted" }, "Besides your password, a code from an app on your phone. Then a password someone finds out isn't enough. Use it if you work from outside the office."),
        sec.second_step ? [h("p", {}, h("span", { class: "state good" }, "Turned on")), btn("Turn it off", () => SB.form("Turn the second step off", secret("password", "Your password"), "Turn it off", (f) => SB.api("/api/me/second-step/off", { password: f.get("password") }), { danger: true }).then((a) => { if (a) { S.me.second_step = false; again(); } }))] : btn("Set it up", () => secondStep(again), "primary")),
      panel("Where you are signed in", h("div", { class: "rows" }, sec.sessions.map((s) => h("div", {}, icon(/phone|tablet|iPad/i.test(s.device) ? "phone" : "computer"), h("div", { class: "grow" }, h("b", {}, s.device), h("small", {}, s.this ? "This device" : ["Used ", SB.time(s.seen)], s.outside && ", from outside the office"))))),
        h("div", { class: "actions" }, btn("Sign out here", signOut, "", "logout"), btn("Sign out everywhere else", async (e) => { const at = e.currentTarget; if (await SB.sure("Sign out everywhere else?", "Your other devices must sign in again, and get no notifications until then. Your AI assistants and the address of your calendar end too: connect them again afterwards.", "Sign out there")) SB.try(async () => { await SB.api("/api/me/end-others", {}); saved("The other devices are signed out."); await SB.phoneReady(); again(); }, at); }))),
    ];
  };
  async function secondStep(after) {
    const a = await SB.form("Set up the second step", [h("p", {}, "You need an authenticator app on your phone, for example Google Authenticator, Microsoft Authenticator or 2FAS."), secret("password", "Your password")], "Continue", (f) => SB.api("/api/me/second-step/start", { password: f.get("password") }));
    if (!a) return;
    const on = await SB.form("Scan this with the app", [h("img", { class: "qr", alt: "QR code for the app", src: "data:image/svg+xml;utf8," + encodeURIComponent(a.svg) }), h("details", {}, h("summary", {}, "It can't be scanned"), h("p", {}, "Type this key into the app: ", h("span", { class: "mono" }, a.key))), field("The six digits the app shows", h("input", { name: "code", required: true, inputmode: "numeric", autocomplete: "one-time-code", autofocus: true }))], "Turn it on", (f) => SB.api("/api/me/second-step/on", { code: f.get("code") }), { keep: true });
    if (!on) return;
    SB.S.me.second_step = true;
    await SB.dialog("Keep these codes", (close) => h("div", { class: "dlg-body" }, h("p", {}, "If you lose your phone, each of these signs you in once. Print them or write them down. They aren't shown again."), h("ul", { class: "codes mono" }, on.codes.map((c) => h("li", {}, c))), h("div", { class: "actions end" }, btn("Copy", (e) => SB.copy(on.codes.join("\n"), e.currentTarget), "", "copy"), btn("I have kept them", () => close(), "primary"))), { keep: true });
    after();
  }
  async function signOut() {
    let device = null;
    try { if (phone) { device = phone.key(); phone.forget(); } else if (iosApp()) device = localStorage.getItem("staff-board-ios"); else { const s = await subscription(); if (s) { device = s.endpoint; await s.unsubscribe(); } } } catch (_) { /* then the server forgets it by itself */ }
    await SB.try(() => SB.api("/api/logout", { device }));
    SB.pushed = false;
    history.replaceState({}, "", "/");
    location.reload();
  }

  // ----- this device's notifications -------------------------------------------------------------------------
  const iosApp = () => !!(window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.staffBoard);
  const iPhone = /iPhone|iPad|iPod/.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
  const installed = () => matchMedia("(display-mode: standalone)").matches || navigator.standalone === true;
  const canPush = () => !win && "serviceWorker" in navigator && "PushManager" in window && "Notification" in window;
  const worker = async () => { const r = await navigator.serviceWorker.getRegistration("/"); return r || navigator.serviceWorker.register("/sw.js", { scope: "/" }); };
  const subscription = async () => { if (!canPush()) return null; const r = await navigator.serviceWorker.getRegistration("/"); return r ? r.pushManager.getSubscription() : null; };
  const bytes = (b64) => Uint8Array.from(atob(b64.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
  const same = (a, b) => a && a.byteLength === b.length && new Uint8Array(a).every((x, i) => x === b[i]);
  const register = (s) => { const k = s.toJSON().keys; return SB.api("/api/devices", { kind: "browser", address: s.endpoint, p256dh: k.p256dh, auth: k.auth }); };
  /** "on", "off", "blocked", "home" (an iPhone's browser: first to the Home Screen) or "never". */
  async function state() {
    if (phone) return phone.on() ? "on" : "off";
    if (iosApp()) return localStorage.getItem("staff-board-ios") ? "on" : "off";
    if (win) return !("Notification" in window) ? "never" : Notification.permission === "granted" ? "on" : Notification.permission === "denied" ? "blocked" : "off";
    if (iPhone && !installed()) return "home";
    if (!canPush() || !window.isSecureContext) return "never";
    if (Notification.permission === "denied") return "blocked";
    return (await subscription()) ? "on" : "off";
  }
  async function turnOn() {
    if (phone) {
      if (!(await new Promise((done) => { window.staffBoardAllowed = done; phone.ask(); }))) throw Object.assign(new Error("Allow notifications for Staff Board in this device's settings, then press Turn on again."), { status: 400 });
      const a = await SB.api("/api/devices", { kind: "android", name: phone.name(), old: phone.key() || null });
      phone.keep(a.key);
      try { localStorage.setItem(PHONE, a.id); } catch (_) { /* then it is registered again the next time */ }
      return true;
    }
    if (iosApp()) {
      const got = await new Promise((done) => { window.staffBoardToken = done; window.webkit.messageHandlers.staffBoard.postMessage({ cmd: "notify" }); });
      if (!got.token) throw Object.assign(new Error(got.error || "Allow notifications for Staff Board in the iPhone's Settings first."), { status: 400 });
      await SB.api("/api/devices", { kind: "ios", address: got.token, name: got.name || "" });
      localStorage.setItem("staff-board-ios", got.token);
      return true;
    }
    const allowed = await Notification.requestPermission();
    if (allowed !== "granted") throw Object.assign(new Error("Notifications are blocked for this page. Allow them in the browser's settings for this site, then try again."), { status: 400 });
    if (win) return true;
    await worker();
    const r = await navigator.serviceWorker.ready, key = bytes(SB.S.vapid);
    let s = await r.pushManager.getSubscription();
    if (s && !same(s.options.applicationServerKey, key)) { await s.unsubscribe(); s = null; }
    try { s = s || await r.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key }); } catch (e) { throw Object.assign(new Error("The browser's push service didn't answer. Is there an internet connection? Some browsers have push turned off in their settings."), { status: 400 }); }
    await register(s);
    SB.pushed = true;
    return true;
  }
  const PHONE = "staff-board-phone";
  async function turnOff() {
    // The server forgets it too: it would go on sending otherwise. (Registering once more tells its number.)
    const drop = async (what) => { const a = await SB.api("/api/devices", what); await SB.api(`/api/devices/${a.id}/remove`, {}); };
    if (phone) { if (phone.key()) await drop({ kind: "android", name: phone.name(), old: phone.key() }); phone.off(); return; }
    if (iosApp()) { const t = localStorage.getItem("staff-board-ios"); if (t) await drop({ kind: "ios", address: t }); localStorage.removeItem("staff-board-ios"); return; }
    const s = await subscription();
    if (s) { const k = s.toJSON().keys; await drop({ kind: "browser", address: s.endpoint, p256dh: k.p256dh, auth: k.auth }).catch(() => {}); await s.unsubscribe(); }
    SB.pushed = false;
  }
  /** After signing in: this device is told again who is on it, and the key of the server may be new. */
  SB.phoneReady = async () => {
    try {
      // (Someone else may have signed in here, or its key was ended with a new password.)
      if (phone) { if (phone.wanted() && !(phone.key() && (await SB.api("/api/devices")).devices.some((d) => d.id === +localStorage.getItem(PHONE)))) await turnOn(); return; }
      if (iosApp()) { if (localStorage.getItem("staff-board-ios")) await turnOn(); return; }
      if (win) { if (Notification.permission === "default") await Notification.requestPermission(); return; }
      if (!canPush() || !window.isSecureContext) return;
      await worker();
      if (Notification.permission === "granted" && await subscription()) await turnOn();
    } catch (_) { /* Settings, Notifications says what is wrong */ }
  };
  /** On a phone or tablet, once: would you like to be told? */
  SB.hintForPhone = () => {
    const kept = "staff-board-hint", touch = matchMedia("(pointer: coarse)").matches;
    try { if (localStorage.getItem(kept)) return null; } catch (_) { return null; }
    if (!touch && !phone && !iosApp()) return null;
    const box = h("div", { class: "panel hint", hidden: true }), gone = () => { try { localStorage.setItem(kept, "1"); } catch (_) { /* then it asks again */ } box.remove(); };
    state().then((s) => {
      if (s !== "off" && s !== "home") return;
      box.replaceChildren(icon("bell"), h("div", {}, h("b", {}, "Hear of new cards and dates on this device"), h("div", { class: "muted small" }, s === "home" ? "Add Staff Board to the Home Screen first: then an iPhone or iPad can show notifications." : "You are told when someone gives you a card or mentions you, and before something is due.")),
        s === "home" ? h("a", { class: "btn primary", href: "/settings/notifications" }, "Show me how") : btn("Turn on", (e) => SB.try(async () => { await turnOn(); saved("Notifications are on for this device."); gone(); }, e.currentTarget), "primary"), btn("Not now", gone, "plain"));
      box.hidden = false;
    }).catch(() => {});
    return box;
  };
  const DEVICE = { android: "phone", ios: "phone", browser: "globe" };
  DRAW.notifications = async (again) => {
    const [d, s] = await Promise.all([SB.api("/api/devices"), state()]), me = SB.S.me, prefs = me.prefs || {}, off = prefs.off || [], quiet = prefs.quiet || {};
    const keep = async (p) => { me.prefs = (await SB.api("/api/me", { prefs: p })).prefs; };
    const here = {
      on: [h("p", {}, h("span", { class: "state good" }, "On for this device")), phone && phone.saving && phone.saving() && h("p", { class: "alert warn" }, "This phone saves battery and may close the connection while the app isn't open. ", h("button", { type: "button", class: "link-btn", onclick: () => phone.unsave() }, "Let Staff Board stay connected")), btn("Turn off here", (e) => SB.try(async () => { await turnOff(); again(); }, e.currentTarget))],
      off: [h("p", {}, "This device isn't told of anything yet."), btn("Turn on for this device", (e) => SB.try(async () => { await turnOn(); saved("Notifications are on for this device."); again(); }, e.currentTarget), "primary", "bell")],
      blocked: h("p", { class: "alert warn" }, "Notifications are blocked for this page. Allow them in the settings of this browser (press the sign before the address), then load this page again."),
      home: h("ol", { class: "steps" }, h("li", {}, h("h3", {}, "Open the Share menu"), h("p", { class: "muted" }, "In Safari, press the square with the arrow pointing up.")), h("li", {}, h("h3", {}, "Choose Add to Home Screen"), h("p", { class: "muted" }, "Then open Staff Board from its new icon, and sign in.")), h("li", {}, h("h3", {}, "Come back to this page there"), h("p", { class: "muted" }, "Press Turn on. It works from iOS 16.4 on."))),
      never: h("p", { class: "alert" }, window.isSecureContext ? "This browser can't show notifications while the page is closed. Use Edge, Chrome, Firefox or Safari, or the phone app." : "This address isn't secure (https with a certificate the browser knows), so the browser allows no notifications. Use the phone app, the window of Staff Board, or the address for outside access."),
    }[win && s === "on" ? "win" : s] || [h("p", {}, h("span", { class: "state good" }, "On")), h("p", { class: "muted" }, "This window shows them as long as Staff Board is open, also behind other windows.")];
    const from = h("input", { type: "time", name: "from", value: quiet.from || "20:00", required: true }), to = h("input", { type: "time", name: "to", value: quiet.to || "07:00", required: true }), digest = prefs.digest === undefined ? "12:00" : prefs.digest;
    const save_quiet = (on) => SB.try(async () => { await keep({ quiet: on ? { from: from.value, to: to.value } : null }); again(); saved(); });
    return [
      panel("This device", here),
      panel("Your devices", d.devices.length ? h("div", { class: "rows" }, d.devices.map((x) => h("div", {}, icon(DEVICE[x.kind] || "bell"), h("div", { class: "grow" }, h("b", {}, x.name), h("small", {}, x.trouble ? h("span", { class: "state bad" }, x.trouble) : x.last_ok ? ["Last told ", SB.time(x.last_ok)] : ["Added ", SB.time(x.created)], x.waiting > 0 && `, ${x.waiting} waiting`)), iconBtn("close", `Remove ${x.name}`, () => SB.try(async () => { await SB.api(`/api/devices/${x.id}/remove`, {}); again(); }))))) : h("p", { class: "muted" }, "None yet. Turn notifications on here, and on your phone."),
        h("div", { class: "actions" }, btn("Send a trial notification", (e) => SB.try(async () => { const a = await SB.api("/api/devices/test", {}); SB.toast(a.devices ? `Sent to ${SB.many(a.devices, "device")}` : "It is in your list of notifications", a.devices ? "It should ring within a few seconds." : "No device is registered yet.", a.devices ? "good" : "news"); }, e.currentTarget), "", "bell"))),
      panel("What you are told", (SB.S.kinds || []).map((k) => SB.tickbox(k.words, !off.includes(k.kind), (on) => SB.try(() => keep({ off: on ? off.splice(off.indexOf(k.kind), 1) && off : off.push(k.kind) && off }))))),
      panel("Daily summary", h("p", { class: "muted" }, "What is due today and tomorrow, and what is overdue. Nothing is sent when there is nothing."), h("div", { class: "row" }, SB.tickbox("Send it every day", !!digest, (on) => SB.try(async () => { await keep({ digest: on ? "12:00" : "" }); again(); })), digest && field("At", h("input", { type: "time", value: digest, onchange: (e) => e.target.value && SB.try(async () => { await keep({ digest: e.target.value }); saved(); }) })))),
      panel("Quiet hours", h("p", { class: "muted" }, "Nothing rings then. What came in meanwhile is sent when they end."), SB.tickbox("Keep quiet every day", !!quiet.from, (on) => save_quiet(on)), quiet.from && h("div", { class: "row" }, field("From", from), field("To", to)), quiet.from && h("div", { class: "actions" }, btn("Save", () => save_quiet(true), "primary"))),
    ];
  };

  // ----- the AI assistant -----------------------------------------------------------------------------------------
  DRAW.ai = async (again) => {
    const a = await SB.api("/api/ai"), here = win && await win.ask("ai-status");
    const make = async (name, change, password) => (await SB.api("/api/ai", { name, may_change: change, password })).key;
    const mine = () => !SB.S.demo && secret("password", "Your password", "Asked because an assistant can do what you can.");
    const may = () => h("div", { class: "field" }, SB.tickbox("It may change things too", true, null, "Make and move cards, comment, send reminders: always as you, and marked as done by your assistant.", { name: "change" }));
    const out = [panel("What it does", h("p", {}, "An AI app such as Claude can read and use your boards through a connection called MCP. You can then ask it: what is overdue this week? Or: make a card for each point of these notes."), h("p", { class: "muted" }, "It sees and changes only what you may. What is on the cards you ask about is sent to the AI app you use."))];
    if (here && here.ok) out.push(panel(`Connect ${here.computer}`, here.connected && h("p", {}, h("span", { class: "state good" }, "The assistant on this computer is connected")), form([may(), mine()], here.connected ? "Connect again" : "Connect this computer", async (f) => {
      const r = await win.ask("ai-connect", { key: await make(here.computer, "change" in f, f.password) });
      if (!r.ok) throw Object.assign(new Error(r.error), { status: 400 });
      await again();
      SB.dialog("Connected", (close) => h("div", { class: "dlg-body" }, r.told ? h("p", {}, "Claude Desktop knows Staff Board now. Close Claude Desktop completely (also beside the clock), then open it again.") : [h("p", {}, "Claude Desktop isn't installed for this Windows user", r.told_problem && `: ${r.told_problem}`, ". For Claude Code or another AI app, use this:"), SB.copyBox(r.code)], h("div", { class: "actions end" }, btn("Done", () => close(), "primary"))));
    }), h("details", {}, h("summary", { class: "muted small" }, "For other AI apps on this computer"), h("p", { class: "small" }, "Claude Code:"), SB.copyBox(here.code), h("p", { class: "small" }, "Apps with a settings file:"), SB.copyBox(here.desktop))));
    else out.push(panel("Connect a computer", h("p", {}, "Easiest is in the window of Staff Board on that computer: this page has a button there. By hand:"), form([field("Name", h("input", { name: "name", required: true, maxlength: 80, placeholder: "Claude on my laptop" })), may(), mine()], "Make a key", async (f) => {
      const key = await make(f.name, "change" in f, f.password);
      await again();
      SB.dialog("Your key", (close) => h("div", { class: "dlg-body" }, h("p", {}, "It is shown only once. Whoever has it can use the boards as you."), h("p", { class: "small" }, "On a computer with Staff Board installed, in a Command Prompt:"), SB.copyBox(`staff-board-cli connect-ai ${key}`), h("p", { class: "small" }, "Or in an AI app that connects to an address (streamable HTTP) with a key of its own:"), SB.copyBox(`claude mcp add --transport http ${a.server} ${a.outside || location.origin + "/mcp"} --header "Authorization: Bearer ${key}"`), h("div", { class: "actions end" }, btn("Done", () => close(), "primary"))), { keep: true });
    })));
    out.push(panel("Connections", a.keys.length ? h("div", { class: "rows" }, a.keys.map((k) => h("div", {}, icon("robot"), h("div", { class: "grow" }, h("b", {}, k.name), h("small", {}, k.may_change ? "Looks and changes" : "Only looks", ", ", k.seen ? ["used ", SB.time(k.seen)] : "not used yet")), btn("End", async () => { if (await SB.sure(`End the connection ${k.name}?`, "The assistant can't use the boards any more until you connect it again.", "End it")) { await SB.try(() => SB.api(`/api/ai/${k.id}/remove`, {})); again(); } }, "small")))) : h("p", { class: "muted" }, "None yet.")),
      panel("What it can do", h("ul", {}, a.tools.map((t) => h("li", {}, t.title, t.changes && h("span", { class: "muted" }, " (changes things)"))))));
    return out;
  };

  // ----- people -----------------------------------------------------------------------------------------------------
  const first = (name, username, password) => SB.dialog("The first password", (close) => h("div", { class: "dlg-body" }, h("p", {}, `Give this to ${name}. It is shown only once; they choose their own when they sign in.`), SB.copyBox(`Username: ${username}\nPassword: ${password}`), h("div", { class: "actions end" }, btn("Done", () => close(), "primary"))), { keep: true });
  DRAW.people = async (again) => {
    const all = await SB.api("/api/people");
    const add = () => SB.form("Add someone", [field("Name", h("input", { name: "name", required: true, maxlength: 80, autofocus: true })), field("Username", h("input", { name: "username", required: true, maxlength: 40, autocapitalize: "none", spellcheck: "false" }), "Small letters, digits, dots and dashes. They sign in with it."), SB.tickbox("An owner too", false, null, "Owners see every board and look after people and settings.", { name: "owner" })], "Add", async (f) => ({ ...(await SB.api("/api/people", { name: f.get("name"), username: f.get("username"), owner: f.has("owner") })), name: f.get("name"), username: f.get("username").toLowerCase() })).then((a) => { if (a) { again(); first(a.name, a.username, a.password); } });
    const set = (p, body) => SB.try(async () => { const a = await SB.api(`/api/people/${p.id}`, body); await again(); if (a.password) first(p.name, p.username, a.password); });
    const menu = (at, p) => SB.menu(at, [
      { label: "Rename", icon: "edit", act: () => SB.form("Rename", field("Name", h("input", { name: "name", value: p.name, required: true, maxlength: 80, autofocus: true })), "Save", (f) => SB.api(`/api/people/${p.id}`, { name: f.get("name") })).then((a) => a && again()) },
      p.active && { label: p.owner ? "No longer an owner" : "Make an owner", icon: "star", act: () => set(p, { owner: !p.owner }) },
      p.active && p.id !== SB.S.me.id && { label: "New first password", icon: "person", act: async () => { if (await SB.sure(`A new password for ${p.name}?`, "Their old one stops working, and they are signed out everywhere.", "Make a new one", false)) set(p, { reset: true }); } },
      p.second_step && p.id !== SB.S.me.id && { label: "Turn off their second step", icon: "phone", more: "When they lost their phone", act: async () => { if (await SB.sure(`Turn off the second step of ${p.name}?`, "Then their password alone is enough to sign in. Be sure it is really them who asks.", "Turn it off")) set(p, { second_step_off: true }); } },
      p.id !== SB.S.me.id && null,
      p.id !== SB.S.me.id && (p.active ? { label: "They no longer work here", icon: "logout", danger: true, act: async () => { if (await SB.sure(`${p.name} no longer works here?`, "They are signed out everywhere and can't sign in. What they wrote stays, and you can let them in again.", "Yes")) set(p, { active: false }); } } : { label: "Let them in again", icon: "person", act: () => set(p, { active: true }) }),
    ].filter((x) => x !== false), { right: true });
    const line = (p) => h("div", { class: p.active ? "" : "gone" }, SB.avatar(p, "big"), h("div", { class: "grow" }, h("b", {}, p.name), h("small", {}, `@${p.username}`, p.owner && ", owner", p.second_step && ", second step on", p.active && p.waiting && ", hasn't chosen a password yet", !p.active && ", no longer here")), iconBtn("more", `Menu of ${p.name}`, (e) => menu(e.currentTarget, p)));
    return [h("div", { class: "actions field" }, btn("Add someone", add, "primary", "plus")), h("div", { class: "rows" }, all.sort((a, b) => b.active - a.active).map(line))];
  };

  // ----- bringing boards over ---------------------------------------------------------------------------------------------
  DRAW.import = async (again) => {
    const input = h("input", { type: "file", accept: ".json,.zip,application/json,application/zip", required: true }), bar = h("p", { class: "muted", hidden: true });
    const look = async () => {
      if (!input.files[0]) throw Object.assign(new Error("Choose the file first."), { status: 400 });
      const f = new FormData(); f.append("file", input.files[0]);
      bar.textContent = "Reading the file. A large one takes a while."; bar.hidden = false;
      try { await choose(await SB.api("/api/import/look", f), again); } finally { bar.hidden = true; }
    };
    return [
      panel("From Trello", h("ol", { class: "steps" }, h("li", {}, h("h3", {}, "Export the board"), h("p", { class: "muted" }, "In Trello, open the board's menu (…), then Print, export and share, then Export as JSON. A Premium workspace can be exported whole, as a ZIP file with its attachments.")), h("li", {}, h("h3", {}, "Choose the file here"), form([h("div", { class: "field" }, input), bar], "Look what is in it", look)), h("li", {}, h("h3", {}, "Say who is who"), h("p", { class: "muted" }, "You see what is in the file, and choose the boards. Nothing is changed in Trello."))), h("p", { class: "muted small" }, "While a large export is brought over, saving can take some seconds longer for everyone. Do it when little is going on.")),
      panel("What comes along", h("p", {}, "Lists, cards, descriptions, labels, dates, checklists, comments with their writers and dates, completed and archived cards, and members you match to people here. Custom fields become lines in the description."), h("p", { class: "muted" }, "A JSON export has no attachments in it, only links to them, which work as long as you can sign in to Trello. Projects of the earlier Staff Board (.taskcraft.zip) can be brought over as well.")),
    ];
  };
  async function choose(a, again) {
    const everyone = await SB.api("/api/everyone"), boards = new Set(a.boards.map((b) => b.id)), who = {};
    a.people.forEach((p) => { if (p.here) who[p.id] = p.here; });
    const done = await SB.form("What is in the file", [
      a.boards.map((b) => SB.tickbox(b.name || "A board", true, (on) => { if (on) boards.add(b.id); else boards.delete(b.id); }, [SB.many(b.lists || 0, "list"), SB.many(b.cards || 0, "card"), SB.many(b.comments || 0, "comment"), SB.many(b.files || 0, "attachment")].join(", ") + (a.files ? ` (${a.files} files are in the ZIP)` : ""))),
      a.people.length > 0 && [h("h3", {}, "Who is who"), h("p", { class: "muted small" }, "Cards go to the people you choose. Comments keep the name of whoever wrote them."), a.people.map((p) => field(p.name, h("select", { onchange: (e) => { if (e.target.value) who[p.id] = +e.target.value; else delete who[p.id]; } }, h("option", { value: "" }, "Nobody here"), everyone.map((e) => h("option", { value: e.id, selected: e.id === p.here }, e.name)))))],
    ].filter(Boolean), "Bring them over", () => SB.api("/api/import/go", { ticket: a.ticket, boards: [...boards], people: who }), { keep: true });
    if (!done) return;
    SB.side(); again();
    SB.dialog("The boards are here", (close) => h("div", { class: "dlg-body" }, h("div", { class: "rows", onclick: (e) => { if (e.target.closest("a")) close(); } }, done.boards.map((b) => h("div", {}, h("a", { class: "grow", href: `/b/${b.board}` }, h("b", {}, b.name), h("small", {}, [SB.many(b.cards || 0, "card"), SB.many(b.comments || 0, "comment"), b.already_here > 0 && `${SB.many(b.already_here, "card")} left as they were (here already)`, b.files > 0 && SB.many(b.files, "file"), b.links > 0 && `${SB.many(b.links, "attachment")} only as a link`, b.without_a_list > 0 && `${SB.many(b.without_a_list, "card")} left out, because the file doesn't say in which list`].filter(Boolean).join(", ")))))), h("p", { class: "muted small" }, "Only you are on them until you add people, in the board's menu."), h("div", { class: "actions end" }, btn("Done", () => close(), "primary"))));
  }

  // ----- outside access ---------------------------------------------------------------------------------------------------
  const STATE = { off: ["", "Off"], starting: ["wait", "Starting…"], on: ["good", "Connected"], trouble: ["bad", "Not connected"] };
  DRAW.outside = async (again) => {
    const s = await SB.api("/api/settings"), o = s.outside, t = o.tunnel, [cls, words] = STATE[t.state] || STATE.off;
    const set = (body, said) => SB.try(async () => { await SB.api("/api/settings", body); await again(); if (said) saved(said); return true; });
    // (A tick that couldn't be saved goes back to what it was.)
    const tick = (body) => set(body).then((a) => a || again());
    const turn = (body, e) => SB.try(async () => { await SB.api("/api/settings/tunnel", body); await again(); setTimeout(() => again(true), 2500); setTimeout(() => again(true), 7000); }, e && e.currentTarget);
    const out = [panel("Phones and people outside the office", h("p", {}, "With a Cloudflare Tunnel, everyone reaches the boards from anywhere over a secure address of your own, also on phones with notifications. Nothing is opened on your router: this computer calls Cloudflare, not the other way round."), h("p", {}, "Tunnel: ", h("span", { class: `state ${cls}` }, words), t.trouble && t.state !== "on" && h("small", { class: "muted" }, ` ${t.trouble}`)),
      t.trial && h("p", { class: "alert good" }, "Trial address: ", h("a", { href: `https://${t.trial}`, target: "_blank", rel: "noopener" }, `https://${t.trial}`), ". It ends when the tunnel stops."), t.mode === "own" && o.on && o.host && h("p", { class: "alert good" }, "Your address: ", h("a", { href: `https://${o.host}`, target: "_blank", rel: "noopener" }, `https://${o.host}`)),
      t.mode !== "off" && btn("Stop the tunnel", (e) => turn({ mode: "off" }, e)))];
    if (s.outside && SB.S.demo) return [panel(null, h("p", {}, "The demonstration stays on this computer."))];
    out.push(panel("Set it up", h("ol", { class: "steps" },
      h("li", {}, h("h3", {}, "Install cloudflared on this computer"), t.program ? h("p", {}, h("span", { class: "state good" }, "It is here"), h("small", { class: "muted" }, ` ${t.program}`)) : [h("p", {}, "It is Cloudflare's own program, and free. Install it with Windows' package manager (in a Command Prompt), or download it from ", h("a", { href: "https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/downloads/", target: "_blank", rel: "noopener" }, "Cloudflare's page"), "."), SB.copyBox("winget install --id Cloudflare.cloudflared"), btn("Look again", again, "small")]),
      h("li", {}, h("h3", {}, "Try it, without an account"), h("p", { class: "muted" }, "Cloudflare lends an address with random words, good for a first look on your phone. It changes every time, so it isn't for daily work."), t.mode === "trial" ? h("p", {}, h("span", { class: `state ${cls}` }, words)) : btn("Start a trial", (e) => turn({ mode: "trial" }, e), "", null, { disabled: !t.program })),
      h("li", {}, h("h3", {}, "For good: a tunnel of your own"), h("p", {}, "You need a free Cloudflare account with your own domain in it. In Cloudflare's dashboard, open Networking, Tunnels, and create a tunnel. Under its routes, add a published application:"), h("dl", { class: "kv" }, h("dt", {}, "Address"), h("dd", {}, "one you choose, for example board.example.com"), h("dt", {}, "Service"), h("dd", {}, h("code", {}, o.service_url))),
        form([field("The tunnel's token", h("input", { name: "token", type: "password", autocomplete: "off", required: !o.has_token, placeholder: o.has_token ? "Kept. Paste another one to change it" : "" }), "Cloudflare shows a command to install a connector: paste all of it here. It is kept encrypted for this computer.")], t.mode === "own" ? "Save and start again" : "Start the tunnel", (f) => turn({ mode: "own", token: f.token }), o.has_token && btn("Forget the token", async () => { if (await SB.sure("Forget the token?", "The tunnel stops, and the address no longer works until you put a token in again.", "Forget it")) turn({ mode: "off", forget: true }); }, "plain"))),
      h("li", {}, h("h3", {}, "Say which address it is"), form(field("Your address", h("input", { name: "outside_host", value: o.host || "", placeholder: "board.example.com", autocapitalize: "none", spellcheck: "false" }), "Staff Board answers only to this name from outside."), "Save", (f) => set({ outside_host: f.outside_host }, "Saved")), SB.tickbox("Let people in at this address", o.on, (on) => tick({ outside_on: on }), null, { disabled: !o.host })))),
      panel("Who may come in from outside", (o.on || t.mode !== "off") && !o.needs_second_step && h("p", { class: "alert warn" }, "Someone who finds out a password can now sign in from anywhere. Turn on the second step for everyone, or let each person turn it on under Settings, Your account."), SB.tickbox("Only with a second step", o.needs_second_step, (on) => tick({ outside_needs_second_step: on }), "Everyone who signs in from outside then needs a code from their phone besides the password. Recommended: turn it on for your own account first."), SB.tickbox("AI assistants too", o.ai, (on) => tick({ outside_ai: on }), "Assistants on computers outside the office can connect with a person's key.")));
    return out;
  };
  DRAW.outside.every = 5000;

  // ----- the iPhone app -------------------------------------------------------------------------------------------------------
  DRAW.iphone = async (again) => {
    const s = await SB.api("/api/settings"), a = s.apple;
    return [
      panel("Without any account at Apple", h("p", {}, "iPhones and iPads get notifications with the page itself: open your outside address in Safari, choose Share, Add to Home Screen, and turn notifications on there. Nothing has to be set up here.")),
      panel("For the iPhone app", h("p", {}, "The app you build with xtool gets its notifications through Apple. For that, Apple wants a key from a paid developer account: in Certificates, Identifiers and Profiles, make a key with Apple Push Notifications service."),
        a && h("p", {}, h("span", { class: "state good" }, "The key is here")),
        form([field("The key file", h("input", { type: "file", accept: ".p8", name: "file" }), a ? "Choose a file only to change the key." : "It is called AuthKey_….p8. It is kept encrypted for this computer."), h("div", { class: "row" }, field("Key ID", h("input", { name: "key_id", required: true, maxlength: 10, value: a ? a.key_id : "", autocapitalize: "characters", spellcheck: "false" })), field("Team ID", h("input", { name: "team_id", required: true, maxlength: 10, value: a ? a.team_id : "", autocapitalize: "characters", spellcheck: "false" }))), field("Bundle ID of the app", h("input", { name: "bundle_id", required: true, value: a ? a.bundle_id : "", placeholder: "com.example.staffboard", autocapitalize: "none", spellcheck: "false" }), "The full name, as it stands under Identifiers in your developer account. xtool puts XTL- and some letters and digits in front of the one in xtool.yml."), SB.tickbox("The app was put on the phone with xtool or Xcode", a ? a.sandbox : true, null, "Turn this off for an app from TestFlight or the App Store.", { name: "sandbox" })], "Save", async (f) => { await SB.api("/api/settings/apple", { key: f.file && f.file.size ? await f.file.text() : "", key_id: f.key_id, team_id: f.team_id, bundle_id: f.bundle_id, sandbox: "sandbox" in f }); await again(); saved("Saved. Send a trial notification from the iPhone app."); }, a && btn("Remove the key", async () => { if (await SB.sure("Remove Apple's key?", "The iPhone app isn't told anything then.", "Remove")) { await SB.try(() => SB.api("/api/settings/apple", { remove: true })); again(); } }, "plain"))),
    ];
  };

  DRAW.computers = async () => {
    const s = await SB.api("/api/settings"), c = s.computers;
    if (!c.code) return panel(null, h("p", {}, "This copy is only for this computer."));
    return [
      panel("Another computer in the office", h("p", {}, "Install Staff Board there and choose that it uses the office's main copy. It asks for:"), h("dl", { class: "kv" }, h("dt", {}, "Address"), h("dd", {}, c.addresses.length ? c.addresses.map((a) => h("div", { class: "mono" }, a.replace(/:8773$/, ""))) : "This computer has no network address right now."), h("dt", {}, "Connection code"), h("dd", { class: "mono" }, c.code)), h("p", { class: "muted small" }, "The code proves that it is really this server. It isn't secret: signing in is still needed.")),
      s.phone && panel("An Android phone or tablet",
        s.phone.app ? [h("p", {}, h("b", {}, "1. Get the app. "), "Scan this with the camera, or open ", h("code", {}, s.phone.app_at), " there. Android asks once whether the browser may install apps.", s.phone.code && " The browser warns first, because it doesn't know this server's own certificate."), h("img", { class: "qr", alt: "QR code: get the app", src: "data:image/svg+xml;utf8," + encodeURIComponent(s.phone.app) }), h("p", {}, h("b", {}, "2. Connect it. "), "Scan this when the app is there.")] : h("p", {}, "With the app installed, scan this with the camera:"),
        h("img", { class: "qr", alt: "QR code: connect the app", src: "data:image/svg+xml;utf8," + encodeURIComponent(s.phone.connect) }),
        h("p", { class: "muted small" }, "Or type into the app: ", h("span", { class: "mono" }, s.phone.address), s.phone.code && [" and the code ", h("span", { class: "mono" }, s.phone.code)], ". ", s.phone.code ? "This works in the office's network. With outside access turned on, the codes here use that address, and the app works everywhere." : "It works everywhere, also outside the office.")),
      panel("An iPhone or iPad", h("p", {}, "Open the outside address in Safari, choose Share, then Add to Home Screen. Notifications work there too. How to build the iPhone app is in the user guide.")),
      panel("A browser", h("p", {}, "Any browser can open ", h("code", {}, `https://${(c.addresses[0] || "the address").replace(/:(\d+)$/, ":$1")}`), ". It warns once, because it doesn't know this server's own certificate. The window of Staff Board and the phone app check it by the code instead."), c.addresses.length > 0 && !s.service && h("p", { class: "muted small" }, "Windows may ask once whether Staff Board may be reached on private networks: allow it.")),
    ];
  };

  DRAW.backup = async (again) => {
    const b = (await SB.api("/api/settings")).backup;
    return [
      panel("Every night", b.trouble ? h("p", { class: "alert bad" }, "The last backup didn't work: ", b.trouble) : b.last ? h("p", {}, h("span", { class: "state good" }, "Last backup"), " ", SB.time(b.last)) : h("p", { class: "muted" }, "None yet. The first one is made tonight."), h("p", { class: "muted" }, "Everything on the boards, with all files. Two weeks are kept. Owners are notified when none has worked for a day and a half."), btn("Make one now", (e) => SB.try(async () => { await SB.api("/api/settings/backup", { now: true }); await again(); saved("The backup worked."); }, e.currentTarget))),
      panel("Where to", form(field("Folder", h("input", { name: "folder", value: b.folder || "", placeholder: b.usual }), "Best on another disk or computer, for example D:\\Backup or \\\\nas\\backup. Empty: beside the boards, which doesn't help when this computer breaks. Whoever can open the folder can read everything on the boards: choose one that only you can open."), "Save", async (f) => { await SB.api("/api/settings/backup", { folder: f.folder }); await again(); saved(); }), b.nights.length > 0 && h("details", {}, h("summary", { class: "small" }, SB.many(b.nights.length, "backup")), h("ul", { class: "small" }, b.nights.map((n) => h("li", {}, `${n.name}: ${SB.many(n.cards, "card")}, ${SB.many(n.files, "file")}`))))),
      panel("Bringing one back", h("p", {}, "Close Staff Board (or stop its service), then in a Command Prompt on this computer:"), SB.copyBox(`staff-board-cli restore "${b.folder || b.usual}" --replace`), h("p", { class: "muted small" }, "The boards that are here now are moved aside, not deleted.")),
    ];
  };

  // ----- the security record ----------------------------------------------------------------------------------
  const WHAT = { in: "person", wrong: "alert", outside: "globe", key: "robot", password: "edit", second: "phone", people: "people", owner: "star", board: "boards" };
  DRAW.security = async () => {
    const list = h("div", { class: "rows" }), more = btn("Show older", (e) => SB.try(next, e.currentTarget), "small"), only = h("select", { "aria-label": "Show", onchange: () => filter() }, [["", "Everything"], ["in", "Sign-ins"], ["wrong", "Wrong passwords and codes"], ["rest", "Changes"]].map(([v, w]) => h("option", { value: v }, w)));
    let last = null;
    const filter = () => { for (const r of list.children) r.hidden = !(!only.value || r.dataset.what === only.value || (only.value === "rest" && !["in", "wrong"].includes(r.dataset.what))); };
    const next = async () => {
      const all = await SB.api(`/api/settings/security${last ? `?before=${last}` : ""}`), rows = Array.isArray(all) ? all : all.rows;
      list.append(...rows.map((r) => h("div", { "data-what": r.what }, icon(WHAT[r.what] || "shield"), h("div", { class: "grow" }, h("b", {}, r.who || "Someone"), ` ${r.words}`, h("small", {}, r.place, r.place && ", ", SB.time(r.at))))));
      if (rows.length) last = rows[rows.length - 1].id;
      more.hidden = rows.length < 100;
      filter();
    };
    await next();
    return [h("p", { class: "muted" }, "Who signed in and from where, wrong passwords, and changes to who may do what. Passwords, codes and keys are never in it. Lines go after some thousands of newer ones."), list.children.length ? [h("div", { class: "field short" }, only), list, more] : h("div", { class: "empty" }, icon("shield"), h("h2", {}, "Nothing yet"), h("p", {}, "The next sign-in is written down here."))];
  };

  // ----- one's dates in another calendar -----------------------------------------------------------------------
  DRAW.calendar = async (again) => {
    const a = await SB.api("/api/me/calendar");
    const make = async (at) => {
      if (a.feed && !(await SB.sure("Make a new address?", "The one you have stops working. Put the new one into your calendar app.", "Make a new one", false))) return;
      const n = await SB.try(() => SB.api("/api/me/calendar", {}), at);
      if (!n) return;
      await again();
      SB.dialog("The address of your calendar", (close) => h("div", { class: "dlg-body" }, h("p", {}, "It is shown only once. Whoever has it can read the titles and dates of your cards, and nothing else."), SB.copyBox(n.address), h("ul", { class: "small" }, h("li", {}, "Google Calendar, on a computer: Other calendars, plus sign, From URL."), h("li", {}, "Outlook: Add calendar, Subscribe from web."), h("li", {}, "iPhone: Settings, Calendar, Accounts, Add Account, Other, Add Subscribed Calendar.")), h("div", { class: "actions end" }, btn("Done", () => close(), "primary"))), { keep: true });
    };
    return [
      panel("Your dates in another calendar", h("p", {}, "The dates of your cards can also be seen in Google Calendar, Outlook or the calendar of your phone. It only shows them: change a date here. Calendars look for news every few hours."),
        !a.outside && h("p", { class: "alert warn" }, SB.S.demo ? "Only programs on this computer can read it: this is the demonstration." : "Outside access is off, so only programs that can reach this server can read it. Google, Outlook.com and a phone outside the office can't."),
        a.feed && h("p", {}, h("span", { class: "state good" }, "On"), h("small", { class: "muted" }, " Made ", SB.time(a.feed.created), a.feed.seen ? [", last read ", SB.time(a.feed.seen)] : ", not read yet")),
        h("div", { class: "actions" }, btn(a.feed ? "Make a new address" : "Make an address", (e) => make(e.currentTarget), a.feed ? "" : "primary", "calendar"), a.feed && btn("Turn it off", async () => { if (await SB.sure("Turn it off?", "The address stops working, and the dates disappear from the calendars that use it.", "Turn it off")) { await SB.try(() => SB.api("/api/me/calendar", { remove: true })); again(); } }))),
    ];
  };

  DRAW.problems = async (again) => {
    const all = await SB.api("/api/settings/problems"), KIND = { crash: "A part stopped", stopped: "It wasn't closed properly", error: "Something went wrong", warning: "Worth a look", page: "In a page" };
    return [all.length ? [h("div", { class: "actions field" }, btn("Copy all", (e) => SB.copy(all.map((p) => `${p.at} ${p.kind} ${p.place} ${p.reference || ""}\n${p.text}`).join("\n\n"), e.currentTarget), "", "copy"), btn("Clear the list", async () => { if (await SB.sure("Clear the list?", "It is only a record of what went wrong. Nothing on the boards changes.", "Clear")) { await SB.try(() => SB.api("/api/settings/problems", {})); again(); } })), h("div", { class: "rows" }, all.map((p) => h("div", {}, icon(p.kind === "warning" ? "info" : "alert"), h("div", { class: "grow" }, h("b", {}, KIND[p.kind] || p.kind, p.reference && ` (${p.reference})`), h("small", {}, p.text), h("small", {}, p.place, " ", SB.time(p.at))))))] : h("div", { class: "empty" }, icon("check"), h("h2", {}, "Nothing went wrong"), h("p", {}, "Errors of the program are kept here, for whoever looks after it."))];
  };

  const newer = (S) => { if (!phone || !phone.version || !S.phone_app) return false; const n = (v) => v.split(".").reduce((a, x) => a * 1000 + (+x || 0), 0); return n(S.version) > n(phone.version()); };
  DRAW.about = async () => {
    const S = SB.S, s = S.me.owner && S.office ? await SB.api("/api/settings") : null, w = win && await win.ask("where");
    return [
      panel("Staff Board", h("dl", { class: "kv" }, h("dt", {}, "Version"), h("dd", {}, S.version), h("dt", {}, "Team"), h("dd", {}, S.team), s && [h("dt", {}, "Runs on"), h("dd", {}, `${s.computer}${s.service ? ", as a Windows service" : ""}`), h("dt", {}, "Boards are kept in"), h("dd", { class: "mono" }, s.data_dir)], w && [h("dt", {}, "This window is on"), h("dd", {}, w.onto === "main" ? `the main copy at ${w.address}` : "this computer")]),
        h("div", { class: "actions" }, h("a", { class: "btn", href: "/help", target: "_blank" }, "User guide"), matchMedia("(hover: hover)").matches && btn("Keyboard shortcuts", SB.keys, "", "keyboard"), w && w.onto === "main" && btn("Use another main copy", () => win.ask("choose")))),
      (phone || iosApp()) && panel("This app", h("p", {}, "Connected to ", h("span", { class: "mono" }, location.host), phone && phone.version && `. Version ${phone.version()}`, "."), newer(S) && h("p", { class: "alert good" }, `Version ${S.version} of this app is here. `, h("a", { href: "/app/android" }, "Get it"), ", then open the file: your settings stay."), btn("Connect to another address", () => (phone ? phone.connect() : window.webkit.messageHandlers.staffBoard.postMessage({ cmd: "connect" })))),
      s && panel("Name of the team", form(field("Shown under the logo and when signing in", h("input", { name: "team", value: s.team || "", required: true, maxlength: 80 })), "Save", async (f) => { await SB.api("/api/settings", { team: f.team }); S.team = f.team; saved(); })),
    ];
  };
})();
