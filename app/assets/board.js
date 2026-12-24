// The boards' page and one board: lists of cards, moved with the mouse or a finger.
"use strict";
(function () {
  const { h, icon, btn, iconBtn } = SB;

  // ----- all boards ------------------------------------------------------------------------------
  SB.star = (b, after) => h("button", { type: "button", class: `icon-btn star ${b.starred ? "on" : ""}`, "aria-pressed": String(b.starred), "aria-label": b.starred ? "Take the star away" : "Star this board", title: b.starred ? "Take the star away" : "Star this board",
    onclick: (e) => { e.preventDefault(); e.stopPropagation(); SB.try(async () => { await SB.api(`/api/boards/${b.id}`, { starred: !b.starred }); b.starred = !b.starred; if (after) after(); SB.side(); }); } }, icon("star"));

  SB.newBoard = async () => {
    let colour = "blue";
    const id = await SB.form("New board", [
      SB.field("Name", h("input", { name: "name", required: true, maxlength: 100, autofocus: true, placeholder: "What the work is about" })),
      h("div", { class: "field" }, h("span", {}, "Colour"), SB.swatches(colour, (c) => { colour = c; })),
      SB.field("Lists", h("textarea", { name: "lists", rows: 4, value: "To do\nIn progress\nDone" }), "One on each line. You can change them later."),
      SB.tickbox("Everyone here can use it", true, null, "Turn this off to choose who sees it.", { name: "open" }),
    ], "Make the board", async (f) => (await SB.api("/api/boards", { name: f.get("name"), colour, open_to_all: f.has("open"), lists: f.get("lists").split("\n") })).id);
    if (id) SB.go(`/b/${id}`);
  };

  /** For good: the name is typed once more, because nothing brings it back but a backup. */
  SB.deleteBoard = (b) => SB.form(`Delete ${b.name} for good?`, [h("p", {}, "All its cards, comments and files are deleted, for everyone. This can't be undone."), SB.field("Type the board's name to go on", h("input", { name: "name", required: true, autofocus: true, autocomplete: "off" }))], "Delete it", async (f) => { await SB.api(`/api/boards/${b.id}/delete`, { name: f.get("name") }); SB.toast("The board is deleted", b.name); return true; }, { danger: true });
  SB.copyBoard = async (b) => {
    const id = await SB.form("Copy this board", [SB.field("Name of the copy", h("input", { name: "name", value: `${b.name} (copy)`, required: true, maxlength: 100, autofocus: true })), SB.tickbox("Its open cards too", true, null, "With their descriptions, dates, people, labels, checklists and files. Nobody is notified. Without this: only the lists and labels, as a start for the same kind of work.", { name: "cards" })], "Copy", async (f) => (await SB.api(`/api/boards/${b.id}/copy`, { name: f.get("name"), cards: f.has("cards") })).id);
    if (id) SB.go(`/b/${id}`);
  };

  SB.pages.home = async () => {
    const el = h("div", { class: "scroll" }), page = h("div", { class: "page" });
    el.append(page);
    const draw = async () => {
      const boards = await SB.api("/api/boards");
      SB.S.boards = boards;
      const tile = (b) => h("a", { class: `tile c-${b.colour}`, href: `/b/${b.id}` }, h("b", {}, b.name), b.description && h("p", {}, b.description),
        h("div", { class: "foot" }, h("span", {}, SB.many(b.open_cards, "open card")), b.mine > 0 && h("span", {}, `${b.mine} yours`), b.overdue > 0 && h("span", { class: "late" }, `${b.overdue} overdue`)), SB.star(b, draw));
      const starred = boards.filter((b) => b.starred), rest = boards.filter((b) => !b.starred);
      const make = h("button", { type: "button", class: "tile new", onclick: SB.newBoard }, icon("plus"), "New board");
      page.replaceChildren(...[
        h("div", { class: "head" }, h("h1", {}, "Boards"), SB.S.me.owner && h("a", { class: "btn", href: "/settings/import" }, icon("import", "s"), "Bring over from Trello"), btn("Closed boards", closed, "plain")),
        SB.hintForPhone ? SB.hintForPhone() : null,
        starred.length ? [h("div", { class: "group" }, h("h2", {}, "Starred")), h("div", { class: "tiles" }, starred.map(tile))] : [],
        starred.length && rest.length ? h("div", { class: "group" }, h("h2", {}, "All other boards")) : [],
        h("div", { class: "tiles" }, rest.map(tile), make),
      ].flat().filter(Boolean));
    };
    const closed = () => SB.dialog("Closed boards", (close) => {
      const box = h("div", { class: "dlg-body" }, h("p", { class: "muted" }, "Loading…"));
      SB.api("/api/boards?closed=1").then((all) => box.replaceChildren(all.length ? h("div", { class: "rows" }, all.map((b) => h("div", { class: "link" }, h("span", { class: `dot c-${b.colour}` }), h("a", { class: "grow", href: `/b/${b.id}`, onclick: () => close() }, h("b", {}, b.name)), btn("Open again", (e) => SB.try(async () => { await SB.api(`/api/boards/${b.id}`, { closed: false }); close(); draw(); }, e.currentTarget), "small"), SB.S.me.owner && iconBtn("close", `Delete ${b.name} for good`, async () => { if (await SB.deleteBoard(b)) { close(); draw(); } })))) : h("p", { class: "muted" }, "No board is closed. A board can be closed from its own menu: nothing in it is lost.")), (e) => box.replaceChildren(h("p", { class: "alert bad" }, e.message)));
      return box;
    });
    await draw();
    return { el, title: "Boards", refresh: () => draw().catch(() => {}), tick: (next) => { if (next) draw().catch(() => {}); }, top: () => el.scrollTo({ top: 0, behavior: "smooth" }) };
  };

  // ----- one card on a board ----------------------------------------------------------------------------
  function cardEl(k, b, may) {
    const labels = k.labels.map((id) => b.labels.find((l) => l.id === id)).filter(Boolean), people = k.people.map((id) => b.people.find((p) => p.id === id)).filter(Boolean);
    return h("article", { class: `card ${k.done ? "is-done" : ""} ${k.archived ? "archived" : ""}`, "data-card": k.id, tabindex: 0, role: "link", "aria-label": `${k.title}${k.done ? ", completed" : ""}` },
      labels.length > 0 && h("div", { class: "labels" }, labels.map((l) => h("span", { class: `chip c-${l.colour}` }, l.name))),
      h("div", { class: "t" }, may && h("button", { type: "button", class: `done-btn ${k.done ? "on" : ""}`, "data-done": k.id, "aria-pressed": String(k.done), "aria-label": k.done ? "Open again" : "Complete", title: k.done ? "Open again" : "Complete" }, icon("check")), h("span", {}, k.title)),
      h("div", { class: "meta" }, SB.dueChip(k.due, k.done), k.text && h("span", { title: "There is a description" }, icon("text")), k.comments > 0 && h("span", { title: "Comments" }, icon("comment"), k.comments), k.files > 0 && h("span", { title: "Files" }, icon("clip"), k.files), k.repeats && h("span", { title: `Repeats ${k.repeats}` }, icon("repeat"), h("span", { class: "sr" }, `Repeats ${k.repeats}`)),
        k.checks > 0 && h("span", { class: k.checked === k.checks ? "full" : "", title: "Checklist" }, icon("list"), `${k.checked}/${k.checks}`), k.archived && h("span", {}, icon("archive"), "Archived"), people.length > 0 && h("span", { class: "avs" }, people.slice(0, 4).map((p) => SB.avatar(p)), people.length > 4 && h("span", { class: "av c-slate" }, `+${people.length - 4}`))));
  }

  // ----- the board ------------------------------------------------------------------------------------------
  const filters = new Map();
  SB.pages.board = async (idText) => {
    const id = +idText, F = filters.get(id) || { words: "", people: new Set(), labels: new Set(), due: "" };
    filters.set(id, F);
    let b = await SB.api(`/api/boards/${id}`), seen = new Map(), composing = null, busy = 0, late = false, gone = false;
    const lists = h("div", { class: "lists" }), tabs = h("div", { class: "tabs", role: "tablist", "aria-label": "Lists" }), head = h("header", { class: "board-head" }), el = h("div", { class: "main" }, head, tabs, lists);
    const may = () => b.role !== "viewer" && !b.closed, admin = () => b.role === "admin" && !b.closed;
    const filtered = () => !!(F.words || F.people.size || F.labels.size || F.due);
    const fits = (k) => {
      const week = SB.ymd(new Date(Date.now() + 7 * 864e5));
      if (F.words && !k.title.toLowerCase().includes(F.words.toLowerCase())) return false;
      if (F.people.size && !(k.people.some((p) => F.people.has(p)) || (F.people.has(0) && !k.people.length))) return false;
      if (F.labels.size && !k.labels.some((l) => F.labels.has(l))) return false;
      if (F.due === "over" && SB.dueState(k.due, k.done) !== "over") return false;
      if (F.due === "week" && !(k.due && !k.done && k.due.slice(0, 10) <= week)) return false;
      if (F.due === "none" && k.due) return false;
      if (F.due === "open" && k.done) return false;
      return true;
    };

    // ----- drawing: a card that didn't change keeps its element, so nothing jumps
    function draw() {
      if (gone) return;
      if (drag) { late = true; return; }
      if (!SB.calm(draw)) return;
      SB.boardNow = b;
      const was = document.activeElement && document.activeElement.closest && document.activeElement.closest("[data-card]"), focus = was && was.dataset.card;
      const scrolled = new Map([...lists.querySelectorAll(".list[data-list]")].map((l) => [l.dataset.list, l.querySelector(".cards").scrollTop])), left = lists.scrollLeft;
      const typing = lists.contains(document.activeElement) && document.activeElement.matches("input, textarea") && document.activeElement;
      const next = new Map(), context = JSON.stringify([b.labels, b.people, may()]);
      const one = (k) => { const key = context + JSON.stringify(k) + (k.due ? SB.dueState(k.due, k.done) + SB.dayWords(k.due) : ""), had = seen.get(k.id), e = had && had.key === key ? had.e : cardEl(k, b, may()); next.set(k.id, { key, e }); return e; };
      const by = new Map(b.lists.map((l) => [l.id, []]));
      for (const k of b.cards) if (by.has(k.list)) by.get(k.list).push(k);
      lists.replaceChildren(...b.lists.map((l) => {
        const all = by.get(l.id), shown = all.filter(fits), box = h("div", { class: "cards" }, shown.map(one));
        return h("section", { class: "list", "data-list": l.id, "aria-label": l.name }, h("div", { class: "list-head" }, h("h2", {}, l.name), h("span", { class: `n ${l.limit && all.length > l.limit ? "over" : ""}`, title: l.limit ? `At most ${l.limit} cards` : null }, filtered() ? `${shown.length} of ${all.length}` : l.limit ? `${all.length}/${l.limit}` : all.length), may() && iconBtn("more", `Menu of the list ${l.name}`, (e) => listMenu(e.currentTarget, l, all))), box,
          may() && (composing && composing.list === l.id ? composing.el : btn("Add a card", () => compose(l.id), "plain add small", "plus")));
      }), ...(may() ? [newList()] : []));
      seen = next;
      for (const l of lists.querySelectorAll(".list[data-list]")) if (scrolled.has(l.dataset.list)) l.querySelector(".cards").scrollTop = scrolled.get(l.dataset.list);
      lists.scrollLeft = left;
      if (typing && typing.isConnected) typing.focus({ preventScroll: true });
      if (focus && document.activeElement !== was) { const e = lists.querySelector(`[data-card="${focus}"]`); if (e) e.focus({ preventScroll: true }); }
      if (!b.lists.length && !may()) lists.append(h("div", { class: "empty" }, "This board has no lists yet."));
      drawHead();
      drawTabs();
    }
    function drawHead() {
      head.className = `board-head c-${b.colour}`;
      const faces = b.people.filter((p) => p.role || b.cards.some((k) => k.people.includes(p.id)));
      SB.redraw(head, [
        h("h1", { title: b.description || null }, b.name), h("span", { class: "wide" }, SB.star(b, drawHead)), b.closed && h("span", { class: "chip" }, "Closed"), b.role === "viewer" && h("span", { class: "chip" }, "Only to look at"), h("span", { class: "gap" }),
        h("div", { class: "avs" }, faces.slice(0, 7).map((p) => h("button", { type: "button", class: F.people.has(p.id) ? "on" : "", title: `Only the cards of ${p.name}`, "aria-pressed": String(F.people.has(p.id)), onclick: () => { toggle(F.people, p.id); draw(); } }, SB.avatar(p)))),
        h("button", { type: "button", class: `btn small wide ${filtered() ? "on" : ""}`, onclick: (e) => filterMenu(e.currentTarget) }, icon("filter", "s"), filtered() ? "Filtered" : "Filter"),
        filtered() && btn("Show all", clear, "plain small wide"),
        iconBtn("more", "Menu of the board", (e) => boardMenu(e.currentTarget)),
      ]);
    }
    const toggle = (set, x) => { if (!set.delete(x)) set.add(x); };
    const clear = () => { F.words = F.due = ""; F.people.clear(); F.labels.clear(); draw(); };

    // ----- phones: the lists as tabs
    function drawTabs() {
      tabs.replaceChildren(...b.lists.map((l) => h("button", { type: "button", role: "tab", "data-tab": l.id, onclick: () => { const e = lists.querySelector(`[data-list="${l.id}"]`); lists.scrollTo({ left: e.offsetLeft - (lists.clientWidth - e.offsetWidth) / 2, behavior: "smooth" }); } }, l.name, " ", h("small", {}, b.cards.filter((k) => k.list === l.id).length))));
      nearest();
    }
    function nearest() {
      if (getComputedStyle(tabs).display === "none") return;
      const mid = lists.scrollLeft + lists.clientWidth / 2;
      let best = null, far = 1e9;
      for (const e of lists.querySelectorAll(".list[data-list]")) { const d = Math.abs(e.offsetLeft + e.offsetWidth / 2 - mid); if (d < far) { far = d; best = e.dataset.list; } }
      for (const t of tabs.children) { const on = t.dataset.tab === best; if (on !== t.classList.contains("on")) { t.classList.toggle("on", on); t.setAttribute("aria-selected", String(on)); if (on) tabs.scrollTo({ left: t.offsetLeft - (tabs.clientWidth - t.offsetWidth) / 2, behavior: "smooth" }); } }
    }
    lists.addEventListener("scroll", () => requestAnimationFrame(nearest), { passive: true });

    // ----- asking and changing
    const load = async () => { if (busy) { late = true; return; } const n = await SB.api(`/api/boards/${id}`); if (!busy) { b = n; draw(); } };
    /** Change something: shown at once, then as the server has it. */
    const change = async (path, body, first) => {
      busy++;
      if (first) { first(); draw(); }
      const a = await SB.try(() => SB.api(path, body));
      busy--;
      await load().catch(() => {});
      return a;
    };
    function compose(list) {
      const area = h("textarea", { placeholder: "What is to be done?", maxlength: 300, "aria-label": "Title of the new card", rows: 2 });
      const close = () => { composing = null; draw(); };
      const done = async () => { if (!area.value.trim() || await add()) close(); };
      const add = async () => {
        const title = area.value.trim();
        if (!title) return false;
        area.value = "";
        const a = await change(`/api/lists/${list}/cards`, { title });
        if (!a) { area.value = title; return false; }
        const box = lists.querySelector(`[data-list="${list}"] .cards`);
        if (box) box.scrollTop = box.scrollHeight;
        if (filtered() && !fits(b.cards.find((k) => k.id === a.id) || {})) SB.toast("The card was added", "It isn't shown because of the filter.");
        area.focus();
        return true;
      };
      area.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); add(); } if (e.key === "Escape") { e.stopPropagation(); close(); } });
      composing = { list, el: h("div", { class: "composer" }, area, h("div", { class: "actions" }, btn("Add", add, "primary small"), btn("Done", done, "plain small"))) };
      draw();
      area.focus();
      composing.el.scrollIntoView({ block: "nearest", inline: "nearest" });
    }
    let naming = null;
    function newList() {
      if (!naming) return h("section", { class: "list new" }, btn(b.lists.length ? "Add another list" : "Add a list", () => { naming = form(); draw(); naming.querySelector("input").focus(); }, "plain", "plus"));
      return naming;
    }
    function form() {
      const i = h("input", { name: "name", placeholder: "Name of the list", maxlength: 100, "aria-label": "Name of the list", onkeydown: (e) => { if (e.key === "Escape") close(); } });
      const close = () => { naming = null; draw(); };
      const add = async () => { const name = i.value; if (!name.trim()) return true; i.value = ""; const a = await change(`/api/boards/${id}/lists`, { name }); if (!a) i.value = name; i.focus(); lists.scrollLeft = lists.scrollWidth; return !!a; };
      return h("section", { class: "list" }, h("form", { class: "composer", onsubmit: (e) => { e.preventDefault(); add(); } }, i, h("div", { class: "actions" }, h("button", { class: "btn primary small" }, "Add the list"), btn("Done", async () => { if (await add()) close(); }, "plain small"))));
    }

    // ----- menus
    function listMenu(at, l, all) {
      const n = b.lists.findIndex((x) => x.id === l.id), done = all.filter((k) => k.done), to = (before) => change(`/api/lists/${l.id}`, { before });
      SB.menu(at, [
        { label: "Add a card", icon: "plus", act: () => compose(l.id) },
        { label: "Rename", icon: "edit", act: () => SB.form("Rename the list", SB.field("Name", h("input", { name: "name", value: l.name, required: true, maxlength: 100, autofocus: true })), "Rename", (f) => SB.api(`/api/lists/${l.id}`, { name: f.get("name") })) },
        { label: l.limit ? `Limit: ${l.limit} cards` : "Set a limit", icon: "alert", act: () => SB.form("How many cards at most", [h("p", { class: "muted" }, "The number at the top of the list turns red when there are more. Nothing is blocked."), SB.field("At most", h("input", { name: "limit", type: "number", min: 1, max: 999, value: l.limit || "", autofocus: true }), "Leave it empty for no limit.")], "Save", (f) => SB.api(`/api/lists/${l.id}`, { limit: f.get("limit") ? +f.get("limit") : 0 })) },
        null,
        n > 0 && { label: "Move to the left", icon: "left", act: () => to(b.lists[n - 1].id) },
        n < b.lists.length - 1 && { label: "Move to the right", icon: "right", act: () => to(n + 2 < b.lists.length ? b.lists[n + 2].id : null) },
        b.lists.length > 1 && null,
        all.length > 1 && { label: "Sort the cards", icon: "filter", act: () => SB.menu(at, [{ title: "Sort by" }, { label: "Due date", icon: "clock", act: () => change(`/api/lists/${l.id}`, { sort: "due" }) }, { label: "Title", icon: "text", act: () => change(`/api/lists/${l.id}`, { sort: "title" }) }, { label: "Newest first", icon: "plus", act: () => change(`/api/lists/${l.id}`, { sort: "newest" }) }], { right: true }) },
        all.length > 0 && b.lists.length > 1 && { label: "Move all cards", icon: "right", act: () => SB.form(`Move all cards of ${l.name}`, SB.field("To the list", h("select", { name: "to", autofocus: true }, b.lists.filter((x) => x.id !== l.id).map((x) => h("option", { value: x.id }, x.name))), "They go to its end, in the order they have now. Nobody is notified."), `Move ${SB.many(all.length, "card")}`, async (f) => { await SB.api(`/api/lists/${l.id}`, { cards_to: +f.get("to") }); await load(); return true; }) },
        done.length > 0 && { label: `Archive ${SB.many(done.length, "completed card")}`, icon: "archive", act: () => change(`/api/lists/${l.id}`, { archive_done: true }) },
        { label: "Archive this list", icon: "archive", act: async () => { if (!all.length || await SB.sure(`Archive ${l.name}?`, `Its ${SB.many(all.length, "card")} go with it. You can bring the list back from Archived items in the board's menu.`, "Archive")) change(`/api/lists/${l.id}`, { archived: true }); } },
      ].filter((x) => x !== false), { right: true });
    }
    function filterMenu(at) {
      SB.menu(at, () => {
        const box = h("div", {});
        const fill = () => SB.redraw(box,
          h("div", { class: "in" }, h("input", { type: "search", placeholder: "Words in the title", "aria-label": "Words in the title", value: F.words, autofocus: true, oninput: (e) => { F.words = e.target.value; draw(); } })),
          h("h3", {}, "Due"), h("div", { class: "in swatches" }, [["over", "Overdue"], ["week", "In 7 days"], ["none", "No date"], ["open", "Not completed"]].map(([k, w]) => h("button", { type: "button", class: `chip pick ${F.due === k ? "c-rust" : ""}`, "data-pick": "", "aria-pressed": String(F.due === k), onclick: () => { F.due = F.due === k ? "" : k; draw(); fill(); } }, w))),
          h("h3", {}, "Labels"), b.labels.map((l) => h("button", { type: "button", class: "opt", onclick: () => { toggle(F.labels, l.id); draw(); fill(); } }, h("span", { class: `dot c-${l.colour}` }), h("span", {}, l.name), F.labels.has(l.id) && h("span", { class: "tick" }, icon("check", "s")))),
          h("h3", {}, "People"), [{ id: 0, name: "Nobody" }, ...b.people].map((p) => h("button", { type: "button", class: "opt", onclick: () => { toggle(F.people, p.id); draw(); fill(); } }, SB.avatar(p), h("span", {}, p.name), F.people.has(p.id) && h("span", { class: "tick" }, icon("check", "s")))));
        fill();
        return box;
      }, { right: true });
    }
    function boardMenu(at) {
      const set = (body) => SB.try(async () => { await SB.api(`/api/boards/${id}`, body); await load(); });
      SB.menu(at, [
        innerWidth <= 640 && { label: filtered() ? "Show all cards" : "Filter", icon: "filter", act: () => (filtered() ? clear() : filterMenu(at)) },
        { label: b.starred ? "Take the star away" : "Star this board", icon: "star", act: async () => { await set({ starred: !b.starred }); SB.side(); } },
        { label: b.watching ? "Stop watching" : "Watch this board", icon: "eye", on: b.watching, more: "Hear of every new and moved card", act: () => set({ watching: !b.watching }) },
        null,
        admin() && { label: "Name, colour and description", icon: "edit", act: details },
        { label: "People", icon: "people", act: people },
        { label: "Labels", icon: "label", act: labels },
        { label: "Activity", icon: "clock", act: activity },
        { label: "Archived items", icon: "archive", act: archived },
        { label: "Copy this board", icon: "copy", act: () => SB.copyBoard(b) },
        { label: "Save as a table", icon: "save", more: "All cards, for Excel (CSV)", href: `/api/boards/${id}/table`, save: true },
        b.role === "admin" && null,
        b.role === "admin" && (b.closed ? { label: "Open this board again", icon: "boards", act: () => set({ closed: false }) } : { label: "Close this board", icon: "close", danger: true, act: async () => { if (await SB.sure(`Close ${b.name}?`, "It disappears from everyone's boards. Nothing is lost: it can be opened again under Closed boards.", "Close the board")) { await set({ closed: true }); SB.go("/"); } } }),
        b.closed && SB.S.me.owner && { label: "Delete for good", icon: "close", danger: true, act: async () => { if (await SB.deleteBoard(b)) SB.go("/"); } },
      ].filter((x) => x !== false), { right: true });
    }
    function details() {
      let colour = b.colour;
      SB.form("This board", [SB.field("Name", h("input", { name: "name", value: b.name, required: true, maxlength: 100 })), h("div", { class: "field" }, h("span", {}, "Colour"), SB.swatches(colour, (c) => { colour = c; })), SB.field("What it is for", h("textarea", { name: "description", value: b.description })), SB.tickbox("Everyone here can use it", b.open_to_all, null, "Without this, only the people you add see it. Owners always can.", { name: "open" })],
        "Save", (f) => { const v = {}; if (f.get("name") !== b.name) v.name = f.get("name"); if (f.get("description") !== b.description) v.description = f.get("description"); if (colour !== b.colour) v.colour = colour; if (f.has("open") !== b.open_to_all) v.open_to_all = f.has("open"); return SB.api(`/api/boards/${id}`, v); });
    }
    /** A window that is drawn again after each change in it. */
    const live = (title, fill) => SB.dialog(title, () => {
      const box = h("div", { class: "dlg-body" });
      const again = async () => { try { await fill(box, again); } catch (e) { box.replaceChildren(h("p", { class: "alert bad" }, e.message)); } };
      again();
      return box;
    });
    const people = () => live("People on this board", async (box, again) => {
      const [now, all] = await Promise.all([SB.api(`/api/boards/${id}`), SB.api("/api/everyone")]);
      const on = now.people.filter((p) => p.role), off = all.filter((p) => !on.some((o) => o.id === p.id)), manage = now.role === "admin" && !now.closed;
      const role = (p, r) => SB.try(async () => { await SB.api(`/api/boards/${id}/people`, { person: p.id, role: r }); await again(); });
      box.replaceChildren(...[
        now.open_to_all && h("p", { class: "muted" }, "Everyone here can use this board. Who is listed below can also be given another role."),
        h("div", { class: "rows" }, on.map((p) => h("div", {}, SB.avatar(p, "big"), h("div", { class: "grow" }, h("b", {}, p.name), h("small", {}, "@" + p.username)), manage ? h("select", { "aria-label": `Role of ${p.name}`, onchange: (e) => role(p, e.target.value || null) }, [["admin", "Administrator"], ["member", "Member"], ["viewer", "Only looks"], ["", "Take off the board"]].map(([v, w]) => h("option", { value: v, selected: v === p.role }, w))) : h("span", { class: "muted" }, { admin: "Administrator", member: "Member", viewer: "Only looks" }[p.role])))),
        manage && off.length > 0 && h("form", { class: "row", onsubmit: (e) => { e.preventDefault(); role({ id: +e.target.elements.who.value }, "member"); } }, SB.field("Add someone", h("select", { name: "who" }, off.map((p) => h("option", { value: p.id }, p.name)))), h("div", { class: "field" }, h("span", {}, "\u00a0"), h("button", { class: "btn primary" }, "Add"))),
      ].filter(Boolean));
    });
    const labels = () => live("Labels", async (box, again) => {
      const now = await SB.api(`/api/boards/${id}`), can = now.role !== "viewer" && !now.closed;
      const edit = (l) => { let colour = l ? l.colour : "green"; return SB.form(l ? "This label" : "New label", [SB.field("Name", h("input", { name: "name", value: l ? l.name : "", required: true, maxlength: 40, autofocus: true })), h("div", { class: "field" }, h("span", {}, "Colour"), SB.swatches(colour, (c) => { colour = c; }))], l ? "Save" : "Add", (f) => SB.api(l ? `/api/labels/${l.id}` : `/api/boards/${id}/labels`, { name: f.get("name"), colour })).then((a) => a && again()); };
      box.replaceChildren(...[h("div", { class: "rows" }, now.labels.map((l) => h("div", {}, h("span", { class: `chip c-${l.colour}` }, l.name), h("span", { class: "grow" }), can && iconBtn("edit", `Change ${l.name}`, () => edit(l)), can && iconBtn("close", `Remove ${l.name}`, async () => { if (await SB.sure(`Remove the label ${l.name}?`, "It is taken off every card of this board.", "Remove")) { await SB.try(() => SB.api(`/api/labels/${l.id}`, { remove: true })); again(); } })))), can && btn("New label", () => edit(null), "", "plus")].filter(Boolean));
    });
    const activity = () => live("Activity", async (box) => {
      const list = h("div", {}), more = btn("Show older", () => next(), "small");
      let last = null;
      const next = async () => {
        const all = await SB.api(`/api/boards/${id}/activity${last ? `?before=${last}` : ""}`);
        list.append(...all.map((a) => h("div", { class: "did" }, h("div", { class: "grow" }, h("b", {}, a.who || "Staff Board"), a.via === "assistant" && [" ", h("span", { class: "ai" }, "AI assistant")], ` ${a.words}`, a.title && [" on ", h("a", { href: `/b/${id}/c/${a.card}`, onclick: (e) => e.currentTarget.closest("dialog").close() }, a.title)], " ", SB.time(a.at)))));
        last = all.length ? all[all.length - 1].id : last;
        more.hidden = all.length < 60;
        if (!list.children.length) list.append(h("p", { class: "muted" }, "Nothing has happened here yet."));
      };
      await next();
      box.replaceChildren(list, h("div", { class: "actions" }, more));
    });
    const archived = () => live("Archived items", async (box, again) => {
      const now = await SB.api(`/api/boards/${id}?archived=1`), can = now.role !== "viewer" && !now.closed, back = (path) => (e) => SB.try(async () => { await SB.api(path, { archived: false }); await again(); }, e.currentTarget);
      const ls = now.lists.filter((l) => l.archived), ks = now.cards.filter((k) => k.archived);
      box.replaceChildren(...[
        ls.length > 0 && [h("h3", {}, "Lists"), h("div", { class: "rows" }, ls.map((l) => h("div", {}, h("div", { class: "grow" }, h("b", {}, l.name), h("small", {}, SB.many(now.cards.filter((k) => k.list === l.id).length, "card"))), can && btn("Bring back", back(`/api/lists/${l.id}`), "small"))))],
        ks.length > 0 && [h("h3", {}, "Cards"), h("div", { class: "rows" }, ks.map((k) => h("div", {}, h("a", { class: "grow", href: `/b/${id}/c/${k.id}`, onclick: (e) => e.currentTarget.closest("dialog").close() }, h("b", {}, k.title), h("small", {}, (now.lists.find((l) => l.id === k.list) || {}).name)), can && btn("Bring back", back(`/api/cards/${k.id}`), "small"), can && now.role === "admin" && iconBtn("close", `Delete ${k.title} for good`, () => SB.deleteCard(k).then((a) => a && again())))))],
        !ls.length && !ks.length && h("p", { class: "muted" }, "Nothing is archived. Cards and lists you archive wait here, and can be brought back."),
      ].flat().filter(Boolean));
    });

    // ----- pressing a card
    lists.addEventListener("click", (e) => {
      if (justDragged) return;
      const done = e.target.closest("[data-done]");
      if (done) { const k = b.cards.find((x) => x.id === +done.dataset.done); if (k) change(`/api/cards/${k.id}`, { done: !k.done }, () => { k.done = !k.done; }); return; }
      const c = e.target.closest("[data-card]");
      if (c) SB.openCard(id, +c.dataset.card);
    });
    lists.addEventListener("keydown", (e) => {
      const c = e.target.matches("[data-card]") && e.target;
      if (!c) return;
      if (e.key === "Enter") SB.openCard(id, +c.dataset.card);
      const k = b.cards.find((x) => x.id === +c.dataset.card), plain = !e.ctrlKey && !e.metaKey && !e.altKey;
      if (k && may() && plain && e.key === "c") { e.preventDefault(); change(`/api/cards/${k.id}`, { done: !k.done }, () => { k.done = !k.done; }); }
      if (k && may() && plain && e.key === "m") { e.preventDefault(); SB.moveCard({ ...k, board: id }).then((a) => a && load()); }
      const step = { ArrowDown: () => c.nextElementSibling, ArrowUp: () => c.previousElementSibling, ArrowRight: () => side(c, "nextElementSibling"), ArrowLeft: () => side(c, "previousElementSibling") }[e.key];
      if (step) { const to = step(); e.preventDefault(); if (to) { to.focus(); to.scrollIntoView({ block: "nearest", inline: "nearest" }); } }
    });
    const side = (c, way) => { for (let l = c.closest(".list")[way]; l; l = l[way]) { const k = l.querySelector("[data-card]"); if (k) return k; } };

    // ----- moving with the mouse, or a finger held on a card for a moment
    let drag = null, wait = null, justDragged = false;
    const HOLD = 260;
    lists.addEventListener("pointerdown", (e) => {
      if (e.button || !may() || drag || e.target.closest("button, input, textarea, a, select")) return;
      const card = e.target.closest("[data-card]"), listHead = !card && e.pointerType === "mouse" && e.target.closest(".list-head"), what = card || (listHead && listHead.closest("[data-list]"));
      if (!what) return;
      const w = wait = { what, card: !!card, x: e.clientX, y: e.clientY, id: e.pointerId, touch: e.pointerType !== "mouse" };
      if (w.touch) w.timer = setTimeout(() => { if (wait === w) { lift(w.x, w.y); if (navigator.vibrate) navigator.vibrate(15); } }, HOLD);
    });
    const move = (e) => {
      if (drag) { if (e.pointerId === drag.id) { drag.x = e.clientX; drag.y = e.clientY; follow(); } return; }
      if (!wait || e.pointerId !== wait.id) return;
      const far = Math.hypot(e.clientX - wait.x, e.clientY - wait.y);
      if (wait.touch) { if (far > 9) forget(); } else if (far > 5) lift(e.clientX, e.clientY);
    };
    const forget = () => { if (wait) clearTimeout(wait.timer); wait = null; };
    function lift(x, y) {
      const w = wait;
      forget();
      if (!w.what.isConnected) return;
      const r = w.what.getBoundingClientRect(), ghost = w.what.cloneNode(true);
      ghost.classList.add("ghost"); ghost.removeAttribute("data-card"); ghost.removeAttribute("data-list"); ghost.setAttribute("aria-hidden", "true");
      ghost.style.width = r.width + "px"; ghost.style.height = Math.min(r.height, innerHeight * .6) + "px";
      document.body.append(ghost);
      drag = { el: w.what, card: w.card, ghost, dx: w.x - r.left, dy: w.y - r.top, x, y, id: w.id, home: w.what.parentNode, next: w.what.nextSibling };
      drag.el.classList.add("gone");
      document.documentElement.classList.add("dragging");
      lists.classList.add("free");
      follow();
      drag.frame = requestAnimationFrame(edge);
    }
    function follow() {
      const d = drag;
      d.ghost.style.translate = `${d.x - d.dx}px ${d.y - d.dy}px`;
      const at = (sel) => { const all = [...lists.querySelectorAll(sel)]; return all.find((l) => { const r = l.getBoundingClientRect(); return d.x >= r.left - 6 && d.x < r.right + 6; }); };
      const list = at(".list[data-list]");
      if (!list) return;
      if (d.card) {
        const box = list.querySelector(".cards"), others = [...box.children].filter((c) => c !== d.el), middle = d.y - d.dy + d.ghost.offsetHeight / 2;
        const before = others.find((c) => { const r = c.getBoundingClientRect(); return middle < r.top + r.height / 2; }) || null;
        if (d.el.parentNode !== box || d.el.nextElementSibling !== before) box.insertBefore(d.el, before);
      } else if (list !== d.el) {
        const r = list.getBoundingClientRect(), after = d.x > r.left + r.width / 2;
        lists.insertBefore(d.el, after ? list.nextSibling : list);
      }
    }
    /** Near an edge, what is beyond it comes into view. */
    function edge() {
      if (!drag) return;
      const r = lists.getBoundingClientRect(), pull = (at, from, to, zone) => (at < from + zone ? -(from + zone - at) / zone : at > to - zone ? (at - to + zone) / zone : 0);
      const sideways = pull(drag.x, r.left, r.right, Math.min(70, r.width / 5));
      if (sideways) { lists.scrollLeft += Math.max(-1, Math.min(1, sideways)) * 15; }
      const list = drag.card && drag.el.closest(".list"), box = list && list.querySelector(".cards");
      let rolled = 0;
      if (box) { const c = box.getBoundingClientRect(), v = pull(drag.y, c.top, c.bottom, 54); if (v) { rolled = box.scrollTop; box.scrollTop += Math.max(-1, Math.min(1, v)) * 11; rolled -= box.scrollTop; } }
      if (sideways || rolled) follow();
      drag.frame = requestAnimationFrame(edge);
    }
    function drop(keep) {
      forget();
      const d = drag;
      if (!d) return;
      drag = null;
      cancelAnimationFrame(d.frame);
      d.ghost.remove();
      d.el.classList.remove("gone");
      document.documentElement.classList.remove("dragging");
      lists.classList.remove("free");
      justDragged = true; setTimeout(() => { justDragged = false; }, 60);
      const same = d.el.parentNode === d.home && d.el.nextSibling === d.next;
      if (!keep || same) { d.home.insertBefore(d.el, d.next && d.next.parentNode === d.home ? d.next : null); if (late) { late = false; load(); } return; }
      if (d.card) {
        const card = +d.el.dataset.card, list = +d.el.closest(".list").dataset.list, next = d.el.nextElementSibling, before = next ? +next.dataset.card : null;
        change(`/api/cards/${card}`, { list, before }, () => { const n = b.cards.findIndex((k) => k.id === card), [k] = b.cards.splice(n, 1); k.list = list; const to = before == null ? b.cards.length : b.cards.findIndex((x) => x.id === before); b.cards.splice(to, 0, k); });
      } else {
        const list = +d.el.dataset.list, next = d.el.nextElementSibling, before = next && next.dataset.list ? +next.dataset.list : null;
        change(`/api/lists/${list}`, { before }, () => { const n = b.lists.findIndex((l) => l.id === list), [l] = b.lists.splice(n, 1); b.lists.splice(before == null ? b.lists.length : b.lists.findIndex((x) => x.id === before), 0, l); });
      }
    }
    const stop = new AbortController(), on = { signal: stop.signal };
    addEventListener("pointermove", move, on);
    addEventListener("pointerup", (e) => { if (!drag || e.pointerId === drag.id) drop(true); }, on);
    addEventListener("pointercancel", (e) => { if (!drag || e.pointerId === drag.id) drop(false); }, on);
    addEventListener("keydown", (e) => { if (e.key === "Escape" && drag) { e.preventDefault(); drop(false); } }, on);
    // (While a card is held, the finger moves it and not the page.)
    lists.addEventListener("touchmove", (e) => { if (drag) e.preventDefault(); }, { passive: false });
    lists.addEventListener("contextmenu", (e) => { if ((drag || wait) && e.target.closest("[data-card]")) e.preventDefault(); });

    draw();
    return {
      el, get title() { return b.name; }, shown: () => { nearest(); },
      tick: () => { if (!busy) draw(); },
      /** Keys that do something on this page. */
      key: (e) => {
        if (e.key === "n" && may() && b.lists.length) { const c = document.activeElement.closest && document.activeElement.closest(".list[data-list]"), t = tabs.querySelector(".on"); compose(c ? +c.dataset.list : getComputedStyle(tabs).display !== "none" && t ? +t.dataset.tab : b.lists[0].id); return true; }
        if (e.key === "f") { filterMenu(head.querySelector(".btn.wide")); return true; }
        return false;
      },
      refresh: (which) => { if (!which || which.includes(id)) load().then(SB.titled, (e) => { if (e.status === 404) SB.go("/", { replace: true }); }); },
      leave: () => { gone = true; stop.abort(); drop(false); SB.boardNow = null; },
    };
  };
})();
