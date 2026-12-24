// The frame around every page, signing in, my work, the calendar, notifications and searching.
"use strict";
(function () {
  const { h, icon, btn, iconBtn } = SB;
  const app = document.getElementById("app");

  // ----- the frame ---------------------------------------------------------------------------------
  const NAV = [["home", "/", "boards", "Boards"], ["mine", "/mine", "mine", "My work"], ["calendar", "/calendar", "calendar", "Calendar"], ["news", "/news", "bell", "Notifications"], ["settings", "/settings", "settings", "Settings"]];
  const link = ([name, href, ic, label], short) => h("a", { href, "data-nav": name }, icon(ic), h("span", {}, short || label), name === "news" && h("b", { class: "badge", "data-unread": "", hidden: true }));
  function frame() {
    const S = SB.S;
    const logo = h("a", { class: "brand", href: "/" }, h("img", { src: "/static/logo.svg", alt: "", width: 36, height: 36 }), h("div", {}, h("b", {}, "Staff Board"), h("small", {}, S.team)));
    app.replaceChildren(h("div", { class: "shell" },
      h("aside", { class: "side" }, logo, h("nav", { class: "nav", "aria-label": "Pages" }, h("button", { type: "button", onclick: SB.find }, icon("search"), h("span", {}, "Search"), h("kbd", {}, "/")), NAV.slice(0, 4).map((n) => link(n, n[0] === "news" && innerWidth <= 1000 ? "News" : null))), h("h2", {}, "Boards"), h("nav", { class: "nav boards", "aria-label": "Boards" }), h("div", { class: "fill" }), h("nav", { class: "nav", "aria-label": "Settings" }, link(NAV[4]))),
      h("main", { class: "main" }, S.demo && h("div", { class: "ribbon" }, "The demonstration: everything in it is made up. ", window.StaffBoardWindow && h("button", { type: "button", onclick: async () => { if (await SB.sure("Remove the demonstration?", "This window closes, and the made-up boards are deleted. Real boards aren't touched.", "Remove")) window.StaffBoardWindow.ask("remove-demo"); } }, "Remove it")), h("div", { class: "ribbon bad off", hidden: true, role: "status" }, "The connection is gone. Trying again…"), h("div", { class: "here main" })),
      h("nav", { class: "bottom", "aria-label": "Pages" }, link(NAV[0]), link(NAV[1]), h("button", { type: "button", onclick: SB.find }, icon("search"), "Search"), link(NAV[3], "News"), link(NAV[4]))));
    drawSide(S.boards || []);
    SB.unread(S.unread || 0);
  }
  function drawSide(boards) {
    const box = document.querySelector(".side .boards");
    if (box) box.replaceChildren(...boards.map((b) => h("a", { href: `/b/${b.id}`, class: `/b/${b.id}` === location.pathname ? "on" : "" }, h("span", { class: `dot c-${b.colour}` }), h("span", {}, b.name), b.overdue > 0 && h("small", { class: "muted", title: `${b.overdue} overdue` }, b.overdue))));
  }
  let sideSoon = 0;
  SB.side = () => { clearTimeout(sideSoon); sideSoon = setTimeout(async () => { if (!SB.S.me) return; try { SB.S.boards = await SB.api("/api/boards"); drawSide(SB.S.boards); } catch (_) { /* the ribbon says it */ } }, 400); };

  // ----- starting, signing in --------------------------------------------------------------------------
  let booting = null;
  SB.boot = () => (booting = booting || start().finally(() => { booting = null; }));
  async function start() {
    SB.hush();
    document.querySelectorAll("dialog").forEach((d) => d.remove());
    SB.card = null;
    let s;
    try { s = await SB.api("/api/start", undefined, { door: true }); } catch (e) {
      app.replaceChildren(h("main", { class: "door" }, doorLogo(), h("div", { class: "panel" }, h("h1", {}, "The server doesn't answer"), h("p", {}, e.message), btn("Try again", () => location.reload(), "primary"))));
      setTimeout(SB.boot, 6000);
      return;
    }
    SB.S = s;
    if (s.setup) return setup(s);
    if (!s.me) return login(s);
    if (s.me.must_change) return firstPassword();
    SB.theme((s.me.prefs && s.me.prefs.theme) || "auto");
    frame();
    const n = new URLSearchParams(location.search).get("n");
    if (n) { SB.read(+n); history.replaceState(history.state, "", location.pathname); }
    await SB.route();
    SB.listen();
    if (SB.phoneReady) SB.phoneReady();
  }
  SB.theme = (t) => {
    try { localStorage.setItem("staff-board-theme", t); } catch (_) { /* storage blocked */ }
    const root = document.documentElement;
    if (t === "light" || t === "dark") root.setAttribute("data-theme", t); else root.removeAttribute("data-theme");
    const dark = t === "dark" || (t !== "light" && matchMedia("(prefers-color-scheme: dark)").matches), bar = document.querySelector("meta[name=theme-color]");
    if (bar) bar.setAttribute("content", dark ? "#121110" : "#f6f5f2");
    if (window.StaffBoardPhone && window.StaffBoardPhone.dark) window.StaffBoardPhone.dark(dark);
    try { window.webkit.messageHandlers.staffBoard.postMessage({ cmd: "dark", on: dark, auto: t !== "light" && t !== "dark" }); } catch (_) { /* not in the iPhone's app */ }
  };
  // (Like the device: also when it changes in the evening, while the page is open.)
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => { const p = SB.S.me && SB.S.me.prefs; SB.theme((p && p.theme) || "auto"); });
  const doorLogo = () => h("div", { class: "door-logo" }, h("img", { src: "/static/logo.svg", alt: "", width: 46, height: 46 }), h("b", {}, "Staff Board"));
  const secret = (name, label, attrs, more) => SB.field(label, h("input", Object.assign({ name, type: "password", required: true, maxlength: 200 }, attrs)), more);
  function door(title, intro, fields, label, act, after) {
    const bad = h("p", { class: "alert bad", role: "alert", hidden: true }), go = h("button", { class: "btn primary" }, label);
    const form = h("form", { onsubmit: async (e) => {
      e.preventDefault(); go.disabled = true; bad.hidden = true;
      try { await act(Object.fromEntries(new FormData(form))); } catch (x) { bad.textContent = x.message; bad.hidden = false; const p = form.querySelector("input[type=password], input[name=code]"); if (p) { p.value = ""; p.focus(); } }
      go.disabled = false;
    } }, bad, fields, go);
    app.replaceChildren(h("main", { class: "door" }, doorLogo(), h("div", { class: "panel" }, h("h1", {}, title), intro && h("p", { class: "muted" }, intro), form), after));
    document.title = `${title} - Staff Board`;
    const first = form.querySelector("[autofocus]") || form.querySelector("input");
    if (first && matchMedia("(hover: hover)").matches) first.focus();
  }
  const door_ = { door: true };
  function login(s) {
    const enter = async (f) => { const a = await SB.api("/api/login", f, door_); if (a.code) return code(a.ticket, s); await SB.boot(); };
    if (s.demo) {
      app.replaceChildren(h("main", { class: "door" }, doorLogo(), h("div", { class: "panel" }, h("h1", {}, "The demonstration"), h("p", { class: "muted" }, "Everyone here is made up. Choose who you want to be; sign out to be someone else."), h("div", { class: "who-list" }, s.demo_people.map((p, i) => h("button", { type: "button", onclick: (e) => SB.try(() => enter({ username: p.username, password: s.demo_password }), e.currentTarget) }, SB.avatar({ id: i + 1, name: p.name }, "big"), h("span", {}, h("b", {}, p.name), h("small", {}, p.what))))))));
      return;
    }
    door("Sign in", s.team || null, [SB.field("Username", h("input", { name: "username", required: true, autocomplete: "username", autocapitalize: "none", spellcheck: "false", autofocus: true })), secret("password", "Password", { autocomplete: "current-password" })], "Sign in", enter,
      h("details", {}, h("summary", { class: "muted small" }, "I forgot my password"), h("p", { class: "muted small" }, "An owner of Staff Board can give you a new one, under Settings, People. An owner who forgot their own can make one on the computer Staff Board runs on: staff-board-cli reset-password, then the username.")));
  }
  function code(ticket, s) {
    door("Your code", "Type the six digits your authenticator app shows, or one of your recovery codes.", SB.field("Code", h("input", { name: "code", required: true, autocomplete: "one-time-code", inputmode: "text", autocapitalize: "characters", spellcheck: "false", autofocus: true })), "Continue", async (f) => { try { await SB.api("/api/login/code", { ticket, code: f.code }, door_); } catch (e) { if (e.status === 410) { login(s); SB.toast(e.message, "", "bad"); return; } throw e; } await SB.boot(); }, h("p", {}, btn("Back", () => login(s), "plain")));
  }
  const NEW = "At least 10 characters. A few unrelated words are easy to remember.";
  function firstPassword() {
    door("Choose your own password", "You signed in with a first password someone gave you. From now on, only you know it.", [secret("old", "The first password", { autocomplete: "current-password" }), secret("new", "Your new password", { autocomplete: "new-password", minlength: 10 }, NEW), secret("twice", "The same again", { autocomplete: "new-password" })], "Save it", async (f) => { if (f.new !== f.twice) throw new Error("The two new passwords aren't the same."); await SB.api("/api/me/password", { old: f.old, new: f.new }, door_); await SB.boot(); });
  }
  function setup(s) {
    if (!s.here) { app.replaceChildren(h("main", { class: "door" }, doorLogo(), h("div", { class: "panel" }, h("h1", {}, "Not set up yet"), h("p", {}, "Open Staff Board on the computer it runs on, and set it up there first.")))); return; }
    door("Set up Staff Board", "You become its first owner. You can add everyone else afterwards.", [SB.field("Name of your team or company", h("input", { name: "team", required: true, maxlength: 80, autofocus: true })), SB.field("Your name", h("input", { name: "name", required: true, maxlength: 80, autocomplete: "name" })), SB.field("Username", h("input", { name: "username", required: true, maxlength: 40, autocapitalize: "none", spellcheck: "false", autocomplete: "username" }), "To sign in, and to be mentioned as @username."), secret("password", "Password", { autocomplete: "new-password", minlength: 10 }, NEW), secret("twice", "The same again", { autocomplete: "new-password" })], "Start",
      async (f) => { if (f.password !== f.twice) throw new Error("The two passwords aren't the same."); await SB.api("/api/setup", f, door_); history.replaceState({}, "", "/"); await SB.boot(); });
  }

  // ----- cards in rows ------------------------------------------------------------------------------------
  const row = (k, done) => h("div", { class: `link ${k.done ? "gone" : ""}` }, done && h("button", { type: "button", class: `done-btn ${k.done ? "on" : ""}`, "aria-label": k.done ? `Open ${k.title} again` : `Complete ${k.title}`, onclick: () => done(k) }, icon("check")), h("a", { class: "grow", href: `/b/${k.board}/c/${k.id}` }, h("b", {}, k.title), h("small", {}, h("span", { class: `dot c-${k.colour}` }), ` ${k.board_name} · ${k.list_name}${k.archived ? " · archived" : ""}`)), SB.dueChip(k.due, k.done));

  SB.pages.mine = async () => {
    const page = h("div", { class: "page narrow" }), el = h("div", { class: "scroll" }, page);
    const draw = async () => {
      const m = await SB.api("/api/mine"), today = SB.ymd(new Date()), week = SB.ymd(new Date(Date.now() + 7 * 864e5));
      const groups = [["Overdue", (k) => SB.dueState(k.due) === "over", "late"], ["Today", (k) => k.due && k.due.slice(0, 10) === today], ["The next 7 days", (k) => k.due && k.due.slice(0, 10) <= week], ["Later", (k) => k.due], ["No date", () => true]];
      const left = [...m.open], out = [];
      for (const [name, fits, cls] of groups) {
        const some = left.filter(fits);
        some.forEach((k) => left.splice(left.indexOf(k), 1));
        if (some.length) out.push(h("div", { class: `group ${cls || ""}` }, h("h2", {}, name), h("span", { class: "muted" }, some.length)), h("div", { class: "rows" }, some.map((k) => row(k, done))));
      }
      if (!m.open.length) out.push(h("div", { class: "empty" }, icon("check"), h("h2", {}, "Nothing is waiting for you"), h("p", {}, "Cards that are given to you are listed here, those due first.")));
      if (m.done.length) out.push(h("details", {}, h("summary", { class: "group" }, "Completed lately"), h("div", { class: "rows" }, m.done.map((k) => row(k, done)))));
      const open = page.querySelector("details") && page.querySelector("details").open;
      page.replaceChildren(h("div", { class: "head" }, h("h1", {}, "My work"), h("a", { class: "btn", href: "/calendar" }, icon("calendar", "s"), "Calendar")), ...out);
      if (open && page.querySelector("details")) page.querySelector("details").open = true;
    };
    const done = (k) => SB.try(async () => { await SB.api(`/api/cards/${k.id}`, { done: !k.done }); if (!k.done) SB.toast("Completed", k.title, "good", { label: "Undo", act: () => SB.try(() => SB.api(`/api/cards/${k.id}`, { done: false })) }); await draw(); });
    await draw();
    return { el, title: "My work", refresh: () => draw().catch(() => {}), tick: () => { draw().catch(() => {}); }, top: () => el.scrollTo({ top: 0, behavior: "smooth" }) };
  };

  // ----- the calendar -----------------------------------------------------------------------------------------
  let month = null, mine = true, picked = null;
  SB.pages.calendar = async () => {
    const page = h("div", { class: "page" }), el = h("div", { class: "scroll" }, page), phone = () => innerWidth <= 640;
    if (!month) { month = new Date(); month.setDate(1); }
    picked = picked || SB.ymd(new Date());
    const draw = async () => {
      const first = new Date(month), from = new Date(first); from.setDate(1 - ((first.getDay() + 6) % 7));
      const weeks = Math.ceil((((first.getDay() + 6) % 7) + new Date(first.getFullYear(), first.getMonth() + 1, 0).getDate()) / 7), days = Array.from({ length: weeks * 7 }, (_, i) => { const d = new Date(from); d.setDate(from.getDate() + i); return d; }), end = new Date(from); end.setDate(from.getDate() + weeks * 7);
      const all = await SB.api(`/api/calendar?from=${SB.ymd(from)}&to=${SB.ymd(end)}${mine ? "&mine=1" : ""}`), by = new Map();
      all.sort((a, b) => a.due.localeCompare(b.due)).forEach((k) => { const d = k.due.slice(0, 10); if (!by.has(d)) by.set(d, []); by.get(d).push(k); });
      const now = new Date(), turn = (n) => { month = new Date(month.getFullYear(), month.getMonth() + n, 1); picked = SB.ymd(month.getFullYear() === now.getFullYear() && month.getMonth() === now.getMonth() ? now : month); SB.try(draw); }, seg = (label, v) => h("button", { type: "button", class: mine === v ? "on" : "", "aria-pressed": String(mine === v), onclick: () => { mine = v; SB.try(draw); } }, label);
      const ev = (k) => h("a", { class: `ev c-${k.colour} ${k.done ? "is-done" : ""}`, href: `/b/${k.board}/c/${k.id}`, title: `${k.title} (${k.board_name})` }, k.due.length > 10 && `${k.due.slice(11, 16)} `, k.title);
      const cell = (d) => {
        const key = SB.ymd(d), ks = by.get(key) || [], room = ks.length > 4 ? 3 : 4;
        return h("div", { class: `day ${d.getMonth() !== month.getMonth() ? "off" : ""} ${key === SB.ymd(new Date()) ? "today" : ""} ${phone() && key === picked ? "pick" : ""}`, onclick: () => { if (phone()) { picked = key; SB.try(draw); } } }, h("span", { class: "num" }, d.getDate()), ks.slice(0, room).map(ev), ks.length > room && h("button", { type: "button", class: "more", onclick: (e) => { e.stopPropagation(); SB.dialog(d.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" }), (close) => h("div", { class: "dlg-body" }, h("div", { class: "rows", onclick: (x) => { if (x.target.closest("a")) close(); } }, ks.map((k) => row(k))))); } }, `${ks.length - room} more`), h("div", { class: "dots" }, ks.slice(0, 5).map((k) => h("span", { class: `dot c-${k.colour}` }))));
      };
      SB.redraw(page, [
        h("div", { class: "head cal" }, h("h1", {}, month.toLocaleDateString(undefined, { month: "long", year: "numeric" })), h("div", { class: "seg" }, seg("My cards", true), seg("Everyone's", false)), h("div", { class: "months" }, iconBtn("left", "The month before", () => turn(-1)), btn("Today", () => { month = new Date(); month.setDate(1); picked = SB.ymd(new Date()); SB.try(draw); }, "small"), iconBtn("right", "The next month", () => turn(1)))),
        h("div", { class: "month" }, days.slice(0, 7).map((d) => h("div", { class: "dow" }, d.toLocaleDateString(undefined, { weekday: phone() ? "narrow" : "short" }))), days.map(cell)),
        phone() && h("div", { class: "of-day" }, h("div", { class: "group" }, h("h2", {}, SB.dayWords(picked))), (by.get(picked) || []).length ? h("div", { class: "rows" }, by.get(picked).map((k) => row(k))) : h("p", { class: "muted" }, "Nothing is due that day.")),
        h("p", { class: "muted small" }, h("a", { href: "/settings/calendar" }, "See these dates in another calendar"), ", for example on your phone or in Outlook."),
      ]);
    };
    await draw();
    return { el, title: "Calendar", refresh: () => draw().catch(() => {}), tick: (next) => { if (next) draw().catch(() => {}); } };
  };

  // ----- notifications -------------------------------------------------------------------------------------------
  const KIND = { assigned: "person", mention: "comment", comment: "comment", moved: "right", due: "clock", digest: "mine", nudge: "bell", board: "boards", test: "check", security: "shield", backup: "save" };
  SB.pages.news = async () => {
    const page = h("div", { class: "page narrow" }), el = h("div", { class: "scroll" }, page);
    let extra = [];
    const item = (n) => h("a", { class: `notice ${n.read ? "" : "new"}`, href: n.link, "data-n": n.read ? null : n.id }, h("span", { class: "kind" }, icon(KIND[n.kind] || "bell")), h("div", { class: "grow" }, h("b", {}, n.title), h("small", {}, n.body)), SB.time(n.created));
    const draw = async () => {
      const a = await SB.api("/api/notices"), all = [...a.notices, ...extra.filter((x) => !a.notices.some((n) => n.id === x.id))];
      SB.unread(a.unread);
      const older = btn("Show older", (e) => SB.try(async () => { const m = await SB.api(`/api/notices?before=${all[all.length - 1].id}`); extra = [...extra, ...m.notices]; if (m.notices.length) await draw(); else older.hidden = true; }, e.currentTarget), "small");
      page.replaceChildren(...[
        h("div", { class: "head" }, h("h1", {}, "Notifications"), a.unread > 0 && btn("Mark all as read", (e) => SB.try(async () => { await SB.api("/api/notices/read", { up_to: a.notices[0].id }); await draw(); }, e.currentTarget)), h("a", { class: "btn", href: "/settings/notifications" }, icon("settings", "s"), "Choose")),
        SB.hintForPhone && SB.hintForPhone(),
        all.length ? h("div", { class: "rows" }, all.map(item)) : h("div", { class: "empty" }, icon("bell"), h("h2", {}, "Nothing yet"), h("p", {}, "When someone gives you a card, mentions you, or a date comes near, it is told here and on your devices.")),
        a.notices.length >= 40 && older,
      ].filter(Boolean));
    };
    await draw();
    return { el, title: "Notifications", refresh: (which) => { if (which === null) draw().catch(() => {}); }, top: () => el.scrollTo({ top: 0, behavior: "smooth" }) };
  };

  // ----- searching --------------------------------------------------------------------------------------------------
  SB.find = () => SB.dialog("Search", (close) => {
    const input = h("input", { type: "search", placeholder: "Search cards and boards", "aria-label": "Search", autofocus: true, enterkeyhint: "search" }), out = h("div", { class: "rows" }), archived = h("input", { type: "checkbox", onchange: () => ask() });
    let n = 0, wait, sel = -1, asked = null;
    const pick = (i) => { const all = [...out.querySelectorAll("a")]; if (!all.length) return; sel = (i + all.length) % all.length; all.forEach((a, x) => a.closest(".link").classList.toggle("sel", x === sel)); all[sel].scrollIntoView({ block: "nearest" }); };
    const ask = async () => {
      const words = input.value.trim(), mineN = ++n;
      clearTimeout(wait);
      const boards = (SB.S.boards || []).filter((b) => !words || b.name.toLowerCase().includes(words.toLowerCase())).slice(0, words ? 4 : 8);
      let cards = [];
      if (words) try { cards = await SB.api(`/api/find?words=${encodeURIComponent(words)}${archived.checked ? "&archived=1" : ""}`); } catch (e) { if (mineN === n) out.replaceChildren(h("div", {}, e.message)); return; }
      if (mineN !== n) return;
      out.replaceChildren(...boards.map((b) => h("div", { class: "link" }, h("span", { class: `dot c-${b.colour}` }), h("a", { class: "grow", href: `/b/${b.id}` }, h("b", {}, b.name), h("small", {}, "Board")))), ...cards.map((k) => row(k)));
      if (!boards.length && !cards.length) out.replaceChildren(h("div", { class: "empty" }, h("div", { class: "grow" }, "Nothing was found.")));
      sel = -1; asked = words;
      if (words) pick(0);
    };
    input.addEventListener("input", () => { clearTimeout(wait); wait = setTimeout(ask, 140); });
    input.addEventListener("keydown", async (e) => { if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); pick(sel + (e.key === "ArrowDown" ? 1 : -1)); } if (e.key === "Enter") { e.preventDefault(); if (input.value.trim() !== asked) await ask(); const a = out.querySelectorAll("a")[Math.max(0, sel)]; if (a) a.click(); } });
    out.addEventListener("click", (e) => { if (e.target.closest("a")) close(); }, true);
    ask();
    return [h("div", { class: "top" }, icon("search"), input, h("label", { class: "check nowrap small muted" }, archived, "Archived too"), iconBtn("close", "Close", () => close())), out];
  }, { bare: true, cls: "find" });
  const KEYS = [["/", "Search"], ["n", "New card, in the list you are in"], ["f", "Filter the board"], ["Arrows", "From card to card"], ["Enter", "Open the card"], ["c", "Complete the card, or open it again"], ["m", "Move the card"], ["Ctrl + Enter", "Send a comment, save a description"], ["Esc", "Close what is open"], ["?", "This list"]];
  SB.keys = () => SB.dialog("Keyboard shortcuts", () => h("div", { class: "dlg-body" }, h("dl", { class: "kv keys" }, KEYS.map(([k, words]) => [h("dt", {}, h("kbd", {}, k)), h("dd", {}, words)])), h("p", { class: "muted small" }, "With c and m, the card you went to with the arrows is meant.")));
  document.addEventListener("keydown", (e) => {
    if (e.target.closest && e.target.closest("input, textarea, select, dialog") && !(e.key === "k" && (e.ctrlKey || e.metaKey))) return;
    if (!SB.S.me || document.querySelector("dialog.find")) return;
    if (e.key === "/" || (e.key === "k" && (e.ctrlKey || e.metaKey))) { e.preventDefault(); SB.find(); return; }
    if (e.ctrlKey || e.metaKey || e.altKey || e.repeat || document.querySelector("dialog[open], .pop")) return;
    if (e.key === "?") { e.preventDefault(); SB.keys(); }
    else if (SB.view() && SB.view().key && SB.view().key(e)) e.preventDefault();
  });
  addEventListener("DOMContentLoaded", SB.boot);
})();
