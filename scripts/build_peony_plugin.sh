#!/usr/bin/env bash
# 编译麒麟 Peony 右键菜单插件。
# 用法：PEONY_PLUGIN_VERSION=<目标机 Peony 的 MetaData version> bash scripts/build_peony_plugin.sh [输出目录]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PLUGIN_DIR="$ROOT/linux/peony-plugin"
PEONY_VERSION="${PEONY_PLUGIN_VERSION:?请通过 PEONY_PLUGIN_VERSION 指定目标机 Peony 插件的 version 字符串}"
OUT_DIR="${1:-$ROOT/build/peony-plugin}"

mkdir -p "$OUT_DIR"
sed "s/@PEONY_PLUGIN_VERSION@/${PEONY_VERSION//\//\\/}/g" \
    "$PLUGIN_DIR/plugin.json.in" > "$PLUGIN_DIR/plugin.json"
trap 'rm -f "$PLUGIN_DIR/plugin.json"' EXIT

# 复制源码到独立构建目录，避免在源码目录留下 qmake 中间产物。
SRC_COPY="$OUT_DIR/src"
rm -rf "$SRC_COPY"
mkdir -p "$SRC_COPY"
cp -R "$PLUGIN_DIR/include" "$SRC_COPY/"
cp "$PLUGIN_DIR/azip_menu_plugin.h" "$PLUGIN_DIR/azip_menu_plugin.cpp" \
   "$PLUGIN_DIR/peony-plugin.pro" "$PLUGIN_DIR/plugin.json" "$SRC_COPY/"

(
    cd "$SRC_COPY"
    qmake peony-plugin.pro
    make -j"${JOBS:-2}"
)

SO_FILE="$SRC_COPY/libpeony-menu-plugin-azip.so"
if [[ ! -f "$SO_FILE" ]]; then
    SO_FILE="$(find "$SRC_COPY" -name '*.so' | head -n 1)"
fi
[[ -n "$SO_FILE" && -f "$SO_FILE" ]] || { echo "未找到编译生成的 .so" >&2; exit 1; }

cp "$SO_FILE" "$OUT_DIR/libpeony-menu-plugin-azip.so"
echo "已生成 Peony 右键菜单插件（MetaData.version=$PEONY_VERSION）：$OUT_DIR/libpeony-menu-plugin-azip.so"
