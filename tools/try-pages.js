// Uses every page the way people do, in browsers nobody sees: node tools/try-pages.js
//
// Four parts run side by side: one person and a card; two people at once, and a phone; every page at
// every size; and what was once wrong or is newer. One alone: node tools/try-pages.js people
"use strict";
const path = require("path");
const { spawn } = require("child_process");
const { wait, until, check, whenBad, same, trial, serve, Person, team, browser, PASSWORD, root } = require("./trial.js");

const PARTS = {};
const noErrors = async (aina, ...pages) => check("no page had an error", async () => {
    // (The browser itself writes a line for each answer that says no; those were meant.)
    const real = pages.flatMap((p) => p.problems).filter((p) => !/Failed to load resource.*(403|404|409|401|400 .*api\/ai)/.test(p));
    if (real.length) throw new Error([...new Set(real)].join("\n"));
    same(await aina.ask("/api/settings/problems"), [], "the list of problems");
  });
const pictures = (pages) => whenBad(async (n) => { for (const [name, p] of Object.entries(pages)) if (p) await p.picture(path.join(process.env.TRIAL_PICTURES || path.join(root, "target", "trial"), `${name} ${n}.png`)); });

PARTS.cards = async (dir) => {
  const [s, b] = await Promise.all([serve(dir, 18771), browser(dir)]);
  const A = await b.page(s.at), aina = new Person(s.at);
  pictures({ A });
  await check("setting it up, by hand", async () => {
    await A.go("/");
    await A.see(".door h1", "Set up Staff Board");
    for (const [n, v] of [["team", "Trial team"], ["name", "Aina Trial"], ["username", "aina"], ["password", PASSWORD], ["twice", PASSWORD]]) { await A.click(`input[name=${n}]`); await A.type(v); }
    await A.click(".door button", "Start");
    await A.see(".head h1", "Boards");
  });
  await aina.ask("/api/login", { username: "aina", password: PASSWORD });
  let board, lists;
  await check("making a board", async () => {
    await A.click(".tile.new");
    await A.type("Yard work");
    await A.click("dialog button", "Make the board");
    await A.see(".board-head h1", "Yard work");
    board = (await aina.ask("/api/boards")).find((x) => x.name === "Yard work").id;
    lists = (await aina.ask(`/api/boards/${board}`)).lists;
    same(lists.map((l) => l.name), ["To do", "In progress", "Done"]);
  });
  await check("adding cards one after the other", async () => {
    await A.click(".list .add");
    for (const t of ["Order cones", "Check the rig", "Call the client"]) { await A.type(t); await A.key("Enter"); await A.see(".card", t); }
    await A.key("Escape");
    await A.gone(".composer textarea");
  });
  const order = async () => { const n = await aina.ask(`/api/boards/${board}`); return n.lists.map((l) => n.cards.filter((k) => k.list === l.id).map((k) => k.title)); };
  await check("moving a card with the mouse, to another list and within one", async () => {
    const to = await A.spot(".list[data-list]", "In progress");
    await A.drag(await A.spot(".card", "Check the rig"), { x: to.x, y: to.top + 70 });
    await until("it is moved", async () => JSON.stringify(await order()) === '[["Order cones","Call the client"],["Check the rig"],[]]');
    const over = await A.spot(".card", "Order cones");
    await A.drag(await A.spot(".card", "Call the client"), { x: over.x, y: over.top - 4 });
    await until("it is first", async () => JSON.stringify(await order()) === '[["Call the client","Order cones"],["Check the rig"],[]]');
    await wait(250);
    same(await A.run(() => location.pathname), `/b/${board}`, "a drag isn't a press: the page");
    same(await A.run(() => document.querySelectorAll(".ghost, .gone").length), 0, "what is left of the drag");
  });
  await check("moving a list", async () => {
    const from = await A.spot(".list-head h2", "Done"), to = await A.spot(".list[data-list]", "To do");
    await A.drag({ x: from.left + 8, y: from.y }, { x: to.left + 30, y: from.y });
    await until("it is moved", async () => same((await aina.ask(`/api/boards/${board}`)).lists.map((l) => l.name), ["Done", "To do", "In progress"]));
  });
  await check("Escape puts a card back", async () => {
    const f = await A.spot(".card", "Order cones");
    await A.mouse("mousePressed", f.x, f.y, 1);
    for (let i = 1; i < 8; i++) await A.mouse("mouseMoved", f.x + i * 30, f.y, 1);
    await A.see(".ghost");
    await A.key("Escape");
    await A.gone(".ghost");
    await A.mouse("mouseReleased", f.x + 210, f.y);
    await wait(150);
    same(await order(), [[], ["Call the client", "Order cones"], ["Check the rig"]]);
  });
  let card;
  await check("a card: title, description, checklist, comment", async () => {
    await A.click(".card .t span", "Check the rig");
    await A.see("dialog.card-dlg h3", "Description");
    card = +(await A.run(() => location.pathname.split("/").pop()));
    await A.click(".write-here"); await A.type("Look at the **brakes**\n- front\n- back"); await A.click(".sec .btn", "Save");
    await A.see(".sec strong, .sec b", "brakes"); await A.see(".sec li", "back");
    await A.click(".card-top .icon-btn[aria-label^=Menu]"); await A.click(".pop button", "Add a checklist");
    await A.see("dialog textarea[name=items]"); await A.click("textarea[name=items]"); await A.type("Oil\nTyres"); await A.click("dialog:not(.card-dlg) button", "Add");
    await A.click(".item label", "Oil");
    await A.see(".sec .muted", "1 of 2");
    await A.click("input[placeholder='Add an item']"); await A.type("Lights"); await A.key("Enter"); await A.see(".item", "Lights");
    await A.type("Horn"); await A.key("Enter"); await A.see(".item", "Horn");
    await A.click(".talk textarea"); await A.type("All good so far"); await A.key("Enter", 2);
    await A.see(".said", "All good so far");
    const k = await aina.ask(`/api/cards/${card}`);
    same([k.checklists[0].items.map((i) => [i.text, i.done]), k.comments[0].text], [[["Oil", true], ["Tyres", false], ["Lights", false], ["Horn", false]], "All good so far"]);
  });
  await check("a file, dropped on the card", async () => {
    await A.run(() => { const d = document.querySelector("dialog.card-dlg"), t = new DataTransfer(); t.items.add(new File(["a plan"], "plan <1>.txt", { type: "text/plain" })); d.dispatchEvent(new DragEvent("drop", { dataTransfer: t, bubbles: true, cancelable: true })); });
    await A.see(".file", "plan <1>.txt");
    const f = (await aina.ask(`/api/cards/${card}`)).files[0], r = await aina.raw(`/files/${f.id}`);
    same([await r.text(), /attachment/.test(r.headers.get("content-disposition"))], ["a plan", true]);
  });
  await check("a date, with the quick choices", async () => {
    await A.click(".facts .plus[title='Set due']"); await A.click("dialog:not(.card-dlg) .chip", "Tomorrow"); await A.click("dialog:not(.card-dlg) button", "Save");
    await A.see(".facts .due", "Tomorrow");
  });
  await check("the description someone else changed isn't lost", async () => {
    await A.click(".sec-head .btn", "Edit");
    await aina.ask(`/api/cards/${card}`, { description: "Changed by someone else", version: (await aina.ask(`/api/cards/${card}`)).version });
    await A.see(".sec .alert", "Someone else changed");
    await A.click(".sec textarea"); await A.type("Mine. "); await A.click(".sec .btn", "Save");
    await A.see(".toast.bad");
    same(await A.run(() => document.querySelector(".sec textarea").value.includes("Mine.")), true, "what was typed is still there");
    await A.click(".sec .btn", "Cancel"); await A.click("dialog:not(.card-dlg) button", "Throw away");
    await A.see(".sec", "Changed by someone else");
  });
  await check("Back closes a card, and Forward opens it", async () => {
    await A.key("Escape"); await A.gone("dialog.card-dlg");
    await until("the address is the board's", () => A.run((x) => location.pathname === x, `/b/${board}`));
    await A.run(() => history.forward()); await A.see("dialog.card-dlg h3", "Description");
    await A.run(() => history.back()); await A.gone("dialog.card-dlg");
  });

  await noErrors(aina, A);
};

