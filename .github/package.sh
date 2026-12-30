#!/usr/bin/env bash
# Prépare l'archive d'une release : package.sh TAG CIBLE
set -euo pipefail

tag=$1
target=$2
name="heartai-$tag-$target"
bin="${CARGO_TARGET_DIR:-target}/$target/release/heartai"

mkdir -p "dist/$name"
case "$target" in
  *windows*) cp "$bin.exe" "dist/$name/" ;;
  *) cp "$bin" "dist/$name/" ;;
esac
cp -R README.md CHANGELOG.md LICENSE catalog examples skills "dist/$name/"

cd dist
case "$target" in
  *windows*) archive="$name.zip"; 7z a -bso0 "$archive" "$name" ;;
  *) archive="$name.tar.gz"; tar -czf "$archive" "$name" ;;
esac
rm -r "$name"

if command -v sha256sum > /dev/null; then
  sha256sum "$archive" > "$archive.sha256"
else
  shasum -a 256 "$archive" > "$archive.sha256"
fi
