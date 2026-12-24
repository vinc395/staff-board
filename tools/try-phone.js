// The Android app's connecting and listening, tried on this computer with the app's own code and a
// real server: node tools/try-phone.js (JAVA_HOME: a JDK 17 or later)
"use strict";
const { spawn, spawnSync } = require("child_process");
const fs = require("fs");
const path = require("path");
const { root, until, check, same, trial, team } = require("./trial.js");

trial("The phone", async (dir) => {
  const [s, other] = [await team(dir, 18777, ["--https-port", "18787", "--https-on", "127.0.0.1"]), await team(path.join(dir, "other"), 18778, ["--https-port", "18788", "--https-on", "127.0.0.1"])];
  const { aina, ben } = s, code = (await aina.ask("/api/settings")).computers.code, key = (await ben.ask("/api/devices", { kind: "android", name: "A phone" })).key;
  const { id: board } = await aina.ask("/api/boards", { name: "Yard", colour: "blue", open_to_all: true, lists: ["To do"] }), list = (await aina.ask(`/api/boards/${board}`)).lists[0].id;
  const java = (n) => (process.env.JAVA_HOME ? path.join(process.env.JAVA_HOME, "bin", n) : n), out = path.join(dir, "classes"), src = path.join(root, "mobile", "android", "app", "src", "main", "java", "app", "staffboard", "mobile");
  const built = spawnSync(java("javac"), ["-encoding", "UTF-8", "--release", "17", "-d", out, path.join(src, "Office.java"), path.join(src, "Line.java"), path.join(__dirname, "phone", "Trial.java")], { encoding: "utf8" });
  if (built.status !== 0) throw new Error(`javac: ${built.error || built.stderr}`);
  const p = spawn(java("java"), ["-Dstdout.encoding=UTF-8", "-cp", out, "app.staffboard.mobile.Trial", "127.0.0.1:18787", code, "127.0.0.1:18788", key], { stdio: ["ignore", "pipe", "pipe"], windowsHide: true });
  let said = "";
  p.stdout.on("data", (d) => { said += d; }); p.stderr.on("data", (d) => { said += d; });
  const ended = new Promise((r) => p.on("close", r));
  await until("it listens", () => said.includes("LISTENING") || p.exitCode !== null, 30000);
  await aina.ask(`/api/lists/${list}/cards`, { title: "Größe prüfen", people: [ben.id] });
  await check("the server knows that the phone has it", async () => { await until("said", () => said.includes("HAS")); const d = await until("nothing waits", async () => { const x = (await ben.ask("/api/devices")).devices[0]; return x.waiting === 0 && x; }); same(!!d.last_ok, true); });
  await until("it closes", () => said.includes("CLOSED") || p.exitCode !== null);
  await aina.ask(`/api/lists/${list}/cards`, { title: "After it was closed", people: [ben.id] });
  const n = await ended;
  console.log(said.trim().split("\n").filter((l) => !/^(LISTENING|HAS|CLOSED)/.test(l)).join("\n"));
  await check("the app's own code", () => same(n, 0));
  if (!fs.existsSync(out)) throw new Error("no classes");
  void other;
});