/** A board with cards, made without the pages. */
async function yard(s) {
  const { id } = await s.aina.ask("/api/boards", { name: "Yard work", colour: "blue", open_to_all: true, lists: ["Done", "To do", "In progress"] }), lists = (await s.aina.ask(`/api/boards/${id}`)).lists;
  const cards = {};
  for (const [l, t] of [[1, "Call the client"], [1, "Order cones"], [2, "Check the rig"]]) cards[t] = (await s.aina.ask(`/api/lists/${lists[l].id}/cards`, { title: t })).id;
  return { board: id, lists, cards };
}

PARTS.people = async (dir) => {
  const [s, b] = await Promise.all([team(dir, 18772), browser(dir)]), { aina, ben } = s;
  const { board, lists } = await yard(s), first = { id: ben.id };
  const A = await b.page(s.at), B = await b.page(s.at);
  pictures({ A, B });
  const order = async () => { const n = await aina.ask(`/api/boards/${board}`); return n.lists.map((l) => n.cards.filter((k) => k.list === l.id).map((k) => k.title)); };
  await check("signing in, and the page that was asked for", async () => {
    await aina.ask("/api/people/" + ben.id, { name: "Ben Trial" });
    const again = await aina.ask("/api/people/" + ben.id, { reset: true });
    await B.go(`/b/${board}`);
    await B.click("input[name=username]"); await B.type("ben"); await B.click("input[name=password]"); await B.type(again.password); await B.click(".door button", "Sign in");
    await B.see(".door h1", "Choose your own password");
    for (const [n, v] of [["old", again.password], ["new", PASSWORD], ["twice", PASSWORD]]) { await B.click(`input[name=${n}]`); await B.type(v); }
    await B.click(".door button", "Save it");
    await B.see(".board-head h1", "Yard work");
    await ben.ask("/api/login", { username: "ben", password: PASSWORD });
    await A.enter("aina"); await A.go(`/b/${board}`);
    // (A new kind of device is told to the person themselves.)
    same((await ben.ask("/api/notices")).notices.filter((n) => n.kind === "security").length, 1, "notices of the sign-in");
    await ben.ask("/api/notices/read", { up_to: 1e9 });
  });
  await check("what one does, the other sees at once", async () => {
    const from = await A.spot(".card", "Order cones"), to = await A.spot(".list[data-list]", "Done"), t = Date.now();
    await A.drag(from, { x: to.x, y: to.top + 60 });
    await until("Ben sees it", () => B.run((l) => !!document.querySelector(`[data-list="${l}"] .card`), lists[2].id), 3000);
    console.log(`       (within ${Date.now() - t} ms, the drag included)`);
  });
  await check("being given a card, and mentioned, shows a message and counts", async () => {
    const id = (await aina.ask(`/api/boards/${board}`)).cards.find((k) => k.title === "Call the client").id;
    await aina.ask(`/api/cards/${id}`, { people: [first.id] });
    await B.see(".toast.news", "Call the client"); await B.see("[data-unread]", "1");
    await A.click(".card .t span", "Call the client"); await A.click(".talk textarea"); await A.type("Can you, @be"); await A.see(".mentions button, .pop button", "Ben"); await A.key("Enter"); await A.type("today?"); await A.key("Enter", 2);
    await B.see("[data-unread]", "2");
    same((await aina.ask(`/api/cards/${id}`)).comments[0].text, "Can you, @ben today?");
    await B.click(".toast.news"); await B.see("dialog.card-dlg", "Can you, @ben today?");
    await until("they count as read", async () => (await ben.ask("/api/notices")).unread === 0);
    await A.key("Escape"); await B.key("Escape"); await B.gone("dialog.card-dlg");
  });
  await check("a board kept to some disappears for the others at once", async () => {
    await aina.ask(`/api/boards/${board}`, { open_to_all: false });
    await until("Ben is back at the boards", () => B.run(() => location.pathname === "/"));
    await ben.refused(`/api/boards/${board}`, undefined, 404);
    await aina.ask(`/api/boards/${board}/people`, { person: first.id, role: "viewer" });
    await B.see(".tile", "Yard work"); await B.click(".tile", "Yard work"); await B.see(".board-head .chip", "Only to look at");
    same(await B.run(() => document.querySelectorAll(".list .add, .card .done-btn").length), 0, "ways to change it");
    await ben.refused(`/api/lists/${lists[0].id}/cards`, { title: "No" }, 403);
    await aina.ask(`/api/boards/${board}/people`, { person: first.id, role: "member" });
    await B.see(".list .add");
    // (Whoever can't see a board any more is taken off its cards.)
    const { id, people } = (await aina.ask(`/api/boards/${board}`)).cards.find((k) => k.title === "Call the client");
    same(people, []); await aina.ask(`/api/cards/${id}`, { people: [first.id] }); await B.see(".card .avs");
  });
  await check("searching, and My work", async () => {
    await B.key("k", 2); await B.type("client"); await B.see(".find .rows a", "Call the client"); await B.key("Enter"); await B.see("dialog.card-dlg h3", "Description"); await B.key("Escape"); await B.gone("dialog.card-dlg");
    await B.click(".side a", "My work"); await B.see(".rows a", "Call the client"); await B.click(".rows .done-btn"); await B.see(".toast", "Completed"); await B.see(".empty", "Nothing is waiting");
  });
  await check("the filter", async () => {
    await A.click(".board-head .btn", "Filter"); await A.click(".pop input"); await A.type("cones"); await A.gone(".card", "Call the client"); await A.key("Escape"); await A.click(".board-head .btn", "Show all"); await A.see(".card", "Call the client");
  });

  await check("on a phone: a finger held on a card moves it, a swipe doesn't", async () => {
    await B.size(390, 800, true); await B.go(`/b/${board}`);
    await B.see(".bottom"); await B.see(".tabs button.on");
    await aina.ask(`/api/lists/${lists[1].id}/cards`, { title: "Second one" });
    await B.click(".tabs button", "To do"); await wait(500);
    await B.see(".card", "Second one");
    const before = JSON.stringify(await order()), c = await B.spot(".card", "Second one");
    await B.touch("touchStart", c.x, c.y); for (let i = 1; i < 8; i++) { await B.touch("touchMove", c.x, c.y - i * 12); await wait(10); } await B.touch("touchEnd"); await wait(400);
    same(JSON.stringify(await order()), before, "after a swipe the order");
    const f = await B.spot(".card", "Second one"), up = await B.spot(".card", "Call the client");
    await B.touch("touchStart", f.x, f.y); await wait(420); await B.see(".ghost");
    for (let i = 1; i <= 10; i++) { await B.touch("touchMove", f.x, f.y + ((up.top - 6 - f.y) * i) / 10); await wait(16); }
    await B.touch("touchEnd");
    await until("it is first", async () => (await order())[1][0] === "Second one");
    // To the next list: held at the edge until that list comes.
    const g = await B.spot(".card", "Second one");
    await B.touch("touchStart", g.x, g.y); await wait(420);
    for (let i = 1; i <= 8; i++) { await B.touch("touchMove", g.x + ((375 - g.x) * i) / 8, g.y); await wait(16); }
    await until("the next list comes", () => B.run((l) => !!document.querySelector(`[data-list="${l}"] .gone`), lists[2].id), 5000);
    await B.touch("touchEnd");
    await until("it is there", async () => (await order())[2].includes("Second one"));
    await wait(400); same(await B.run(() => document.querySelectorAll("dialog").length), 0, "opened cards");
  });
  await noErrors(aina, A, B);
};

