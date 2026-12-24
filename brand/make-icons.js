// The Staff Board logo, drawn once: two lists of a board, and a person beside them.
//
//   node brand/make-icons.js
//
// writes every picture of it that the program, the phone apps and the installer use. The shapes are
// round rectangles and circles, so this file draws them itself: no other program is needed.
"use strict";
const fs = require("fs");
const path = require("path");
const zlib = require("zlib");
const root = path.join(__dirname, "..");

const RUST = "#b53501", WHITE = "#ffffff", AMBER = "#ffb866", PAPER = "#f6f5f2";
// On a square of 64: x, y, width, height, radius, colour.
const TILE = [0, 0, 64, 64, 14.5, RUST];
const MARKS = [
  [12, 14, 11.5, 36, 3.4, WHITE],
  [26.25, 14, 11.5, 24, 3.4, WHITE],
  [40.5, 14, 11.5, 11.5, 5.75, AMBER],
  [40.5, 28.5, 11.5, 21.5, 5.2, AMBER],
];

const rgb = (c) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16));
/** Whether a point is inside a round rectangle. */
function inside([x, y, w, h, r], px, py) {
  const dx = Math.max(x + r - px, px - (x + w - r), 0), dy = Math.max(y + r - py, py - (y + h - r), 0);
  return px >= x && px <= x + w && py >= y && py <= y + h && dx * dx + dy * dy <= r * r;
}
/** Paint shapes on a picture of `w` by `h`: RGBA, each point the middle of 16. */
function paint(w, h, shapes, back) {
  const out = Buffer.alloc(w * h * 4), under = back ? rgb(back) : null;
  const list = shapes.map((s) => [s, rgb(s[5])]);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
    let r = 0, g = 0, b = 0, a = 0;
    for (let k = 0; k < 16; k++) {
      const px = x + (k % 4 + 0.5) / 4, py = y + ((k >> 2) + 0.5) / 4;
      let c = under;
      for (const [s, colour] of list) if (inside(s, px, py)) c = colour;
      if (c) { r += c[0]; g += c[1]; b += c[2]; a++; }
    }
    const i = (y * w + x) * 4;
    if (a) { out[i] = Math.round(r / a); out[i + 1] = Math.round(g / a); out[i + 2] = Math.round(b / a); out[i + 3] = Math.round((a * 255) / 16); }
  }
  return out;
}
/** Shapes of the square of 64, at a size and place. */
const at = (shapes, size, dx = 0, dy = dx) => shapes.map(([x, y, w, h, r, c]) => [x, y, w, h, r].map((v) => (v * size) / 64).map((v, i) => (i === 0 ? v + dx : i === 1 ? v + dy : v)).concat(c));
const one = (shapes, colour) => shapes.map((s) => s.slice(0, 5).concat(colour));

