#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
cargo build --locked -p infinite-viewer-viewport-surface --example appkit_surface
xcrun swiftc -swift-version 6 apps/appkit-probe/main.swift -import-objc-header apps/appkit-probe/bridge.h \
  "$CARGO_TARGET_DIR/debug/examples/libappkit_surface.a" -framework Metal -framework QuartzCore \
  -framework CoreGraphics -framework IOKit -framework CoreVideo -lc++ \
  -o "$CARGO_TARGET_DIR/debug/appkit-probe"
