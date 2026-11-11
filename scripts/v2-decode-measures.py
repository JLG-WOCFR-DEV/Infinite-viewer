#!/usr/bin/env python3
"""Decode benchmark per format, peak memory of the decode worker and weight of the binaries (phase 2 plan, P2.6).

    python3 scripts/v2-decode-measures.py [--label <label>] [--samples 7] [--sizes 6000x4000,12000x8334] [--skip-weight]
    python3 scripts/v2-decode-measures.py --weights-only [--label <label>]
    python3 scripts/v2-decode-measures.py --peaks [--label <label>] [--sizes 12000x8334] [--worker <binary>]

Builds in-memory sources with `v2-decode-conformance bench-sources` and encodes the rest locally with sips, ffmpeg
(libaom), cjxl and opj_compress: no photo is involved. Each file is timed in `decode_working`, then decoded once by the
real worker, a child process of `/usr/bin/time -l`, for its peak memory. The worker and the app are then built with the
product profile, `release-v2-thin`, and weighed stripped; a link map attributes the worker's bytes to crates and
libraries. Inputs stay under `target/v2-decode-bench/`; `artifacts/v2/bench/measures-<label>.json` names no path.

`--peaks` decodes each file once in the worker and reports its peaks only (lot B2). It adds three files that declare a
quarter turn, since a turned image used to cost a second copy. `--worker` measures another worker binary, such as one
built at an earlier commit, in place of this commit's.
"""

from __future__ import annotations

import collections
import importlib.util
import json
import os
import re
import secrets
import struct
import subprocess
import sys
import tempfile
import time
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "artifacts" / "v2" / "bench"
INPUTS = ROOT / "target" / "v2-decode-bench"
BINARY = ROOT / "target" / "release" / "v2-decode-conformance"
PROFILE = "release-v2-thin"
WORKER = ROOT / "target" / PROFILE / "infinite-viewer-decode-worker"
APP = ROOT / "target" / PROFILE / "infinite-viewer-gpui"
# Decision D14: each binary has its budget; v2-gates.py gates them, this report only states them.
BINARY_BUDGET_BYTES = {"app": 25_000_000, "decodeWorker": 10_000_000}
MAX_PIXELS = 250_000_000

SRGB8 = "png8-srgb.png"
PQ16 = "png16-rec2020-pq-cicp.png"
AVIF_TAGS = {SRGB8: ("bt709", "iec61966-2-1", "bt709"), PQ16: ("bt2020", "smpte2084", "bt2020nc")}
# id, source, extension, description, encoder.
ENCODED = [
    ("avif10-srgb", SRGB8, "avif", "10-bit 4:2:0 AVIF, ffmpeg libaom crf 28, sRGB by CICP", "aom"),
    ("avif10-pq", PQ16, "avif", "10-bit 4:2:0 AVIF, ffmpeg libaom crf 28, Rec.2020 PQ by CICP", "aom"),
    ("avif-sips-srgb", SRGB8, "avif", "AVIF grid from sips", "sips-avif"),
    ("jxl-srgb", SRGB8, "jxl", "Lossy JPEG XL, cjxl -d 1 -e 3, from 8-bit sRGB", "cjxl"),
    ("jxl-pq", PQ16, "jxl", "Lossy JPEG XL, cjxl -d 1 -e 3, from 16-bit PQ", "cjxl"),
    ("heic-srgb", SRGB8, "heic", "HEIC from sips, from 8-bit sRGB", "sips-heic"),
    ("heic-pq", PQ16, "heic", "10-bit HEIC from sips, from 16-bit PQ", "sips-heic"),
    ("jp2-8-srgb", SRGB8, "jp2", "8-bit JP2, opj_compress -r 10", "opj"),
    ("jp2-16-pq-source", PQ16, "jp2", "16-bit JP2, opj_compress -r 10, without colour tags", "opj"),
]


