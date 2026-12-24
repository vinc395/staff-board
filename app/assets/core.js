// What every page of Staff Board shares: drawing, asking the server, small windows, news as it
// happens, and which page an address means. No library, nothing from outside.
"use strict";
const SB = (window.SB = { pages: {}, S: {} });
(function () {
  // ----- drawing ---------------------------------------------------------------------------------
  // (Text is only ever put in as text: what people type can never become part of the page's code.)
  const h = SB.h = (tag, attrs, ...kids) => {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs || {})) {
      if (v == null || v === false) continue;
      if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
      else if (k === "value") e.value = v;
      else if (k === "checked" || k === "disabled" || k === "hidden") e[k] = !!v;
      else e.setAttribute(k, v === true ? "" : v);
    }
    e.append(...kids.flat(3).filter((x) => x != null && x !== false));
    return e;
  };
  const ICONS = {
    boards: "M4 4h6v16H4zM14 4h6v10h-6z", mine: "M9 6h11M9 12h11M9 18h11M4 6l1 1 1.6-2M4 12l1 1 1.6-2M4 18l1 1 1.6-2", calendar: "M4 6h16v14H4zM4 10h16M8 3v4M16 3v4", bell: "M6 16V11a6 6 0 1 1 12 0v5l1.5 2h-15zM10 21h4",
    settings: "M4 7h9M17 7h3M4 17h3M11 17h9M15 7m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0M9 17m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0", search: "M11 11m-6.5 0a6.5 6.5 0 1 0 13 0a6.5 6.5 0 1 0-13 0M16 16l4.5 4.5", plus: "M12 5v14M5 12h14", close: "M6 6l12 12M18 6L6 18", more: "M5 12h.01M12 12h.01M19 12h.01",
    check: "M5 12.5l4.5 4.5L19 7.5", star: "M12 3.6l2.6 5.3 5.8.8-4.2 4.1 1 5.8-5.2-2.7-5.2 2.7 1-5.8-4.2-4.1 5.8-.8z", clock: "M12 12m-8.5 0a8.5 8.5 0 1 0 17 0a8.5 8.5 0 1 0-17 0M12 7.5V12l3 2", text: "M5 6h14M5 11h14M5 16h9", comment: "M4 5h16v11H11l-4.5 4v-4H4z", clip: "M19 11.5l-7.6 7.6a4.6 4.6 0 0 1-6.5-6.5L12.6 5a3 3 0 0 1 4.3 4.3l-7.4 7.3a1.4 1.4 0 0 1-2-2L14 8.200", list: "M4 5h16v14H4zM8 10l1.200 1.200L11.500 9M14 10h3M8 15h9",
    eye: "M2.500 12S6 5.500 12 5.500 21.500 12 21.500 12 18 18.500 12 18.500 2.500 12 2.500 12zM12 12m-2.800 0a2.800 2.800 0 1 0 5.600 0a2.800 2.800 0 1 0-5.600 0", archive: "M4 5h16v4H4zM5.500 9v10h13V9M10 13h4", filter: "M4 6h16M7 12h10M10 18h4", people: "M9 8m-3.500 0a3.500 3.500 0 1 0 7 0a3.500 3.500 0 1 0-7 0M2.500 20c0-4 3-6 6.500-6s6.500 2 6.500 6M16 5a3.500 3.500 0 0 1 0 6.500M18 14.500c2.300.700 3.500 2.700 3.500 5.500", person: "M12 8m-4 0a4 4 0 1 0 8 0a4 4 0 1 0-8 0M4.500 20.500c0-4.500 3.500-6.500 7.500-6.500s7.500 2 7.500 6.500",
    label: "M4 5h9l7 7-7.500 7.500L4 11zM8.500 9h.01", left: "M15 5l-7 7 7 7", right: "M9 5l7 7-7 7", up: "M5 15l7-7 7 7", down: "M5 9l7 7 7-7", keyboard: "M3 6h18v12H3zM7 10h.01M11 10h.01M15 10h.01M7 14h10", edit: "M5 19l1-4L16.500 4.500l3 3L9 18z", link: "M10 14a4 4 0 0 0 6 .400l3-3a4 4 0 0 0-5.700-5.700L12 7M14 10a4 4 0 0 0-6-.400l-3 3a4 4 0 0 0 5.700 5.700L12 17", alert: "M12 4l9 16H3zM12 10v4M12 17h.01", logout: "M14 4H5v16h9M10 12h11M18 8.500L21.500 12 18 15.500",
    phone: "M7 3h10v18H7zM11 18h2", computer: "M3 5h18v11H3zM9 20h6M12 16v4", robot: "M5 9h14v10H5zM12 5v4M9 13h.01M15 13h.01M10 16h4M12 4h.01", globe: "M12 12m-8.500 0a8.500 8.500 0 1 0 17 0a8.500 8.500 0 1 0-17 0M3.500 12h17M12 3.500c3 3 3 14 0 17M12 3.500c-3 3-3 14 0 17", import: "M12 4v11M7.500 10.500L12 15l4.500-4.500M4 19h16", save: "M4 7c0-4 16-4 16 0v10c0 4-16 4-16 0zM4 7c0 4 16 4 16 0M4 12c0 4 16 4 16 0", info: "M12 12m-8.500 0a8.500 8.500 0 1 0 17 0a8.500 8.500 0 1 0-17 0M12 11v5M12 8h.01", send: "M4 12l16-7-6 15-3-6.500z", repeat: "M5 11V9.500A3.500 3.500 0 0 1 8.500 6H19M16 3l3 3-3 3M19 13v1.500a3.500 3.500 0 0 1-3.500 3.500H5M8 21l-3-3 3-3", shield: "M12 3.500l7.500 3v5.500c0 4.500-3.200 7.400-7.500 8.500-4.300-1.100-7.500-4-7.500-8.500V6.500zM8.800 12l2.200 2.200 4.200-4.400", copy: "M8 8h12v12H8zM4 16V4h12",
  };
  SB.icon = (name, cls) => {
    const NS = "http://www.w3.org/2000/svg", s = document.createElementNS(NS, "svg"), p = document.createElementNS(NS, "path");
    s.setAttribute("viewBox", "0 0 24 24"); s.setAttribute("class", "i" + (cls ? " " + cls : "")); s.setAttribute("aria-hidden", "true");
    p.setAttribute("d", ICONS[name] || ""); if (name === "more") p.setAttribute("stroke-width", "3"); s.append(p);
    return s;
  };
  const icon = SB.icon;
  SB.btn = (label, onclick, cls = "", ic, attrs) => h("button", Object.assign({ type: "button", class: `btn ${cls}`, onclick }, attrs), ic && icon(ic, "s"), label);
  SB.iconBtn = (ic, label, onclick, cls = "") => h("button", { type: "button", class: `icon-btn ${cls}`, "aria-label": label, title: label, onclick }, icon(ic));
  SB.field = (label, input, more) => h("label", { class: "field" }, h("span", {}, label), input, more && h("small", {}, more));
  SB.tickbox = (label, checked, onchange, more, attrs) => h("label", { class: "check" }, h("input", Object.assign({ type: "checkbox", checked, onchange: (e) => onchange && onchange(e.target.checked, e.target) }, attrs)), h("span", {}, label, more && h("small", {}, more)));

  SB.COLOURS = ["rust", "amber", "green", "teal", "blue", "violet", "rose", "slate"];
  SB.initials = (name) => { const w = (name || "?").trim().split(/\s+/); return ((w[0] || "?")[0] + (w.length > 1 ? w[w.length - 1][0] : (w[0] || "")[1] || "")).toUpperCase(); };
  SB.avatar = (p, cls = "") => h("span", { class: `av c-${SB.COLOURS[(p.id || 0) * 3 % 8]} ${cls}`, title: p.name, "aria-label": p.name, role: "img" }, SB.initials(p.name));

  // ----- dates ------------------------------------------------------------------------------------
  // (Due dates are the office's own days and times: "2026-12-24", or with "T17:00".)
  const pad = (n) => String(n).padStart(2, "0");
  SB.ymd = (d) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  SB.dayOf = (s) => new Date(+s.slice(0, 4), +s.slice(5, 7) - 1, +s.slice(8, 10));
  const daysTo = (s) => Math.round((SB.dayOf(s) - SB.dayOf(SB.ymd(new Date()))) / 864e5);
  SB.dueState = (due, done) => {
    if (!due) return "";
    if (done) return "done";
    const n = daysTo(due), now = new Date();
    if (n < 0 || (n === 0 && due.length > 10 && due.slice(11) < `${pad(now.getHours())}:${pad(now.getMinutes())}`)) return "over";
    return n <= 1 ? "soon" : "";
  };
  SB.dayWords = (s) => {
    const n = daysTo(s), d = SB.dayOf(s);
    const day = n === 0 ? "Today" : n === 1 ? "Tomorrow" : n === -1 ? "Yesterday" : d.toLocaleDateString(undefined, Object.assign({ weekday: Math.abs(n) < 7 ? "short" : undefined, day: "numeric", month: "short" }, d.getFullYear() !== new Date().getFullYear() && { year: "numeric" }));
    return s.length > 10 ? `${day}, ${s.slice(11, 16)}` : day;
  };
  SB.dueChip = (due, done) => due && h("span", { class: `chip due ${SB.dueState(due, done)}` }, icon("clock", "s"), SB.dayWords(due));
  SB.ago = (iso) => {
    const t = new Date(iso), s = (Date.now() - t) / 1000;
    if (s < 60) return "just now";
    if (s < 3600) return `${Math.floor(s / 60)} min ago`;
    const time = t.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
    if (SB.ymd(t) === SB.ymd(new Date())) return time;
    return `${t.toLocaleDateString(undefined, { day: "numeric", month: "short", year: t.getFullYear() !== new Date().getFullYear() ? "numeric" : undefined })}, ${time}`;
  };
  SB.time = (iso) => h("time", { datetime: iso, title: new Date(iso).toLocaleString() }, SB.ago(iso));
  SB.many = (n, one, more) => `${n} ${n === 1 ? one : more || one + "s"}`;
  SB.size = (b) => (b < 1024 ? `${b} bytes` : b < 1048576 ? `${Math.round(b / 1024)} KB` : `${(b / 1048576).toFixed(1)} MB`);

  // ----- texts people wrote --------------------------------------------------------------------------
  // A little of Markdown, as cards brought over from Trello have it, made into elements one by one.
  // (An address may have brackets in it, as those of Wikipedia do: only one too many isn't part of it.)
  const INLINE = /(`[^`\n]+`)|(\*\*[^*\n]+\*\*)|\[([^\]\n]+)\]\((https?:\/\/(?:[^\s()]|\([^\s()]*\))+)(?:\s+"[^"]*")?\)|(https?:\/\/[^\s<>"]+)|(^|[^\w@])@([a-zA-Z0-9][\w.-]*)/g;
  const count = (s, c) => s.split(c).length - 1;
  const address = (s) => { for (;;) { const cut = /[.,;:!?'\]]$/.test(s) || (s.endsWith(")") && count(s, ")") > count(s, "(")); if (!cut) return s; s = s.slice(0, -1); } };
  function inline(text, to) {
    let last = 0;
    for (const m of text.matchAll(INLINE)) {
      to.append(text.slice(last, m.index));
      const out = (href, words) => h("a", { href, target: "_blank", rel: "noopener noreferrer nofollow" }, words);
      if (m[1]) to.append(h("code", {}, m[1].slice(1, -1)));
      else if (m[2]) to.append(h("b", {}, m[2].slice(2, -2)));
      else if (m[3]) to.append(out(m[4], m[3]));
      else if (m[5]) { const a = address(m[5]); to.append(out(a, a.length > 70 ? a.slice(0, 67) + "…" : a)); }
      else to.append(m[6] || "", h("span", { class: "at" }, "@" + m[7]));
      last = m.index + (m[5] ? address(m[5]).length : m[0].length);
    }
    to.append(text.slice(last));
    return to;
  }
  SB.text = (text) => {
    const root = h("div", { class: "text" });
    let list = null, para = null, code = null;
    for (const raw of (text || "").replace(/\r/g, "").split("\n")) {
      if (raw.trim().startsWith("```")) { if (code) code = null; else { code = h("code", {}); root.append(h("pre", {}, code)); } list = para = null; continue; }
      if (code) { code.append(raw + "\n"); continue; }
      const l = raw.trim();
      if (!l) { list = para = null; continue; }
      const head = l.match(/^#{1,6}\s+(.*)/), item = l.match(/^(?:[-*+•]|(\d+)[.)])\s+(.*)/), quote = l.match(/^>\s?(.*)/);
      if (/^([-*_])\s*(\1\s*){2,}$/.test(l)) { root.append(h("hr")); list = para = null; }
      else if (head) { root.append(inline(head[1], h("h4"))); list = para = null; }
      else if (item) { const tag = item[1] ? "OL" : "UL"; if (!list || list.tagName !== tag) { list = h(tag, { start: item[1] && +item[1] !== 1 ? +item[1] : null }); root.append(list); } list.append(inline(item[2], h("li"))); para = null; }
      else if (quote) { root.append(inline(quote[1], h("blockquote"))); list = para = null; }
      else { if (para) para.append(h("br")); else { para = h("p"); root.append(para); } inline(l, para); list = null; }
    }
    return root;
  };

  // ----- asking the server -----------------------------------------------------------------------------
  SB.api = async (path, body, how = {}) => {
    let r;
    try {
      r = await fetch(path, body === undefined ? { headers: { Accept: "application/json" } } : { method: "POST", headers: body instanceof FormData ? {} : { "Content-Type": "application/json" }, body: body instanceof FormData ? body : JSON.stringify(body) });
    } catch (_) { throw Object.assign(new Error("Staff Board can't be reached. Check the connection and try again."), { status: 0 }); }
    const a = await r.json().catch(() => ({}));
    if (r.ok) return a;
    if (r.status === 401 && !how.door) { SB.boot(); }
    throw Object.assign(new Error(a.error || `That didn't work (${r.status}).`), { status: r.status });
  };
  /** Do something, and say what went wrong if it does. Undefined then. */
  SB.try = async (what, button) => {
    if (button) button.disabled = true;
    try { return await what(); } catch (e) { if (e.status === undefined) SB.problem(e, "action"); SB.toast(e.message, "", "bad"); } finally { if (button) button.disabled = false; }
  };
  SB.problem = (e, place) => { try { fetch("/api/problem", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ what: String((e && e.stack) || e), place: `${place || ""} ${location.pathname}` }) }).catch(() => {}); } catch (_) { /* nothing more to do */ } };
  window.addEventListener("error", (e) => { if (e.error) SB.problem(e.error, "page"); });
  window.addEventListener("unhandledrejection", (e) => { if (e.reason && e.reason.status === undefined) SB.problem(e.reason, "page"); });

  // ----- small windows -----------------------------------------------------------------------------------
  const toasts = h("div", { class: "toasts", role: "status", "aria-live": "polite", popover: "manual" });
  document.body.append(toasts);
  SB.toast = (title, text, kind = "good", how = {}) => {
    const t = h(how.go ? "a" : "div", { class: `toast ${kind}`, href: how.go }, icon(kind === "bad" ? "alert" : kind === "news" ? "bell" : "check"), h("div", { class: "grow" }, h("b", {}, title), text && h("small", {}, text)), how.label && h("button", { type: "button", onclick: (e) => { e.preventDefault(); t.remove(); how.act(); } }, how.label));
    // (In the window that is on top: what is behind it can't be pressed, and isn't read out.)
    const over = [...document.querySelectorAll("dialog[open]")].pop() || document.body;
    if (toasts.parentNode !== over) over.append(toasts);
    toasts.append(t);
    if (toasts.showPopover) { try { toasts.hidePopover(); } catch (_) { /* wasn't shown */ } toasts.showPopover(); }
    while (toasts.children.length > 4) toasts.firstChild.remove();
    const gone = () => { t.remove(); if (!toasts.children.length && toasts.hidePopover) try { toasts.hidePopover(); } catch (_) { /* gone already */ } };
    if (!how.stay) setTimeout(gone, kind === "bad" ? 7000 : 4500);
    t.addEventListener("click", gone);
    return t;
  };
  document.addEventListener("close", (e) => {
    if (!e.target.contains || !e.target.contains(toasts)) return;
    ([...document.querySelectorAll("dialog[open]")].filter((d) => d !== e.target).pop() || document.body).append(toasts);
    if (toasts.children.length && toasts.showPopover) try { toasts.showPopover(); } catch (_) { /* shown already */ }
  }, true);
  // Something drawn again between pressing a button and letting go would swallow the press: it waits.
  let pressed = 0;
  const waiting = new Set(), free = () => { clearTimeout(pressed); pressed = 0; const all = [...waiting]; waiting.clear(); all.forEach((draw) => draw()); };
  SB.calm = (draw) => !pressed || (draw && waiting.add(draw), false);
  document.addEventListener("pointerdown", () => { clearTimeout(pressed); pressed = setTimeout(free, 3000); }, true);
  document.addEventListener("pointerup", () => { if (pressed) { clearTimeout(pressed); pressed = setTimeout(free, 60); } }, true);
  document.addEventListener("click", () => { if (pressed) { clearTimeout(pressed); pressed = 0; if (waiting.size) setTimeout(free); } }, true);
  document.addEventListener("pointercancel", free, true);
  /** Draw a part again; whoever was on one of its buttons stays there. */
  SB.redraw = (box, ...kids) => {
    const all = () => [...box.querySelectorAll("button, a[href], input, select")], at = document.activeElement, n = box.contains(at) ? all().indexOf(at) : -1, same = at && at.getAttribute("aria-label");
    box.replaceChildren(...kids.flat(3).filter((x) => x != null && x !== false));
    if (n < 0 || box.contains(document.activeElement)) return;
    const now = all(), e = (same && now.find((x) => x.getAttribute("aria-label") === same)) || now[Math.min(n, now.length - 1)];
    if (e) e.focus({ preventScroll: true });
  };
  /** A window over the page. `body` gets a function that closes it. */
  SB.dialog = (title, body, how = {}) => new Promise((done) => {
    const d = h("dialog", { class: how.cls || "", "aria-label": title });
    let answer, typed = false;
    const from = document.activeElement, same = (e) => e.dataset.keep || e.getAttribute("aria-label"), name = from && from !== document.body && same(from);
    const close = (a) => { answer = a; d.close(); };
    d.append(...(how.bare ? [] : [h("div", { class: "dlg-head" }, h("h2", {}, title), SB.iconBtn("close", "Close", () => close()))]), ...[body(close, d)].flat());
    // Closed by a press beside it, unless something was being typed.
    d.addEventListener("input", () => { typed = true; });
    d.addEventListener("pointerdown", (e) => { if (e.target === d && !how.keep && !typed) { const r = d.getBoundingClientRect(); if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) close(); } });
    d.addEventListener("close", () => {
      d.remove();
      // (Where one came from may have been drawn again meanwhile.)
      if (name && document.activeElement === document.body) { const e = [...([...document.querySelectorAll("dialog[open]")].pop() || document).querySelectorAll("button, a, input, select")].find((x) => same(x) === name); if (e) e.focus({ preventScroll: true }); }
      done(answer);
    });
    document.body.append(d);
    d.showModal();
    const first = d.querySelector("[autofocus]");
    if (first) first.focus();
  });
  SB.form = (title, fields, label, act, how = {}) => SB.dialog(title, (close) => {
    const bad = h("p", { class: "alert bad", role: "alert", hidden: true }), go = h("button", { class: `btn ${how.danger ? "danger solid" : "primary"}` }, label);
    return h("form", { class: "dlg-body", onsubmit: async (e) => {
      e.preventDefault(); go.disabled = true; bad.hidden = true;
      try { close((await act(new FormData(e.target), e.target)) || true); } catch (x) { bad.textContent = x.message; bad.hidden = false; if (x.status === undefined) SB.problem(x, title); }
      go.disabled = false;
    } }, bad, fields, h("div", { class: "actions end" }, h("button", { type: "button", class: "btn", onclick: () => close() }, "Cancel"), go));
  }, how);
  SB.sure = (title, text, label, danger = true) => SB.dialog(title, (close) => h("div", { class: "dlg-body" }, h("p", {}, text), h("div", { class: "actions end" }, SB.btn("Cancel", () => close(false)), SB.btn(label, () => close(true), danger ? "danger solid" : "primary", null, { autofocus: true }))));

  /** A menu at a button. Items: {label, icon, act, on, danger, more} or null for a line. `more`
   *  instead of items: an element, or a function that makes one. */
  let pop = null;
  SB.closeMenu = () => { if (pop) { const p = pop; pop = null; p.el.remove(); p.stop.abort(); if (p.at.isConnected && p.focus) p.at.focus({ preventScroll: true }); } };
  SB.menu = (at, items, how = {}) => {
    const same = pop && pop.at === at;
    SB.closeMenu();
    if (same) return;
    const el = h("div", { class: "pop", role: Array.isArray(items) ? "menu" : "dialog" });
    if (Array.isArray(items)) for (const i of items) el.append(!i ? h("hr") : i.title ? h("h3", {}, i.title) : h(i.href ? "a" : "button", { class: `opt ${i.danger ? "danger" : ""}`, type: i.href ? null : "button", href: i.href, download: i.save, role: "menuitem", onclick: () => { if (!i.stay) { if (pop) pop.focus = true; SB.closeMenu(); } if (i.act) i.act(); } }, i.icon && (typeof i.icon === "string" ? icon(i.icon, "s") : i.icon), h("span", {}, i.label, i.more && h("small", {}, i.more)), i.on && h("span", { class: "tick" }, icon("check", "s"))));
    else el.append(typeof items === "function" ? items(SB.closeMenu, () => place()) : items);
    const stop = new AbortController(), on = { signal: stop.signal };
    (at.closest("dialog") || document.body).append(el);
    pop = { el, at, stop, focus: false };
    const place = () => {
      const r = at.getBoundingClientRect(), w = el.offsetWidth, t = el.offsetHeight, W = innerWidth, H = innerHeight;
      el.style.left = Math.max(8, Math.min(how.right ? r.right - w : r.left, W - w - 8)) + "px";
      el.style.top = (r.bottom + 6 + t <= H - 8 ? r.bottom + 6 : r.top - t - 6 >= 8 ? r.top - t - 6 : Math.max(8, H - t - 8)) + "px";
    };
    place();
    const opts = () => [...el.querySelectorAll(".opt")];
    setTimeout(() => {
      if (stop.signal.aborted) return;
      document.addEventListener("pointerdown", (e) => { if (!el.contains(e.target) && !at.contains(e.target)) SB.closeMenu(); }, { capture: true, signal: stop.signal });
      const f = el.querySelector("[autofocus]") || (matchMedia("(hover: hover)").matches && opts()[0]);
      if (f) f.focus();
    });
    // (A phone's keyboard makes the page lower, not narrower: the menu stays then.)
    const wide = innerWidth;
    addEventListener("resize", () => { if (innerWidth === wide) place(); else SB.closeMenu(); }, on);
    // (Also when what was pressed in it is gone, and with it the focus.)
    document.addEventListener("keydown", (e) => { if (e.key === "Escape" && !el.contains(e.target)) { e.preventDefault(); e.stopPropagation(); if (pop) pop.focus = true; SB.closeMenu(); } }, { capture: true, signal: stop.signal });
    el.addEventListener("keydown", (e) => {
      if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); if (pop) pop.focus = true; SB.closeMenu(); }
      if ((e.key === "ArrowDown" || e.key === "ArrowUp") && e.target.matches(".opt")) { e.preventDefault(); const o = opts(), n = o.indexOf(e.target) + (e.key === "ArrowDown" ? 1 : -1); (o[(n + o.length) % o.length] || o[0]).focus(); }
    });
    return el;
  };
  SB.swatches = (chosen, pick) => {
    const box = h("div", { class: "swatches", role: "radiogroup", "aria-label": "Colour" });
    for (const c of SB.COLOURS) box.append(h("button", { type: "button", class: `c-${c} ${c === chosen ? "on" : ""}`, role: "radio", "aria-checked": String(c === chosen), "aria-label": c, title: c, onclick: (e) => { for (const b of box.children) { b.classList.toggle("on", b === e.currentTarget); b.setAttribute("aria-checked", String(b === e.currentTarget)); } pick(c); } }, icon("check")));
    return box;
  };
  SB.copy = async (text, button) => {
    try { await navigator.clipboard.writeText(text); } catch (_) {
      const t = h("textarea", { value: text }); (button.closest("dialog") || document.body).append(t); t.select(); document.execCommand("copy"); t.remove();
    }
    const had = [...button.childNodes]; button.replaceChildren(icon("check", "s"), "Copied"); setTimeout(() => button.replaceChildren(...had), 1600);
  };
  SB.copyBox = (text, mono = true) => h("div", { class: "copy" }, h(mono ? "pre" : "code", {}, text), SB.btn("Copy", (e) => SB.copy(text, e.currentTarget), "small", "copy"));

  /** Names after an @, below a field for text. */
  SB.mentions = (area, people) => {
    const box = h("div", { class: "suggest" }, area);
    let list = null, found = [], sel = 0;
    const word = () => { const m = area.value.slice(0, area.selectionStart).match(/(?:^|[^\w@])@([\w.-]*)$/); return m && m[1].toLowerCase(); };
    const close = () => { if (list) { list.remove(); list = null; } };
    const take = (p) => { const at = area.selectionStart, w = word(); area.setRangeText(`${p.username} `, at - w.length, at, "end"); close(); area.focus(); };
    const draw = () => {
      close();
      const w = word();
      if (w == null) return;
      found = people().filter((p) => p.username.startsWith(w) || p.name.toLowerCase().split(/\s+/).some((n) => n.startsWith(w))).slice(0, 6);
      if (!found.length) return;
      sel = 0;
      list = h("div", { class: "pop", role: "listbox" }, found.map((p, i) => h("button", { type: "button", class: `opt ${i ? "" : "sel"}`, onpointerdown: (e) => { e.preventDefault(); take(p); } }, SB.avatar(p), h("span", {}, p.name, h("small", {}, "@" + p.username)))));
      box.append(list);
      list.scrollIntoView({ block: "nearest" });
    };
    area.addEventListener("input", draw);
    area.addEventListener("blur", () => setTimeout(close, 150));
    area.addEventListener("keydown", (e) => {
      if (!list) return;
      if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); sel = (sel + (e.key === "ArrowDown" ? 1 : found.length - 1)) % found.length; [...list.children].forEach((o, i) => o.classList.toggle("sel", i === sel)); }
      else if (e.key === "Enter" || e.key === "Tab") { e.preventDefault(); e.stopImmediatePropagation(); take(found[sel]); }
      else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); close(); }
    }, true);
    return box;
  };

  // ----- which page -------------------------------------------------------------------------------------------
  // A page is {el, title, refresh(what), leave()}. A card opens over whatever page is there.
  let view = null, turn = 0;
  SB.view = () => view;
  /** Leave the page that is there: the next one is drawn afresh. */
  SB.leave = () => { if (view && view.leave) view.leave(); view = null; };
  // (Where we are, for when Back only closes a window.)
  let kept = { path: "", state: null };
  const keep = () => { kept = { path: location.pathname + location.search, state: history.state }; };
  const CARD = /^\/b\/(\d+)\/c\/(\d+)$/;
  const ROUTES = [[/^\/$/, "home"], [/^\/b\/(\d+)$/, "board"], [/^\/mine$/, "mine"], [/^\/calendar$/, "calendar"], [/^\/news$/, "news"], [/^\/settings(?:\/([\w-]+))?$/, "settings"]];
  SB.go = (to, how = {}) => {
    if (to === location.pathname + location.search && !how.again) { if (view && view.top) view.top(); return; }
    history[how.replace ? "replaceState" : "pushState"]({ over: how.over || false }, "", to);
    return SB.route();
  };
  SB.route = async () => {
    const path = location.pathname.replace(/(.)\/+$/, "$1"), mine = ++turn;
    keep();
    SB.closeMenu();
    const card = path.match(CARD);
    if (card) {
      if (!view) await show(`/b/${card[1]}`, "board", [card[1]], mine);
      if (mine === turn) SB.pages.card(+card[1], +card[2]);
      return;
    }
    if (SB.card) SB.card.close(true);
    if (view && view.path === path) return title();
    const r = ROUTES.map(([re, name]) => [path.match(re), name]).find(([m]) => m);
    if (!r) { history.replaceState({}, "", "/"); return SB.route(); }
    await show(path, r[1], r[0].slice(1), mine);
  };
  async function show(path, name, given, mine) {
    const main = document.querySelector(".main .here");
    if (!main) return;
    if (view && view.leave) view.leave();
    view = null;
    mark(name);
    const wait = setTimeout(() => main.replaceChildren(h("div", { class: "skeleton" }, "Loading…")), 250);
    let v;
    try { v = await SB.pages[name](...given); } catch (e) {
      if (e.status === undefined) SB.problem(e, "drawing");
      v = { title: "Staff Board", el: h("div", { class: "scroll" }, h("div", { class: "empty" }, icon(e.status === 404 ? "search" : "alert"), h("h2", {}, e.status === 404 ? "This isn't here, or you can't see it" : "This page can't be shown"), h("p", {}, e.message), h("div", {}, e.status === 404 ? h("a", { class: "btn", href: "/" }, "All boards") : SB.btn("Try again", () => { view = null; SB.route(); })))) };
      if (e.status !== 404) v.refresh = () => { view = null; SB.route(); };
    }
    clearTimeout(wait);
    if (mine !== turn) { if (v.leave) v.leave(); return; }
    v.path = path;
    view = v;
    main.replaceChildren(v.el);
    if (v.shown) v.shown();
    title();
  }
  const title = () => { document.title = view && view.title && view.title !== "Staff Board" ? `${view.title} - Staff Board` : "Staff Board"; };
  SB.titled = title;
  const mark = (name) => document.querySelectorAll("[data-nav]").forEach((a) => { const on = a.dataset.nav === name || a.getAttribute("href") === location.pathname; a.classList.toggle("on", on); if (on) a.setAttribute("aria-current", "page"); else a.removeAttribute("aria-current"); });
  /** The window on top, other than a card (a card is a page of its own). */
  const window_ = () => { const d = [...document.querySelectorAll("dialog[open]")].pop(); return d && !d.classList.contains("card-dlg") ? d : null; };
  addEventListener("popstate", () => {
    if (!document.querySelector(".main")) return;
    const d = window_();
    if (d) { history.pushState(kept.state, "", kept.path); d.close(); return; }
    SB.route();
  });
  /** What a phone's Back closes first. False: nothing was open, go back a page. */
  SB.back = () => {
    if (pop) { SB.closeMenu(); return true; }
    const d = window_();
    if (d) { d.close(); return true; }
    if (SB.card) { SB.card.leave(); return true; }
    return false;
  };
  document.addEventListener("click", (e) => {
    const a = e.target.closest("a[href]");
    if (!a || e.defaultPrevented || e.button || e.ctrlKey || e.metaKey || e.shiftKey || a.target || a.hasAttribute("download") || a.origin !== location.origin || a.pathname.startsWith("/files/")) return;
    e.preventDefault();
    const card = a.pathname.match(CARD);
    if (a.dataset.n) SB.read(+a.dataset.n);
    if (card) SB.openCard(+card[1], +card[2]); else SB.go(a.pathname + a.search);
  });
  /** Open a card over the page that is there; closing it goes back to that page. */
  SB.openCard = (board, card) => SB.go(`/b/${board}/c/${card}`, { over: !!view, replace: !!SB.card });

  // ----- news as it happens ---------------------------------------------------------------------------------------
  let line = null, greeted = false, off = 0, again = 0;
  const offline = (is) => { const r = document.querySelector(".ribbon.off"); if (r) r.hidden = !is; };
  const everything = () => { SB.changed(null); };
  SB.changed = (boards) => {
    if (SB.card) SB.card.refresh(boards);
    if (view && view.refresh) view.refresh(boards);
    SB.side();
  };
  SB.listen = () => {
    clearTimeout(again);
    if (line) line.close();
    const l = line = new EventSource("/api/events");
    l.addEventListener("hello", (e) => {
      clearTimeout(off); offline(false);
      const v = JSON.parse(e.data).version;
      if (v !== SB.S.version) { SB.S.version = v; SB.toast("Staff Board was updated", "Load the page again to use the new version.", "news", { label: "Load again", act: () => location.reload(), stay: true }); }
      if (greeted) { everything(); SB.api("/api/notices").then((n) => SB.unread(n.unread)).catch(() => {}); }
      greeted = true;
    });
    l.addEventListener("boards", (e) => SB.changed(JSON.parse(e.data)));
    l.addEventListener("all", everything);
    l.addEventListener("news", (e) => { const n = JSON.parse(e.data); SB.unread(n.unread); n.new.reverse().forEach(ring); if (view && view.path === "/news") view.refresh(null); });
    l.onerror = () => {
      clearTimeout(off); off = setTimeout(() => offline(true), 3000);
      // (Closed for good: signed out somewhere else, or the server isn't there.)
      if (l.readyState === EventSource.CLOSED && l === line) again = setTimeout(async () => { try { const s = await SB.api("/api/start", undefined, { door: true }); if (!s.me) SB.boot(); else SB.listen(); } catch (_) { SB.listen(); } }, 3000);
    };
  };
  SB.hush = () => { if (line) line.close(); line = null; greeted = false; clearTimeout(again); clearTimeout(off); clearTimeout(sleep); SB.leave(); };
  // (The Android app has a line of its own for notifications: a page nobody looks at needs none.)
  let sleep = 0;
  document.addEventListener("visibilitychange", () => {
    clearTimeout(sleep);
    if (document.hidden) { if (window.StaffBoardPhone) sleep = setTimeout(() => { if (line) { line.close(); clearTimeout(again); clearTimeout(off); } }, 30000); return; }
    if (line && line.readyState === EventSource.CLOSED) SB.listen();
    minute();
  });
  // Time goes on while a board is open: "Tomorrow" becomes "Today", and a time that passes is overdue.
  let day = SB.ymd(new Date());
  const minute = () => {
    if (document.hidden || !SB.S.me) return;
    const now = SB.ymd(new Date()), next = now !== day;
    day = now;
    if (view && view.tick) view.tick(next);
    if (next) { SB.side(); if (SB.card) SB.card.refresh(null); }
  };
  setInterval(minute, 60000);

  SB.unread = (n) => {
    SB.S.unread = n;
    document.querySelectorAll("[data-unread]").forEach((b) => { b.textContent = n > 99 ? "99+" : n; b.hidden = !n; });
    try { window.webkit.messageHandlers.staffBoard.postMessage({ cmd: "unread", n }); } catch (_) { /* not in the iPhone's app */ }
    if (navigator.setAppBadge) (n ? navigator.setAppBadge(n) : navigator.clearAppBadge()).catch(() => {});
  };
  SB.read = (id) => SB.api("/api/notices/read", { id }).then((a) => SB.unread(a.unread)).catch(() => {});
  function quiet() {
    const q = SB.S.me && SB.S.me.prefs && SB.S.me.prefs.quiet;
    if (!q || !q.from || !q.to || q.from === q.to) return false;
    const d = new Date(), t = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
    return q.from < q.to ? t >= q.from && t < q.to : t >= q.from || t < q.to;
  }
  /** Show a new notice: in the page when it is in front, from Windows when it isn't. */
  function ring(n) {
    const open = SB.card && n.link.endsWith(`/c/${SB.card.id}`);
    if (!document.hidden && document.hasFocus()) {
      if (open) { SB.read(n.id); return; }
      const t = SB.toast(n.title, n.body, "news", { go: n.link });
      t.dataset.n = n.id;
      return;
    }
    // (A browser that is registered is told by its push service, a phone by its app.)
    if (SB.pushed || window.StaffBoardPhone || quiet() || !("Notification" in window) || Notification.permission !== "granted") return;
    const w = new Notification(n.title, { body: n.body, tag: "n" + n.id, icon: "/static/icon-192.png" });
    w.onclick = () => { if (window.StaffBoardWindow) window.StaffBoardWindow.ask("front"); window.focus(); w.close(); SB.read(n.id); SB.follow(n.link); };
  }
  SB.follow = (link) => { const c = link.match(CARD); if (c) SB.openCard(+c[1], +c[2]); else SB.go(link); };
  if (navigator.serviceWorker) navigator.serviceWorker.addEventListener("message", (e) => { if (e.data && typeof e.data.go === "string" && e.data.go.startsWith("/")) { if (e.data.id) SB.read(e.data.id); SB.follow(e.data.go); } });
})();
