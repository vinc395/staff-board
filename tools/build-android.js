// Builds the Android app (an APK for phones and tablets): node tools/build-android.js
//
// Needs the Android SDK (ANDROID_HOME, or where Android Studio puts it) and a JDK 17 or later
// (JAVA_HOME). The first time it makes the key the app is signed with, in mobile/android/signing.
// Keep that folder: phones take an update only when it is signed with the same key.
"use strict";
const { spawnSync } = require("child_process");
const crypto = require("crypto");
const fs = require("fs");
const os = require("os");
const path = require("path");

const root = path.join(__dirname, ".."), from = path.join(root, "mobile", "android"), signing = path.join(from, "signing");
const fail = (m) => { console.error(`build-android: ${m}`); process.exit(1); };
const local = process.env.LOCALAPPDATA || "";
const first = (all) => all.find((d) => d && fs.existsSync(d));
const jdks = () => { const d = path.join(local, "Programs"); return fs.existsSync(d) ? fs.readdirSync(d).filter((n) => /^jdk-(17|21|25)/.test(n)).sort().reverse().map((n) => path.join(d, n)) : []; };
const java = first([process.env.JAVA_HOME, ...jdks(), path.join(process.env.ProgramFiles || "", "Android", "Android Studio", "jbr")]) || fail("no JDK was found. Set JAVA_HOME");
const sdk = first([process.env.ANDROID_HOME, process.env.ANDROID_SDK_ROOT, path.join(local, "Android", "Sdk")]) || fail("the Android SDK wasn't found. Set ANDROID_HOME");
const exe = (n) => path.join(java, "bin", process.platform === "win32" ? `${n}.exe` : n);

if (!fs.existsSync(path.join(signing, "signing.properties"))) {
  fs.mkdirSync(signing, { recursive: true });
  const password = crypto.randomBytes(24).toString("base64url");
  const r = spawnSync(exe("keytool"), ["-genkeypair", "-keystore", path.join(signing, "staff-board.jks"), "-storetype", "PKCS12", "-alias", "staff-board", "-keyalg", "RSA", "-keysize", "3072", "-validity", "18250", "-dname", "CN=Staff Board", "-storepass:env", "STAFF_BOARD_KEY"], { env: { ...process.env, STAFF_BOARD_KEY: password }, encoding: "utf8" });
  if (r.status) fail(`the signing key couldn't be made: ${r.stdout}${r.stderr}`);
  fs.writeFileSync(path.join(signing, "signing.properties"), `# The key the Android app is signed with. Keep this folder, and keep it to yourself.\npassword=${password}\n`);
  console.log("A signing key was made in mobile/android/signing. Keep that folder safe.");
}

// (Built in a folder with a short name: Windows allows 260 letters for a path.)
const at = process.env.STAFF_BOARD_ANDROID || path.join(os.tmpdir(), "staff-board-android");
fs.mkdirSync(at, { recursive: true });
fs.rmSync(path.join(at, "app", "src"), { recursive: true, force: true });
// (The signing key stays where it is.)
fs.rmSync(path.join(at, "signing"), { recursive: true, force: true });
fs.cpSync(from, at, { recursive: true, filter: (f) => path.resolve(f) !== path.resolve(signing) });
const own = path.join(os.homedir(), ".gradle", "wrapper", "dists", "gradle-9.4.1-bin");
const cached = fs.existsSync(own) ? fs.readdirSync(own).map((d) => path.join(own, d, "gradle-9.4.1", "bin", process.platform === "win32" ? "gradle.bat" : "gradle")).find((p) => fs.existsSync(p)) : null;
const gradle = process.env.GRADLE || cached || "gradle";
const run = (...more) => spawnSync([`"${gradle}"`, "--console=plain", "-q", "assembleRelease", ...(process.argv.includes("--lint") ? ["lintRelease"] : []), ...more].join(" "), { cwd: at, shell: true, stdio: ["ignore", "inherit", more.length && !only ? "ignore" : "inherit"], env: { ...process.env, JAVA_HOME: java, ANDROID_HOME: sdk, STAFF_BOARD_SIGNING: signing } });
// With what is here already; only when something is missing does Gradle fetch it from Google.
const only = process.argv.includes("--offline");
let r = run("--offline");
if (r.status && !only) r = run();
if (r.status) fail("the app wasn't built");
const made = path.join(at, "app", "build", "outputs", "apk", "release", "app-release.apk"), out = path.join(root, "dist", "Staff Board.apk");
fs.mkdirSync(path.dirname(out), { recursive: true });
fs.copyFileSync(made, out);
const tools = path.join(sdk, "build-tools"), newest = fs.readdirSync(tools).sort((a, b) => a.localeCompare(b, undefined, { numeric: true })).pop();
const v = spawnSync(exe("java"), ["-jar", path.join(tools, newest, "lib", "apksigner.jar"), "verify", "--print-certs", out], { encoding: "utf8" });
if (v.status) fail(`the signature isn't right: ${v.stdout}${v.stderr}`);
console.log(`${path.relative(root, out)}: ${Math.round(fs.statSync(out).size / 1024)} KB, ${(/SHA-256 digest: (\w+)/.exec(v.stdout) || [])[1]}`);
