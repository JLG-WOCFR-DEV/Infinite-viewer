#!/bin/sh
# Type-check-only stand-in for x86_64-w64-mingw32-windres, for `cargo v2-check --target x86_64-pc-windows-gnu`
# on macOS: RC_x86_64_pc_windows_gnu="$PWD/scripts/v2-stub-windres.sh". gpui-pre-platform's build script embeds the
# Windows manifest through embed-resource; checking never links, so an empty COFF placeholder is enough. Never use
# it for a real Windows build: build on Windows with MSVC, or install mingw-w64.
case "$1" in -V|--version) echo "GNU windres (type-check stub)"; exit 0;; esac
while [ $# -gt 0 ]; do
  if [ "$1" = "--output" ]; then : > "$2"; exit 0; fi
  shift
done
exit 0
