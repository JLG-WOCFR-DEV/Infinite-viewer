"""Run on macOS from the worktree root: python3 crates/ui-kit/benches/n1/run.py."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import subprocess
import tempfile
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
REPEATS = 8


def command(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()


def summary(samples):
    ordered = sorted(samples)

    def percentile(p):
        return ordered[math.ceil(len(ordered) * p) - 1]

    return dict(p50=percentile(.5), p95=percentile(.95), p99=percentile(.99),
                maximum=max(ordered), sample_count=len(ordered))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--build-only", action="store_true", help="compile without opening windows")
    args = parser.parse_args()
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve()
    env = dict(os.environ, CARGO_TARGET_DIR=str(target), CARGO_NET_OFFLINE="true")
    with tempfile.TemporaryDirectory() as scratch:
        observer = Path(scratch) / "observe.o"
        command("clang", "-fobjc-arc", "-Wall", "-Werror", "-O2", "-c",
                HERE / "observe.m", "-o", observer)
        subprocess.run(["cargo", "rustc", "--release", "--offline", "--locked", "--features", "n1-benchmark", "-j", "3",
                        "-p", "infinite-viewer-ui-kit", "--bin", "n1_grid",
                        "--", "-C", f"link-arg={observer}"], cwd=ROOT, env=env, check=True)
    if args.build_only:
        return
    executable = target / "release/n1_grid"
    names = ("first_us", "wheel_us", "keyboard_us", "end_us", "native_nodes",
             "native_cells", "footprint_bytes")
    candidates = ("uniform", "variable")
    metrics = {c: {k: [] for k in names} for c in candidates}
    runs = []
    start = time.monotonic()
    # Reverse the order on alternate pairs to spread startup and thermal effects.
    order = [c for i in range(REPEATS) for c in (candidates if i % 2 == 0 else candidates[::-1])]
    for candidate in order:
        load_before = os.getloadavg()
        run = {k: [] for k in names}
        first = last = False
        ax = []
        completed = subprocess.run([executable, candidate], text=True, capture_output=True, timeout=90, check=False)
        for line in completed.stdout.splitlines():
            parts = line.split()
            if not parts:
                continue
            if parts[0] == "ax":
                nodes, cells, head, tail, footprint = map(int, parts[1:])
                first |= bool(head)
                last |= bool(tail)
                run["native_nodes"].append(nodes)
                run["native_cells"].append(cells)
                run["footprint_bytes"].append(footprint)
                ax.append([nodes, cells, head, tail, footprint])
            elif parts[0] in names:
                run[parts[0]].append(int(parts[1]))
        checks = dict(process_exit=completed.returncode, first_cell=first, last_cell=last,
                      bounded_tree=bool(ax) and all(0 < a[1] <= a[0] < 100_000 for a in ax))
        print(candidate, checks, flush=True)
        for metric, expected in [("first_us", 1), ("wheel_us", 32), ("keyboard_us", 32), ("end_us", 1)]:
            checks[metric + "_complete"] = len(run[metric]) == expected
        for k, samples in run.items():
            metrics[candidate][k].extend(samples)
        runs.append(dict(candidate=candidate, checks=checks, load_average_before=load_before, load_average_after=os.getloadavg(), timing_us={k: v for k, v in run.items() if k.endswith("_us")}, ax=ax))
    result = dict(measurement_date=time.strftime("%Y-%m-%d"),
                  timing_definition=dict(first_us="main entry to second native frame callback",
                                         wheel_us="GPUI scroll dispatch to completed scene construction",
                                         keyboard_us="PageDown dispatch to completed scene construction",
                                         end_us="End dispatch to completed scene construction"),
                  git_sha=command("git", "rev-parse", "HEAD"),
                  fixture_sha256={p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in
                                  [Path(__file__), HERE / "observe.m", HERE / "grid.rs", ROOT / "crates/ui-kit/src/table.rs", ROOT / "crates/ui-kit/Cargo.toml"]},
                  machine=dict(model=command("sysctl", "-n", "hw.model"), arch=platform.machine(),
                               macos=platform.mac_ver()[0], ram_bytes=int(command("sysctl", "-n", "hw.memsize"))),
                  profile="release", rows=12500, columns=8, window_points=[800, 600],
                  duration_s=time.monotonic() - start, processes=len(order),
                  percentile_method="nearest rank", metrics={c: {k: summary(v) if v else None for k, v in group.items()} for c, group in metrics.items()},
                  ax_columns=["nodes", "cells", "contains_first", "contains_last", "footprint_bytes"], runs=runs)
    report = ROOT / "artifacts/v2/n1-2026-11-18"
    report.mkdir(parents=True, exist_ok=True)
    (report / "report.json").write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result["metrics"], indent=2))
    failed = [i for i, run in enumerate(runs, 1) if run["checks"]["process_exit"] != 0
              or not all(value for key, value in run["checks"].items() if key != "process_exit")]
    if failed:
        raise SystemExit(f"Incomplete grid or accessibility checks in runs {failed}; see report.json")


if __name__ == "__main__":
    main()