# Bench files that `--peaks` also measures turned, and the container that declares the turn.
TURNED = [("jpeg8-srgb", "jpg", "jpeg"), ("png16-display-p3-icc", "png", "png"), ("tiff32f-linear", "tif", "tiff")]
# EXIF orientation 6: the stored image is shown after a quarter turn clockwise.
QUARTER_TURN = 6
# A big-endian TIFF header and a directory of one entry, the orientation, as an `Exif` block holds it.
EXIF_QUARTER_TURN = (b"MM\x00\x2a\x00\x00\x00\x08" + b"\x00\x01"
                     + struct.pack(">HHIHH", 0x0112, 3, 1, QUARTER_TURN, 0) + b"\x00\x00\x00\x00")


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


def encode(kind: str, source: Path, output: Path) -> None:
    if kind == "aom":
        primaries, transfer, matrix = AVIF_TAGS[source.name]
        command = ["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-i", str(source), "-c:v", "libaom-av1",
                   "-crf", "28", "-cpu-used", "8", "-still-picture", "1", "-pix_fmt", "yuv420p10le",
                   "-color_primaries", primaries, "-color_trc", transfer, "-colorspace", matrix, str(output)]
    elif kind == "sips-avif":
        command = ["sips", "-s", "format", "avif", str(source), "--out", str(output)]
    elif kind == "sips-heic":
        command = ["sips", "-s", "format", "heic", str(source), "--out", str(output)]
    elif kind == "cjxl":
        command = ["cjxl", str(source), str(output), "-d", "1", "-e", "3", "--quiet"]
    else:
        command = ["opj_compress", "-i", str(source), "-o", str(output), "-r", "10"]
    subprocess.run(command, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)


def inputs(size: str) -> list[dict]:
    width, height = size.split("x")
    directory = INPUTS / size
    if not (directory / "sources.json").exists():
        subprocess.run([str(BINARY), "bench-sources", str(directory), "--width", width, "--height", height], check=True)
    entries = [
        {"id": entry["id"], "description": entry["description"], "path": str(directory / entry["file"])}
        for entry in json.loads((directory / "sources.json").read_text(encoding="utf-8"))
    ]
    for image_id, source, extension, description, kind in ENCODED:
        output = directory / f"{image_id}.{extension}"
        if not output.exists():
            print(f"{size}: encoding {image_id}", flush=True)
            encode(kind, directory / source, output)
        entries.append({"id": image_id, "description": description, "path": str(output)})
    return entries


def turn(container: str, source: Path, output: Path) -> None:
    """Writes `source` with a declared quarter turn and the same pixels: an APP1 segment in a JPEG, an `eXIf` chunk
    in a PNG, an orientation tag in a new directory at the end of a little-endian TIFF."""
    data = bytearray(source.read_bytes())
    if container == "jpeg":
        if data[:2] != b"\xff\xd8":
            raise SystemExit(f"{source.name} is not a JPEG")
        body = b"Exif\x00\x00" + EXIF_QUARTER_TURN
        data[2:2] = b"\xff\xe1" + struct.pack(">H", len(body) + 2) + body
    elif container == "png":
        at = data.index(b"IDAT") - 4
        chunk = b"eXIf" + EXIF_QUARTER_TURN
        data[at:at] = struct.pack(">I", len(EXIF_QUARTER_TURN)) + chunk + struct.pack(">I", zlib.crc32(chunk))
    else:
        if data[:4] != b"II\x2a\x00":
            raise SystemExit(f"{source.name} is not a little-endian TIFF")
        (directory,) = struct.unpack_from("<I", data, 4)
        (count,) = struct.unpack_from("<H", data, directory)
        entries = [bytes(data[directory + 2 + 12 * index:directory + 14 + 12 * index]) for index in range(count)]
        entries = [entry for entry in entries if struct.unpack_from("<H", entry)[0] != 274]
        entries.append(struct.pack("<HHII", 274, 3, 1, QUARTER_TURN))
        entries.sort(key=lambda entry: struct.unpack_from("<H", entry)[0])
        if len(data) % 2:
            data += b"\x00"
        struct.pack_into("<I", data, 4, len(data))
        data += struct.pack("<H", len(entries)) + b"".join(entries) + b"\x00\x00\x00\x00"
    output.write_bytes(data)


