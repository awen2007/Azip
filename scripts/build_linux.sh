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
# 包名明确标注 Kylin 10，因此不允许把其他发行版的构建冒充为麒麟兼容包。
source /etc/os-release
[[ "${ID:-}" == "kylin" ]] || fail "请在银河麒麟系统上运行此脚本。"
[[ "${VERSION_ID:-}" == "v10" ]] || fail "此构建配置面向银河麒麟 V10；其他版本请单独验证。"

for command in node npm cargo rustc pkg-config dpkg dpkg-deb ldd; do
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
PACKAGE="$ROOT/src-tauri-linux/target/release/bundle/deb/AZip_${VERSION}_amd64.deb"
OUTPUT="$ROOT/release/AZip-${VERSION}-kylin10-amd64.deb"
CHECK_DIR="$ROOT/artifacts/linux-deb-check-$VERSION"
trap 'rm -rf "$CHECK_DIR"' EXIT

printf '构建环境：%s %s，%s\n' "${PRETTY_NAME:-Kylin}" "$(uname -m)" "$(getconf GNU_LIBC_VERSION 2>/dev/null || echo 'glibc 版本未知')"
printf 'WebKitGTK：%s\n' "$(pkg-config --modversion webkit2gtk-4.0)"

# 兼容外壳复用全部核心测试，并在目标系统编译 Linux 专属代码。
cargo test --manifest-path src-tauri-linux/Cargo.toml
npm run build:frontend:linux

# Tauri 1 支持系统已有的 WebKitGTK 4.0；必须从其独立工程目录加载配置。
(
    cd "$ROOT/src-tauri-linux"
    node "$ROOT/node_modules/@tauri-apps/cli-v1/tauri.js" build
)

[[ -f "$PACKAGE" ]] || fail "构建结束但未找到 $PACKAGE"
[[ "$(dpkg-deb -f "$PACKAGE" Architecture)" == "amd64" ]] || fail "生成包的架构不是 amd64。"
[[ "$(dpkg-deb -f "$PACKAGE" Version)" == "$VERSION" ]] || fail "生成包的版本号与 package.json 不一致。"

rm -rf "$CHECK_DIR"
mkdir -p "$CHECK_DIR"
dpkg-deb -x "$PACKAGE" "$CHECK_DIR"
dpkg-deb -e "$PACKAGE" "$CHECK_DIR/DEBIAN"
# Tauri 1 不支持配置 maintainer scripts，在原生解包目录中注入后重新打包。
cp "$ROOT/linux/postinstall.sh" "$CHECK_DIR/DEBIAN/postinst"
cp "$ROOT/linux/postremove.sh" "$CHECK_DIR/DEBIAN/postrm"
chmod 755 "$CHECK_DIR/DEBIAN/postinst" "$CHECK_DIR/DEBIAN/postrm"

[[ -x "$CHECK_DIR/usr/bin/azip" ]] || fail "安装包缺少可执行程序 usr/bin/azip。"
[[ -f "$CHECK_DIR/usr/share/applications/AZip.desktop" ]] || fail "安装包缺少桌面入口。"
[[ -f "$CHECK_DIR/usr/share/mime/packages/AZip.xml" ]] || fail "安装包缺少分卷 MIME 类型。"
[[ -f "$CHECK_DIR/DEBIAN/postinst" ]] || fail "安装包缺少安装后刷新脚本。"
[[ -f "$CHECK_DIR/DEBIAN/postrm" ]] || fail "安装包缺少卸载后刷新脚本。"
grep -Eq '^Exec=.*%F[[:space:]]*$' "$CHECK_DIR/usr/share/applications/AZip.desktop" \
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

echo "已完成原生构建与静态安装包检查：$OUTPUT"
echo "仍请在目标桌面环境验证首次启动、压缩解压、双击关联和文件管理器集成。"