const CRC = Array.from({ length: 256 }, (_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c >>> 0; });
function crc(b) { let c = 0xffffffff; for (const v of b) c = CRC[(c ^ v) & 255] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; }
function png(w, h, rgba, solid = false) {
  const n = solid ? 3 : 4, rows = Buffer.alloc(h * (w * n + 1));
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) rgba.copy(rows, y * (w * n + 1) + 1 + x * n, (y * w + x) * 4, (y * w + x) * 4 + n);
  const part = (name, data) => { const b = Buffer.alloc(12 + data.length); b.writeUInt32BE(data.length, 0); b.write(name, 4, "latin1"); data.copy(b, 8); b.writeUInt32BE(crc(b.subarray(4, 8 + data.length)), 8 + data.length); return b; };
  const head = Buffer.alloc(13); head.writeUInt32BE(w, 0); head.writeUInt32BE(h, 4); head[8] = 8; head[9] = solid ? 2 : 6;
  return Buffer.concat([Buffer.from("\x89PNG\r\n\x1a\n", "latin1"), part("IHDR", head), part("IDAT", zlib.deflateSync(rows, { level: 9 })), part("IEND", Buffer.alloc(0))]);
}
/** A Windows icon: small sizes as bitmaps, 256 as PNG. */
function ico(sizes) {
  const pictures = sizes.map((s) => {
    const px = paint(s, s, at([TILE, ...MARKS], s));
    if (s === 256) return png(s, s, px);
    const mask = Math.ceil(s / 32) * 4, b = Buffer.alloc(40 + s * s * 4 + mask * s);
    b.writeUInt32LE(40, 0); b.writeInt32LE(s, 4); b.writeInt32LE(s * 2, 8); b.writeUInt16LE(1, 12); b.writeUInt16LE(32, 14);
    for (let y = 0; y < s; y++) for (let x = 0; x < s; x++) {
      const f = (y * s + x) * 4, t = 40 + ((s - 1 - y) * s + x) * 4;
      b[t] = px[f + 2]; b[t + 1] = px[f + 1]; b[t + 2] = px[f]; b[t + 3] = px[f + 3];
    }
    return b;
  });
  const head = Buffer.alloc(6 + 16 * sizes.length); head.writeUInt16LE(1, 2); head.writeUInt16LE(sizes.length, 4);
  let off = head.length;
  sizes.forEach((s, i) => { const e = 6 + i * 16; head[e] = head[e + 1] = s === 256 ? 0 : s; head.writeUInt16LE(1, e + 4); head.writeUInt16LE(32, e + 6); head.writeUInt32LE(pictures[i].length, e + 8); head.writeUInt32LE(off, e + 12); off += pictures[i].length; });
  return Buffer.concat([head, ...pictures]);
}
function bmp(w, h, rgba) {
  const row = Math.ceil((w * 3) / 4) * 4, b = Buffer.alloc(54 + row * h);
  b.write("BM", 0, "latin1"); b.writeUInt32LE(b.length, 2); b.writeUInt32LE(54, 10); b.writeUInt32LE(40, 14); b.writeInt32LE(w, 18); b.writeInt32LE(h, 22); b.writeUInt16LE(1, 26); b.writeUInt16LE(24, 28);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) { const f = (y * w + x) * 4, t = 54 + (h - 1 - y) * row + x * 3; b[t] = rgba[f + 2]; b[t + 1] = rgba[f + 1]; b[t + 2] = rgba[f]; }
  return b;
}
const n = (v) => String(+v.toFixed(2));
const svg = (shapes) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" role="img" aria-label="Staff Board">${shapes.map(([x, y, w, h, r, c]) => `<rect x="${n(x)}" y="${n(y)}" width="${n(w)}" height="${n(h)}" rx="${n(r)}" fill="${c}"/>`).join("")}</svg>\n`;
const round = ([x, y, w, h, r]) => `M${n(x + r)},${n(y)}h${n(w - 2 * r)}a${n(r)},${n(r)} 0 0 1 ${n(r)},${n(r)}v${n(h - 2 * r)}a${n(r)},${n(r)} 0 0 1 ${n(-r)},${n(r)}h${n(2 * r - w)}a${n(r)},${n(r)} 0 0 1 ${n(-r)},${n(-r)}v${n(2 * r - h)}a${n(r)},${n(r)} 0 0 1 ${n(r)},${n(-r)}z`;
const vector = (size, box, shapes) => `<?xml version="1.0" encoding="utf-8"?>\n<!-- Written by brand/make-icons.js. -->\n<vector xmlns:android="http://schemas.android.com/apk/res/android" android:width="${size}dp" android:height="${size}dp" android:viewportWidth="${box}" android:viewportHeight="${box}">\n${shapes.map((s) => `    <path android:fillColor="${s[5].toUpperCase()}" android:pathData="${round(s)}" />`).join("\n")}\n</vector>\n`;

function write(file, what) { const f = path.join(root, file); fs.mkdirSync(path.dirname(f), { recursive: true }); fs.writeFileSync(f, what); console.log(`${file}  ${Buffer.byteLength(what)}`); }
const square = (s, shapes, back) => png(s, s, paint(s, s, shapes, back), !!back);

write("brand/logo.svg", svg([TILE, ...MARKS]));
write("app/assets/logo.svg", svg([TILE, ...MARKS]));
write("app/assets/staff-board.ico", ico([16, 20, 24, 32, 40, 48, 64, 256]));
for (const s of [192, 512]) write(`app/assets/icon-${s}.png`, square(s, at([TILE, ...MARKS], s)));
// (Phones cut these to their own shape: colour to the edge, the marks well inside.)
write("app/assets/icon-maskable.png", square(512, at(MARKS, 400, 56), RUST));
write("app/assets/apple-touch-icon.png", square(180, at(MARKS, 162, 9), RUST));
write("app/assets/badge.png", square(96, at(one(MARKS, WHITE), 116, -10)));
const res = "mobile/android/app/src/main/res";
write(`${res}/drawable/ic_front.xml`, vector(108, 108, at(MARKS, 76, 16)));
write(`${res}/drawable/ic_plain.xml`, vector(108, 108, at(one(MARKS, WHITE), 76, 16)));
write(`${res}/drawable/ic_notice.xml`, vector(24, 24, at(one(MARKS, WHITE), 30, -3)));
write("mobile/ios/icon.png", square(1024, at(MARKS, 920, 52), RUST));
write("installer/small.bmp", bmp(138, 140, paint(138, 140, at([TILE, ...MARKS], 112, 13, 14), WHITE)));
write("installer/large.bmp", bmp(328, 628, paint(328, 628, at([[0, 0, 64, 64, 14.5, "#c9480f"], ...MARKS], 170, 79, 180), RUST)));
write("brand/preview.png", square(512, at([TILE, ...MARKS], 512)));
