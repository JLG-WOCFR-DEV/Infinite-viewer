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
import tempfile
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


def external_comparisons(corpus: str) -> dict:
    """Decoders the product does not use, for the corpus files ImageIO reads wrongly (see `CRITERION_3`). `djxl` writes
    linear Rec.2020 with 1.0 at the file's intensity target, and keeps greyscale in PQ; `ffmpeg` keeps the AVIF's sRGB
    encoding."""
    manifest = json.loads((ROOT / "tests" / "v2-corpus" / "manifest.json").read_text(encoding="utf-8"))
    files = {entry["id"]: Path(corpus) / entry["file"] for entry in manifest["files"]}
    results = {}
    with tempfile.TemporaryDirectory() as directory:
        for image_id, scale in (("R4-hdr-pq", "49.2611"), ("R4-hdr-hlg", "4.92611"), ("R4-pq-gradient", "pq")):
            output = Path(directory) / f"{image_id}.pfm"
            subprocess.run(
                ["djxl", str(files[image_id]), str(output), "--color_space=RGB_D65_202_Rel_Lin", "--quiet"], check=True
            )
            result = subprocess.run(
                [str(BINARY), "compare-linear", str(files[image_id]), str(output), scale],
                capture_output=True, text=True, check=True,
            )
            results[image_id] = {"decoder": "djxl", **json.loads(result.stdout)}
        output = Path(directory) / "R3-fox-12bpc-420.pfm"
        subprocess.run(
            ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-i", str(files["R3-fox-12bpc-420"]),
             "-sws_flags", "accurate_rnd+full_chroma_int+bilinear", "-pix_fmt", "gbrpf32le", "-frames:v", "1", str(output)],
            check=True,
        )
        result = subprocess.run(
            [str(BINARY), "compare-nominal", str(files["R3-fox-12bpc-420"]), str(output)],
            capture_output=True, text=True, check=True,
        )
        results["R3-fox-12bpc-420"] = {"decoder": "ffmpeg", **json.loads(result.stdout)}
    return results


# Files whose default reference does not apply, and what stands in for it.
CRITERION_3 = {
    "R5-jp2-file5": ("imageIo", "the ISO reference holds raw samples, without the file's ICC profile"),
    "R6-exr-rec709-yc": ("imageIo", "Rec709.exr is the full-resolution master of a subsampled file"),
    "R6-exr-xyz": ("reference", "ImageIO adapts the white of XYZ files; the four renderings must match"),
    "R6-exr-xyz-yc": ("sibling", "ImageIO adapts the white of XYZ files; the subsampled Rec.709 file is the same picture"),
    "R6-tiff-rgb-contig-10": ("sibling", "ImageIO reads 10-bit RGB TIFF as noise"),
    "R3-fox-12bpc-420": ("external", "ImageIO reads 12-bit AV1 as black"),
    "R4-hdr-hlg": ("external", "ImageIO applies the HLG gain per channel, not on luminance"),
    "R4-hdr-pq": ("external", "libjxl directly"),
    "R4-pq-gradient": ("external", "ImageIO reads this greyscale PQ file about 50 times too dark"),
    "R4-lossless-pfm": ("nominal", "ImageIO clips at 1.0; the reference holds the file's float samples"),
    "R5-p1-04": ("nominal", "the reference is a PGX of 12-bit codes"),
}
# No reference exists: the file carries no colour information to check against.
NOT_MEASURABLE = {"R6-tiff-cmyk-contig-16": "CMYK without a profile: every conversion is a convention"}


def criterion_3(report: dict, external: dict) -> dict:
    """Exit criterion 3 per corpus image: mean ΔE2000 below 1 in SDR, mean luminance error below 1 % in PQ and HLG."""
    limits = report["thresholds"]
    rows = []
    for entry in report["corpus"]["entries"]:
        image_id, v2 = entry["id"], entry.get("v2", {})
        if image_id.endswith("-reference") or "-reference-" in image_id or v2.get("status") != "ok":
            continue
        hdr = v2["signal"].strip('"').split("/")[-1] in ("16", "18") and v2["signal"].strip('"').startswith("cicp")
        source, why = CRITERION_3.get(image_id, (None, None))
        reference = entry.get("reference") or {}
        if source is None:
            source = "reference" if reference.get("v2Comparison", {}).get("status") == "ok" else "imageIo"
        measure = {
            "reference": reference.get("v2Comparison"),
            "imageIo": v2.get("imageIo"),
            "sibling": (entry.get("sibling") or {}).get("comparison"),
            "external": external.get(image_id),
            "nominal": reference.get("nominalComparison"),
        }[source] or {}
        row = {"id": image_id, "class": "HDR" if hdr else "SDR", "reference": source}
        if why:
            row["why"] = why
        if image_id in NOT_MEASURABLE:
            row |= {"verdict": "not-measurable", "why": NOT_MEASURABLE[image_id]}
        elif source == "nominal" or (source == "external" and "rmsError" in measure):
            row |= {key: measure.get(key) for key in ("peakError", "rmsError", "mse")}
            row["tolerance"] = reference.get("tolerance")
            row["verdict"] = "see-tolerance"
        elif hdr:
            row["meanLuminanceError"] = measure.get("meanLuminanceError")
            row["verdict"] = "pass" if (measure.get("meanLuminanceError", 1.0) < limits["luminanceErrorMax"]) else "fail"
        else:
            row["meanDeltaE2000"] = measure.get("meanDeltaE2000")
            row["verdict"] = "pass" if (measure.get("meanDeltaE2000", 99.0) < limits["deltaE2000Max"]) else "fail"
        rows.append(row)
    return {
        "measure": "mean over the pixels, against the reference named on each row",
        "rows": rows,
        "counts": {verdict: sum(row["verdict"] == verdict for row in rows)
                   for verdict in ("pass", "fail", "see-tolerance", "not-measurable")},
    }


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
    if corpus:
        external = external_comparisons(corpus)
        report["corpus"]["externalDecoders"] = external
        report["criterion3"] = criterion_3(report, external)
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
        print(f"corpus, v2: {summary['v2Decoded']}/{summary['images']} images decoded, {summary['v2Errors']} errors")
        print(f"criterion 3 on the corpus: {report['criterion3']['counts']}")
    print(f"report: {target.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
