#!/usr/bin/env python3
"""Decode conformance report (phase 2 plan, P2.0): synthetic fixtures and the real corpus against their references.

    python3 scripts/v2-decode-conformance.py [--label baseline-v1-8bit] [--corpus <root>]

Builds `v2-decode-conformance` in release, runs it and writes `artifacts/v2/conformance/<label>.json` with the git
SHA and the machine identity of the v2 gates. The corpus root comes from `--corpus` or `INFINITE_VIEWER_V2_CORPUS`;
without one, only the fixtures are measured. The report names corpus files by their manifest path: it never holds a
local path or pixels, and the script refuses to write one that quotes the corpus root or the home directory.

The report records measures, it does not gate: phase 2 exit criterion 3 is checked by P2.6 on the v2 decoders.
"""

from __future__ import annotations

import importlib.util
import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "artifacts" / "v2" / "conformance"
BINARY = ROOT / "target" / "release" / ("v2-decode-conformance.exe" if sys.platform == "win32" else "v2-decode-conformance")


def gates_module():
    """The v2 gates script, for its machine identity and provenance (one definition for every v2 report)."""
    spec = importlib.util.spec_from_file_location("v2_gates", ROOT / "scripts" / "v2-gates.py")
    if spec is None or spec.loader is None:
        raise SystemExit("cannot load scripts/v2-gates.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def option(arguments: list[str], name: str) -> str | None:
    if name not in arguments:
        return None
    index = arguments.index(name)
    if index + 1 >= len(arguments):
        raise SystemExit(f"{name} needs a value")
    return arguments[index + 1]


def main(arguments: list[str]) -> int:
    label = option(arguments, "--label") or "baseline-v1-8bit"
    if not label.replace("-", "").replace("_", "").isalnum():
        raise SystemExit("--label takes letters, digits, '-' and '_' only")
    corpus = option(arguments, "--corpus") or os.environ.get("INFINITE_VIEWER_V2_CORPUS")
    subprocess.run(
        ["cargo", "build", "--locked", "--release", "-p", "infinite-viewer-v2-conformance"], cwd=ROOT, check=True
    )
    command = [str(BINARY), "run"] + (["--corpus", corpus] if corpus else [])
    result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, check=False)
    if result.returncode != 0:
        print(result.stderr, file=sys.stderr)
        return result.returncode
    report = json.loads(result.stdout)
    gates = gates_module()
    report = {"label": label, "provenance": gates.provenance(), "machine": gates.machine(), **report}
    text = json.dumps(report, indent=2, ensure_ascii=False) + "\n"
    for private in filter(None, (corpus, str(Path.home()), str(ROOT))):
        if private in text:
            raise SystemExit("the report quotes a local path; nothing written")
    OUT.mkdir(parents=True, exist_ok=True)
    target = OUT / f"{label}.json"
    target.write_text(text, encoding="utf-8")
    for decoder in report["decoders"]:
        print(f"{decoder['id']}: {decoder['fixturesPassing']}/{decoder['fixtures']} fixtures meet criterion 3")
    summary = report["corpus"].get("summary")
    if summary:
        print(f"corpus: {summary['decoded']}/{summary['images']} images decoded, {summary['errors']} errors")
    print(f"report: {target.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
