// The light or dark choice, before the page is drawn, so that it doesn't flash. "auto" follows the
// device. It is changed under Settings, Your account (settings.js).
(function () {
  let pref = "auto";
  try { pref = localStorage.getItem("staff-board-theme") || "auto"; } catch (e) { /* storage blocked */ }
  if (pref === "light" || pref === "dark") document.documentElement.setAttribute("data-theme", pref);
  const dark = pref === "dark" || (pref !== "light" && window.matchMedia("(prefers-color-scheme: dark)").matches);
  const bar = document.querySelector("meta[name=theme-color]");
  if (bar && dark) bar.setAttribute("content", "#121110");
})();
