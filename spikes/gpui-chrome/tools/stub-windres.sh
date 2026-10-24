#!/bin/sh
# Type-check-only stand-in for x86_64-w64-mingw32-windres (not installed on this Mac).
# `cargo check --target x86_64-pc-windows-gnu` runs gpui-pre's build.rs, which embeds the
# Windows manifest through embed-resource. Checking never links, so an empty COFF placeholder is
# enough. Never use this for a real Windows build: install mingw-w64 or build on Windows (MSVC).
case "$1" in -V|--version) echo "GNU windres (spike stub)"; exit 0;; esac
while [ $# -gt 0 ]; do
  if [ "$1" = "--output" ]; then : > "$2"; exit 0; fi
  shift
done
exit 0
