#!/bin/sh
# Type-check-only stand-in for a cross C compiler, for `cargo clippy --target x86_64-unknown-linux-gnu` or
# `x86_64-pc-windows-gnu` on macOS, where no target sysroot exists: CC_<target>="$PWD/scripts/v2-stub-cc.sh".
# Build scripts that bundle C (SQLite in catalog-store, the log shim of wayland-backend, FreeType) then finish with
# empty objects. Checking never links, so nothing reads them. Never use it for a real build: build on the target OS.
# cc-rs detects the compiler family: `-E` on a probe file (`gcc` in the output means GNU), then `-?`, which only
# MSVC accepts. Answering both as GCC keeps GNU-style flags with `-o`.
case "$1" in
  --version|-v) echo "cc (type-check stub)"; exit 0;;
  -E) echo "gcc"; exit 0;;
  "-?") exit 1;;
esac
while [ $# -gt 0 ]; do
  case "$1" in
    -o) : > "$2"; exit 0;;
    -o*) : > "${1#-o}"; exit 0;;
  esac
  shift
done
exit 0
