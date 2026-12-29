#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

fail() {
    echo "错误：$*" >&2
    exit 1
}

[[ "$(uname -s)" == "Linux" ]] || fail "请在银河麒麟目标机上原生构建，不要使用 macOS 交叉打包。"
[[ "$(uname -m)" == "x86_64" ]] || fail "当前安装包仅面向 x86_64（Debian amd64）系统。"
[[ "$(dpkg --print-architecture)" == "amd64" ]] || fail "系统 Debian 架构不是 amd64。"

[[ -r /etc/os-release ]] || fail "无法识别当前 Linux 系统。"
source /etc/os-release
if [[ "${AZIP_LINUX_COMPAT_BUILD:-0}" == "1" ]]; then
    # 仅允许明确匹配目标基线的容器，不用任意 Ubuntu 包冒充麒麟原生构建。
    [[ "${ID:-}" == "ubuntu" && "${VERSION_ID:-}" == "20.04" ]] \
        || fail "兼容容器必须使用 Ubuntu 20.04。"
    [[ "$(getconf GNU_LIBC_VERSION)" == "glibc 2.31" ]] \
        || fail "兼容容器必须使用 glibc 2.31。"
    BUILD_KIND="Ubuntu 20.04 x86_64 兼容"
else
    [[ "${ID:-}" == "kylin" ]] || fail "请在银河麒麟系统上运行此脚本。"
    [[ "${VERSION_ID:-}" == "v10" ]] || fail "此构建配置面向银河麒麟 V10；其他版本请单独验证。"
    BUILD_KIND="银河麒麟原生"
fi

for command in node npm cargo rustc pkg-config dpkg dpkg-deb ldd qmake; do
    command -v "$command" >/dev/null 2>&1 || fail "缺少命令 $command，请先安装对应构建工具。"
done

node -e 'const major = Number(process.versions.node.split(".")[0]); process.exit(major >= 20 ? 0 : 1)' \
    || fail "需要 Node.js 20 或更高版本。"
[[ -d node_modules ]] || fail "请先执行 npm ci 安装前端依赖。"

if ! pkg-config --exists webkit2gtk-4.0 gtk+-3.0 librsvg-2.0; then
    cat >&2 <<'EOF'
错误：缺少麒麟兼容外壳所需的 WebKitGTK 4.0、GTK 3 或 librsvg 开发库。
本脚本不会自动修改系统。请安装构建依赖：
  sudo apt install build-essential pkg-config libwebkit2gtk-4.0-dev libgtk-3-dev librsvg2-dev
EOF
    exit 1
fi

VERSION="$(node -p "require('./package.json').version")"
BUNDLE_DIR="$ROOT/src-tauri-linux/target/release/bundle/deb"
OUTPUT="$ROOT/release/AZip-${VERSION}-kylin10-amd64.deb"
CHECK_DIR="$ROOT/artifacts/linux-deb-check-$VERSION"
trap 'rm -rf "$CHECK_DIR"' EXIT

printf '构建环境：%s %s，%s\n' "${PRETTY_NAME:-Kylin}" "$(uname -m)" "$(getconf GNU_LIBC_VERSION 2>/dev/null || echo 'glibc 版本未知')"
printf 'WebKitGTK：%s\n' "$(pkg-config --modversion webkit2gtk-4.0)"

# 旧版协议模式在编译时嵌入前端，必须先生成 dist，再运行测试和打包。
npm run build:frontend:linux
cargo test --manifest-path src-tauri-linux/Cargo.toml

# Tauri 1 支持系统已有的 WebKitGTK 4.0；必须从其独立工程目录加载配置。
(
    cd "$ROOT/src-tauri-linux"
    node "$ROOT/node_modules/@tauri-apps/cli-v1/tauri.js" build
)

