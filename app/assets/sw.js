// The part of the page that listens while it is closed: it shows notifications. It keeps no copies of
// pages: without the server there is nothing to work with.
"use strict";
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));

self.addEventListener("push", (e) => e.waitUntil((async () => {
  let m = {};
  try { m = e.data ? e.data.json() : {}; } catch (_) { /* not ours */ }
  if (navigator.setAppBadge) { const n = m.unread || 0; (n ? navigator.setAppBadge(n) : navigator.clearAppBadge()).catch(() => {}); }
  const pages = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
  // The page in front shows it by itself.
  if (m.kind !== "test" && pages.some((p) => p.focused && p.visibilityState === "visible")) return;
  await self.registration.showNotification(m.title || "Staff Board", {
    body: m.body || "", tag: "n" + (m.id || ""), data: { link: m.link || "/news", id: m.id }, icon: "/static/icon-192.png", badge: "/static/badge.png", timestamp: Date.parse(m.created) || Date.now(),
  });
})()));

self.addEventListener("notificationclick", (e) => {
  e.notification.close();
  const { link, id } = e.notification.data || {};
  const to = new URL(typeof link === "string" && link.startsWith("/") && !link.startsWith("//") ? link : "/news", self.location.origin);
  e.waitUntil((async () => {
    const pages = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
    const page = pages.find((p) => new URL(p.url).origin === self.location.origin);
    if (page) {
      page.postMessage({ go: to.pathname, id });
      return page.focus();
    }
    if (id) to.searchParams.set("n", id);
    return self.clients.openWindow(to.href);
  })());
});

// The browser changed its address: tell the server the new one.
self.addEventListener("pushsubscriptionchange", (e) => e.waitUntil((async () => {
  const old = e.oldSubscription;
  const sub = e.newSubscription || (old && await self.registration.pushManager.subscribe(old.options));
  if (!sub) return;
  const k = sub.toJSON();
  await fetch("/api/devices", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ kind: "browser", address: sub.endpoint, p256dh: k.keys.p256dh, auth: k.keys.auth }) });
})()));