def turned_inputs(size: str) -> list[dict]:
    """Three bench files of `size` with a declared quarter turn, written beside them on first use."""
    directory = INPUTS / size / "turned"
    directory.mkdir(parents=True, exist_ok=True)
    entries = []
    for image_id, extension, container in TURNED:
        output = directory / f"{image_id}.{extension}"
        if not output.exists():
            turn(container, INPUTS / size / f"{image_id}.{extension}", output)
        entries.append({"id": f"{image_id}-turned", "path": str(output),
                        "description": f"{image_id} with a declared quarter turn (EXIF orientation {QUARTER_TURN})"})
    return entries


def worker_decode(path: str) -> dict:
    """One decode in the real worker, run by `/usr/bin/time -l`, so the peaks are the worker's own."""
    session = secrets.token_hex(8)
    process = subprocess.Popen(
        ["/usr/bin/time", "-l", str(WORKER), "--session", session],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
    )
    assert process.stdin is not None and process.stdout is not None
    process.stdout.readline()
    command = {"command": "decode", "job": 1, "lease": {"slot": 0, "generation": 1}, "path": path,
               "maxPixels": MAX_PIXELS}
    start = time.monotonic()
    process.stdin.write(json.dumps(command) + "\n")
    process.stdin.flush()
    event = json.loads(process.stdout.readline())
    elapsed = (time.monotonic() - start) * 1000
    process.stdin.write('{"command":"shutdown"}\n')
    process.stdin.flush()
    _, stderr = process.communicate()
    def counter(label: str) -> int | None:
        found = re.search(rf"(\d+)\s+{label}", stderr)
        return int(found.group(1)) if found else None
    return {
        "status": event.get("event"),
        "message": event.get("message"),
        "workerMs": round(elapsed, 1),
        "regionBytes": event.get("byteLen"),
        "peakResidentBytes": counter("maximum resident set size"),
        "peakFootprintBytes": counter("peak memory footprint"),
    }


def worker_pair(path: str) -> dict:
    """Two decodes of one file asked at once of one worker, run by `/usr/bin/time -l`: what the worker's memory
    budget is for (lot B1). Without a budget both run together; with one, the second waits when both do not fit."""
    session = secrets.token_hex(8)
    process = subprocess.Popen(
        ["/usr/bin/time", "-l", str(WORKER), "--session", session],
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
    )
    assert process.stdin is not None and process.stdout is not None
    process.stdout.readline()
    start = time.monotonic()
    for job in (1, 2):
        command = {"command": "decode", "job": job, "lease": {"slot": job - 1, "generation": 1}, "path": path,
                   "maxPixels": MAX_PIXELS}
        process.stdin.write(json.dumps(command) + "\n")
    process.stdin.flush()
    events, answered = [], []
    for _ in (1, 2):
        events.append(json.loads(process.stdout.readline()))
        answered.append(round((time.monotonic() - start) * 1000, 1))
    process.stdin.write('{"command":"shutdown"}\n')
    process.stdin.flush()
    _, stderr = process.communicate()
    def counter(label: str) -> int | None:
        found = re.search(rf"(\d+)\s+{label}", stderr)
        return int(found.group(1)) if found else None
    return {
        "statuses": [event.get("event") for event in events],
        "answeredMs": answered,
        "regionBytes": [event.get("byteLen") for event in events],
        "peakResidentBytes": counter("maximum resident set size"),
        "peakFootprintBytes": counter("peak memory footprint"),
    }


