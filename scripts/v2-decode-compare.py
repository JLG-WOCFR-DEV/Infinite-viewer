#!/usr/bin/env python3
"""Two builds of the decoder on the same files, alternated, so that both see the same machine load (lots B2 and B3).

    python3 scripts/v2-decode-compare.py --old <v2-decode-conformance> --new <v2-decode-conformance> --label <label>
        [--old-sha <commit>] [--size 12000x8334] [--runs 3] [--ids jpeg8-srgb,jxl-pq]

A report taken before a change and another taken after it are only comparable on an idle machine. This runs
`bench-files` of the old binary and of the new one on one generated file at a time, `--runs` times, the old one first
on even runs and the new one first on odd runs, and records for each run the wall time of `decode_working` and the processor time of the whole process, file read included. On a
busy machine the processor time is the one to read: the load moves it far less than the wall time.

`--old` is a `v2-decode-conformance` built at an earlier commit, in `cargo --release`, and kept aside; `--new` defaults
to this checkout's. Inputs are the generated files of `scripts/v2-decode-measures.py`, under
`target/v2-decode-bench/<size>/`; `artifacts/v2/bench/compare-<label>.json` names no path.
"""

from __future__ import annotations

import importlib.util
import json
import os
import resource
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "artifacts" / "v2" / "bench"
INPUTS = ROOT / "target" / "v2-decode-bench"
NEW = ROOT / "target" / "release" / "v2-decode-conformance"


def gates_module():
    spec = importlib.util.spec_from_file_location("v2_gates", ROOT / "scripts" / "v2-gates.py")
    if spec is None or spec.loader is None:
        raise SystemExit("cannot load scripts/v2-gates.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def option(arguments: list[str], name: str, default: str) -> str:
    if name not in arguments:
        return default
    index = arguments.index(name)
    if index + 1 >= len(arguments):
        raise SystemExit(f"{name} needs a value")
    return arguments[index + 1]


def children_cpu_seconds() -> float:
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


def decode_once(binary: Path, listing: Path) -> dict:
    """One process, one decode: the wall time `bench-files` reports and the processor time the process took."""
    before = children_cpu_seconds()
    done = subprocess.run([str(binary), "bench-files", str(listing), "1"], stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL, text=True, check=True)
    case = json.loads(done.stdout)["cases"][0]
    if "samplesMs" not in case:
        raise SystemExit(f"{binary.name} does not decode {case.get('id')}: {case.get('error')}")
    return {"wallMs": round(case["samplesMs"][0], 1), "cpuS": round(children_cpu_seconds() - before, 2)}


def summary(runs: list[dict]) -> dict:
    walls = [run["wallMs"] for run in runs]
    cpus = [run["cpuS"] for run in runs]
    return {"wallMinMs": min(walls), "wallMedianMs": statistics.median(walls),
            "cpuMinS": min(cpus), "cpuMedianS": statistics.median(cpus)}


def main(arguments: list[str]) -> int:
    label = option(arguments, "--label", "")
    if "--old" not in arguments:
        raise SystemExit("--old <binary> is required: a v2-decode-conformance built at the commit to compare with")
    old = Path(option(arguments, "--old", "")).resolve()
    new = Path(option(arguments, "--new", str(NEW))).resolve()
    size = option(arguments, "--size", "12000x8334")
    runs = option(arguments, "--runs", "3")
    if not label.replace("-", "").replace("_", "").isalnum() or not runs.isdigit() or int(runs) < 1:
        raise SystemExit("--label takes letters, digits, '-' and '_', --runs a positive integer")
    for binary in (old, new):
        if not binary.is_file():
            raise SystemExit(f"no such binary: {binary.name}; --old and --new take a built v2-decode-conformance")
    directory = INPUTS / size
    files = {path.stem: path for path in sorted(directory.glob("*")) if path.is_file() and path.suffix != ".json"}
    if not files:
        raise SystemExit(f"no generated file for {size}: run scripts/v2-decode-measures.py first")
    ids = option(arguments, "--ids", ",".join(files)).split(",")
    missing = [image for image in ids if image not in files]
    if missing:
        raise SystemExit(f"no generated file named {', '.join(missing)} at {size}")
    gates = gates_module()
    cases = []
    with tempfile.TemporaryDirectory() as scratch:
        listing = Path(scratch) / "list.json"
        for image in ids:
            listing.write_text(json.dumps([{"id": image, "description": image, "path": str(files[image])}]),
                               encoding="utf-8")
            case = {"id": image, "old": [], "new": [], "loads": []}
            for run in range(int(runs)):
                # Whichever goes second starts on a machine the first one has just loaded: take turns.
                order = (("old", old), ("new", new)) if run % 2 == 0 else (("new", new), ("old", old))
                for name, binary in order:
                    case[name].append(decode_once(binary, listing))
                case["loads"].append(round(os.getloadavg()[0], 1))
            case["oldSummary"], case["newSummary"] = summary(case["old"]), summary(case["new"])
            cases.append(case)
            before, after = case["oldSummary"], case["newSummary"]
            print(f"{size} {image}: processor {before['cpuMedianS']:.2f} -> {after['cpuMedianS']:.2f} s (median), "
                  f"wall {before['wallMinMs']:.0f} -> {after['wallMinMs']:.0f} ms (best), load {case['loads']}",
                  flush=True)
    report = {
        "label": label,
        "schema": "infinite-viewer/v2/decode-compare@1",
        "measures": "media_decode::decode_working on one generated file per process, by `v2-decode-conformance "
                    "bench-files` of two builds run in turn, each going first every other run. wallMs is the decode alone; cpuS is the user and system "
                    "time of the whole process, file read included. loads are the 1-minute average after each pair.",
        "provenance": gates.provenance(),
        "old": {"gitSha": option(arguments, "--old-sha", "unknown"), "binary": "given with --old"},
        "new": {"binary": "this checkout's" if new == NEW.resolve() else "given with --new"},
        "machine": gates.machine(),
        "size": size,
        "runs": int(runs),
        "cases": cases,
    }
    text = json.dumps(report, indent=2, ensure_ascii=False) + "\n"
    for private in (str(Path.home()), str(ROOT)):
        if private in text:
            raise SystemExit("the report quotes a local path; nothing written")
    OUT.mkdir(parents=True, exist_ok=True)
    target = OUT / f"compare-{label}.json"
    target.write_text(text, encoding="utf-8")
    print(f"report: {target.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
