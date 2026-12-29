#!/usr/bin/env python3
"""Similarity bench report (roadmap v2, jalon S, spike S0).

    python3 scripts/similarity-lab.py --root <corpus>/R7 [--label s0] [--samples 200] [--threads 4]

Builds `similarity-lab` in release and writes `artifacts/v2/similarity/<label>.json`: the quality of each method on the
test half, the time per photo, the peak memory, the git SHA and the machine identity. The quality part runs twice, at
the same time, and the script fails when both passes do not agree. Times are then measured alone, one photo at a time;
the load is recorded. A busy machine only adds time, so it can meet the 100 ms threshold but not fail it.

The report names photos by their public id at most: it never holds a local path or pixels.
"""

from __future__ import annotations

import concurrent.futures
import hashlib
import importlib.util
import json
import re
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CORPUS = ROOT / "tests" / "similarity-corpus"
OUT = ROOT / "artifacts" / "v2" / "similarity"
BINARY = ROOT / "target" / "release" / "similarity-lab"
INDEXING_P95_MS = 100
MEMORY_MAX_BYTES = 1 << 30


def load(name: str):
    spec = importlib.util.spec_from_file_location(name.replace("-", "_"), ROOT / "scripts" / f"{name}.py")
    if spec is None or spec.loader is None:
        raise SystemExit(f"cannot load scripts/{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def option(arguments: list[str], name: str, default: str | None = None) -> str:
    if name in arguments[:-1]:
        return arguments[arguments.index(name) + 1]
    if default is None:
        raise SystemExit(__doc__)
    return default


def lab(command: str, root: str, *more: str) -> tuple[dict, int]:
    """One command of the bench: its JSON and its peak memory footprint in bytes (macOS `time -l`)."""
    result = subprocess.run(
        ["/usr/bin/time", "-l", str(BINARY), command, "--root", root, "--manifest", str(CORPUS / "manifest.tsv"),
         "--groups", str(CORPUS / "hdrplus-groups.tsv"), *more],
        cwd=ROOT, capture_output=True, text=True, check=False,
    )
    if result.returncode != 0:
        raise SystemExit(f"similarity-lab {command} failed:\n{result.stderr}")
    peak = re.search(r"(\d+)\s+peak memory footprint", result.stderr)
    return json.loads(result.stdout), int(peak[1]) if peak else 0


def main(arguments: list[str]) -> int:
    root, label = option(arguments, "--root"), option(arguments, "--label", "s0")
    if not label.replace("-", "").replace("_", "").isalnum():
        raise SystemExit("--label takes letters, digits, '-' and '_' only")
    if load("similarity-corpus").verify(Path(root)) != 0:
        return 1
    subprocess.run(
        ["cargo", "build", "--locked", "--release", "-p", "infinite-viewer-similarity-lab"], cwd=ROOT, check=True
    )
    gates = load("v2-gates")
    threads = option(arguments, "--threads", "4")
    started = time.monotonic()
    with concurrent.futures.ThreadPoolExecutor(2) as pool:
        first, second = pool.map(lambda _: lab("quality", root, "--threads", threads)[0], range(2))
    if first != second:
        print("FAIL two passes gave different quality figures")
        return 1
    duration = time.monotonic() - started

    load_before = gates.machine_load()
    timing, peak = lab("timing", root, "--samples", option(arguments, "--samples", "200"))
    load_after = gates.machine_load()
    busy = bool(load_before["busy"] or load_after["busy"])
    times = {name: {key: value for key, value in gates.summary(timing[name], "ms", timing["durationS"]).items()
                    if key != "samples"}
             for name in ("readAndDecodeMs", "classicalMs", "visionMs", "decodeAndVisionMs")}
    manifest = (CORPUS / "manifest.tsv").read_text(encoding="utf-8").splitlines()[1:]
    report = {
        "schema": "infinite-viewer/v2/similarity@1",
        "label": label,
        "provenance": gates.provenance(),
        "machine": gates.machine(),
        "corpus": {"name": "R7", "photos": len(manifest),
                   "manifestSha256": hashlib.sha256((CORPUS / "manifest.tsv").read_bytes()).hexdigest(),
                   "groupsSha256": hashlib.sha256((CORPUS / "hdrplus-groups.tsv").read_bytes()).hexdigest()},
        "quality": first,
        "qualityPasses": {"count": 2, "identical": True, "durationS": round(duration, 1)},
        "timing": {
            "loadBefore": load_before,
            "loadAfter": load_after,
            "visionFirstCallMs": round(timing["visionFirstCallMs"], 2),
            "visionVectorBytesF32": timing["visionElements"] * 4,
            "peakMemoryBytes": peak,
            **times,
            "indexingWithVision": {
                "p95MaxMs": INDEXING_P95_MS,
                "verdict": "pass" if times["decodeAndVisionMs"]["p95"] <= INDEXING_P95_MS
                else "inconclusive: busy machine" if busy else "fail",
            },
            "memory": {"maxBytes": MEMORY_MAX_BYTES, "verdict": "pass" if 0 < peak <= MEMORY_MAX_BYTES else "fail"},
        },
    }
    text = json.dumps(report, indent=2, ensure_ascii=False) + "\n"
    for private in (root, str(Path.home()), str(ROOT)):
        if private in text:
            raise SystemExit("the report quotes a local path; nothing written")
    OUT.mkdir(parents=True, exist_ok=True)
    target = OUT / f"{label}.json"
    target.write_text(text, encoding="utf-8")

    variants, series = first["nearVariants"], first["series"]
    for row in variants["methods"]:
        print(f"variants {row['method']}: recall@10 {row['recallAt10']}, light {row['light']['recallAt10']}, "
              f"angle {row['angle']['recallAt10']}, generated {row['generatedRecallAt10']}")
    print(f"  Vision against classical: {variants['visionAgainstClassical']}")
    for row in series["methods"]:
        print(f"series {row['method']}: F1 {row['f1']} (calibration {row['calibrationF1']}) {row['parameters']}")
    print(f"  Vision against time+phash: {series['visionAgainstTimeHash']}")
    print(f"  Vision against the strongest classical: {series['visionAgainstStrongestClassical']}")
    print(f"Vision in int8: {variants['visionInt8']}")
    for name, value in times.items():
        print(f"{name}: p50 {value['p50']}, p95 {value['p95']}, p99 {value['p99']}, max {value['max']}")
    print(f"peak memory {peak / 2**20:.0f} MiB, load {load_before['loadavg_1m']} → {load_after['loadavg_1m']}, "
          f"indexing: {report['timing']['indexingWithVision']['verdict']}")
    print(f"report: {target.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
