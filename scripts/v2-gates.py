#!/usr/bin/env python3
"""Local v2 gates that drive the real app (macOS): layer autotest, NSAccessibility snapshot, startup benchmark.

    python3 scripts/v2-gates.py autotest       # needs a `--features autotest` release build and an unlocked session
    python3 scripts/v2-gates.py ax-snapshot [--update]   # same build
    python3 scripts/v2-gates.py measure        # needs a product release build (no features)

Every run uses a fresh data directory and no catalogue, so the window is the same on every machine. Reports go to
`artifacts/v2/local-gates/` and never record a local path, a user name or a host name. Each gate exits 1 when one of
its checks fails, and prints why.
"""

from __future__ import annotations

import difflib
import json
import os
import platform
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BINARY = ROOT / "target" / "release" / "infinite-viewer-gpui"
OUT = ROOT / "artifacts" / "v2" / "local-gates"
AX_SNAPSHOT = ROOT / "apps" / "viewer-gpui" / "tests" / "snapshots" / "shell.macos-ax.txt"

# The scripted resize sweep keeps the layer and GPUI in one Core Animation transaction. P1.4 measured 1887/1888 and
# P1.6 234/236 in its worst run: GPUI presents a frame outside the transaction now and then (D5). The gate allows
# that rare frame, not a regression to a systematic seam.
RESIZE_ATOMIC_MIN = 0.99
RESIZE_FRAMES_MIN = 200
HIT_GRID_POINTS = 400
ASYNC_PRESENTS_MIN = 120
BUDGETS = {
    "first_frame_p50_ms": 250.0,
    "first_frame_p95_ms": 600.0,
    "idle_physical_footprint_p50_mib": 64.0,
    "stripped_binary_bytes": 25_000_000,
}


# ---- shared ---------------------------------------------------------------------------------------------------


def percentile(samples: list[float], p: float) -> float | None:
    ordered = sorted(samples)
    if not ordered:
        return None
    k = (len(ordered) - 1) * p / 100
    low, high = int(k), min(int(k) + 1, len(ordered) - 1)
    return round(ordered[low] + (ordered[high] - ordered[low]) * (k - low), 2)


def summary(samples: list[float], unit: str, duration_s: float) -> dict:
    return {
        "unit": unit,
        "count": len(samples),
        "duration_s": round(duration_s, 2),
        "p50": percentile(samples, 50),
        "p95": percentile(samples, 95),
        "p99": percentile(samples, 99),
        "max": round(max(samples), 2) if samples else None,
        "min": round(min(samples), 2) if samples else None,
        "mean": round(statistics.mean(samples), 2) if samples else None,
        "samples": [round(sample, 2) for sample in samples],
    }


def command(*args: str) -> str:
    result = subprocess.run(args, cwd=ROOT, capture_output=True, text=True, check=False)
    return result.stdout.strip() if result.returncode == 0 else ""


def machine() -> dict:
    """Hardware and OS, plus the runner's non-personal alias. No host or user name."""
    alias = os.environ.get("INFINITE_VIEWER_BENCH_MACHINE") or "-".join(
        part
        for part in (
            "local",
            sys.platform,
            platform.machine(),
            re.sub(r"[^a-z0-9]+", "-", command("sysctl", "-n", "machdep.cpu.brand_string").lower()).strip("-"),
        )
        if part
    )
    identity = {"alias": alias, "arch": platform.machine(), "python": platform.python_version()}
    if sys.platform == "darwin":
        identity |= {
            "model": command("sysctl", "-n", "hw.model"),
            "cpu": command("sysctl", "-n", "machdep.cpu.brand_string"),
            "cores": command("sysctl", "-n", "hw.ncpu"),
            "memory_bytes": command("sysctl", "-n", "hw.memsize"),
            "os": f"macOS {command('sw_vers', '-productVersion')} ({command('sw_vers', '-buildVersion')})",
        }
    identity["rustc"] = command("rustc", "-V")
    return identity


def provenance() -> dict:
    return {
        "gitSha": command("git", "rev-parse", "HEAD") or "unknown",
        "gitDirty": bool(command("git", "status", "--porcelain")),
        "date": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
    }


def isolated_environment(data_dir: Path, extra: dict | None = None) -> dict:
    environment = dict(os.environ)
    environment["INFINITE_VIEWER_PREVIEW_DATA_DIR"] = str(data_dir)
    environment["INFINITE_VIEWER_PREVIEW_CATALOG"] = str(data_dir / "no-catalogue.sqlite3")
    environment.update(extra or {})
    return environment


