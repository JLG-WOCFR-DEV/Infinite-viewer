#!/usr/bin/env python3
"""What giving a decode up saves the decode behind it, per format (the cancellation lot of the improvement plan).

    python3 scripts/v2-cancel-measures.py [--label <label>] [--size 12000x8334] [--runs 3] [--ids jxl-pq,png16-...]

Speaks the worker's protocol directly, with the files `scripts/v2-decode-measures.py` generated under
`target/v2-decode-bench/<size>/` (run it once first): no photo is involved. For each file, with a memory budget of
one byte so that decodes run one at a time, as two heavy files do under the real budget:

- `aloneMs`: one decode, nothing in its way;
- `behindMs`: a second decode asked 300 ms after a first one, which runs to its end;
- `behindGivenUpMs`: the same, the first one given up as the second is asked;
- `stopMs`: from giving the first one up to the worker's `cancelled`.
- `behindReplacedMs` (D24): the same, but the worker is killed and a new one started when the first decode has not
  answered 100 ms after it was given up, as `DecodeClient::stop_given_up` does; the second decode runs on the new
  worker, and the time includes its start.

A decode given up stops at the worker's next check: at once while it waits, before each band of a file decoded a band
at a time, and otherwise only once its codec has run. `artifacts/v2/bench/cancel-<label>.json` names no path.
"""

from __future__ import annotations

import importlib.util
import json
import os
import secrets
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "artifacts" / "v2" / "bench"
INPUTS = ROOT / "target" / "v2-decode-bench"
WORKER = ROOT / "target" / "release" / "infinite-viewer-decode-worker"
MAX_PIXELS = 250_000_000
# How long the first decode runs before the second one is asked.
HEAD_START_S = 0.3
DEFAULT_IDS = "png16-rec2020-pq-cicp,tiff32f-linear,jpeg8-srgb,jxl-pq,jp2-16-pq-source"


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


