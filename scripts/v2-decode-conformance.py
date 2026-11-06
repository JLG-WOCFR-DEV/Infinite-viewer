#!/usr/bin/env python3
"""Decode conformance report (phase 2 plan, P2.0): synthetic fixtures and the real corpus against their references.

    python3 scripts/v2-decode-conformance.py [--label baseline-v1-8bit] [--corpus <root>]
    python3 scripts/v2-decode-conformance.py --bench [--label <label>] [--samples 7]
    python3 scripts/v2-decode-conformance.py --cache-bench [--label <label>] [--samples 7] [--corpus <root>]

Builds `v2-decode-conformance` in release, runs it and writes `artifacts/v2/conformance/<label>.json` with the git
SHA and the machine identity of the v2 gates. The corpus root comes from `--corpus` or `INFINITE_VIEWER_V2_CORPUS`;
without one, only the fixtures are measured. The report names corpus files by their manifest path: it never holds a
local path or pixels, and the script refuses to write one that quotes the corpus root or the home directory.

The report records measures, it does not gate: phase 2 exit criterion 3 is checked by P2.6 on the v2 decoders.

`--bench` times the v2 decode of 24 MP sources built in memory (one per conversion path) and writes
`artifacts/v2/bench/decode-<label>.json` with p50, p95, p99, maximum, sample count and duration per case, plus the
same provenance and machine identity.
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
BENCH_OUT = ROOT / "artifacts" / "v2" / "bench"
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


def bench(arguments: list[str], label: str) -> int:
    samples = option(arguments, "--samples") or "7"
    if not samples.isdigit() or int(samples) < 1:
        raise SystemExit("--samples takes a positive integer")
    subprocess.run(
        ["cargo", "build", "--locked", "--release", "-p", "infinite-viewer-v2-conformance"], cwd=ROOT, check=True
    )
    result = subprocess.run(
        [str(BINARY), "bench", "--samples", samples], cwd=ROOT, capture_output=True, text=True, check=False
    )
    if result.returncode != 0:
        print(result.stderr, file=sys.stderr)
        return result.returncode
    raw = json.loads(result.stdout)
    gates = gates_module()
    cases = [
        {key: case[key] for key in case if key != "samplesMs"}
        | {"decodeMs": gates.summary(case["samplesMs"], "ms", case["durationS"])}
        for case in raw["cases"]
    ]
    report = {
        "label": label,
        "provenance": gates.provenance(),
        "machine": gates.machine(),
        **{key: raw[key] for key in raw if key != "cases"},
        "build": "cargo --release",
        "cases": cases,
    }
    text = json.dumps(report, indent=2, ensure_ascii=False) + "\n"
    for private in (str(Path.home()), str(ROOT)):
        if private in text:
            raise SystemExit("the report quotes a local path; nothing written")
    BENCH_OUT.mkdir(parents=True, exist_ok=True)
    target = BENCH_OUT / f"decode-{label}.json"
    target.write_text(text, encoding="utf-8")
    for case in cases:
        timing = case["decodeMs"]
        print(f"{case['id']}: p50 {timing['p50']} ms, p95 {timing['p95']} ms, max {timing['max']} ms ({timing['count']} samples)")
    print(f"report: {target.relative_to(ROOT)}")
    return 0


def cache_bench(arguments: list[str], label: str) -> int:
    samples = option(arguments, "--samples") or "7"
    if not samples.isdigit() or int(samples) < 1:
        raise SystemExit("--samples takes a positive integer")
    corpus = option(arguments, "--corpus") or os.environ.get("INFINITE_VIEWER_V2_CORPUS")
    subprocess.run(
        ["cargo", "build", "--locked", "--release", "-p", "infinite-viewer-v2-conformance"], cwd=ROOT, check=True
    )
    command = [str(BINARY), "cache-bench", "--samples", samples] + (["--corpus", corpus] if corpus else [])
    result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, check=False)
    if result.returncode != 0:
        print(result.stderr, file=sys.stderr)
        return result.returncode
    raw = json.loads(result.stdout)
    gates = gates_module()
    cases = [
        {key: case[key] for key in case if key not in ("putSamplesMs", "getSamplesMs")}
        | {
            "putMs": gates.summary(case["putSamplesMs"], "ms", case["durationS"]),
            "getMs": gates.summary(case["getSamplesMs"], "ms", case["durationS"]),
        }
        for case in raw["cases"]
    ]
    report = {
        "label": label,
        "provenance": gates.provenance(),
        "machine": gates.machine(),
        **{key: raw[key] for key in raw if key != "cases"},
        "build": "cargo --release",
        "cases": cases,
    }
    text = json.dumps(report, indent=2, ensure_ascii=False) + "\n"
    for private in (str(Path.home()), str(ROOT)):
        if private in text:
            raise SystemExit("the report quotes a local path; nothing written")
    BENCH_OUT.mkdir(parents=True, exist_ok=True)
    target = BENCH_OUT / f"cache-{label}.json"
    target.write_text(text, encoding="utf-8")
    for case in cases:
        print(
            f"{case['id']}: {case['previewSize']} {case['entryBytes'] / 1e6:.1f} MB, "
            f"put p50 {case['putMs']['p50']} ms, get p50 {case['getMs']['p50']} ms"
        )
    print(f"report: {target.relative_to(ROOT)}")
    return 0


def main(arguments: list[str]) -> int:
    default = "bench" if "--bench" in arguments or "--cache-bench" in arguments else "baseline-v1-8bit"
    label = option(arguments, "--label") or default
    if not label.replace("-", "").replace("_", "").isalnum():
        raise SystemExit("--label takes letters, digits, '-' and '_' only")
    if "--bench" in arguments:
        return bench(arguments, label)
    if "--cache-bench" in arguments:
        return cache_bench(arguments, label)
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