def require_binary() -> None:
    if not BINARY.exists():
        raise SystemExit(f"missing {BINARY.relative_to(ROOT)}: build it first (see the v2 profile)")


def write_json(path: Path, value: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def check(name: str, ok: bool, value, expectation: str) -> dict:
    return {"check": name, "ok": bool(ok), "value": value, "expected": expectation}


def machine_load() -> dict:
    """The one-minute load average against the core count: GPUI's frame pacing slips on a busy machine."""
    one_minute = os.getloadavg()[0]
    cores = os.cpu_count() or 1
    return {"loadavg_1m": round(one_minute, 2), "cores": cores, "busy": one_minute > cores / 2}


def report_checks(gate: str, checks: list[dict]) -> bool:
    for item in checks:
        print(f"{'PASS' if item['ok'] else 'FAIL'} {gate}: {item['check']} = {item['value']} (expected {item['expected']})")
    return all(item["ok"] for item in checks)


# ---- autotest -------------------------------------------------------------------------------------------------


def evaluate_autotest(report: dict) -> tuple[list[dict], dict]:
    """Gated checks and published figures of one `autotest.json`."""
    phases = report.get("phases") or {}
    window = report.get("window") or {}
    resize = phases.get("resize_sweep") or {}
    sidebar = phases.get("sidebar_sweep") or {}
    animation = phases.get("animate_async") or {}
    hit = report.get("hit_test") or {}
    readback = ((report.get("readback") or {}).get("surface")) or {}
    changes = resize.get("geometry_change_frames") or 0
    atomic = resize.get("geometry_change_with_host_transaction") or 0
    checks = [
        check(
            "window visible and key",
            window.get("visible") is True and window.get("key") is True,
            window or None,
            "visible and key: run with the session unlocked and the screen awake",
        ),
        check("native layer", report.get("error") is None and report.get("surface") is not None, report.get("error"), "no error"),
        check("resize frames", changes >= RESIZE_FRAMES_MIN, changes, f">= {RESIZE_FRAMES_MIN}"),
        check(
            "resize frames in the host transaction",
            changes > 0 and atomic / changes >= RESIZE_ATOMIC_MIN,
            f"{atomic}/{changes}",
            f">= {RESIZE_ATOMIC_MIN:.0%}",
        ),
        check("resize size mismatches", resize.get("size_mismatch_frames") == 0, resize.get("size_mismatch_frames"), "0"),
        check(
            "events received by the layer",
            (report.get("input") or {}).get("layer_events_received") == 0,
            (report.get("input") or {}).get("layer_events_received"),
            "0",
        ),
        check(
            "hit test of the viewport grid",
            hit.get("gpui") == HIT_GRID_POINTS and hit.get("layer") == 0 and hit.get("other") == 0,
            hit or None,
            f"GPUI {HIT_GRID_POINTS}, layer 0, other 0",
        ),
        check(
            "readback deeper than 8 bits",
            (readback.get("banding_unique_f16") or 0) > (readback.get("banding_unique_8bit") or 0)
            and (readback.get("ramp_max_value") or 0) > 1.0,
            {key: readback.get(key) for key in ("ramp_max_value", "banding_unique_f16", "banding_unique_8bit")},
            "more f16 levels than 8-bit, ramp above 1.0",
        ),
        check("asynchronous presents in 3 s", (animation.get("presented") or 0) >= ASYNC_PRESENTS_MIN, animation.get("presented"), f">= {ASYNC_PRESENTS_MIN}"),
    ]
    sidebar_changes = sidebar.get("geometry_change_frames") or 0
    published = {
        "resize_atomic": f"{atomic}/{changes}",
        "layout_only_atomic": f"{sidebar.get('geometry_change_with_host_transaction') or 0}/{sidebar_changes}",
        "layout_only_note": "published, not gated: transactional presents for layout-only changes wait for D5",
        "resize_sync_cost_us": resize.get("sync_cost"),
        "async_present_interval_ms": animation.get("present_interval"),
    }
    return checks, published


def run_autotest() -> int:
    require_binary()
    out = OUT / "autotest"
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    with tempfile.TemporaryDirectory() as data:
        environment = isolated_environment(
            Path(data), {"VIEWPORT_SURFACE_AUTOTEST": "1", "VIEWPORT_SURFACE_OUT": str(out)}
        )
        started = time.perf_counter()
        process = subprocess.run([str(BINARY), "--theme", "light"], env=environment, cwd=ROOT, timeout=180, check=False)
        duration = time.perf_counter() - started
    report_path = out / "autotest.json"
    if process.returncode != 0 or not report_path.exists():
        print(f"FAIL autotest: the app exited with {process.returncode} and wrote no report "
              "(was it built with `--features autotest`?)")
        return 1
    report = json.loads(report_path.read_text(encoding="utf-8"))
    checks, published = evaluate_autotest(report)
    passed = report_checks("autotest", checks)
    load = machine_load()
    if not passed and load["busy"]:
        print(f"note: the machine was busy (load {load['loadavg_1m']} on {load['cores']} cores); a red frame-pacing "
              "check may come from that load. It stays red: rerun on an idle machine before concluding.")
    write_json(
        OUT / "autotest-gate.json",
        {
            "schema": "infinite-viewer/v2/local-gates/autotest@1",
            **provenance(),
            "machine": machine(),
            "duration_s": round(duration, 2),
            "load": load,
            "passed": passed,
            "checks": checks,
            "published": published,
        },
    )
    print(f"layout-only atomicity (published): {published['layout_only_atomic']}")
    return 0 if passed else 1


# ---- NSAccessibility snapshot ---------------------------------------------------------------------------------


# Text that changes from run to run or from display to display. The status bar's surface line carries the
# negotiated format, the display headroom, frame counts and timings; the snapshot keeps that the line exists.
VOLATILE_TEXT = (re.compile(r"^.* · headroom .*$"), "<surface diagnostics>")


def stable(text: str) -> str:
    pattern, replacement = VOLATILE_TEXT
    return pattern.sub(replacement, text)


def ax_lines(node: dict, depth: int = 0) -> list[str]:
    """One line per node: role, names and states. Geometry and object identities stay out of the snapshot."""
    role = (node.get("role") or "?").removeprefix("AX")
    subrole = node.get("subrole")
    parts = [role + (f"/{subrole.removeprefix('AX')}" if subrole else "")]
    for key in ("label", "title", "value", "identifier"):
        if node.get(key):
            parts.append(f"{key}={json.dumps(stable(node[key]), ensure_ascii=False)}")
    if node.get("selected"):
        parts.append("selected")
    if node.get("enabled") is False:
        parts.append("disabled")
    if node.get("focused"):
        parts.append("FOCUSED")
    shown = len(node.get("children") or [])
    if node.get("child_count", 0) > shown:
        parts.append(f"+{node['child_count'] - shown} more")
    lines = ["  " * depth + " ".join(parts)]
    for child in node.get("children") or []:
        lines.extend(ax_lines(child, depth + 1))
    return lines


def ax_diff(expected: str, actual: str) -> list[str]:
    return list(
        difflib.unified_diff(
            expected.splitlines(), actual.splitlines(), "versioned snapshot", "this build", lineterm=""
        )
    )


def run_ax_snapshot(update: bool) -> int:
    require_binary()
    out = OUT / "ax"
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    dump = out / "shell.macos-ax.json"
    with tempfile.TemporaryDirectory() as data:
        process = subprocess.run(
            [str(BINARY), "--theme", "light", "--dump-ax", str(dump)],
            env=isolated_environment(Path(data)),
            cwd=ROOT,
            timeout=90,
            check=False,
        )
    if process.returncode != 0 or not dump.exists():
        print(f"FAIL ax-snapshot: the app exited with {process.returncode} and wrote no tree "
              "(was it built with `--features autotest`?)")
        return 1
    actual = "\n".join(ax_lines(json.loads(dump.read_text(encoding="utf-8")))) + "\n"
    (out / "shell.macos-ax.txt").write_text(actual, encoding="utf-8")
    if update:
        AX_SNAPSHOT.write_text(actual, encoding="utf-8")
        print(f"updated {AX_SNAPSHOT.relative_to(ROOT)}: review the diff before committing")
        return 0
    if not AX_SNAPSHOT.exists():
        print(f"FAIL ax-snapshot: {AX_SNAPSHOT.relative_to(ROOT)} is missing; create it with --update")
        return 1
    difference = ax_diff(AX_SNAPSHOT.read_text(encoding="utf-8"), actual)
    if difference:
        print("FAIL ax-snapshot: the NSAccessibility tree changed. Explain the diff, then rerun with --update:")
        print("\n".join(difference))
        return 1
    print(f"PASS ax-snapshot: {actual.count(chr(10))} nodes match the versioned snapshot")
    return 0


# ---- startup, memory and size ---------------------------------------------------------------------------------


def footprint_mib(pid: int) -> float | None:
    match = re.search(r"Physical footprint:\s+([0-9.]+)([KMG])", command("vmmap", "--summary", str(pid)))
    if not match:
        return None
    return float(match.group(1)) * {"K": 1 / 1024, "M": 1, "G": 1024}[match.group(2)]


def evaluate_budgets(startup: dict, memory: dict, binary: dict) -> list[dict]:
    values = {
        "first_frame_p50_ms": startup["main_to_first_frame_ms"]["p50"],
        "first_frame_p95_ms": startup["main_to_first_frame_ms"]["p95"],
        "idle_physical_footprint_p50_mib": (memory.get("physical_footprint_mib") or {}).get("p50"),
        "stripped_binary_bytes": binary.get("stripped_bytes"),
    }
    return [
        check(name, values[name] is not None and values[name] <= budget, values[name], f"<= {budget}")
        for name, budget in BUDGETS.items()
    ]


def measure_startup(runs: int, data: Path) -> dict:
    in_process, wall = [], []
    started = time.perf_counter()
    for _ in range(runs):
        before = time.perf_counter()
        result = subprocess.run(
            [str(BINARY), "--measure-startup", "--theme", "light"],
            env=isolated_environment(data),
            cwd=ROOT,
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
        )
        after = time.perf_counter()
        match = re.search(r'"first_frame_ms":\s*([0-9.]+)', result.stdout)
        if match:
            in_process.append(float(match.group(1)))
            wall.append((after - before) * 1000)
        time.sleep(0.5)
    duration = time.perf_counter() - started
    return {
        "note": "warm start: the file cache is not purged (no sudo); samples[0] is the first launch after the build",
        "runs": runs,
        "main_to_first_frame_ms": summary(in_process, "ms", duration),
        "spawn_to_exit_after_first_frame_ms": summary(wall, "ms", duration),
    }


def measure_idle_memory(runs: int, settle_s: float, data: Path) -> dict:
    rss, footprint = [], []
    started = time.perf_counter()
    for _ in range(runs):
        process = subprocess.Popen(
            [str(BINARY), "--theme", "light"],
            env=isolated_environment(data),
            cwd=ROOT,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        time.sleep(settle_s)
        resident = command("ps", "-o", "rss=", "-p", str(process.pid))
        if resident:
            rss.append(int(resident) / 1024)
        physical = footprint_mib(process.pid)
        if physical is not None:
            footprint.append(physical)
        process.terminate()
        process.wait(timeout=10)
        time.sleep(0.5)
    duration = time.perf_counter() - started
    return {
        "note": f"main window 1200x780 over the HDR pattern, no catalogue, idle {settle_s} s after launch, one process",
        "rss_mib": summary(rss, "MiB", duration),
        "physical_footprint_mib": summary(footprint, "MiB", duration) if footprint else None,
    }


def measure_binary() -> dict:
    with tempfile.TemporaryDirectory() as scratch:
        stripped = Path(scratch) / "stripped"
        subprocess.run(["strip", "-o", str(stripped), str(BINARY)], check=True, capture_output=True)
        stripped_bytes = stripped.stat().st_size
    return {
        "release_bytes": BINARY.stat().st_size,
        "stripped_bytes": stripped_bytes,
        "note": "release profile as built, then a stripped copy (what packaging ships); budget on the stripped copy",
    }


def run_measure() -> int:
    require_binary()
    started = time.perf_counter()
    with tempfile.TemporaryDirectory() as data:
        startup = measure_startup(20, Path(data))
        memory = measure_idle_memory(5, 6.0, Path(data))
    binary = measure_binary()
    budgets = evaluate_budgets(startup, memory, binary)
    passed = report_checks("measure", budgets)
    write_json(
        OUT / "startup-memory-size.json",
        {
            "schema": "infinite-viewer/v2/local-gates/startup-memory-size@1",
            **provenance(),
            "machine": machine(),
            "duration_s": round(time.perf_counter() - started, 2),
            "pin": {"gpui-kit": "=0.8.0", "gpui-pre": "=0.3.9", "wgpu": "=30.0.1"},
            "binary": binary,
            "startup": startup,
            "idle_memory": memory,
            "budgets": budgets,
            "passed": passed,
        },
    )
    return 0 if passed else 1


def main(arguments: list[str]) -> int:
    if not arguments or arguments[0] not in ("autotest", "ax-snapshot", "measure"):
        print(__doc__)
        return 2
    if sys.platform != "darwin":
        print("these gates drive the macOS app; Windows and Linux follow in P1.9")
        return 2
    if arguments[0] == "autotest":
        return run_autotest()
    if arguments[0] == "ax-snapshot":
        return run_ax_snapshot("--update" in arguments)
    return run_measure()


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