def pair_only(label: str, size: str, image_id: str) -> int:
    """Measures [`worker_pair`] on the bench source `image_id` at `size`, and nothing else."""
    subprocess.run(["cargo", "build", "--locked", "--release", "-p", "infinite-viewer-v2-conformance"], cwd=ROOT, check=True)
    subprocess.run(["cargo", "build", "--locked", "-p", "infinite-viewer-decode-worker", "--profile", PROFILE], cwd=ROOT,
                   check=True)
    width, height = size.split("x")
    directory = INPUTS / size
    if not (directory / "sources.json").exists():
        subprocess.run([str(BINARY), "bench-sources", str(directory), "--width", width, "--height", height], check=True)
    entry = next((entry for entry in json.loads((directory / "sources.json").read_text(encoding="utf-8"))
                  if entry["id"] == image_id), None)
    if entry is None:
        raise SystemExit(f"the bench sources hold no {image_id}")
    gates = gates_module()
    load_before = os.getloadavg()[0]
    path = str(directory / entry["file"])
    report = {
        "label": label,
        "provenance": gates.provenance(),
        "machine": gates.machine(),
        "schema": "infinite-viewer/v2/decode-pair@1",
        "measures": f"two decodes of one generated file asked at once of one {PROFILE} worker; the peaks are the "
                    "worker's own and include the two shared regions it fills",
        "image": {"id": image_id, "size": size, "megapixels": int(width) * int(height) / 1e6},
        "single": worker_decode(path),
        "pair": worker_pair(path),
        "load": {"before": load_before, "after": os.getloadavg()[0]},
    }
    text = json.dumps(report, indent=2, ensure_ascii=False) + "\n"
    for private in (str(Path.home()), str(ROOT)):
        if private in text:
            raise SystemExit("the report quotes a local path; nothing written")
    OUT.mkdir(parents=True, exist_ok=True)
    target = OUT / f"measures-{label}.json"
    target.write_text(text, encoding="utf-8")
    for name in ("single", "pair"):
        peak = (report[name]["peakFootprintBytes"] or 0) / 2**30
        took = report[name].get("workerMs") or report[name]["answeredMs"]
        print(f"{name}: peak footprint {peak:.2f} GiB, answered after {took} ms")
    print(f"report: {target.relative_to(ROOT)}")
    return 0


def peaks_only(label: str, size: str, given_worker: str) -> int:
    """One decode of every bench file at `size` in the real worker, and of three turned ones, for its peak memory and
    nothing else (lot B2). `given_worker` is a worker binary to measure in place of this commit's, or empty."""
    global WORKER
    subprocess.run(["cargo", "build", "--locked", "--release", "-p", "infinite-viewer-v2-conformance"], cwd=ROOT, check=True)
    if given_worker:
        WORKER = Path(given_worker).resolve()
        if not WORKER.is_file():
            raise SystemExit(f"--worker: no such file: {given_worker}")
    else:
        subprocess.run(["cargo", "build", "--locked", "-p", "infinite-viewer-decode-worker", "--profile", PROFILE],
                       cwd=ROOT, check=True)
    gates = gates_module()
    load_before = os.getloadavg()[0]
    cases = []
    for entry in inputs(size) + turned_inputs(size):
        measured = worker_decode(entry["path"])
        cases.append({"id": entry["id"], "description": entry["description"],
                      "fileBytes": Path(entry["path"]).stat().st_size} | measured)
        peak = (measured["peakFootprintBytes"] or 0) / 2**30
        print(f"{size} {entry['id']}: {measured['status']}, peak footprint {peak:.2f} GiB, {measured['workerMs']} ms",
              flush=True)
    width, height = size.split("x")
    report = {
        "label": label,
        "provenance": gates.provenance(),
        "machine": gates.machine(),
        "schema": "infinite-viewer/v2/decode-peaks@1",
        "measures": f"one decode of each generated file in the {PROFILE} worker, run by /usr/bin/time -l; the peaks "
                    "are the worker's own and include the shared region it fills",
        "worker": "a binary given with --worker, not built from this commit" if given_worker
                  else "built from this commit",
        "size": size,
        "megapixels": int(width) * int(height) / 1e6,
        "load": {"before": load_before, "after": os.getloadavg()[0]},
        "tools": tools(),
        "cases": cases,
    }
    text = json.dumps(report, indent=2, ensure_ascii=False) + "\n"
    for private in (str(Path.home()), str(ROOT)):
        if private in text:
            raise SystemExit("the report quotes a local path; nothing written")
    OUT.mkdir(parents=True, exist_ok=True)
    target = OUT / f"measures-{label}.json"
    target.write_text(text, encoding="utf-8")
    print(f"report: {target.relative_to(ROOT)}")
    return 0