PARTS.sizes = async (dir) => {
  const [s, b] = await Promise.all([team(dir, 18773), browser(dir)]), { aina } = s;
  const { board, cards } = await yard(s), card = cards["Check the rig"], all = [];
  await aina.ask(`/api/cards/${card}`, { description: "A long address: https://example.com/" + "a-very-long-part-of-an-address".repeat(6), due: "2030-01-02T09:30", people: [1, s.ben.id], start: "2030-01-01" });
  await aina.ask(`/api/cards/${card}/links`, { link: "https://example.com/plan", name: "The plan " + "with a long name ".repeat(8) });
  await aina.ask(`/api/cards/${card}/comments`, { text: "word".repeat(60) });
  await aina.ask("/api/devices/test", {});
  await check("no page is wider than its screen, from a small phone to a large screen", async () => {
    const wide = [];
    // (Each size in a page of its own, side by side.)
    await Promise.all([[340, 640, true], [390, 844, true], [768, 1024, true], [1024, 768, true], [1360, 860, false]].map(async ([w, h, phone]) => {
      const A = await b.page(s.at);
      all.push(A);
      await A.cookie(aina.cookie); await A.size(w, h, phone);
      for (const p of ["/", `/b/${board}`, `/b/${board}/c/${card}`, "/mine", "/calendar", "/news", "/settings", ...["account", "notifications", "calendar", "ai", "people", "import", "outside", "iphone", "computers", "backup", "security", "problems", "about"].map((x) => `/settings/${x}`)]) {
        await A.go(p); await wait(60);
        const over = await A.run(() => { const seen = []; if (document.documentElement.scrollWidth > innerWidth) seen.push(`page ${document.documentElement.scrollWidth}`); for (const s of document.querySelectorAll(".scroll, dialog, .panel")) if (s.scrollWidth > s.clientWidth + 1) seen.push(`${s.className || s.tagName} ${s.scrollWidth} in ${s.clientWidth}`); const bad = document.querySelector(".here .alert.bad"); if (bad) seen.push(bad.textContent);
          if (/\[object|undefined|NaN/.test(document.body.innerText)) seen.push(`says “${document.body.innerText.match(/.{0,30}(\[object|undefined|NaN).{0,30}/)[0]}”`);
          // Words squeezed into a column of a letter or two.
          for (const e of document.querySelectorAll(".here *, dialog *")) { if (![...e.childNodes].some((c) => c.nodeType === 3 && c.data.trim().length > 12) || !e.getClientRects().length) continue; const q = e.getBoundingClientRect(); if (q.width < 60 && q.height > 3 * q.width && getComputedStyle(e).position !== "absolute") seen.push(`squeezed to ${Math.round(q.width)}: ${e.textContent.trim().slice(0, 30)}`); }
          return seen; });
        if (over.length) wide.push(`${w} ${p}: ${over.join(", ")}`);
      }
    }));
    if (wide.length) throw new Error(wide.join("\n"));
  });
  await noErrors(aina, ...all);
};

PARTS.more = async (dir) => {
  const [s, b] = await Promise.all([team(dir, 18774), browser(dir)]), { aina, ben } = s, { board, lists, cards } = await yard(s), A = await b.page(s.at);
  pictures({ A });
  const open = async (id) => { await A.go(`/b/${board}/c/${id}`); await A.see("dialog.card-dlg h3", "Description"); }, get = (id) => aina.ask(`/api/cards/${id}`), titles = async (l) => (await aina.ask(`/api/boards/${board}`)).cards.filter((k) => k.list === l).map((k) => k.title);
  const menu = async (at, item) => { await A.click(at); await A.click(".pop button", item); };
  const rig = cards["Check the rig"], cones = cards["Order cones"];
  await aina.ask(`/api/boards/${board}/labels`, { name: "Urgent", colour: "rose" });
  await A.cookie(aina.cookie);
  await check("the filter shows labels and people as buttons, and Escape closes it after a press", async () => {
    await A.go(`/b/${board}`); await A.click(".board-head .btn", "Filter"); await A.see(".pop .opt", "Urgent"); await A.see(".pop .opt", "Ben Trial");
    same(await A.run(() => /\[object/.test(document.body.innerText)), false);
    await A.click(".pop .opt", "Urgent"); await A.see(".board-head .btn", "Filtered"); await A.key("Escape"); await A.gone(".pop"); await A.click(".board-head .btn", "Show all"); await A.see(".card", "Order cones");
  });
  await check("a new card with Done, and a list with Done, keep what was typed", async () => {
    await A.click(".list .add"); await A.type("Typed, then Done"); await A.click(".composer button", "Done"); await A.see(".card", "Typed, then Done"); await A.gone(".composer textarea");
    await A.click(".list.new button"); await A.type("Later"); await A.click(".composer button", "Done"); await A.see(".list-head h2", "Later");
  });
  await check("shortcuts: help, new card, complete, move to a place on another board", async () => {
    await A.run(() => document.activeElement.blur());
    await A.key("?"); await A.see("dialog h2", "Keyboard shortcuts"); await A.key("Escape"); await A.gone("dialog");
    await A.run((k) => document.querySelector(`[data-card="${k}"]`).focus(), rig); await A.key("c"); await until("completed", async () => (await get(rig)).done); await A.key("c"); await until("open again", async () => !(await get(rig)).done);
    const other = await aina.ask("/api/boards", { name: "Workshop", colour: "green", open_to_all: true, lists: ["Bench"] }), bench = (await aina.ask(`/api/boards/${other.id}`)).lists[0].id;
    for (const title of ["First", "Second"]) await aina.ask(`/api/lists/${bench}/cards`, { title });
    await A.key("m"); await A.see("dialog select[name=board]");
    const choose = (name, words) => A.run((n, w) => { const e = document.querySelector(`dialog select[name=${n}]`); e.selectedIndex = [...e.options].findIndex((o) => o.textContent.includes(w)); e.dispatchEvent(new Event("change", { bubbles: true })); }, name, words);
    await choose("board", "Workshop"); await until("its lists", () => A.run(() => document.querySelector("dialog select[name=list]").textContent === "Bench")); await choose("before", "Below First"); await A.click("dialog button", "Move");
    await until("it is there, second", async () => JSON.stringify((await aina.ask(`/api/boards/${other.id}`)).cards.map((k) => k.title)) === '["First","Check the rig","Second"]');
    await A.gone(".card", "Check the rig"); await aina.ask(`/api/cards/${rig}`, { list: lists[1].id });
  });
  await check("what isn't sent: Close asks, Back keeps it", async () => {
    await A.go(`/b/${board}`); await A.click(".card .t span", "Order cones"); await A.see("dialog.card-dlg"); await A.click(".talk textarea"); await A.type("Half a sent");
    await A.click(".card-top .icon-btn[aria-label=Close]"); await A.see("dialog h2", "Close this card?"); await A.click("dialog:not(.card-dlg) button", "Cancel"); await A.see("dialog.card-dlg");
    await A.run(() => history.back()); await A.gone("dialog.card-dlg"); await A.click(".card .t span", "Order cones"); await A.see(".toast", "still there");
    same(await A.run(() => document.querySelector(".talk textarea").value), "Half a sent"); await A.click(".talk textarea"); await A.key("Enter", 2); await A.see(".said", "Half a sent"); await A.key("Escape"); await A.gone("dialog.card-dlg");
  });
  await check("Back with a window open over a card closes only that", async () => {
    await A.click(".card .t span", "Order cones"); await menu(".card-top .icon-btn[aria-label^=Menu]", "Add a checklist"); await A.see("dialog textarea[name=items]");
    await A.run(() => history.back()); await A.gone("dialog textarea[name=items]"); await A.see("dialog.card-dlg"); same(await A.run(() => location.pathname), `/b/${board}/c/${cones}`);
  });
  await check("messages are in the window on top, and can be pressed there", async () => { await A.run(() => { SB.toast("Hello"); }); same(await A.run(() => !!document.querySelector("dialog.card-dlg .toast")), true); });
  await check("the description is saved although the date changed meanwhile", async () => {
    await A.click(".write-here"); await A.type("Two rows of ten"); await aina.ask(`/api/cards/${cones}`, { due: "2030-03-04" }); await A.see(".facts .due", "Mar"); await A.click(".sec .btn", "Save"); await A.see(".sec .text", "Two rows of ten");
  });
  await check("a repeating card comes back when it is completed", async () => {
    await A.click(".facts button", "No"); await A.click(".pop button", "Every two weeks"); await A.see(".facts button", "Every two weeks"); await A.click(".card-title .done-btn"); await until("the next one", async () => (await aina.ask(`/api/boards/${board}`)).cards.some((k) => k.title === "Order cones" && k.id !== cones && k.due === "2030-03-18" && k.repeats));
  });
  await check("a checklist: put in order, and made a card", async () => {
    await aina.ask(`/api/cards/${cones}/checklists`, { name: "Parts", items: ["One", "Two", "Three"] }); await A.see(".item", "Three");
    await menu(".item .icon-btn[aria-label='Menu of Three']", "Move up"); await until("moved", async () => same((await get(cones)).checklists[0].items.map((i) => i.text), ["One", "Three", "Two"]));
    await menu(".item .icon-btn[aria-label='Menu of One']", "Make it a card"); await until("a card", async () => (await titles(lists[1].id)).includes("One")); same((await get(cones)).checklists[0].items.length, 2);
  });
  await check("files one by one: a large one is refused in the page, the others arrive; a picture is shown", async () => {
    await A.run(() => { const d = document.querySelector("dialog.card-dlg"), t = new DataTransfer(), png = Uint8Array.from(atob("iVBORw0KGgoAAAANSUhEUgAAAAoAAAAKCAYAAACNMs+9AAAAFUlEQVR42mP8z8BQz0AEYBxVSF+FABJADveWkH6oAAAAAElFTkSuQmCC"), (c) => c.charCodeAt(0)); t.items.add(new File([png], "red.png", { type: "image/png" })); t.items.add(new File([new Uint8Array(51 * 1024 * 1024)], "film.mov")); t.items.add(new File(["words"], "note.txt", { type: "text/plain" })); d.dispatchEvent(new DragEvent("drop", { dataTransfer: t, bubbles: true, cancelable: true })); });
    await A.see(".toast.bad", "film.mov is too large"); await A.see(".file", "note.txt"); same((await get(cones)).files.map((f) => f.name).sort(), ["note.txt", "red.png"]);
    await A.click(".file button.pic"); await A.see("dialog.pic-dlg img"); await A.key("Escape"); await A.gone("dialog.pic-dlg"); await A.see("dialog.card-dlg");
  });
  await check("words and a picture together, pasted into a field, are words", async () => {
    await A.click(".talk textarea");
    same(await A.run(() => { const c = new DataTransfer(); c.setData("text/plain", "Some words"); c.items.add(new File(["x"], "x.png", { type: "image/png" })); return document.querySelector(".talk textarea").dispatchEvent(new ClipboardEvent("paste", { clipboardData: c, bubbles: true, cancelable: true })); }), true, "left to the browser");
  });
  await check("a card is copied, archived and deleted for good", async () => {
    await menu(".card-top .icon-btn[aria-label^=Menu]", "Copy"); await A.see("dialog input[name=title]"); await A.click("dialog:not(.card-dlg) button", "Copy"); await A.see(".toast", "The card is copied");
    await menu(".card-top .icon-btn[aria-label^=Menu]", "Archive"); await A.gone("dialog.card-dlg"); await A.click(".board-head .icon-btn[aria-label='Menu of the board']"); await A.click(".pop button", "Archived items"); await A.see("dialog .rows", "Order cones"); await A.click("dialog .icon-btn[aria-label^='Delete Order cones']"); await A.click("dialog button", "Delete it"); await A.see("dialog", "Nothing is archived"); await aina.refused(`/api/cards/${cones}`, undefined, 404); await A.key("Escape"); await A.gone("dialog");
  });
  await check("a list: sorted, and all its cards moved", async () => {
    await A.click(`[data-list="${lists[1].id}"] .list-head .icon-btn`); await A.click(".pop button", "Sort the cards"); await A.click(".pop button", "Title"); await until("sorted", async () => { const t = await titles(lists[1].id); return t.length > 2 && JSON.stringify(t) === JSON.stringify([...t].sort()); });
    const n = (await titles(lists[1].id)).length; await A.click(`[data-list="${lists[1].id}"] .list-head .icon-btn`); await A.click(".pop button", "Move all cards"); await A.click("dialog button", "Move"); await until("moved", async () => (await titles(lists[1].id)).length === 0 && (await titles(lists[0].id)).length >= n);
  });
  await check("a board: saved as a table, copied, closed and deleted for good", async () => {
    const r = await aina.raw(`/api/boards/${board}/table`); same([r.status, /attachment/.test(r.headers.get("content-disposition")), (await r.text()).includes("Typed, then Done")], [200, true, true]);
    await A.click(".board-head .icon-btn[aria-label='Menu of the board']"); await A.click(".pop button", "Copy this board"); await A.click("dialog button", "Copy"); await A.see(".board-head h1", "Yard work (copy)"); const copy = +(await A.run(() => location.pathname.split("/").pop()));
    await A.click(".board-head .icon-btn[aria-label='Menu of the board']"); await A.click(".pop button", "Close this board"); await A.click("dialog button", "Close the board"); await A.see(".head h1", "Boards"); await A.click(".head button", "Closed boards"); await A.click("dialog .icon-btn[aria-label^='Delete Yard work (copy)']"); await A.see("dialog", "for good?"); await A.type("Yard work (copy)"); await A.click("dialog button", "Delete it"); await A.see(".toast", "The board is deleted"); await aina.refused(`/api/boards/${copy}`, undefined, 404);
  });
  await check("the calendar's address, an assistant with the password, and the security record", async () => {
    await A.go("/settings/calendar"); await A.click(".panel button", "Make an address"); const at = await until("the address", () => A.run(() => (document.querySelector("dialog .copy") || {}).textContent)), ics = await fetch(at.match(/https?:\S+\.ics/)[0].replace(/^https?:\/\/[^/]+/, s.at)); same([ics.status, (await ics.text()).startsWith("BEGIN:VCALENDAR")], [200, true]); await A.click("dialog button", "Done");
    await A.go("/settings/ai"); await A.click("input[name=name]"); await A.type("Laptop"); await A.click("input[name=password]"); await A.type("wrong words here"); await A.click(".panel button", "Make a key"); await A.see(".toast.bad"); await A.click("input[name=password]"); await A.run(() => document.querySelector("input[name=password]").select()); await A.type(PASSWORD); await A.click(".panel button", "Make a key"); await A.see("dialog h2", "Your key"); await A.click("dialog button", "Done");
    await A.go("/settings/security"); await A.see(".rows", "signed in"); await A.see(".rows", "Ben Trial");
  });
  await check("a page of settings being filled in isn't drawn over", async () => { await A.go("/settings/outside"); await A.click("input[name=outside_host]"); await A.type("board.exam"); await A.click(".here h1"); await wait(5600); same(await A.run(() => document.querySelector("input[name=outside_host]").value), "board.exam"); });
  await check("signing in as someone else shows nothing of before", async () => { await A.go("/mine"); await aina.ask("/api/logout", {}); await A.run(() => SB.boot()); await A.see(".door h1", "Sign in"); await A.click("input[name=username]"); await A.type("ben"); await A.click("input[name=password]"); await A.type(PASSWORD); await A.click(".door button", "Sign in"); await A.see(".head h1", "My work"); same(await A.run(() => SB.S.me.name), "Ben Trial"); });
  await aina.ask("/api/login", { username: "aina", password: PASSWORD });
  await noErrors(aina, A);
};

const asked = process.argv[2];
if (asked) trial(`The pages, ${asked}`, PARTS[asked]);
else Promise.all(Object.keys(PARTS).map((p) => new Promise((done) => { let out = ""; const c = spawn(process.execPath, [__filename, p], { windowsHide: true }); c.stdout.on("data", (d) => { out += d; }); c.stderr.on("data", (d) => { out += d; }); c.on("close", (code) => { console.log(out); done(code); }); }))).then((codes) => process.exit(codes.some(Boolean) ? 1 : 0));
