#!/bin/sh
# Strict Clippy on the v2 members for another OS, from macOS, with no target sysroot:
#
#     scripts/v2-cross-clippy.sh linux     # x86_64-unknown-linux-gnu
#     scripts/v2-cross-clippy.sh windows   # x86_64-pc-windows-gnu
#
# Type checking only. The C compiler, pkg-config and windres are stubs that let build scripts finish without
# producing anything usable; nothing links. It catches Rust errors in `cfg(target_os)` code before a session on the
# target machine. It replaces neither the build nor the tests there (`npm run quality:v2`).
set -eu
root="$(cd "$(dirname "$0")/.." && pwd)"
case "${1:-}" in
  linux) target=x86_64-unknown-linux-gnu;;
  windows) target=x86_64-pc-windows-gnu;;
  *) echo "usage: $0 linux|windows" >&2; exit 2;;
esac
variable="$(echo "$target" | tr '-' '_')"
export "CC_$variable=$root/scripts/v2-stub-cc.sh"
export "CXX_$variable=$root/scripts/v2-stub-cc.sh"
export "AR_$variable=ar"
export "RC_$variable=$root/scripts/v2-stub-windres.sh"
export PKG_CONFIG="$root/scripts/v2-stub-pkg-config.sh"
export PKG_CONFIG_ALLOW_CROSS=1
# Its own target directory: stub-built C objects never mix with real artefacts.
exec cargo clippy --locked --target "$target" --target-dir "$root/target/cross-check" --all-targets --all-features \
  -p infinite-viewer-gpui -p infinite-viewer-ui-kit -p infinite-viewer-viewport-surface -p infinite-viewer-viewport-renderer -p infinite-viewer-decoded-image -p infinite-viewer-media-transport -p infinite-viewer-preview-cache \
  -- -D warnings
