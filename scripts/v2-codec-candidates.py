#!/usr/bin/env python3
"""Measurements for decisions D10 (AVIF decoder) and D11 (jxl-oxide upgrade), phase 2 plan.

    python3 scripts/v2-codec-candidates.py [--label <label>] [--megapixels 24,100] [--samples 3] [--corpus <root>]

Builds `tools/v2-codec-candidates` (a standalone workspace: the candidates never enter the product's lockfile),
encodes the inputs locally (sips, ffmpeg with libaom, cjxl), decodes each with every candidate in child processes,
repeats the JPEG XL rows with jxl-oxide 0.12.5 (the product's version, through `cargo update --precise` on the tool's
lockfile, restored afterwards) and with jxl-oxide's rayon pool (left out of the product build), weighs each decoder in a stripped binary, and writes `artifacts/v2/codec-candidates/<label>.json`
with the v2 gates' provenance and machine identity. Inputs stay under the tool's `target/`; the report holds no path,
no pixel and no file name from the corpus beyond its manifest ids.
"""

from __future__ import annotations

import importlib.util
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TOOL = ROOT / "tools" / "v2-codec-candidates"
OUT = ROOT / "artifacts" / "v2" / "codec-candidates"
PRODUCT_JXL = "0.12.5"
LATEST_CACHED_JXL = "0.12.6"
WEIGHTS = ["none", "avif-rust", "avif-rust-next", "dav1d", "jxl-oxide"]


