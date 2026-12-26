# Staff Board for iPhone and iPad

The app shows the team's own server, like the Android one: over the internet, or in the office with the
connection code. It is built with [xtool](https://github.com/xtool-org/xtool) on Linux, on Windows
with WSL, or on a Mac.

**You may not need it.** Open the outside address in Safari, choose Share, Add to Home Screen, and turn
on notifications there. That is free, needs no building and never expires.

## What Apple asks for

| | Free Apple account | Paid developer account |
|---|---|---|
| The app on your own devices | yes, for 7 days at a time | yes, for a year |
| Notifications through Apple | no | yes |
| TestFlight and the App Store | no | yes, but xtool doesn't upload: that needs Xcode on a Mac |

## Once: the tools

In Ubuntu (WSL: `wsl --install -d Ubuntu-24.04`):

1. Swift 6.4 for Linux, from <https://www.swift.org/install/linux/>.
2. `sudo apt install usbmuxd` to talk to an iPhone over USB. In WSL the phone has to be handed over
   first, in PowerShell as administrator, with [usbipd](https://github.com/dorssel/usbipd-win):
   `usbipd list`, `usbipd bind --busid <id>`, `usbipd attach --wsl --busid <id>`.
   **This may not work:** with some iPhones, xtool in WSL stops at "Connecting" or with `muxError`,
   because large pieces of data don't get through usbipd. It is an
   [open fault](https://github.com/xtool-org/xtool/issues/19), where others also describe a way around it
   through iTunes. Or leave out WSL's USB: a signing program on Windows, such as
   [Sideloadly](https://sideloadly.io/), can sign the `.ipa` of a release with your Apple account and
   install it. Neither way has been tried with this app yet.
3. xtool, from <https://github.com/xtool-org/xtool/releases>, made executable and put in the PATH as
   `xtool`. (Or unpack both without installing: `~/ios-tools/swift` and `~/ios-tools/xtool/xtool`.
   `build.sh` looks there.)
4. Xcode's `.xip` file, from <https://developer.apple.com/download/all/?q=Xcode> with your own Apple
   account. xtool 1.26 names Xcode 27.1; 27.3 works too. Its licence is between you and Apple.
5. `xtool setup`: it asks for your Apple account and for the `.xip`. Only to make the `.ipa`, without
   an account: `xtool sdk install /mnt/c/Users/you/Downloads/Xcode_27.3.xip`. Both need the internet:
   while a VPN is on in Windows, WSL may have none.

## Build it

    ./build.sh com.yourname.staffboard            # with notifications: paid account
    ./build.sh com.yourname.staffboard --free     # without: free account
    ./build.sh com.yourname.staffboard --ipa      # only the file, dist/Staff Board.ipa

The name must be your own; Apple gives each to one developer. The phone asks once to trust you: Settings,
General, VPN & Device Management. Developer Mode must be on (Settings, Privacy & Security).

## Notifications through Apple

1. On <https://developer.apple.com/account>, under Certificates, Identifiers & Profiles, Keys, make a
   key with Apple Push Notifications service, and download its `.p8` file.
2. On the same pages, under Identifiers, look up the app's full name. xtool puts `XTL-` and some letters
   and digits in front of yours when it signs: `XTL-....com.yourname.staffboard`. It is there once the app
   was put on a phone.
3. In Staff Board, on the main copy: Settings, iPhone app. Choose the file, type the Key ID and your Team
   ID, and as Bundle ID that full name with `XTL-`, not the one in `xtool.yml`: with the short one, Apple
   refuses the notifications. Leave "put on the phone with xtool or Xcode" on.
4. In the app: Settings, Notifications, Turn on, then send yourself a trial.

## What has been checked

It compiles with Swift 6.4.4, xtool 1.26 and Xcode 27.3, without errors, into an app for iPhone and iPad.
The `.ipa` file of a release isn't signed: iOS takes it only after it was signed with your own Apple
account, which `build.sh` or a signing program does.
The part that connects (addresses, the connection code, which pages are the server's own) was run on Linux
and agrees with a real server. The server's side of Apple's push is tested against a stand-in for Apple's
service. **It has not been run on an iPhone or iPad yet**, so try it on one before you give it to others.

It needs iOS 18 or later: built this way, SwiftUI uses a part of iOS that came with that version. On older
ones, use the Home Screen.

The files are few:

- `Office.swift`: the address, the connection code, and which certificate is trusted.
- `Board.swift`: the pages, links, files, and what the page may ask of the device.
- `Connect.swift`: the first screen.
- `StaffBoardApp.swift`: the app, notifications.
