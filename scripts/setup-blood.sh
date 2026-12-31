#!/bin/sh
# Installs the Blood compiler that `blood/workspace.blood` pins into `.cache/blood`: nothing outside the checkout.
set -eu
version=0.0.28
sha256=67037f4b13d6e8eacfd9f320dac2a02f9f6fe393263bed06d02ba281db2d9ee1
[ "$(uname -sm)" = "Darwin arm64" ] || { echo "only macOS on Apple Silicon is set up" >&2; exit 1; }
target="$(cd "$(dirname "$0")/.." && pwd)/.cache/blood"
if [ -x "$target/blood" ] && "$target/blood" --version | grep -q "^blood $version "; then exit 0; fi
mkdir -p "$target"
archive="$target/blood.tar.gz"
curl -fsSL -o "$archive" "https://github.com/anomalyco/blood/releases/download/v$version/blood-$version-macos-arm64.tar.gz"
echo "$sha256  $archive" | shasum -a 256 -c -
tar xzf "$archive" -C "$target"
rm "$archive"