# Tauri 1 会把 productName（如 AZip）转成 kebab-case（a-zip）作为 deb 文件名，按版本与架构匹配实际产物。
PACKAGE="$(find "$BUNDLE_DIR" -maxdepth 1 -type f -name "*_${VERSION}_amd64.deb" | head -n 1)"
[[ -n "$PACKAGE" && -f "$PACKAGE" ]] || fail "构建结束但未在 $BUNDLE_DIR 找到版本为 $VERSION 的 amd64 deb 包。"
[[ "$(dpkg-deb -f "$PACKAGE" Architecture)" == "amd64" ]] || fail "生成包的架构不是 amd64。"
[[ "$(dpkg-deb -f "$PACKAGE" Version)" == "$VERSION" ]] || fail "生成包的版本号与 package.json 不一致。"

rm -rf "$CHECK_DIR"
mkdir -p "$CHECK_DIR"
dpkg-deb -x "$PACKAGE" "$CHECK_DIR"
dpkg-deb -e "$PACKAGE" "$CHECK_DIR/DEBIAN"

# 统一可执行文件与桌面入口名称，避免 kebab-case 影响命令行启动和文件关联。
BIN_FILE="$(find "$CHECK_DIR/usr/bin" -maxdepth 1 -type f | head -n 1)"
[[ -n "$BIN_FILE" ]] || fail "安装包 usr/bin 下缺少可执行程序。"
if [[ "$BIN_FILE" != "$CHECK_DIR/usr/bin/azip" ]]; then
    mv "$BIN_FILE" "$CHECK_DIR/usr/bin/azip"
fi

DESKTOP_FILE="$(find "$CHECK_DIR/usr/share/applications" -maxdepth 1 -type f -name "*.desktop" | head -n 1)"
[[ -n "$DESKTOP_FILE" ]] || fail "安装包缺少桌面入口文件。"
if [[ "$DESKTOP_FILE" != "$CHECK_DIR/usr/share/applications/AZip.desktop" ]]; then
    mv "$DESKTOP_FILE" "$CHECK_DIR/usr/share/applications/AZip.desktop"
fi
DESKTOP_FILE="$CHECK_DIR/usr/share/applications/AZip.desktop"
sed -i -E 's|^Exec=.*|Exec=/usr/bin/azip %F|' "$DESKTOP_FILE"

# 图标名称与桌面入口保持一致。
ICON_FILE="$(find "$CHECK_DIR/usr/share/icons" -type f -name '*.png' | head -n 1)"
if [[ -n "$ICON_FILE" ]]; then
    ICON_NAME="$(basename "$ICON_FILE" .png)"
    sed -i -E "s|^Icon=.*|Icon=${ICON_NAME}|" "$DESKTOP_FILE"
fi

# 编译麒麟 Peony 右键菜单插件并放入扩展目录（对应 MetaData.version 为 3.2.2 的 Peony）。
PEONY_BUILD_DIR="$ROOT/artifacts/peony-plugin-$VERSION"
rm -rf "$PEONY_BUILD_DIR"
PEONY_PLUGIN_VERSION="${PEONY_PLUGIN_VERSION:-3.2.2}" bash "$ROOT/scripts/build_peony_plugin.sh" "$PEONY_BUILD_DIR"
PLUGIN_SO="$PEONY_BUILD_DIR/libpeony-menu-plugin-azip.so"
[[ -f "$PLUGIN_SO" ]] || fail "Peony 右键菜单插件编译失败。"
# 构建服务器可能是老内核（如 3.10），ldd 在容器内加载 Qt5Core 会误报 not found；
# 这里校验 ELF 头与所需 Qt 依赖声明，实际库依赖由 deb 的 Depends 交给 apt 保证。
readelf -h "$PLUGIN_SO" >/dev/null 2>&1 || fail "右键插件不是有效的 ELF 文件。"
PLUGIN_NEEDED="$(readelf -d "$PLUGIN_SO" | grep 'Shared library:' || true)"
for required_lib in libQt5Widgets.so.5 libQt5Gui.so.5 libQt5Core.so.5; do
    grep -Fq "$required_lib" <<<"$PLUGIN_NEEDED" || fail "右键插件未声明依赖 $required_lib。"