def build_stripped(package: str, binary: Path, extra: list[str]) -> int:
    subprocess.run(["cargo", "rustc", "--locked", "-p", package, "--profile", PROFILE, "--", *extra], cwd=ROOT, check=True)
    with tempfile.TemporaryDirectory() as scratch:
        stripped = Path(scratch) / "stripped"
        subprocess.run(["strip", "-o", str(stripped), str(binary)], check=True, capture_output=True)
        return stripped.stat().st_size


def owner(symbol: str, file: str) -> str:
    """The crate of a mangled Rust symbol, or the library it was linked from. Thin LTO with one codegen unit puts all
    Rust code in one object, so only the symbol names tell the crates apart. An impl counts for its type's crate."""
    found = re.search(r"_ZN\d+_\$LT\$(?:\$RF\$|\$u5b\$)*([a-z][a-z0-9_]*)\.\.", symbol)
    if found is None:
        length = re.search(r"_ZN(\d+)", symbol)
        if length is not None:
            start = length.end()
            found_name = symbol[start:start + int(length.group(1))]
            if "infinite_viewer_decode_worker" in file and re.fullmatch(r"[a-z][a-z0-9_]*", found_name):
                return found_name
    elif "infinite_viewer_decode_worker" in file:
        return found.group(1)
    if "infinite_viewer_decode_worker" in file:
        return "other Rust and generated symbols"
    name = Path(file.split("(")[0]).name
    return re.sub(r"[.-].*$", "", re.sub(r"^lib", "", name)) or name


def attribute(link_map: Path) -> list[dict]:
    """Bytes of the worker per crate or native library, from the linker's map (symbols, before stripping)."""
    files: dict[str, str] = {}
    groups: collections.Counter = collections.Counter()
    section = ""
    for line in link_map.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith(("# Object files", "# Sections", "# Symbols", "# Dead Stripped")):
            section = line
            continue
        if section.startswith("# Object files"):
            found = re.match(r"\[\s*(\d+)\]\s+(.*)$", line)
            if found:
                files[found.group(1)] = found.group(2)
        elif section.startswith("# Symbols"):
            found = re.match(r"0x[0-9A-Fa-f]+\s+0x([0-9A-Fa-f]+)\s+\[\s*(\d+)\]\s+(.*)$", line)
            if found:
                groups[owner(found.group(3), files.get(found.group(2), "?"))] += int(found.group(1), 16)
    return [{"name": name, "bytes": size} for name, size in groups.most_common() if size > 0]


def weights() -> dict:
    with tempfile.TemporaryDirectory() as scratch:
        link_map = Path(scratch) / "worker.map"
        worker = build_stripped("infinite-viewer-decode-worker", WORKER, [f"-Clink-arg=-Wl,-map,{link_map}"])
        groups = attribute(link_map)
    app = build_stripped("infinite-viewer-gpui", APP, [])
    return {
        "profile": PROFILE,
        "budgetBytes": BINARY_BUDGET_BYTES,
        "strippedBytes": {"app": app, "decodeWorker": worker, "both": app + worker},
        "workerBySource": groups,
        "note": "workerBySource sums symbols before stripping, so it does not add up to the stripped size",
    }


def tools() -> dict:
    def first_line(*command: str) -> str:
        result = subprocess.run(command, capture_output=True, text=True, check=False)
        return ((result.stdout or result.stderr).splitlines() or [""])[0]
    return {"ffmpeg": first_line("ffmpeg", "-version"), "cjxl": first_line("cjxl", "--version"),
            "sips": first_line("sips", "--version")}


def weights_only(label: str) -> int:
    """Weighs the binaries again into an existing report, with the commit it was done at."""
    target = OUT / f"measures-{label}.json"
    report = json.loads(target.read_text(encoding="utf-8"))
    report["weights"] = weights() | {"provenance": gates_module().provenance()}
    target.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"report: {target.relative_to(ROOT)}")
    return 0


