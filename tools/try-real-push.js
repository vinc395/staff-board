// Once, over the internet, with made-up people: does Microsoft's push service bring a notification to a
// real Edge, and does Apple's understand what it is sent? node tools/try-real-push.js
//
// Apple gets a key nobody knows, so its answer has to be that it doesn't know the key: that shows the
// line (HTTP/2), the address and the form of the message are right, not that an iPhone gets it.
"use strict";
const crypto = require("crypto");
const { until, check, same, trial, team, browser } = require("./trial.js");

trial("The real push services", async (dir) => {
  const [{ at, aina, ben }, b] = await Promise.all([team(dir, 18792), browser(dir)]);
  await Promise.all([
    check("Edge: turned on, sent through its push service, and shown", async () => {
      const B = await b.page(at, undefined, true);
      await B.grant(at, ["notifications"]);
      await B.enter("ben");
      await B.go("/settings/notifications");
      await B.click("button", "Turn on");
      const d = await until("the device is registered", async () => (await ben.ask("/api/devices")).devices.find((d) => d.kind === "browser") || B.run(() => { const t = [...document.querySelectorAll(".toast, .alert")].map((e) => e.textContent).join(" "); if (t) throw new Error(t); return false; }), 25000);
      await ben.ask("/api/devices/test", {});
      const shown = await until("the notification shows", async () => { const s = await B.run(async () => (await (await navigator.serviceWorker.ready).getNotifications()).map((n) => `${n.title}: ${n.body}`)); return s.length && s; }, 25000);
      console.log(`       ${shown[0]}`);
      same(!!(await until("it is taken", async () => (await ben.ask("/api/devices")).devices.find((x) => x.id === d.id && x.last_ok))), true);
    }),
    check("Apple: answers, and says that it doesn't know this key", async () => {
      const { privateKey } = crypto.generateKeyPairSync("ec", { namedCurve: "P-256" });
      await aina.ask("/api/settings/apple", { key: privateKey.export({ type: "pkcs8", format: "pem" }), key_id: "ABC1234567", team_id: "TEAM123456", bundle_id: "com.example.staffboard", sandbox: true });
      await aina.ask("/api/devices", { kind: "ios", address: crypto.randomBytes(32).toString("hex"), name: "iPhone" });
      await aina.ask("/api/devices/test", {});
      const d = await until("Apple answers", async () => (await aina.ask("/api/devices")).devices.find((d) => d.kind === "ios" && d.trouble), 25000);
      console.log(`       ${d.trouble}`);
      same(/^Apple answered 403: .*InvalidProviderToken/.test(d.trouble), true, d.trouble);
    }),
  ]);
});
