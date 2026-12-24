// The window's own page, before there are boards to show: which computer is this, and waiting for the
// main copy. (crate::desktop)
"use strict";
(function () {
  const root = document.getElementById("app"), data = JSON.parse(root.dataset.window), win = window.StaffBoardWindow;
  const h = (tag, attrs, ...kids) => {
    const e = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs || {})) if (k.startsWith("on")) e.addEventListener(k.slice(2), v); else if (v === true) e.setAttribute(k, ""); else if (v !== false && v != null) e.setAttribute(k, v);
    e.append(...kids.flat().filter((x) => x != null && x !== false));
    return e;
  };
  const field = (label, name, attrs) => h("label", { class: "field" }, h("span", {}, label), h("input", Object.assign({ name, autocomplete: "off", spellcheck: "false" }, attrs)));
  const trouble = () => h("p", { class: "alert bad", hidden: true, role: "alert" });
  function connect(form, bad, withCode) {
    form.addEventListener("submit", async (e) => {
      e.preventDefault();
      const b = form.querySelector("button.primary");
      b.disabled = true; bad.hidden = true;
      const a = await win.ask("connect", { address: form.address.value, code: withCode ? form.code.value : "" });
      if (!a.ok) { bad.textContent = a.error; bad.hidden = false; b.disabled = false; }
    });
    return form;
  }
  const address = () => field("Address of the main copy", "address", { placeholder: "192.168.1.20", required: true, autocapitalize: "none" });
  const page = (...kids) => root.append(h("main", { class: "door wide" }, h("div", { class: "door-logo" }, h("img", { src: "/static/logo.svg", alt: "", width: 44, height: 44 }), h("b", {}, "Staff Board")), h("div", { class: "panel" }, kids)));

  if (data.mode === "waiting") {
    const other = data.where.onto === "main";
    if (!other) return page(h("h1", {}, "Staff Board is starting"), h("p", {}, "The boards open by themselves in a moment. Just after Windows starts, this takes a minute or two."));
    const bad = trouble();
    page(h("h1", {}, "Waiting for the main copy"), h("p", {}, "The main copy at ", h("b", {}, data.where.address), " doesn't answer yet. This page goes on by itself as soon as it does."),
      h("p", {}, h("b", {}, "If it takes longer than a few minutes")), h("ul", {}, h("li", {}, "Is this computer on the office network?"), h("li", {}, "Is the server on? It needs a minute or two after it starts."), h("li", {}, "Did the server get another address?")),
      h("details", {}, h("summary", {}, "The server has another address now"), connect(h("form", {}, bad, address(), h("div", { class: "actions" }, h("button", { class: "btn primary" }, "Use this address"), h("button", { class: "btn", type: "button", onclick: () => win.ask("choose") }, "Use another main copy"))), bad, false)));
    return;
  }
  const bad = trouble();
  const once = (label, cmd, after) => h("button", { class: "btn", type: "button", onclick: async (e) => { const b = e.currentTarget; b.disabled = true; const a = await win.ask(cmd); if (after) { b.textContent = a.ok ? after : "It didn't start. Try again."; b.disabled = false; } } }, label);
  page(h("h1", {}, "What is this computer?"), h("p", {}, "The boards are kept in one place, the main copy. Every other computer and phone works with it live."),
    h("section", { class: "choice" }, h("h2", {}, "It is the main copy"), h("p", {}, "The boards are kept on this computer, and it has to be on for others to work. On a server, choose this in the installer instead: it then runs by itself, also when nobody is signed in."), h("div", { class: "actions" }, once("Keep the boards on this computer", "main-here"))),
    h("section", { class: "choice" }, h("h2", {}, "It uses the office's main copy"), h("p", {}, "The address and the code are on the main copy, under Settings, Other computers."),
      connect(h("form", {}, bad, h("div", { class: "row" }, address(), field("Connection code", "code", { placeholder: "ABCD-EFGH-JK23", required: true, autocapitalize: "characters" })), h("div", { class: "actions" }, h("button", { class: "btn primary" }, "Connect"), data.had && h("button", { class: "btn", type: "button", onclick: () => win.ask("back") }, "Go back"))), bad, true)),
    h("section", { class: "choice" }, h("h2", {}, "Only looking"), h("p", {}, "A demonstration with a made-up team, apart from the real boards. It can be removed in one step."), h("div", { class: "actions" }, once("Open the demonstration", "demo", "It opens in a window of its own"))));
})();