def main(arguments: list[str]) -> int:
    label = option(arguments, "--label", "p2-6")
    if "--weights-only" in arguments:
        return weights_only(label)
    if "--peaks" in arguments:
        # `--peaks --sizes <one size>`: the worker's peak memory per format (lot B2).
        return peaks_only(label, option(arguments, "--sizes", "12000x8334").split(",")[0],
                          option(arguments, "--worker", ""))
    if "--pair" in arguments:
        # `--pair <source id> --sizes <one size>`: two decodes at once of one worker (lot B1).
        return pair_only(label, option(arguments, "--sizes", "12000x8334").split(",")[0], option(arguments, "--pair", ""))
    samples = option(arguments, "--samples", "7")
    sizes = option(arguments, "--sizes", "6000x4000,12000x8334").split(",")
    if not label.replace("-", "").replace("_", "").isalnum() or not samples.isdigit():
        raise SystemExit("--label takes letters, digits, '-' and '_', --samples an integer")
    subprocess.run(["cargo", "build", "--locked", "--release", "-p", "infinite-viewer-v2-conformance"], cwd=ROOT, check=True)
    subprocess.run(["cargo", "build", "--locked", "-p", "infinite-viewer-decode-worker", "--profile", PROFILE], cwd=ROOT,
                   check=True)
    gates = gates_module()
    started = time.monotonic()
    load_before = os.getloadavg()[0]
    runs = []
    for size in sizes:
        entries = inputs(size)
        with tempfile.TemporaryDirectory() as scratch:
            listing = Path(scratch) / "list.json"
            listing.write_text(json.dumps(entries), encoding="utf-8")
            result = subprocess.run([str(BINARY), "bench-files", str(listing), samples], stdout=subprocess.PIPE,
                                    text=True, check=True)
        raw = json.loads(result.stdout)
        paths = {entry["id"]: entry["path"] for entry in entries}
        cases = []
        for case in raw["cases"]:
            print(f"{size}: worker on {case['id']}", flush=True)
            measured = {"worker": worker_decode(paths[case["id"]])}
            if "samplesMs" in case:
                measured["decodeMs"] = gates.summary(case["samplesMs"], "ms", case["durationS"])
            cases.append({key: case[key] for key in case if key != "samplesMs"} | measured)
        runs.append({"size": size, "threads": raw["threads"], "durationS": raw["durationS"], "cases": cases})
    report = {
        "label": label,
        "provenance": gates.provenance(),
        "machine": gates.machine(),
        "schema": "infinite-viewer/v2/decode-measures@1",
        "measures": "media_decode::decode_working in cargo --release; peaks and time of one decode in the "
                    f"{PROFILE} worker. The resident peak includes the shared region the worker fills.",
        "load": {"before": load_before, "after": os.getloadavg()[0]},
        "tools": tools(),
        "durationS": time.monotonic() - started,
        "runs": runs,
    }
    if "--skip-weight" not in arguments:
        report["weights"] = weights()
    text = json.dumps(report, indent=2, ensure_ascii=False) + "\n"
    for private in (str(Path.home()), str(ROOT)):
        if private in text:
            raise SystemExit("the report quotes a local path; nothing written")
    OUT.mkdir(parents=True, exist_ok=True)
    target = OUT / f"measures-{label}.json"
    target.write_text(text, encoding="utf-8")
    for run in runs:
        for case in run["cases"]:
            timing, worker = case.get("decodeMs", {}), case["worker"]
            if not timing:
                print(f"{run['size']} {case['id']}: {case.get('error')}; worker {worker['status']}")
                continue
            peak = (worker["peakResidentBytes"] or 0) / 2**30
            print(f"{run['size']} {case['id']}: p50 {timing['p50']} ms, p95 {timing['p95']} ms, worker {worker['status']} "
                  f"{worker['workerMs']} ms, peak {peak:.2f} GiB")
    print(f"report: {target.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
