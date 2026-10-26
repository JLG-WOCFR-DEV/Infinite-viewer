#!/bin/sh
# Type-check-only stand-in for pkg-config, for cross `cargo clippy` from macOS (see scripts/v2-cross-clippy.sh):
# every library exists, with no flags. Build scripts that probe system libraries (fontconfig, xkbcommon) then finish;
# checking never links. Never use it for a real build: on Linux, install the -dev packages instead.
for argument in "$@"; do
  case "$argument" in
    --modversion) echo "999.0"; exit 0;;
    --version) echo "0.29.2"; exit 0;;
  esac
done
exit 0