done
PEONY_EXT_DIR="$CHECK_DIR/usr/lib/x86_64-linux-gnu/peony-extensions"
mkdir -p "$PEONY_EXT_DIR"
cp "$PLUGIN_SO" "$PEONY_EXT_DIR/libpeony-menu-plugin-azip.so"
chmod 644 "$PEONY_EXT_DIR/libpeony-menu-plugin-azip.so"

# Tauri 1 不支持配置 maintainer scripts，在原生解包目录中注入后重新打包。
cp "$ROOT/linux/postinstall.sh" "$CHECK_DIR/DEBIAN/postinst"

CONTROL_FILE="$CHECK_DIR/DEBIAN/control"
if grep -Eq '^Maintainer:[[:space:]]*$' "$CONTROL_FILE"; then
    sed -i 's/^Maintainer:.*/Maintainer: AZip Maintainers <maintainers@azip.local>/' "$CONTROL_FILE"
elif ! grep -q '^Maintainer:' "$CONTROL_FILE"; then
    sed -i '/^Package:/a Maintainer: AZip Maintainers <maintainers@azip.local>' "$CONTROL_FILE"
fi
if ! grep -q 'libqt5widgets5' "$CONTROL_FILE"; then
    sed -i 's/^Depends:/Depends: libqt5widgets5, libqt5gui5,/' "$CONTROL_FILE"
fi
cp "$ROOT/linux/postremove.sh" "$CHECK_DIR/DEBIAN/postrm"
chmod 755 "$CHECK_DIR/DEBIAN/postinst" "$CHECK_DIR/DEBIAN/postrm"

[[ -x "$CHECK_DIR/usr/bin/azip" ]] || fail "安装包缺少可执行程序 usr/bin/azip。"
[[ -f "$DESKTOP_FILE" ]] || fail "安装包缺少桌面入口。"
[[ -f "$CHECK_DIR/usr/share/mime/packages/AZip.xml" ]] || fail "安装包缺少分卷 MIME 类型。"
[[ -f "$CHECK_DIR/DEBIAN/postinst" ]] || fail "安装包缺少安装后刷新脚本。"
[[ -f "$CHECK_DIR/DEBIAN/postrm" ]] || fail "安装包缺少卸载后刷新脚本。"
[[ -f "$CHECK_DIR/usr/lib/x86_64-linux-gnu/peony-extensions/libpeony-menu-plugin-azip.so" ]] \
    || fail "安装包缺少 Peony 右键菜单插件。"
grep -Eq '^Exec=.*%F[[:space:]]*$' "$DESKTOP_FILE" \
    || fail "桌面入口未声明文件参数 %F。"
grep -Fq 'application/x-azip-split' "$CHECK_DIR/usr/share/applications/AZip.desktop" \
    || fail "桌面入口未声明 ZIP/7Z 分卷类型。"
grep -Fq 'application/x-azip-split' "$CHECK_DIR/usr/share/mime/packages/AZip.xml" \
    || fail "MIME 配置未声明 ZIP/7Z 分卷类型。"

LDD_OUTPUT="$(ldd "$CHECK_DIR/usr/bin/azip" 2>&1)" || fail "无法检查程序动态依赖：$LDD_OUTPUT"
if grep -Fq 'not found' <<<"$LDD_OUTPUT"; then
    printf '%s\n' "$LDD_OUTPUT" >&2
    fail "程序在当前麒麟系统上存在缺失的动态库。"
fi

mkdir -p "$ROOT/release"
dpkg-deb --build "$CHECK_DIR" "$OUTPUT"
[[ "$(dpkg-deb -f "$OUTPUT" Architecture)" == "amd64" ]] || fail "最终安装包架构校验失败。"
(
    cd "$ROOT/release"
    sha256sum "$(basename "$OUTPUT")" > "$(basename "$OUTPUT").sha256"
)

echo "已完成${BUILD_KIND}构建与静态安装包检查：$OUTPUT"
echo "仍请在目标桌面环境验证首次启动、压缩解压、双击关联和文件管理器集成。"
