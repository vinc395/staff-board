// The guide's pictures, from the demonstration: node docs/guide/take-pictures.js
// (Needs port 8780 and Edge. Everything on them is made up.)
"use strict";
const { spawn } = require("child_process");
const path = require("path");
const { cli, wait, until, trial, browser, closing, check } = require("../../tools/trial.js");

const img = (n) => path.join(__dirname, "img", `${n}.png`), at = "http://127.0.0.1:8780";
trial("The guide's pictures", async (dir) => {
  const p = spawn(cli, ["demo", "--no-window"], { env: { ...process.env, STAFF_BOARD_LOCAL: dir }, stdio: "ignore", windowsHide: true });
  closing.push(async () => { p.kill(); await wait(500); });
  const [b] = await Promise.all([browser(dir), until("the demonstration", async () => (await fetch(`${at}/hello`)).ok, 30000)]);
  const as = async (name, size, phone) => {
    const m = await b.page(at, size);
    if (phone) await m.size(size.width, size.height, true);
    await m.cdp("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "light" }] });
    await m.cdp("Emulation.setDeviceMetricsOverride", { ...size, deviceScaleFactor: 2, mobile: !!phone });
    await m.cdp("Page.navigate", { url: at });
    await m.see(".who-list button", name, 15000);
    await m.click(".who-list button", name);
    await m.see(".head h1", "Boards");
    m.board = (await m.run(async () => (await (await fetch("/api/boards")).json()))); m.board = (m.board.boards || m.board).find((x) => x.name === "Site operations").id;
    m.card = await m.run(async () => { const a = await (await fetch("/api/find?words=boreholes")).json(); return (a.cards || a)[0].id; });
    m.take = async (name, to) => { await m.go(to); await wait(500); await m.picture(img(name)); };
    return m;
  };
  await check("taken", async () => {
    await Promise.all([
      (async () => { const m = await as("Aina", { width: 1280, height: 760 }); await m.take("home", "/"); await m.take("board", `/b/${m.board}`); await m.take("card", `/b/${m.board}/c/${m.card}`); await m.take("calendar", "/calendar"); await m.take("ai", "/settings/ai"); })(),
      (async () => { const m = await as("Marcus", { width: 390, height: 780 }, true); await m.take("phone-board", `/b/${m.board}`); await m.take("phone-card", `/b/${m.board}/c/${m.card}`); await m.take("phone-mine", "/mine"); await m.take("phone-news", "/settings/notifications"); })(),
      (async () => { const m = await as("Priya", { width: 1024, height: 768 }, true); await m.take("tablet-board", `/b/${m.board}`); })(),
    ]);
  });
});