class Worker:
    """One worker process, its decodes one at a time."""

    def __init__(self) -> None:
        self.process = subprocess.Popen(
            [str(WORKER), "--session", secrets.token_hex(8), "--memory-budget", "1"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True,
        )
        assert self.process.stdin is not None and self.process.stdout is not None
        if json.loads(self.process.stdout.readline()).get("event") != "ready":
            raise SystemExit("the worker did not say it was ready")

    def send(self, command: dict) -> None:
        self.process.stdin.write(json.dumps(command) + "\n")
        self.process.stdin.flush()

    def decode(self, job: int, path: str) -> None:
        self.send({"command": "decode", "job": job, "lease": {"slot": job, "generation": job}, "path": path,
                   "maxPixels": MAX_PIXELS})

    def event(self) -> dict:
        return json.loads(self.process.stdout.readline())

    def close(self) -> None:
        # Its stdin ending makes the worker remove the regions nobody claimed.
        self.process.stdin.close()
        self.process.wait(timeout=120)


def alone(path: str) -> float:
    worker = Worker()
    started = time.monotonic()
    worker.decode(1, path)
    event = worker.event()
    elapsed = (time.monotonic() - started) * 1000
    worker.close()
    if event.get("event") != "decoded":
        raise SystemExit(f"the worker answered {event.get('event')}: {event.get('message')}")
    return elapsed


def behind(path: str, give_up: bool) -> dict:
    """The second decode's time, from its command to its answer, behind a first one given up or not."""
    worker = Worker()
    worker.decode(1, path)
    time.sleep(HEAD_START_S)
    started = time.monotonic()
    if give_up:
        worker.send({"command": "cancel", "job": 1})
    worker.decode(2, path)
    answers, stop_ms = {}, None
    while 2 not in answers:
        event = worker.event()
        answers[event.get("job")] = event.get("event")
        if event.get("job") == 1 and event.get("event") == "cancelled":
            stop_ms = (time.monotonic() - started) * 1000
    elapsed = (time.monotonic() - started) * 1000
    worker.close()
    if answers[2] != "decoded":
        raise SystemExit(f"the second decode answered {answers[2]}")
    return {"ms": elapsed, "first": answers.get(1), "stopMs": stop_ms}


GRACE_S = 0.1


def behind_replaced(path: str) -> dict:
    """The second decode's time when the worker is replaced if the first has not stopped within the grace."""
    worker = Worker()
    worker.decode(1, path)
    time.sleep(HEAD_START_S)
    started = time.monotonic()
    worker.send({"command": "cancel", "job": 1})
    deadline = started + GRACE_S
    stopped = False
    import select
    while time.monotonic() < deadline:
        ready, _, _ = select.select([worker.process.stdout], [], [], max(0.0, deadline - time.monotonic()))
        if ready:
            stopped = worker.event().get("event") == "cancelled"
            break
    replaced = not stopped
    if replaced:
        worker.process.kill()
        worker.process.wait()
        worker = Worker()
    worker.decode(2, path)
    while worker.event().get("job") != 2:
        pass
    elapsed = (time.monotonic() - started) * 1000
    worker.close()
    return {"ms": elapsed, "replaced": replaced}


def median(values: list[float]) -> float:
    return round(statistics.median(values), 1)


def main(arguments: list[str]) -> int:
    label = option(arguments, "--label", "local")
    size = option(arguments, "--size", "12000x8334")
    runs = int(option(arguments, "--runs", "3"))
    ids = option(arguments, "--ids", DEFAULT_IDS).split(",")
    folder = INPUTS / size
    if not WORKER.exists():
        raise SystemExit("build the worker first: cargo build --release -p infinite-viewer-decode-worker")
    gates = gates_module()
    load_before = os.getloadavg()[0]
    started = time.monotonic()
    cases = []
    for image_id in ids:
        found = sorted(folder.glob(f"{image_id}.*"))
        if not found:
            raise SystemExit(f"no generated file for {image_id}: run scripts/v2-decode-measures.py first")
        path = str(found[0])
        alone_ms, kept, given_up, replaced = [], [], [], []
        for _ in range(runs):
            alone_ms.append(alone(path))
            kept.append(behind(path, give_up=False))
            given_up.append(behind(path, give_up=True))
            replaced.append(behind_replaced(path))
        stops = [run["stopMs"] for run in given_up if run["stopMs"] is not None]
        case = {
            "id": image_id,
            "aloneMs": median(alone_ms),
            "behindMs": median([run["ms"] for run in kept]),
            "behindGivenUpMs": median([run["ms"] for run in given_up]),
            "behindReplacedMs": median([run["ms"] for run in replaced]),
            "workerReplaced": sum(run["replaced"] for run in replaced),
            "stopMs": median(stops) if stops else None,
            "firstWhenGivenUp": sorted({str(run["first"]) for run in given_up}),
            "samples": {"aloneMs": [round(value, 1) for value in alone_ms],
                        "behindMs": [round(run["ms"], 1) for run in kept],
                        "behindGivenUpMs": [round(run["ms"], 1) for run in given_up],
                        "behindReplacedMs": [round(run["ms"], 1) for run in replaced]},
        }
        cases.append(case)
        print(f"{size} {image_id}: alone {case['aloneMs']} ms, behind {case['behindMs']} ms, behind a decode given up "
              f"{case['behindGivenUpMs']} ms (stopped in {case['stopMs']} ms), with the worker replaced "
              f"{case['behindReplacedMs']} ms ({case['workerReplaced']}/{runs} replaced)", flush=True)
    width, height = size.split("x")
    report = {
        "label": label,
        "provenance": gates.provenance(),
        "machine": gates.machine(),
        "schema": "infinite-viewer/v2/cancel-measures@1",
        "measures": "one cargo --release worker with a memory budget of one byte, so decodes run one at a time; the "
                    f"second decode is asked {HEAD_START_S} s after the first; medians of the runs, wall-clock time",
        "size": size,
        "megapixels": int(width) * int(height) / 1e6,
        "runs": runs,
        "load": {"before": load_before, "after": os.getloadavg()[0]},
        "durationS": time.monotonic() - started,
        "cases": cases,
    }
    text = json.dumps(report, indent=2, ensure_ascii=False) + "\n"
    for private in (str(Path.home()), str(ROOT)):
        if private in text:
            raise SystemExit("the report quotes a local path; nothing written")
    OUT.mkdir(parents=True, exist_ok=True)
    target = OUT / f"cancel-{label}.json"
    target.write_text(text, encoding="utf-8")
    print(f"report: {target.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
