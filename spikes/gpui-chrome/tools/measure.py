"""Cost measurements for the GPUI chrome spike: startup, idle memory, binary size, incremental builds.

Usage (from spikes/gpui-chrome): python3 -I tools/measure.py <out.json> [--clean-times <json>]
Writes raw samples plus p50/p95/p99/max. No absolute paths are recorded.
"""

import json
import os
import platform
import re
import statistics
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TARGET = os.environ.get("CARGO_TARGET_DIR", os.path.join(HERE, "target"))
BIN = os.path.join(TARGET, "release", "gpui-chrome-spike")


def pct(samples, p):
    s = sorted(samples)
    if not s:
        return None
    k = (len(s) - 1) * p / 100
    lo, hi = int(k), min(int(k) + 1, len(s) - 1)
    return round(s[lo] + (s[hi] - s[lo]) * (k - lo), 2)


def summary(samples, unit):
    return {
        "unit": unit,
        "count": len(samples),
        "p50": pct(samples, 50),
        "p95": pct(samples, 95),
        "p99": pct(samples, 99),
        "max": round(max(samples), 2),
        "min": round(min(samples), 2),
        "mean": round(statistics.mean(samples), 2),
        "samples": [round(x, 2) for x in samples],
    }


def run(cmd, **kw):
    return subprocess.run(cmd, cwd=HERE, capture_output=True, text=True, **kw)


def machine():
    sysctl = lambda k: run(["sysctl", "-n", k]).stdout.strip()
    return {
        "cpu": sysctl("machdep.cpu.brand_string"),
        "cores": int(sysctl("hw.ncpu")),
        "memory_bytes": int(sysctl("hw.memsize")),
        "model": sysctl("hw.model"),
        "os": "macOS " + run(["sw_vers", "-productVersion"]).stdout.strip()
        + " (" + run(["sw_vers", "-buildVersion"]).stdout.strip() + ")",
        "arch": platform.machine(),
        "rustc": run(["rustc", "-V"]).stdout.strip(),
        "cargo": run(["cargo", "-V"]).stdout.strip(),
    }


def startup(n=20):
    in_process, wall = [], []
    for _ in range(n):
        t0 = time.perf_counter()
        out = run([BIN, "--measure-startup"], timeout=60).stdout
        t1 = time.perf_counter()
        m = re.search(r'"first_frame_ms":\s*([0-9.]+)', out)
        if m:
            in_process.append(float(m.group(1)))
            wall.append((t1 - t0) * 1000)
        time.sleep(0.5)
    return {
        "note": "first run after a fresh build is samples[0]; macOS file cache not purged (no sudo), so this is warm start",
        "main_to_first_frame_ms": summary(in_process, "ms"),
        "spawn_to_exit_after_first_frame_ms": summary(wall, "ms"),
    }


def footprint_mb(pid):
    out = run(["vmmap", "--summary", str(pid)]).stdout
    m = re.search(r"Physical footprint:\s+([0-9.]+)([KMG])", out)
    if not m:
        return None
    value, unit = float(m.group(1)), m.group(2)
    return value * {"K": 1 / 1024, "M": 1, "G": 1024}[unit]


def idle_memory(n=5, settle=6.0):
    rss, phys = [], []
    for _ in range(n):
        proc = subprocess.Popen([BIN], cwd=HERE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(settle)
        r = run(["ps", "-o", "rss=", "-p", str(proc.pid)]).stdout.strip()
        if r:
            rss.append(int(r) / 1024)
        f = footprint_mb(proc.pid)
        if f is not None:
            phys.append(f)
        proc.terminate()
        proc.wait(timeout=10)
        time.sleep(0.5)
    return {
        "note": f"main window 1280x800, 100k-row table, idle {settle}s after launch, single process",
        "rss_mb": summary(rss, "MiB"),
        "physical_footprint_mb": summary(phys, "MiB") if phys else None,
    }


def incremental(profile_args, n=3):
    samples = []
    for _ in range(n):
        os.utime(os.path.join(HERE, "src", "chrome.rs"))
        t0 = time.perf_counter()
        r = run(["cargo", "build", "--locked", *profile_args])
        samples.append(time.perf_counter() - t0)
        assert r.returncode == 0, r.stderr[-2000:]
    return summary(samples, "s")


def main():
    out_path = sys.argv[1]
    clean = None
    if "--clean-times" in sys.argv:
        with open(sys.argv[sys.argv.index("--clean-times") + 1]) as f:
            clean = json.load(f)
    assert run(["cargo", "build", "--release", "--locked"]).returncode == 0
    sha = run(["git", "rev-parse", "HEAD"]).stdout.strip()
    dirty = bool(run(["git", "status", "--porcelain", "--", "."]).stdout.strip())
    report = {
        "schema": "infinite-viewer/phase0/gpui-chrome-costs@1",
        "date": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
        "git_sha": sha,
        "git_dirty_spike_dir": dirty,
        "machine": machine(),
        "pin": {"gpui-kit": "=0.8.0", "gpui-component": "0.8.0", "gpui-pre": "0.3.9", "zed_rev": "93d745668805029476e6d7fbb19652116fed51de"},
        "binary": {
            "release_stripped_bytes": os.path.getsize(BIN),
            "profile": "release, strip=true, debug=false, no LTO, opt-level 3",
        },
        "startup": startup(),
        "idle_memory": idle_memory(),
        "build": {
            "clean": clean,
            "incremental_debug_touch_chrome_rs": incremental([]),
            "incremental_release_touch_chrome_rs": incremental(["--release"]),
        },
    }
    with open(out_path, "w") as f:
        json.dump(report, f, indent=2, ensure_ascii=False)
    print(json.dumps({k: report[k] for k in ("binary",)}, indent=2))
    print("startup p50", report["startup"]["main_to_first_frame_ms"]["p50"], "ms;",
          "idle footprint p50", (report["idle_memory"]["physical_footprint_mb"] or {}).get("p50"), "MiB")


if __name__ == "__main__":
    main()
