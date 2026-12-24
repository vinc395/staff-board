# Staff Board

Boards, lists and cards for a team, on your own computer. One Windows program written in Rust, with
push notifications, access from outside through a Cloudflare Tunnel, a connection for AI assistants
(MCP), an Android app and an iPhone and iPad app. It brings boards over from Trello.

![A board with lists and cards](docs/guide/img/board.png)

## Get it

Under [Releases](https://github.com/vinc395/staff-board/releases):

| File | For |
|---|---|
| `Staff-Board-Setup-….exe` | Windows 10 and 11: the server, and every other computer. It isn't signed, so Windows warns: *More info*, *Run anyway* |
| `Staff-Board-….apk` | Android 8 or later, phones and tablets |
| `Staff-Board-….ipa` | iOS 18 or later. Not signed: it must be signed with your own Apple account first ([how](mobile/ios/README.md)) |
| `Staff-Board-User-Guide-….pdf` | How to install and use it, step by step |

Without the iPhone app: open the outside address in Safari and add it to the Home Screen. Notifications
work there too, from iOS 16.4.

## What it does

- Boards everyone sees or only some; cards with people, labels, dates, checklists, files, comments and
  history; cards that repeat; my work and a calendar over all boards. Changes show on every screen at once.
- **Notifications** to browsers, the Android app (straight from your server, without Google), iPhones and
  the Windows program, with quiet hours and a daily summary.
- **Local hosting:** everything is in one SQLite file on your computer, with nightly backups. Other
  computers and phones connect over https with a connection code.
- **From outside:** a Cloudflare Tunnel, set up in the program, with a second sign-in step.
- **AI assistants (MCP):** 21 tools, a key for each person; an assistant sees and changes only what that
  person may.

<p><img src="docs/guide/img/phone-board.png" width="200" alt="A board on a phone"> <img src="docs/guide/img/phone-card.png" width="200" alt="A card on a phone"> <img src="docs/guide/img/phone-mine.png" width="200" alt="My work on a phone"></p>

## Try it from the source code

With a made-up team, apart from any real boards (Rust 1.90 or newer, Windows):

    cargo run -p staff-board --bin staff-board -- demo

- To change or build it: [DEVELOPER.md](DEVELOPER.md).
- What is new: [CHANGELOG.md](CHANGELOG.md).
- The licence: [LICENSE.txt](LICENSE.txt). Other people's parts: [docs/THIRD-PARTY.txt](docs/THIRD-PARTY.txt).
