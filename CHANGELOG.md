# Changes

## 0.2.0 (24 December 2026)

After a review of the whole program: new features, and corrections. An update keeps all boards.

**New**

- Cards: copy a card, move it to another board, and cards that repeat (every day to every year).
- Checklists: move an item up or down, or make it a card. Pictures open over the card.
- Lists: sort them, move all their cards, archive what is done. Boards: copy one, save it as a table.
- Delete archived cards, lists and boards for good.
- Your cards in Outlook, Google Calendar or a phone's calendar, through a secret address.
- Keyboard: `?` shows the keys; cards can be moved without a mouse.
- A security record for owners, and a notice to everyone whose name signs in on a new device.
- Owners are told when nightly backups stop working.
- The Android app says when a newer version is there. The assistant connection has 21 tools.

**Security**

- Watching or starring a board no longer made someone a member of it, who stayed when it was closed to others.
- A new password, or "Sign out everywhere else", now also ends assistants' keys, the calendar's address and
  notifications on other devices. Connecting an assistant asks for the password.
- "Only with a second step" from outside now also holds for those who were signed in before.
- From outside, only https is answered. Guessing passwords is slowed down for each name and address apart.
- Reminders and summaries no longer mention cards of boards someone can't see any more.
- Limits on how much one request, import or upload can bring.

**Corrected**

- Backups: a damaged file no longer replaces a good copy, clearing up touches only this server's own
  backups, and a restore checks the backup first and changes nothing when it doesn't fit.
- Pages: a press was lost when something changed at the same moment; text typed on a card was lost with
  Escape or the back button; an older description could replace a newer one; menus, focus and narrow phones.
- Android: the back button closes what is open first; it says when Android stops notifications, and when a
  server doesn't answer; what was read elsewhere goes away; files open on Android 8 and 9 too.
- iPhone: the number on the icon is right; changing the server signs out at the old one; a pressed
  notification no longer loses what is being typed; dark and light follow the device.
- Windows: the program finds the right boards when a service was installed later.
- Dates from calendars and assistants no longer move by a day in some time zones.

## 0.1.0 (24 December 2026)

The first version, written new in Rust. It takes over what the earlier candidate (TaskCraft 0.2.0,
PostgreSQL and React) kept: its project files can be brought in, as can Trello's.

- Boards, lists and cards with people, labels, dates, checklists, comments, files, links, history and
  search; my work and a calendar over all boards. Everyone sees changes live.
- One program for Windows: a window, a Windows service for a server, and a command line. The boards are
  in one SQLite file with nightly backups.
- Other computers, phones and tablets connect over https with a connection code.
- Outside access through a Cloudflare Tunnel, with a second sign-in step.
- Push notifications: to browsers, to iPhones with Staff Board on the Home Screen, to the Android app
  without anyone in between, and to the iPhone app through Apple.
- An AI assistant connection (MCP) with 19 tools, one key for each person.
- An Android app for phones and tablets, and an iPhone and iPad app to build with xtool.
