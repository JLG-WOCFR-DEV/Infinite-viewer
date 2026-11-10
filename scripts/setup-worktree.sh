#!/bin/sh
# Prepares a linked worktree for the local suite, offline. Safe to run again.
#
# It links node_modules (root and the four workspaces) to the main repository where the worktree has none and the
# main repository has one, refuses when the two package-lock.json files differ, and checks that the main
# repository's .venv (or the worktree's own, if it has one) runs Python 3.11 or newer with jsonschema and Pillow.
# It installs and downloads nothing.
set -eu

fail() {
  printf 'setup-worktree: %s\n' "$1" >&2
  exit 1
}

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
worktree_root=$(git -C "$script_dir" rev-parse --show-toplevel 2>/dev/null) ||
  fail 'this script must stay inside a checkout of the repository.'
common_dir=$(git -C "$worktree_root" rev-parse --path-format=absolute --git-common-dir 2>/dev/null) ||
  fail 'git could not report the shared .git directory (git 2.31 or newer is needed).'
[ "$(basename "$common_dir")" = '.git' ] || fail "the shared git directory is not a main checkout's .git: $common_dir"
main_root=$(dirname "$common_dir")

if [ "$main_root" = "$worktree_root" ]; then
  printf 'This is the main checkout; nothing to link.\n'
else
  [ -f "$main_root/package-lock.json" ] || fail 'the main repository has no package-lock.json to compare with.'
  cmp -s "$worktree_root/package-lock.json" "$main_root/package-lock.json" ||
    fail "package-lock.json differs from the main repository's; its node_modules would not match, so nothing was linked."
fi

command -v node >/dev/null 2>&1 || fail 'node is not on PATH; the local suite needs it.'
# The suite prefers the checkout's own .venv, so check that one when it exists.
if [ -e "$worktree_root/.venv/bin/python" ]; then
  python="$worktree_root/.venv/bin/python"
  python_label='checkout .venv'
else
  python="$main_root/.venv/bin/python"
  python_label='main repository .venv'
  [ -e "$python" ] ||
    fail 'the main repository has no .venv; create it with Python 3.11 or newer and install requirements-dev.txt into it.'
fi
python_report=$(node "$worktree_root/scripts/python-environment.mjs" "$python" "$python_label" 2>&1) ||
  fail "$python_report"

if [ "$main_root" != "$worktree_root" ]; then
  for relative in . apps/desktop packages/ui packages/contracts tests/e2e; do
    if [ "$relative" = . ]; then
      target="$worktree_root/node_modules"
      source="$main_root/node_modules"
      shown=node_modules
    else
      target="$worktree_root/$relative/node_modules"
      source="$main_root/$relative/node_modules"
      shown="$relative/node_modules"
    fi
    if [ -L "$target" ] && [ ! -e "$target" ]; then
      fail "$shown is a broken link; remove it and run this script again."
    elif [ -e "$target" ]; then
      printf 'kept     %s (already present)\n' "$shown"
    elif [ ! -d "$source" ]; then
      printf 'skipped  %s (the main repository has none)\n' "$shown"
    elif [ ! -d "$(dirname "$target")" ]; then
      printf 'skipped  %s (this checkout has no %s)\n' "$shown" "$relative"
    else
      ln -s "$source" "$target"
      printf 'linked   %s\n' "$shown"
    fi
  done
fi

printf '%s\n' "$python_report"
printf 'Ready. Run:\n  npm run verify:local -- --profile fast\n'
