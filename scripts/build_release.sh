#!/bin/bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="$(node -p "require('./package.json').version")"
ARCH="$(uname -m)"
APP="$ROOT/src-tauri/target/release/bundle/macos/AZip.app"
EXTENSION="$APP/Contents/PlugIns/AZipFinderSync.appex"
STAGE="$ROOT/release/dmg-root-$VERSION"
DMG="$ROOT/release/AZip-$VERSION-$ARCH.dmg"
LSREGISTER="/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"

cleanup_test_registrations() {
    # 构建目录和 DMG  staging 目录不是正式安装位置，不应留在系统扩展列表中。
    if [[ -d "$APP" ]]; then
        "$LSREGISTER" -u "$APP" >/dev/null 2>&1 || true
    fi
    if [[ -d "$STAGE/AZip.app" ]]; then
        "$LSREGISTER" -u "$STAGE/AZip.app" >/dev/null 2>&1 || true
    fi
    if [[ -d "/Applications/AZip.app" ]]; then
        "$LSREGISTER" -f "/Applications/AZip.app" >/dev/null 2>&1 || true
    fi
}
trap cleanup_test_registrations EXIT

# Only build the app here. The sole distributable DMG is created after signing.
npm run build:app
bash "$ROOT/scripts/sign_app.sh" "$APP"

SANDBOX="$(codesign -d --entitlements :- "$EXTENSION" 2>/dev/null)"
if [[ "$SANDBOX" != *"<key>com.apple.security.app-sandbox</key><true/>"* ]]; then
    echo "Finder 扩展缺少必需的沙盒授权，停止发布。" >&2
    exit 1
fi

rm -rf "$STAGE"
mkdir -p "$STAGE"
ditto "$APP" "$STAGE/AZip.app"
ln -s /Applications "$STAGE/Applications"
codesign --verify --deep --strict "$STAGE/AZip.app"

hdiutil create -volname AZip -srcfolder "$STAGE" -ov -format UDZO "$DMG"
hdiutil verify "$DMG"

# 暂存副本只用于生成 DMG。保留它们会让 LaunchServices 在“打开方式”中
# 重复列出每个历史版本；打包完成后删除，正式注册始终指向 /Applications。
rm -rf "$STAGE"

echo "已生成经过签名和沙盒校验的安装包：$DMG"
