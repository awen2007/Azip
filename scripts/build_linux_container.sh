#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="$(node -p "require('./package.json').version")"
NAME="AZip-${VERSION}-kylin10-amd64.deb"
OUTPUT="$ROOT/artifacts/linux-container-output"

command -v docker >/dev/null 2>&1 || { echo "错误：需要 Docker。" >&2; exit 1; }
docker info >/dev/null 2>&1 || { echo "错误：请先启动 Docker。" >&2; exit 1; }

rm -rf "$OUTPUT"
mkdir -p "$OUTPUT"
docker buildx build \
    --platform linux/amd64 \
    --file linux/Dockerfile.kylin \
    --build-arg "BASE_IMAGE=${AZIP_BASE_IMAGE:-ubuntu:20.04}" \
    --target export \
    --output "type=local,dest=$OUTPUT" \
    .

[[ -f "$OUTPUT/$NAME" ]] || { echo "错误：容器未生成 $NAME。" >&2; exit 1; }
[[ -f "$OUTPUT/$NAME.sha256" ]] || { echo "错误：容器未生成 SHA-256 文件。" >&2; exit 1; }
mkdir -p "$ROOT/release"
cp "$OUTPUT/$NAME" "$OUTPUT/$NAME.sha256" "$ROOT/release/"
echo "已生成麒麟兼容构建（尚需麒麟实机验证）：$ROOT/release/$NAME"
