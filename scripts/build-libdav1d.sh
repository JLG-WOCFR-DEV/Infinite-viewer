#!/bin/sh
# Builds the static libdav1d that `media-decode` links (decision D10), into target/libdav1d/<version>/.
#
# The sources of dav1d and of meson, its build tool, are downloaded into a new empty directory and checked against
# pinned SHA-256 digests (those of Homebrew's formulae) before anything runs. meson is run from its archive, never
# installed; it needs Python 3.10 or later (`PYTHON` overrides the choice). ninja must be on PATH; nasm is not needed
# on arm64. The library targets the deployment version rustc uses for aarch64-apple-darwin (11.0), so it never raises
# the minimum of the binaries that link it.
#
# .cargo/config.toml gives `system-deps` the library's path and a static link, without pkg-config: run this once per
# checkout before building the v2 crates. A second run with the library already built does nothing.
set -eu

DAV1D_VERSION=1.5.4
DAV1D_URL="https://code.videolan.org/videolan/dav1d/-/archive/$DAV1D_VERSION/dav1d-$DAV1D_VERSION.tar.bz2"
DAV1D_SHA256=2abfb0c89212e6e4733a54e0ae509ec00a5b845a6360946f918806e14aedb011
MESON_VERSION=1.12.1
MESON_URL="https://github.com/mesonbuild/meson/releases/download/$MESON_VERSION/meson-$MESON_VERSION.tar.gz"
MESON_SHA256=ab0a6ca09f8ef70c564c8241fb5a23957886a0b53fb58412b5e07eaf07dba743
DEPLOYMENT_TARGET=11.0

root="$(cd "$(dirname "$0")/.." && pwd)"
prefix="$root/target/libdav1d/$DAV1D_VERSION"
stamp="$prefix/.built"

if [ -f "$stamp" ] && [ -f "$prefix/lib/libdav1d.a" ]; then
  echo "libdav1d $DAV1D_VERSION already built in target/libdav1d/$DAV1D_VERSION"
  exit 0
fi
command -v ninja >/dev/null || { echo "ninja is required (brew install ninja)" >&2; exit 1; }
# meson needs Python 3.10 or later; macOS's own python3 is 3.9.
python=""
for candidate in "${PYTHON:-}" python3.14 python3.13 python3.12 python3.11 python3.10 /opt/homebrew/bin/python3 python3; do
  if [ -n "$candidate" ] && command -v "$candidate" >/dev/null &&
    "$candidate" -c 'import sys; sys.exit(sys.version_info < (3, 10))' 2>/dev/null; then
    python="$candidate"
    break
  fi
done
[ -n "$python" ] || { echo "meson needs Python 3.10 or later (set PYTHON)" >&2; exit 1; }

mkdir -p "$root/target"
work="$(mktemp -d "$root/target/libdav1d-build.XXXXXX")"
trap 'rm -rf "$work"' EXIT

# Verified archives are kept in target/libdav1d/sources/, so a rebuild does not download them again.
sources="$root/target/libdav1d/sources"
mkdir -p "$sources"

fetch() { # url digest file
  if [ -f "$3" ] && [ "$(shasum -a 256 "$3" | cut -d ' ' -f 1)" = "$2" ]; then
    echo "$(basename "$3"): already downloaded, SHA-256 verified"
    return
  fi
  rm -f "$3"
  curl --fail --location --silent --show-error --proto '=https' --output "$3" "$1"
  actual="$(shasum -a 256 "$3" | cut -d ' ' -f 1)"
  if [ "$actual" != "$2" ]; then
    echo "$(basename "$3"): SHA-256 $actual, expected $2" >&2
    rm -f "$3"
    exit 1
  fi
  echo "$(basename "$3"): $(wc -c <"$3" | tr -d ' ') bytes, SHA-256 verified"
}

mkdir "$work/dav1d" "$work/meson" "$work/build"
fetch "$DAV1D_URL" "$DAV1D_SHA256" "$sources/dav1d-$DAV1D_VERSION.tar.bz2"
fetch "$MESON_URL" "$MESON_SHA256" "$sources/meson-$MESON_VERSION.tar.gz"
tar -xjf "$sources/dav1d-$DAV1D_VERSION.tar.bz2" -C "$work/dav1d" --strip-components 1
tar -xzf "$sources/meson-$MESON_VERSION.tar.gz" -C "$work/meson" --strip-components 1

rm -rf "$prefix"
MACOSX_DEPLOYMENT_TARGET="$DEPLOYMENT_TARGET" "$python" "$work/meson/meson.py" setup \
  --buildtype release \
  --default-library static \
  --prefix "$prefix" \
  --libdir lib \
  -Denable_tools=false \
  -Denable_examples=false \
  -Denable_tests=false \
  -Denable_docs=false \
  "$work/build" "$work/dav1d"
MACOSX_DEPLOYMENT_TARGET="$DEPLOYMENT_TARGET" ninja -C "$work/build"
"$python" "$work/meson/meson.py" install -C "$work/build" --quiet
cp "$work/dav1d/COPYING" "$prefix/COPYING"
echo "dav1d $DAV1D_VERSION ($DAV1D_SHA256), meson $MESON_VERSION, macOS $DEPLOYMENT_TARGET" >"$stamp"
echo "libdav1d $DAV1D_VERSION built in target/libdav1d/$DAV1D_VERSION"
