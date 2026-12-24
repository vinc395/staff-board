// One card, over whatever page is there: everything on it, and changing it.
"use strict";
(function () {
  const { h, icon, btn, iconBtn } = SB;
  SB.card = null;
  // What was written on a card and not sent: kept while the page is open, for whoever wrote it.
  const drafts = new Map();
  const REPEATS = [["", "Doesn't repeat"], ["day", "Every day"], ["weekday", "Every working day"], ["week", "Every week"], ["fortnight", "Every two weeks"], ["month", "Every month"], ["quarter", "Every three months"], ["year", "Every year"]];
  const MOST = 50 * 1024 * 1024;

  /** Fields to choose a place: the board, the list and, for a card that is moved, where in it. */
  async function places(k, where) {
    let b = await SB.api(`/api/boards/${k.board}`);
    const all = (await SB.api("/api/boards")).filter((x) => x.id === k.board || x.role !== "viewer" || SB.S.me.owner);
    const list = h("select", { name: "list", onchange: () => fill() }), at = h("select", { name: "before" });
    const fill = () => {
      const l = +list.value, there = b.cards.filter((c) => c.list === l && c.id !== k.id), here = b.cards.filter((c) => c.list === l), n = here.findIndex((c) => c.id === k.id), next = n >= 0 ? (here[n + 1] || { id: "" }).id : "";
      at.replaceChildren(h("option", { value: there.length ? there[0].id : "" }, "At the top"), ...there.map((c, i) => h("option", { value: there[i + 1] ? there[i + 1].id : "" }, there[i + 1] ? `Below ${c.title}` : `At the end, below ${c.title}`)));
      at.selectedIndex = n >= 0 && next !== "" ? there.findIndex((c) => c.id === next) : at.options.length - 1;
    };
    const lists = () => { list.replaceChildren(...b.lists.map((l) => h("option", { value: l.id, selected: l.id === k.list }, l.name))); fill(); };
    const board = h("select", { name: "board", autofocus: true, onchange: () => SB.try(async () => { b = await SB.api(`/api/boards/${board.value}`); lists(); }) }, all.map((x) => h("option", { value: x.id, selected: x.id === k.board }, x.name)));
    lists();
    return [all.length > 1 && SB.field("Board", board), SB.field("List", list), where && SB.field("Place", at)];
  }
  const ELSEWHERE = "On another board it keeps the labels that board has too, and the people who can see that board.";
  /** Move a card without dragging it. */
  SB.moveCard = async (k) => {
    const fields = await SB.try(() => places(k, true));
    return fields && SB.form("Move this card", [fields, h("p", { class: "muted small" }, ELSEWHERE)], "Move", (f) => {
      if (!f.get("list")) throw Object.assign(new Error("That board has no lists yet."), { status: 400 });
      return SB.api(`/api/cards/${k.id}`, { list: +f.get("list"), before: f.get("before") ? +f.get("before") : null });
    });
  };
  SB.copyCard = async (k) => {
    const fields = await SB.try(() => places(k, false));
    if (!fields) return;
    const a = await SB.form("Copy this card", [SB.field("Title", h("input", { name: "title", value: k.title, required: true, maxlength: 300 })), fields, h("p", { class: "muted small" }, "Everything on it is copied but the comments, and nothing on its checklists is ticked. Nobody is notified. ", ELSEWHERE)], "Copy", async (f) => {
      if (!f.get("list")) throw Object.assign(new Error("That board has no lists yet."), { status: 400 });
      return { id: (await SB.api(`/api/cards/${k.id}/copy`, { list: +f.get("list"), title: f.get("title") })).id, board: +(f.get("board") || k.board) };
    });
    if (a) SB.toast("The card is copied", "", "good", { label: "Open it", act: () => SB.openCard(a.board, a.id) });
  };
  SB.deleteCard = async (k) => (await SB.sure(`Delete ${k.title} for good?`, "Its comments, checklists and files are deleted with it, for everyone. This can't be undone.", "Delete it")) && SB.try(async () => { await SB.api(`/api/cards/${k.id}/delete`, {}); SB.toast("The card is deleted", k.title); return true; });
  /** Pictures, over the page: one after the other with the arrows. */
  const look = (all, n) => SB.dialog("Picture", (close, d) => {
    const pic = h("img", { alt: "" }), name = h("b", {}), save = h("a", { class: "btn small", download: "" }, "Save it"), box = h("div", { class: "look" });
    const show = (to) => { n = (to + all.length) % all.length; const f = all[n]; pic.src = `/files/${f.id}`; pic.alt = f.name; name.textContent = f.name; save.href = `/files/${f.id}`; save.download = f.name; };
    show(n);
    if (all.length > 1) d.addEventListener("keydown", (e) => { if (e.key === "ArrowRight") show(n + 1); if (e.key === "ArrowLeft") show(n - 1); });
    box.append(h("div", { class: "top" }, name, h("span", { class: "grow" }), all.length > 1 && [iconBtn("left", "The picture before", () => show(n - 1)), iconBtn("right", "The next picture", () => show(n + 1))], save, iconBtn("close", "Close", () => close())), pic);
    return box;
  }, { bare: true, cls: "pic-dlg" });

  SB.pages.card = async (board, id) => {
    if (SB.card && SB.card.id === id) return;
    if (SB.card) SB.card.close(true);
    let k, people = [], labels = [], lists = [];
    const about = async () => { const b = await SB.api(`/api/boards/${k.board}`); people = b.people; labels = b.labels; lists = b.lists; };
    try { k = await SB.api(`/api/cards/${id}`); await about(); } catch (e) {
      SB.toast(e.status === 404 ? "This card isn't here, or you can't see it" : "The card can't be opened", e.status === 404 ? "" : e.message, "bad");
      SB.go(SB.view() ? SB.view().path : `/b/${board}`, { replace: true });
      return;
    }
    if (location.pathname !== `/b/${board}/c/${id}`) return;

    const d = h("dialog", { class: `card-dlg c-${k.colour}`, "aria-label": k.title });
    const may = () => k.role !== "viewer" && !k.closed;
    const mine = `${SB.S.me.id} ${id}`;
    let silent = false, thrown = false, writing = false, stale = false, had = k;
    const back = () => { if (history.state && history.state.over) history.back(); else SB.go(SB.view() ? SB.view().path : `/b/${k.board}`, { replace: true }); };
    const me = (SB.card = {
      id,
      close: (quietly) => { silent = quietly; d.close(); },
      /** Close it as someone who presses Close does: asked first when something isn't sent. */
      leave: () => (unsent() ? ask() : me.close()),
      refresh: (which) => { if (!which || which.includes(k.board)) load(); },
    });
    const load = async () => {
      try { const n = await SB.api(`/api/cards/${id}`); await about(); k = n; draw(); } catch (e) { if (e.status === 404) { SB.toast("This card is no longer here", "", "bad"); me.close(); } }
    };
    /** Change the card: what the server has then is shown. */
    const save = (path, body, button) => SB.try(async () => { const a = await SB.api(path, body); if (a.id === id && a.title) { k = a; draw(); } else await load(); return a; }, button).then((a) => { if (!a) draw(); return a; });
    const set = (body, button) => save(`/api/cards/${id}`, body, button);

    // ----- the parts that stay while the rest is drawn again: whoever types there isn't disturbed
    const title = h("textarea", { rows: 1, maxlength: 300, "aria-label": "Title", spellcheck: "true" });
    const fit = () => { title.style.height = "0"; title.style.height = title.scrollHeight + 2 + "px"; };
    title.addEventListener("input", fit);
    title.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); title.blur(); } if (e.key === "Escape") { e.stopPropagation(); e.preventDefault(); title.value = k.title; title.blur(); } });
    title.addEventListener("blur", () => { const t = title.value.trim(); if (t && t !== k.title) set({ title: t }).then((a) => { if (!a) { title.value = t; fit(); } }); else { title.value = k.title; fit(); } });
    const say = h("textarea", { placeholder: "Write a comment. @name tells someone.", "aria-label": "Write a comment", maxlength: 10000 });
    const send = async () => { const t = say.value.trim(); if (!t || sendBtn.disabled) return; const a = await save(`/api/cards/${id}/comments`, { text: t }, sendBtn); if (a) { say.value = ""; } };
    const sendBtn = btn("Send", send, "primary small", "send");
    say.addEventListener("keydown", (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); send(); } });
    const write = h("div", {}, SB.mentions(say, () => people), h("div", { class: "actions" }, sendBtn));
    const top = h("div", { class: "card-top" }), name = h("div", { class: "card-title" }), left = h("div", {}), text = h("section", { class: "sec" }), rest = h("div", {}), right = h("aside", { class: "talk", "aria-label": "Comments and activity" }), saidList = h("div", {});
    left.append(text, rest);
    const facts = h("div", { class: "facts" });
    left.prepend(facts);
    d.append(top, name, h("div", { class: "card-cols" }, left, right));

    let shown = "comments";
    function draw() {
      if (!d.isConnected || !SB.calm(draw)) return;
      if (d.querySelector(":scope > .pop")) { if (refill) refill(); return drawSoon(); }
      const can = may(), at = document.activeElement, same = (e) => e.dataset.keep || e.getAttribute("aria-label"), focus = at && at !== d && d.contains(at) && same(at);
      d.className = `card-dlg c-${k.colour}`;
      top.replaceChildren(h("div", { class: "where" }, h("span", { class: `dot c-${k.colour}` }), h("a", { href: `/b/${k.board}`, onclick: async (e) => { e.preventDefault(); e.stopPropagation(); if (unsent() && !(await sureToLeave())) return; silent = true; d.close(); SB.go(`/b/${k.board}`, { replace: true }); } }, k.board_name),
        h("select", { "aria-label": "List", "data-keep": "list", disabled: !can, onchange: (e) => set({ list: +e.target.value, before: null }) }, lists.some((l) => l.id === k.list) ? null : h("option", { value: k.list, selected: true }, `${k.list_name} (archived)`), lists.map((l) => h("option", { value: l.id, selected: l.id === k.list }, l.name)))),
      iconBtn("eye", k.watching ? "Stop watching this card" : "Watch this card", () => set({ watching: !k.watching }), k.watching ? "on" : ""), iconBtn("more", "Menu of the card", (e) => menu(e.currentTarget)), iconBtn("close", "Close", () => me.leave()));
      if (document.activeElement !== title) title.value = k.title;
      title.disabled = !can;
      if (!name.contains(title)) name.append(title);
      if (name.firstChild !== title) name.firstChild.remove();
      name.prepend(h("button", { type: "button", class: `done-btn ${k.done ? "on" : ""}`, "data-keep": "done", disabled: !can, "aria-pressed": String(k.done), "aria-label": k.done ? "Open again" : "Complete", title: k.done ? "Open again" : "Complete", onclick: () => set({ done: !k.done }) }, icon("check")));
      fit();
      drawFacts(can);
      if (!writing) drawText(can);
      else if (k.version !== had.version && k.description !== had.description && !stale) { stale = true; text.prepend(h("p", { class: "alert warn" }, "Someone else changed the description meanwhile. Copy what you wrote before you close this.")); }
      drawRest(can);
      drawTalk(can);
      if (focus && document.activeElement !== at) { const e = [...d.querySelectorAll("button, a, input, select, textarea")].find((x) => same(x) === focus); if (e) e.focus({ preventScroll: true }); }
    }

    function drawFacts(can) {
      const plus = (label, act, square) => can && h("button", { type: "button", class: `plus ${square ? "square" : ""}`, "aria-label": label, title: label, "data-keep": label, onclick: (e) => act(e.currentTarget) }, icon("plus", "s"));
      const date = (key, label) => (k[key] || can) && h("div", {}, h("span", {}, label), h("div", { class: "set" }, k[key] ? h("button", { type: "button", class: `chip pick due ${key === "due" ? SB.dueState(k.due, k.done) : ""}`, disabled: !can, "data-keep": key, onclick: () => pickDate(key) }, SB.dayWords(k[key])) : plus(`Set ${label.toLowerCase()}`, () => pickDate(key), true)));
      facts.replaceChildren(...[
        (k.archived || k.closed) && h("p", { class: "alert warn" }, k.closed ? "This board is closed. Open it again to change the card." : "This card is archived. ", k.archived && can && h("button", { type: "button", class: "link-btn", onclick: () => set({ archived: false }) }, "Bring it back")),
        h("div", {}, h("span", {}, "People"), h("div", { class: "set" }, k.people.map((p) => h("button", { type: "button", class: "av-btn", disabled: !can, "aria-label": p.name, title: p.name, onclick: (e) => pickPeople(e.currentTarget) }, SB.avatar(p, "big"))), plus("Choose people", pickPeople), !k.people.length && !can && h("span", { class: "muted" }, "Nobody"))),
        h("div", {}, h("span", {}, "Labels"), h("div", { class: "set" }, k.labels.map((l) => h("button", { type: "button", class: `chip pick c-${l.colour}`, disabled: !can, onclick: (e) => pickLabels(e.currentTarget) }, l.name)), plus("Choose labels", pickLabels, true), !k.labels.length && !can && h("span", { class: "muted" }, "None"))),
        date("start", "Start"), date("due", "Due"),
        (k.repeats || (can && k.due && !k.done)) && h("div", {}, h("span", {}, "Repeats"), h("div", { class: "set" }, h("button", { type: "button", class: `chip pick ${k.repeats ? "" : "none"}`, disabled: !can, "data-keep": "repeats", onclick: (e) => pickRepeat(e.currentTarget) }, icon("repeat", "s"), k.repeats ? (REPEATS.find((r) => r[0] === k.repeats) || [, k.repeats])[1] : "No"))),
      ].filter(Boolean));
    }
    const pickRepeat = (at) => SB.menu(at, [{ title: "When it is completed, the next one is made with the next date" }, ...REPEATS.map(([kind, words]) => ({ label: words, on: (k.repeats || "") === kind, act: () => { if ((k.repeats || "") !== kind) set({ repeats: kind }); } }))]);
    /** A menu to tick several. What others change meanwhile is shown, and stays. */
    let refill = null, asked = 0;
    function pick(at, all, chosen, look, key) {
      let now = new Set(chosen);
      const given = () => new Set(k[key].map((x) => x.id));
      SB.menu(at, () => {
        const box = h("div", {}), find = h("input", { type: "search", placeholder: "Find", "aria-label": "Find", oninput: () => fill() });
        const list = h("div", {});
        const fill = () => SB.redraw(list, all.filter((x) => x.name.toLowerCase().includes(find.value.toLowerCase())).map((x) => h("button", { type: "button", class: "opt", role: "menuitemcheckbox", "aria-checked": String(now.has(x.id)), onclick: async () => {
          if (!asked) now = given();
          if (!now.delete(x.id)) now.add(x.id);
          fill();
          asked++;
          const a = await SB.try(() => SB.api(`/api/cards/${id}`, { [key]: [...now] }));
          asked--;
          if (a) k = a;
          if (!asked) { now = given(); fill(); }
          drawSoon();
        } }, look(x), now.has(x.id) && h("span", { class: "tick" }, icon("check", "s")))));
        refill = () => { if (!asked) { now = given(); fill(); } };
        fill();
        if (all.length > 7) box.append(h("div", { class: "in" }, find));
        box.append(list);
        return box;
      });
    }
    // (Drawn once the menu is closed: its button must stay where it is.)
    let soon = 0;
    const drawSoon = () => { clearInterval(soon); soon = setInterval(() => { if (!d.isConnected) clearInterval(soon); else if (!d.querySelector(":scope > .pop")) { clearInterval(soon); refill = null; draw(); } }, 120); };
    const pickPeople = (at) => pick(at, [...people].sort((a, b) => (b.id === SB.S.me.id) - (a.id === SB.S.me.id)), k.people.map((p) => p.id), (p) => [SB.avatar(p), h("span", {}, p.id === SB.S.me.id ? `${p.name} (you)` : p.name)], "people");
    const pickLabels = (at) => (labels.length ? pick(at, labels, k.labels.map((l) => l.id), (l) => [h("span", { class: `dot c-${l.colour}` }), h("span", {}, l.name)], "labels") : SB.toast("This board has no labels yet", "Make some from the board's menu, Labels."));
    function pickDate(key) {
      const v = k[key] || "", day = (n) => { const t = new Date(); t.setDate(t.getDate() + n); return SB.ymd(t); }, monday = () => day((8 - new Date().getDay()) % 7 || 7);
      const date = h("input", { type: "date", name: "date", required: true, value: v.slice(0, 10) || day(key === "due" ? 1 : 0) }), time = h("input", { type: "time", name: "time", value: v.slice(11, 16) });
      SB.form(key === "due" ? "When is it due?" : "When does it start?", [
        h("div", { class: "swatches field" }, [["Today", day(0)], ["Tomorrow", day(1)], ["Next Monday", monday()], ["In two weeks", day(14)]].map(([w, x]) => h("button", { type: "button", class: "chip pick", onclick: () => { date.value = x; } }, w))),
        h("div", { class: "row" }, SB.field("Day", date), SB.field("Time", time, "Only if it matters.")),
        key === "due" && h("p", { class: "muted small" }, "Whoever has the card is reminded: on the morning of the day, or a day and an hour before when there is a time."),
        v && h("button", { type: "button", class: "btn small danger", onclick: (e) => { e.currentTarget.closest("dialog").close(); set({ [key]: null }); } }, "Remove the date"),
      ].filter(Boolean), "Save", async (f) => { k = await SB.api(`/api/cards/${id}`, { [key]: f.get("time") ? `${f.get("date")}T${f.get("time")}` : f.get("date") }); draw(); return true; });
    }

    // ----- the description
    function drawText(can) {
      text.replaceChildren(...[
        h("div", { class: "sec-head" }, icon("text"), h("h3", {}, "Description"), can && k.description && btn("Edit", () => editText(), "small", null, { "data-keep": "edit" })),
        k.description ? SB.text(k.description) : can ? h("button", { type: "button", class: "write-here", onclick: () => editText() }, "Say more about this card") : h("p", { class: "muted" }, "There is no description."),
      ].filter(Boolean));
    }
    function editText(left) {
      writing = true; stale = false; had = left ? left.had : k;
      const area = h("textarea", { rows: 9, value: left ? left.text : k.description, "aria-label": "Description", maxlength: 50000 });
      const end = () => { writing = false; draw(); };
      // (Another change of the card, such as its date, doesn't get in the way. Another text does.)
      const keep = async (e) => { if (area.value === had.description) return end(); const version = k.description === had.description ? k.version : had.version; const a = await SB.try(() => SB.api(`/api/cards/${id}`, { description: area.value, version }), e && e.currentTarget); if (a) { k = a; end(); } };
      area.addEventListener("keydown", (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) keep(); if (e.key === "Escape") { e.stopPropagation(); e.preventDefault(); if (area.value === had.description) end(); } });
      const buttons = h("div", { class: "actions" }, btn("Save", keep, "primary small"), btn("Cancel", async () => { if (area.value === had.description || await SB.sure("Throw away what you wrote?", "The description stays as it was.", "Throw away")) end(); }, "plain small"));
      text.replaceChildren(h("div", { class: "sec-head" }, icon("text"), h("h3", {}, "Description")), SB.mentions(area, () => people), h("p", { class: "muted small" }, "Lines that start with - become a list. **bold**, `code` and web addresses work too."), buttons);
      if (!left) area.focus();
    }

    // ----- checklists and files
    const adding = new Map();
    function drawRest(can) {
      const old = document.activeElement, typing = old && rest.contains(old) && old.dataset.item ? old : null;
      rest.replaceChildren(...k.checklists.map((l) => {
        const done = l.items.filter((i) => i.done).length, bar = h("i", {});
        bar.style.width = `${l.items.length ? (done / l.items.length) * 100 : 0}%`;
        let add = adding.get(l.id);
        if (!add && can) {
          const input = h("input", { placeholder: "Add an item", "aria-label": `Add an item to ${l.name}`, maxlength: 2000, "data-item": l.id });
          input.addEventListener("keydown", async (e) => { if (e.key !== "Enter" || e.isComposing) return; e.preventDefault(); const t = input.value.trim(); if (!t) return; input.value = ""; if (!(await save(`/api/checklists/${l.id}/items`, { text: t }))) input.value = t; });
          input.addEventListener("paste", (e) => { const t = e.clipboardData.getData("text"); if (/\n/.test(t.trim())) { e.preventDefault(); save(`/api/checklists/${l.id}/items`, { text: t }); } });
          add = input; adding.set(l.id, add);
        }
        return h("section", { class: "sec" }, h("div", { class: "sec-head" }, icon("list"), h("h3", {}, l.name), h("span", { class: "muted small" }, `${done} of ${l.items.length}`), can && iconBtn("more", `Menu of ${l.name}`, (e) => SB.menu(e.currentTarget, [{ label: "Rename", icon: "edit", act: () => SB.form("Rename the checklist", SB.field("Name", h("input", { name: "name", value: l.name, required: true, maxlength: 100, autofocus: true })), "Rename", (f) => SB.api(`/api/checklists/${l.id}`, { name: f.get("name") })).then((a) => a && load()) }, { label: "Remove", icon: "close", danger: true, act: async () => { if (await SB.sure(`Remove ${l.name}?`, `Its ${SB.many(l.items.length, "item")} are deleted for good.`, "Remove")) save(`/api/checklists/${l.id}`, { remove: true }); } }], { right: true }))),
          l.items.length > 0 && h("div", { class: "bar", role: "progressbar", "aria-label": l.name, "aria-valuemin": 0, "aria-valuemax": l.items.length, "aria-valuenow": done }, bar),
          l.items.map((i) => h("div", { class: `item ${i.done ? "is-done" : ""}` }, h("input", { type: "checkbox", checked: i.done, disabled: !can, id: `i${i.id}`, "data-keep": `i${i.id}`, onchange: (e) => save(`/api/items/${i.id}`, { done: e.target.checked }) }), h("label", { for: `i${i.id}` }, i.text), can && iconBtn("more", `Menu of ${i.text.slice(0, 60)}`, (e) => itemMenu(e.currentTarget, l, i)))),
          add);
      }), k.files.length || can ? files(can) : "");
      if (typing && typing.isConnected) typing.focus({ preventScroll: true });
    }
    function itemMenu(at, l, i) {
      const n = l.items.findIndex((x) => x.id === i.id), to = (before) => save(`/api/items/${i.id}`, { before });
      SB.menu(at, [
        { label: "Change", icon: "edit", act: () => SB.form("Change the item", SB.field("What is to be done", h("textarea", { name: "text", rows: 3, value: i.text, required: true, maxlength: 2000, autofocus: true })), "Save", (f) => SB.api(`/api/items/${i.id}`, { text: f.get("text").replace(/\s*\n\s*/g, " ") })).then((a) => a && load()) },
        n > 0 && { label: "Move up", icon: "up", act: () => to(l.items[n - 1].id) },
        n < l.items.length - 1 && { label: "Move down", icon: "down", act: () => to(n + 2 < l.items.length ? l.items[n + 2].id : null) },
        { label: "Make it a card", icon: "boards", more: "In the list this card is in", act: async () => { const a = await save(`/api/items/${i.id}/card`, {}); if (a) SB.toast("It is a card of its own now", i.text.slice(0, 120), "good", { label: "Open it", act: () => SB.openCard(k.board, a.id) }); } },
        null,
        { label: "Remove", icon: "close", danger: true, act: () => save(`/api/items/${i.id}`, { remove: true }) },
      ].filter((x) => x !== false), { right: true });
    }
    const chooser = h("input", { type: "file", multiple: true, hidden: true, onchange: () => { send_files([...chooser.files]); chooser.value = ""; } });
    async function send_files(all) {
      if (!all.length || !may()) return;
      // One at a time: a large one that fails doesn't take the others with it.
      const large = all.filter((f) => f.size > MOST), some = all.filter((f) => f.size <= MOST);
      let sent = 0;
      for (const f of some) {
        const t = SB.toast(some.length > 1 ? `Sending file ${some.indexOf(f) + 1} of ${some.length}…` : "Sending the file…", f.name, "news", { stay: true }), form = new FormData();
        form.append("file", f, f.name || "picture.png");
        try { k = await SB.api(`/api/cards/${id}/files`, form); sent++; draw(); } catch (e) { if (e.status === undefined) SB.problem(e, "sending a file"); const left = some.length - some.indexOf(f) - 1; SB.toast(`${f.name || "The picture"} wasn't sent${left && (!e.status || e.status === 401) ? `, and ${left} more` : ""}`, e.message, "bad"); if (!e.status || e.status === 401) { t.click(); break; } }
        t.click();
      }
      if (large.length) SB.toast(large.length > 1 ? `${large.length} files are too large` : `${large[0].name} is too large`, "At most 50 MB each. Put a larger one where it can be shared, and add a link to it here.", "bad");
      if (sent) SB.toast(`${SB.many(sent, "file")} attached`);
    }
    function files(can) {
      const isPic = (f) => !f.link && f.kept && /^image\/(png|jpeg|gif|webp)$/.test(f.kind), pics = k.files.filter(isPic);
      const kind = (f) => (f.link ? icon("link") : isPic(f) ? h("img", { src: `/files/${f.id}`, alt: "", loading: "lazy" }) : (f.name.match(/\.(\w{1,4})$/) || [, "file"])[1].toUpperCase());
      return h("section", { class: "sec" }, h("div", { class: "sec-head" }, icon("clip"), h("h3", {}, "Files and links"), can && btn("Add a file", () => chooser.click(), "small"), can && btn("Add a link", () => SB.form("Add a link", [SB.field("Web address", h("input", { name: "link", type: "url", required: true, placeholder: "https://", autofocus: true })), SB.field("Name", h("input", { name: "name", maxlength: 200 }), "What is there. You can leave it empty.")], "Add", (f) => SB.api(`/api/cards/${id}/links`, { link: f.get("link"), name: f.get("name") })).then((a) => a && load()), "small"), can && chooser),
        k.files.map((f) => h("div", { class: "file" }, isPic(f) ? h("button", { type: "button", class: "pic", "aria-label": `Look at ${f.name}`, onclick: () => look(pics, pics.indexOf(f)) }, kind(f)) : h("div", { class: "pic" }, kind(f)), h("div", { class: "grow" }, isPic(f) ? h("a", { href: `/files/${f.id}`, onclick: (e) => { if (e.ctrlKey || e.metaKey || e.shiftKey) return; e.preventDefault(); e.stopPropagation(); look(pics, pics.indexOf(f)); } }, f.name) : f.link ? h("a", { href: f.link, target: "_blank", rel: "noopener noreferrer" }, f.name) : f.kept ? h("a", { href: `/files/${f.id}`, download: f.name }, f.name) : h("span", {}, f.name), h("small", {}, f.link ? "Link" : f.kept ? SB.size(f.bytes) : "Wasn't in the file from Trello", ", ", SB.time(f.created))), can && iconBtn("close", `Remove ${f.name}`, async () => { if (await SB.sure(`Remove ${f.name}?`, f.link ? "Only the link goes." : "The file is deleted for good.", "Remove")) save(`/api/files/${f.id}/remove`, {}); }))),
        !k.files.length && h("p", { class: "muted small" }, matchMedia("(hover: hover)").matches ? "Drop files anywhere on this card, or paste a picture. 50 MB each at most." : "50 MB each at most."));
    }

    // ----- comments and what happened
    function drawTalk(can) {
      const tab = (key, label) => h("button", { type: "button", class: shown === key ? "on" : "", "aria-pressed": String(shown === key), onclick: () => { shown = key; drawTalk(can); } }, label);
      const head = h("div", { class: "seg" }, tab("comments", k.comments.length ? `Comments (${k.comments.length})` : "Comments"), tab("activity", "Activity"));
      if (!right.contains(write)) right.append(h("div", { class: "field" }), write, saidList);
      right.firstChild.replaceChildren(head);
      write.hidden = !can || shown !== "comments";
      if (shown === "activity") { saidList.replaceChildren(...k.activity.map((a) => h("div", { class: "did" }, h("div", { class: "grow" }, h("b", {}, a.who || "Staff Board"), a.via === "assistant" && [" ", h("span", { class: "ai" }, "AI assistant")], ` ${a.words} `, SB.time(a.at)))), h("p", { class: "muted small did" }, `Card ${k.number}, made ${new Date(k.created).toLocaleDateString()}${k.created_by ? ` by ${k.created_by}` : ""}.`)); return; }
      saidList.replaceChildren(...k.comments.map((c) => {
        const who = { id: c.person || 7, name: c.who || "?" };
        return h("div", { class: "said" }, SB.avatar(who), h("div", { class: "grow" }, h("div", { class: "who" }, h("b", {}, c.who || "Someone"), c.via === "assistant" && h("span", { class: "ai" }, "AI assistant"), SB.time(c.created), c.edited && h("span", { class: "muted small" }, "changed")), h("div", { class: "bubble" }, SB.text(c.text)),
          can && (c.mine || k.role === "admin") && h("div", { class: "tools" }, c.mine && h("button", { type: "button", onclick: () => { const area = h("textarea", { name: "text", rows: 5, required: true, value: c.text, autofocus: true }); SB.form("Change your comment", SB.mentions(area, () => people), "Save", (f) => SB.api(`/api/comments/${c.id}`, { text: f.get("text") })).then((a) => a && load()); } }, "Change"), h("button", { type: "button", onclick: async () => { if (await SB.sure("Remove this comment?", "It is deleted for good.", "Remove")) save(`/api/comments/${c.id}`, { remove: true }); } }, "Remove"))));
      }), ...(!k.comments.length && !can ? [h("p", { class: "muted" }, "No comments yet.")] : []));
    }

    function menu(at) {
      const can = may();
      SB.menu(at, [
        can && { label: "Add a checklist", icon: "list", act: () => SB.form("New checklist", [SB.field("Name", h("input", { name: "name", value: "Checklist", maxlength: 100 })), SB.field("Items", h("textarea", { name: "items", rows: 6, autofocus: true }), "One on each line.")], "Add", (f) => SB.api(`/api/cards/${id}/checklists`, { name: f.get("name"), items: f.get("items").split("\n") })).then((a) => a && load()) },
        can && { label: "Move", icon: "right", more: "To another list, place or board", act: () => SB.moveCard(k).then(async (a) => { if (!a) return; await load(); if (location.pathname !== `/b/${k.board}/c/${id}`) SB.go(`/b/${k.board}/c/${id}`, { replace: true, over: history.state && history.state.over }); }) },
        { label: "Copy", icon: "copy", act: () => SB.copyCard(k) },
        can && { label: "Send a reminder", icon: "bell", more: "A notification to someone's phone and computer", act: remind },
        { label: "Copy the link", icon: "link", act: async () => { try { await navigator.clipboard.writeText(location.origin + `/b/${k.board}/c/${id}`); SB.toast("The link is copied"); } catch (_) { SB.dialog("Link to this card", () => h("div", { class: "dlg-body" }, SB.copyBox(location.origin + `/b/${k.board}/c/${id}`, false))); } } },
        can && null,
        can && (k.archived ? { label: "Bring it back", icon: "archive", act: () => set({ archived: false }) } : { label: "Archive", icon: "archive", act: async () => { if (await set({ archived: true })) { me.close(); SB.toast("The card is archived", "", "good", { label: "Undo", act: () => SB.try(() => SB.api(`/api/cards/${id}`, { archived: false })) }); } } }),
        can && k.archived && k.role === "admin" && { label: "Delete for good", icon: "close", danger: true, act: async () => { if (await SB.deleteCard(k)) { thrown = true; me.close(); } } },
      ].filter((x) => x !== false), { right: true });
    }
    function remind() {
      const others = people.filter((p) => p.id !== SB.S.me.id), on = k.people.filter((p) => p.id !== SB.S.me.id);
      if (!others.length) return SB.toast("Nobody else is on this board", "", "bad");
      SB.form("Send a reminder", [SB.field("To", h("select", { name: "who" }, on.length > 0 && h("option", { value: "" }, on.length === 1 ? on[0].name : "Everyone who has this card"), others.filter((p) => on.length !== 1 || p.id !== on[0].id).map((p) => h("option", { value: p.id }, p.name)))), SB.field("Say something", h("input", { name: "words", maxlength: 300, placeholder: "Can you finish this today?", autofocus: true }), "You can leave it empty.")],
        "Send", (f) => SB.api(`/api/cards/${id}/remind`, { person: f.get("who") ? +f.get("who") : null, words: f.get("words") })).then((a) => a && SB.toast(`Sent to ${SB.many(a.told, "person", "people")}`));
    }

    // ----- files dropped or pasted, and closing
    const carries = (e) => may() && e.dataTransfer && [...e.dataTransfer.types].includes("Files");
    d.addEventListener("dragover", (e) => { if (carries(e)) { e.preventDefault(); d.classList.add("drop"); } });
    d.addEventListener("dragleave", (e) => { if (!d.contains(e.relatedTarget)) d.classList.remove("drop"); });
    d.addEventListener("drop", (e) => { if (carries(e)) { e.preventDefault(); d.classList.remove("drop"); send_files([...e.dataTransfer.files]); } });
    // (Word and Excel put a picture beside the words they copy: in a field for text, the words are meant.)
    d.addEventListener("paste", (e) => { const c = e.clipboardData, all = [...(c ? c.files : [])]; if (all.length && !(e.target.matches("input, textarea") && c.types.includes("text/plain"))) { e.preventDefault(); send_files(all); } });
    const unsent = () => !!(writing && text.querySelector("textarea") && text.querySelector("textarea").value !== had.description) || say.value.trim();
    d.addEventListener("cancel", async (e) => { if (unsent()) { e.preventDefault(); ask(); } });
    let asking = false;
    const sureToLeave = async () => { if (asking) return false; asking = true; const yes = await SB.sure("Close this card?", "What you wrote isn't saved yet.", "Close without saving"); asking = false; if (yes) thrown = true; return yes; };
    const ask = async () => { if (await sureToLeave()) me.close(); };
    d.addEventListener("pointerdown", (e) => { if (e.target !== d) return; const r = d.getBoundingClientRect(); if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) me.leave(); });
    // (Left in another way, with Back or a link: what was written is there again when the card is opened.)
    const leaving = (e) => { if (unsent()) e.preventDefault(); };
    addEventListener("beforeunload", leaving);
    d.addEventListener("close", () => { removeEventListener("beforeunload", leaving); const w = writing && text.querySelector("textarea"), changed = w && w.value !== had.description; if (!thrown && unsent()) drafts.set(mine, { said: say.value, text: changed ? w.value : null, had }); else drafts.delete(mine); d.remove(); if (SB.card === me) SB.card = null; SB.titled(); if (!silent) back(); });
    document.body.append(d);
    d.showModal();
    draw();
    const left_ = may() && drafts.get(mine);
    if (left_) { say.value = left_.said; if (left_.text != null) { editText(left_); draw(); } SB.toast("What you were writing here is still there", "It isn't sent yet.", "news"); }
    d.focus();
    document.title = `${k.title} - Staff Board`;
    // Its notices are read now.
    if (SB.S.unread) SB.api("/api/notices").then((n) => n.notices.filter((x) => !x.read && x.link.endsWith(`/c/${id}`)).forEach((x) => SB.read(x.id))).catch(() => {});
  };
})();
