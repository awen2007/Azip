#!/bin/bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SOURCE="$ROOT/macos/FinderSync"
OUTPUT="$ROOT/macos/AZipFinderSync.appex"
ARCH="$(uname -m)"

if [[ "$(uname -s)" != "Darwin" ]]; then
  exit 0
fi

mkdir -p "$OUTPUT/Contents/MacOS" "$OUTPUT/Contents/Resources"
clang \
  -O2 \
  -fobjc-arc \
  -fmodules \
  -arch "$ARCH" \
  -mmacosx-version-min=11.0 \
  -framework Cocoa \
  -framework FinderSync \
  "$SOURCE/main.m" \
  -o "$OUTPUT/Contents/MacOS/AZipFinderSync"
cp "$SOURCE/Info.plist" "$OUTPUT/Contents/Info.plist"
cp "$ROOT/src-tauri/icons/icon.icns" "$OUTPUT/Contents/Resources/icon.icns"
plutil -lint "$OUTPUT/Contents/Info.plist"
