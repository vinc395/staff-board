// Prints the user guide: node docs/guide/make-pdf.js   -> docs/Staff-Board-User-Guide.pdf
// (Needs Edge. The pictures are made by take-pictures.js.)
"use strict";
const { spawnSync } = require("child_process");
const fs = require("fs");
const os = require("os");
const path = require("path");

const root = path.join(__dirname, "..", ".."), out = path.join(root, "docs", "Staff-Board-User-Guide.pdf");
const version = /^version\s*=\s*"([^"]+)"/m.exec(fs.readFileSync(path.join(root, "Cargo.toml"), "utf8"))[1];
const edge = [process.env["ProgramFiles(x86)"], process.env.ProgramFiles].map((d) => path.join(d || "", "Microsoft", "Edge", "Application", "msedge.exe")).find((p) => fs.existsSync(p));
if (!edge) { console.error("make-pdf: Microsoft Edge isn't here"); process.exit(1); }
const own = fs.mkdtempSync(path.join(os.tmpdir(), "staff-board guide ")), page = path.join(own, "guide.html"), made = path.join(own, "guide.pdf");
// (Whole addresses for the pictures, and none for the chapters: links inside the guide stay inside it,
// and the folder it was made in isn't written into it.)
const base = `file:///${__dirname.replace(/\\/g, "/").replace(/ /g, "%20")}/`;
fs.writeFileSync(page, fs.readFileSync(path.join(__dirname, "guide.html"), "utf8").replaceAll("{{version}}", version).replace(/(src|href)="(?!#|https?:)/g, `$1="${base}`));
spawnSync(edge, ["--headless=new", `--user-data-dir=${path.join(own, "edge")}`, "--no-first-run", "--allow-file-access-from-files", "--no-pdf-header-footer", `--print-to-pdf=${made}`, page], { timeout: 60000, windowsHide: true });
if (!fs.existsSync(made)) { console.error("make-pdf: nothing was printed"); process.exit(1); }
fs.copyFileSync(made, out);
try { fs.rmSync(own, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }); } catch (_) { /* Edge is still closing */ }
console.log(`${path.relative(root, out)}: ${(fs.statSync(out).size / 1048576).toFixed(1)} MB`);