def gates_module():
    spec = importlib.util.spec_from_file_location("v2_gates", ROOT / "scripts" / "v2-gates.py")
    if spec is None or spec.loader is None:
        raise SystemExit("cannot load scripts/v2-gates.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def option(arguments: list[str], name: str, default: str | None = None) -> str | None:
    if name not in arguments:
        return default
    index = arguments.index(name)
    if index + 1 >= len(arguments):
        raise SystemExit(f"{name} needs a value")
    return arguments[index + 1]


def cargo(args: list[str], target: Path) -> None:
    env = {**os.environ, "CARGO_TARGET_DIR": str(target), "CARGO_NET_OFFLINE": "true"}
    subprocess.run(["cargo", *args], cwd=TOOL, env=env, check=True)


def tool_run(binary: Path, arguments: list[str]) -> dict:
    result = subprocess.run([str(binary), *arguments], cwd=TOOL, capture_output=True, text=True, check=False)
    if result.returncode != 0:
        raise SystemExit(f"{binary.name} {' '.join(arguments[:1])} failed: {result.stderr.strip()}")
    return json.loads(result.stdout)


def jxl_variant_rows(inputs: Path, corpus: str | None, samples: str, label: str, precise: str | None,
                     features: list[str]) -> list:
    """The jxl-oxide rows again for one variant: another version through `cargo update --precise` on the tool's
    lockfile (restored afterwards), or another feature set."""
    lock = TOOL / "Cargo.lock"
    saved = lock.read_bytes()
    try:
        if precise:
            env = {**os.environ, "CARGO_NET_OFFLINE": "true"}
            subprocess.run(["cargo", "update", "-p", "jxl-oxide", "--precise", precise], cwd=TOOL, env=env, check=True)
        target = TOOL / "target" / f"jxl-{label}"
        cargo(["build", "--release", "--bin", "v2-codec-candidates", *features], target)
        arguments = ["run", str(inputs), "--samples", samples, "--only", "jxl-oxide", "--jxl-label", label]
        if corpus:
            arguments += ["--corpus", corpus]
        return tool_run(target / "release" / "v2-codec-candidates", arguments)["rows"]
    finally:
        lock.write_bytes(saved)


def weights() -> dict:
    sizes = {}
    for feature in WEIGHTS:
        target = TOOL / "target" / f"weight-{feature}"
        features = ["--no-default-features"] + ([] if feature == "none" else ["--features", feature])
        cargo(["build", "--release", "--bin", "weight", *features], target)
        sizes[feature] = (target / "release" / "weight").stat().st_size
    added = {name: sizes[name] - sizes["none"] for name in WEIGHTS if name != "none"}
    dav1d = Path("/opt/homebrew/opt/dav1d/lib/libdav1d.dylib")
    return {
        "baselineBytes": sizes["none"],
        "addedBytes": added,
        "dynamicLibraries": {"dav1d": dav1d.resolve().stat().st_size if dav1d.exists() else None},
        "note": "stripped release binaries with thin LTO and one codegen unit; libdav1d is linked dynamically from "
        "Homebrew and would have to ship with the app; ImageIO is a system framework",
    }


def summarise(rows: list, gates) -> list:
    out = []
    for row in rows:
        attempts = row["attempts"]
        ok = [a for a in attempts if a.get("status") == "ok"]
        statuses = sorted({a.get("status") for a in attempts})
        entry = {key: row[key] for key in ("input", "origin", "container", "candidate")}
        entry["status"] = "ok" if len(ok) == len(attempts) else "/".join(statuses)
        failure = next((a for a in attempts if a.get("status") != "ok"), None)
        if failure:
            entry["failure"] = {k: failure[k] for k in failure if k in ("status", "error", "exit", "signal", "afterS")}
        if ok:
            first = ok[0]
            entry |= {k: first[k] for k in ("size", "sourceBits", "signal") if k in first}
            entry["totalMs"] = gates.summary([a["totalMs"] for a in ok], "ms", sum(a["totalMs"] for a in ok) / 1000)
            entry["codecMs"] = gates.summary([a["codecMs"] for a in ok], "ms", sum(a["codecMs"] for a in ok) / 1000)
            rss = [a["peakRssBytes"] for a in ok if a.get("peakRssBytes")]
            entry["peakRssBytes"] = max(rss) if rss else None
            if "criterion3" in first:
                c3 = first["criterion3"]
                entry["criterion3"] = {k: c3[k] for k in c3 if k != "patches"}
            if "reference" in first:
                entry["reference"] = first["reference"]
        out.append(entry)
    return out


def main(arguments: list[str]) -> int:
    label = option(arguments, "--label", "d10-d11")
    megapixels = option(arguments, "--megapixels", "24,100")
    samples = option(arguments, "--samples", "3")
    corpus = option(arguments, "--corpus") or os.environ.get("INFINITE_VIEWER_V2_CORPUS")
    started = time.monotonic()
    target = TOOL / "target"
    cargo(["build", "--release", "--bin", "v2-codec-candidates"], target)
    binary = target / "release" / "v2-codec-candidates"
    inputs = target / "inputs"
    if inputs.exists():
        shutil.rmtree(inputs)
    subprocess.run([str(binary), "inputs", str(inputs), "--megapixels", megapixels], cwd=TOOL, check=True)
    run_arguments = ["run", str(inputs), "--samples", samples, "--jxl-label", LATEST_CACHED_JXL]
    if corpus:
        run_arguments += ["--corpus", corpus]
    rows = (
        tool_run(binary, run_arguments)["rows"]
        + jxl_variant_rows(inputs, corpus, samples, PRODUCT_JXL, PRODUCT_JXL, [])
        + jxl_variant_rows(inputs, corpus, samples, f"{LATEST_CACHED_JXL}+rayon", None, ["--features", "jxl-rayon"])
    )
    gates = gates_module()
    listing = json.loads((inputs / "inputs.json").read_text(encoding="utf-8"))
    report = {
        "schema": "infinite-viewer/v2/codec-candidates@1",
        "label": label,
        "provenance": gates.provenance(),
        "machine": gates.machine(),
        "inputs": [{k: v for k, v in entry.items() if k != "file"} for entry in listing["inputs"]],
        "corpus": "measured" if corpus else "skipped",
        "weights": weights(),
        "rows": summarise(rows, gates),
        "durationS": round(time.monotonic() - started, 1),
    }
    text = json.dumps(report, indent=2, ensure_ascii=False) + "\n"
    for private in filter(None, (corpus, str(Path.home()), str(ROOT), str(inputs))):
        if private in text:
            raise SystemExit("the report quotes a local path; nothing written")
    OUT.mkdir(parents=True, exist_ok=True)
    path = OUT / f"{label}.json"
    path.write_text(text, encoding="utf-8")
    print(f"report: {path.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
