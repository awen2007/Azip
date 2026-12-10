#!/bin/bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="${1:-$ROOT/src-tauri/target/release/bundle/macos/AZip.app}"
EXTENSION="$APP/Contents/PlugIns/AZipFinderSync.appex"

if [[ -d "$EXTENSION" ]]; then
  codesign --force --sign - \
    --entitlements "$ROOT/macos/FinderSync/entitlements.plist" \
    "$EXTENSION"
fi
# Sign only the main bundle after its extension. --deep would replace the
# extension signature and silently strip its required sandbox entitlement.
codesign --force --sign - "$APP"
codesign --verify --deep --strict "$APP"
