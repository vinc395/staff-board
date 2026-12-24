# Staff Board, for whoever changes it

## What is where

    store/          the boards: SQLite, all rules about who may do what, history, notifications to send, import
    app/            the program: web server, window, service, tunnel, push, MCP, command line
      assets/       the pages (plain JavaScript and CSS, no build step), service worker, icons
      src/web/      what the pages ask (JSON), live changes (SSE), files, settings
      src/push.rs   sending: browsers (Web Push, RFC 8291 and 8292) and Apple
      src/tls.rs    https in the office: own authority, connection code
      src/tunnel.rs cloudflared as a child process
      src/mcp.rs, src/web/ai.rs   the assistant's connection and its tools
    mobile/android/ the Android app: plain Java, no libraries
    mobile/ios/     the iPhone and iPad app: SwiftUI, for xtool
    brand/          the logo; make-icons.js draws every icon from it
    docs/guide/     the user guide and its pictures
    installer/      Inno Setup, the list of other people's parts, the source zip
    tools/          trials of the whole program, and the Android build

## Build and try

    cargo test --workspace
    cargo run -p staff-board --bin staff-board -- demo

A debug build reads the pages from `app/assets`, so a change there needs no build. If linking fails with
LNK1104 the path is too long: set `CARGO_TARGET_DIR` to a short folder.

The trials start a server of their own in a new folder with made-up people. They need Node 22 and Edge:

    node tools/try-pages.js [cards|people|sizes|more]   the pages in a browser, at every size
    node tools/try-push.js                         notifications, with stand-ins for the push services
    node tools/try-doors.js                        who may come in, MCP, tunnel rules, Trello, backup
    node tools/try-phone.js                        the Android app's own connecting and listening (JDK 17)
    node tools/try-window.js                       the window; it shows on the screen for a moment
    node tools/try-real-push.js                    once, over the internet: Microsoft's and Apple's service

Everything that is handed over: `installer\build-installer.ps1`. The Android app alone:
`node tools/build-android.js`.

## Settings for trials

| Variable | What it does |
|---|---|
| `STAFF_BOARD_LOCAL` | another folder instead of `%LOCALAPPDATA%\Staff Board`; nothing is opened to the network |
| `STAFF_BOARD_PORT` | with the one above: the port of its own server |
| `STAFF_BOARD_CLI` | which `staff-board-cli.exe` the trials use |
| `STAFF_BOARD_ANDROID` | the folder the Android app is built in, instead of one in the temporary folder |
| `STAFF_BOARD_IOS` | the same for the iPhone app, in `build.sh` |
| `STAFF_BOARD_APPLE` | debug builds only: `http://127.0.0.1:...` in place of Apple |

Ports: 8770 http, only on the computer itself; 8773 https for the office; 8780 the demonstration.

## Things to keep

- **`mobile/android/signing`**: the key the Android app is signed with. An update signed with another key
  is refused by every phone that has the app. It isn't in the source zip; keep a copy somewhere safe.
- **The AppId in `installer/staff-board.iss`**: with another one, an update becomes a second program.
- **`applicationId` in `mobile/android/app/build.gradle.kts`**, for the same reason. Raise `versionCode`
  with each release.
- **The steps of the database** (`store/src/schema.sql`, `step2.sql`, ...): never change one that was
  released. Add the next one to `STEPS` in `store/src/lib.rs`.
- **The connection code** is worked out the same way in `tls.rs`, `Office.java` and `Office.swift`.
  `tools/try-phone.js` compares the first two.

## Rules the code follows

- What someone may see or do is decided in `store/`, never in the pages.
- The pages have a strict content policy: no inline styles or scripts, nothing from other addresses.
- A change is only taken from the program's own pages (Origin), or with a device's or an assistant's key.
- Requests through the tunnel are known by Cloudflare's headers on the local port. They are answered only
  for the configured address, and never for server settings.
- Push addresses may only be those of the known push services.
- Secrets (tunnel token, push keys, Apple's key, the authority) are sealed with Windows' DPAPI.
