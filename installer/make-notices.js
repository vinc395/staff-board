// Writes docs/THIRD-PARTY.txt: every open-source part inside the programs, with its licence.
// Run from anywhere: node installer/make-notices.js   (needs cargo, and the parts downloaded)
// It stops with an error when a part has no licence, or one that isn't on the list below, so a new
// part is looked at before it is shipped.
"use strict";
const fs = require("fs");
const path = require("path");
const { execFileSync } = require("child_process");

const root = path.join(__dirname, "..");
// Licences that let a program be passed on when their text and notices come along.
const FINE = ["MIT", "MIT-0", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "0BSD", "CC0-1.0", "Unlicense", "BSL-1.0", "Unicode-3.0", "MPL-2.0", "CDLA-Permissive-2.0"];

const meta = JSON.parse(execFileSync("cargo", ["metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-msvc"], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 }));
const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
const packages = new Map(meta.packages.map((p) => [p.id, p]));

// What is really in the programs: not what only the tests use.
const seen = new Set();
const walk = (id) => {
  if (seen.has(id)) return;
  seen.add(id);
  for (const d of nodes.get(id).deps) if (d.dep_kinds.some((k) => k.kind !== "dev")) walk(d.pkg);
};
meta.workspace_members.forEach(walk);
const parts = [...seen].map((id) => packages.get(id)).filter((p) => p.source).sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));

const licenceFiles = (dir) => fs.readdirSync(dir).filter((f) => /^(licen[cs]e|copying|notice|copyright|unlicense)/i.test(f) && fs.statSync(path.join(dir, f)).isFile()).map((f) => path.join(dir, f));
const texts = new Map();
const add = (file, who) => {
  const text = fs.readFileSync(file, "utf8").replace(/\r\n/g, "\n").trim();
  if (!text) return;
  const same = text.replace(/\s+/g, " ");
  if (!texts.has(same)) texts.set(same, { text, who: [] });
  texts.get(same).who.push(who);
};

const wrong = [];
const rows = parts.map((p) => {
  const licence = (p.license || "").replace(/\s*\/\s*/g, " OR ");
  const one = (s) => FINE.includes(s.trim());
  // "A OR B": one of them is enough. "A AND B": all of them.
  const ok = (s) => {
    s = s.trim();
    if (one(s)) return true;
    const strip = s.match(/^\((.*)\)$/s);
    if (strip && balanced(strip[1])) return ok(strip[1]);
    const by = (word) => split(s, word);
    if (by(" AND ").length > 1) return by(" AND ").every(ok);
    if (by(" OR ").length > 1) return by(" OR ").some(ok);
    return false;
  };
  if (!licence || !ok(licence)) wrong.push(`${p.name} ${p.version}: ${licence || "no licence given"}`);
  for (const f of licenceFiles(path.dirname(p.manifest_path))) add(f, `${p.name} ${p.version}`);
  return `${p.name} ${p.version}`.padEnd(46) + licence;
});
function balanced(s) { let n = 0; for (const c of s) { if (c === "(") n++; if (c === ")" && --n < 0) return false; } return n === 0; }
function split(s, word) {
  const out = []; let n = 0, at = 0;
  for (let i = 0; i < s.length; i++) { if (s[i] === "(") n++; if (s[i] === ")") n--; if (!n && s.startsWith(word, i)) { out.push(s.slice(at, i)); at = i + word.length; } }
  out.push(s.slice(at));
  return out;
}
if (wrong.length) { console.error("Look at these licences first:\n  " + wrong.join("\n  ")); process.exit(1); }

const line = "=".repeat(78);
const out = [
  "OTHER PEOPLE'S WORK IN STAFF BOARD", line, "",
  "Staff Board is built with these open-source parts. They keep their own licences, which follow",
  "after the list. SQLite (inside libsqlite3-sys), which keeps the boards, is in the public domain.",
  "They are used unchanged; the source of each one is at https://crates.io/crates/ and its name.",
  "The apps for phones and tablets use only what Android and iOS bring along. Staff Board also works",
  "with two programs that are not inside it: Microsoft Edge WebView2 (to show its window) and, if you",
  "want access from outside, Cloudflare's cloudflared.", "",
  `PARTS OF THE PROGRAMS (${parts.length})`, line, ...rows, "",
  "LICENCES", line,
];
for (const { text, who } of texts.values()) out.push("", line, ...wrap(who.join(", ")), line, text);
function wrap(s) { const lines = [""]; for (const w of s.split(" ")) { if ((lines.at(-1) + " " + w).length > 100) lines.push(w); else lines[lines.length - 1] = (lines.at(-1) + " " + w).trim(); } return lines; }
fs.writeFileSync(path.join(root, "docs", "THIRD-PARTY.txt"), out.join("\r\n").replace(/\r?\n/g, "\r\n") + "\r\n");
const without = parts.filter((p) => !licenceFiles(path.dirname(p.manifest_path)).length).map((p) => p.name);
console.log(`${parts.length} parts, ${texts.size} different licence texts.${without.length ? ` Without a licence file of their own: ${without.join(", ")}.` : ""}`);
