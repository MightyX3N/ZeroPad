#!/usr/bin/env bash
# Builds single-file programs of the protocol test and zips them.
set -euo pipefail
cd "$(dirname "$0")/.."
bun run build:web
mkdir -p dist
rm -rf dist/*
for target in windows-x64 linux-x64 darwin-arm64 darwin-x64; do
  name="ZeroPad-ProtocolTest-$target"
  out="dist/$name/ZeroPad-ProtocolTest"
  [ "$target" = "windows-x64" ] && out="$out.exe"
  mkdir -p "dist/$name"
  bun build src/server.ts --compile --minify --target="bun-$target" --outfile "$out"
  cp README.md NOTICE.md "dist/$name/"
  (cd dist && zip -qr "$name.zip" "$name")
done
ls -la dist/*.zip
