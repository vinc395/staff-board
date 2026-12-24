#!/usr/bin/env bash
# Builds the iPhone and iPad app with xtool, on Linux, WSL or a Mac.
#
#   ./build.sh com.yourname.staffboard            with notifications through Apple (paid account)
#   ./build.sh com.yourname.staffboard --free     with a free Apple account: without Apple's push
#   ./build.sh com.yourname.staffboard --ipa      only make the .ipa file, in dist/
#
# First, once: install Swift and xtool, download Xcode's .xip with your own Apple account, and run
# "xtool setup". README.md has the steps.
set -euo pipefail
cd "$(dirname "$0")"
id="" free="" ipa=""
for a in "$@"; do case "$a" in --free) free=1 ;; --ipa) ipa=1 ;; -*) echo "What is $a?" >&2; exit 2 ;; *) id="$a" ;; esac; done
[[ "$id" =~ ^[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)+$ ]] || { echo "Give the app a name of your own, like com.yourname.staffboard" >&2; exit 2; }
# (Swift and xtool may also be unpacked in ~/ios-tools, without installing anything.)
if [[ -d "$HOME/ios-tools" ]]; then PATH="$HOME/ios-tools/swift/usr/bin:$HOME/ios-tools/xtool:$PATH"; fi
command -v xtool >/dev/null || { echo "xtool isn't installed: see README.md" >&2; exit 1; }
# (In the home folder: building over /mnt/c is slow, and xtool.yml here stays as it is.)
at="${STAFF_BOARD_IOS:-$HOME/.cache/staff-board-ios}"
mkdir -p "$at"
rm -rf "$at/Sources"
cp -R Package.swift Sources Info.plist StaffBoard.entitlements icon.png "$at/"
sed -e "s/^bundleID:.*/bundleID: $id/" ${free:+-e /^entitlementsPath:/d} xtool.yml > "$at/xtool.yml"
out="$(cd ../.. && pwd)/dist"
cd "$at"
if [[ -n "$ipa" ]]; then
  xtool dev build -c release
  # An .ipa is a zip file with the app in a folder named Payload.
  rm -rf Payload StaffBoard.ipa
  mkdir Payload
  cp -R xtool/StaffBoard.app Payload/
  if command -v zip >/dev/null; then zip -qry StaffBoard.ipa Payload; else python3 -m zipfile -c StaffBoard.ipa Payload; fi
  rm -rf Payload
  mkdir -p "$out"
  cp StaffBoard.ipa "$out/Staff Board.ipa"
  echo "dist/Staff Board.ipa"
else
  # Builds it, signs it with your Apple account and puts it on the connected iPhone or iPad.
  xtool dev run -c release
fi
