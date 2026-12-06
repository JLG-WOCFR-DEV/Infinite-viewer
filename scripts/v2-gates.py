#!/usr/bin/env python3
"""Local v2 gates that drive the real app: layer autotest, NSAccessibility snapshot, startup benchmark.

    python3 scripts/v2-gates.py autotest       # needs a `--features autotest` release build and an unlocked session
    python3 scripts/v2-gates.py autotest-image # same, with an image on the layer and the decode worker built beside
    python3 scripts/v2-gates.py ax-snapshot [--update]   # same build, macOS only
    python3 scripts/v2-gates.py ax-focus [--update]      # same build, macOS only: what VoiceOver announces on ⌘F, Tab
    python3 scripts/v2-gates.py measure        # needs a product release build (no features)
    python3 scripts/v2-gates.py measure-open   # opening time of a generated 24 MP JPEG; published, not gated
    python3 scripts/v2-gates.py measure-browse # time to the next photo, with and without decoding ahead; published
    python3 scripts/v2-gates.py corpus         # criterion 3 and the worker's path on the photo corpus (lot C2)

Every run uses a fresh data directory and no catalogue, so the window is the same on every machine. Reports go to
`artifacts/v2/local-gates/`, named after the platform (`autotest-gate-wayland.json`), and never record a local path,
a user name or a host name. On Linux, `env -u WAYLAND_DISPLAY python3 scripts/v2-gates.py autotest` runs the X11
path (XWayland) in a Wayland session. Each gate exits 1 when one of
its checks fails, and prints why.

The checks depend on the platform the layer runs on (`host_platform`): macOS and Windows have a scripted driver,
Wayland has none (no client API resizes, hit-tests or posts input for another surface), and X11 has no layer at all.
What a platform cannot measure is published or left to the manual checks (W1-W6, L1-L7), never passed by default.

`corpus` needs the photo corpus of `tests/v2-corpus/manifest.json`, which is not in the repository: its folder is
named by `INFINITE_VIEWER_V2_CORPUS`. Without it the gate says so, writes a report that says so, and exits 77: a run
without the corpus is a run that did not check the photos, and must read as one.
"""

from __future__ import annotations

import base64
import difflib
import json
import os
import platform
import re
import shutil
import signal
import statistics
import struct
import subprocess
import sys
import tempfile
import time
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
# The Cargo profile the gates run (`INFINITE_VIEWER_V2_PROFILE`, default `release`): its output directory under
# `target/` holds the binary.
PROFILE = os.environ.get("INFINITE_VIEWER_V2_PROFILE") or "release"
EXE_SUFFIX = ".exe" if sys.platform == "win32" else ""
BINARY = ROOT / "target" / PROFILE / f"infinite-viewer-gpui{EXE_SUFFIX}"
WORKER = ROOT / "target" / PROFILE / f"infinite-viewer-decode-worker{EXE_SUFFIX}"
OUT = ROOT / "artifacts" / "v2" / "local-gates"
AX_SNAPSHOT = ROOT / "apps" / "viewer-gpui" / "tests" / "snapshots" / "shell.macos-ax.txt"
AX_FOCUS_SNAPSHOT = ROOT / "apps" / "viewer-gpui" / "tests" / "snapshots" / "shell.macos-focus.txt"
SEARCH_FIELD = ("AXTextField", "Filtrer les sources")

# The scripted resize sweep keeps the layer and GPUI in one Core Animation transaction. P1.4 measured 1887/1888 and
# P1.6 234/236 in its worst run: GPUI presents a frame outside the transaction now and then (D5). The gate allows
# that rare frame, not a regression to a systematic seam.
RESIZE_ATOMIC_MIN = 0.99
RESIZE_FRAMES_MIN = 200
HIT_GRID_POINTS = 400
# The scripted view commands of the autotest's `view` phase (lot A4): nearly all must change the view and present.
VIEW_COMMANDS_MIN = 100
# The image `measure-open` opens (lot A5, exit criterion 5 of the improvement plan): the generated 24 MP JPEG of the
# decode bench. `v2-decode-conformance bench-sources` writes it; it is generated data, never a photo.
OPEN_IMAGE_SIZE = (6000, 4000)
OPEN_IMAGE_ID = "jpeg8-srgb"
OPEN_RUNS = 10
# The folder `measure-browse` walks (the prefetch lot): copies of that image, and the moves to the next photo.
BROWSE_PHOTOS = 9
BROWSE_MOVES = 8
# Launches of each variant, taking turns to go first: the second launch of a pair finds a machine the first one
# has just loaded.
BROWSE_ROUNDS = 2
CONFORMANCE = ROOT / "target" / "release" / f"v2-decode-conformance{EXE_SUFFIX}"
# The image the `autotest-image` run opens: generated, and larger than the viewport on any display, so that the
# fit is below 100 % and the photo can be moved at 100 %.
AUTOTEST_IMAGE_SIZE = (3000, 2000)
ASYNC_PRESENTS_MIN = 120
# The corpus gate (lot C2). The exit code of a gate that could not run, as automake and others use it: the gate
# runner reads it as « skipped », never as « passed ».
SKIPPED = 77
# A gate never takes the foreground from someone using the machine (see `wait_for_idle`).
TAKE_FOCUS_ENV = "INFINITE_VIEWER_V2_TAKE_FOCUS"
IDLE_BEFORE_S = 60.0
IDLE_WAIT_S = 600.0
IDLE_POLL_S = 2.0
IDLE_SLACK_S = 0.5
CORPUS_ENV = "INFINITE_VIEWER_V2_CORPUS"
CORPUS_LABEL = "local-gate"
CORPUS_REPORT = ROOT / "artifacts" / "v2" / "conformance" / f"{CORPUS_LABEL}.json"
# Images of the corpus that met exit criterion 3 at the end of phase 2, on macOS, with the whole corpus. Fewer is a
# regression; more, after the manifest grows, is the time to raise this.
CRITERION3_PASS_MIN = 46
# What the corpus gate checks, as the report of a skipped run lists it.
CORPUS_CHECKS = (
    "exit criterion 3 on each photo of the corpus (mean ΔE2000 below 1 in SDR, mean luminance error below 1 % in HDR)",
    "the decode worker's path against the one-step decode, bit for bit, on each photo of the corpus",
)
BUDGETS = {
    "first_frame_p50_ms": 250.0,
    "first_frame_p95_ms": 600.0,
    "idle_physical_footprint_p50_mib": 64.0,
    "stripped_binary_bytes": 25_000_000,
    # Decision D14 (7 November 2026): the app keeps its budget and the decode worker, which holds the codecs, has its
    # own. There is no budget on the two together.
    "stripped_worker_bytes": 10_000_000,
}
# The budgets come from the macOS spike and gate macOS only. On Windows and Linux they are evaluated against the
# closest metric and published until a human sets per-OS budgets from the first raw reports (decision D9).
BUDGET_PLATFORMS = ("macos",)
STARTUP_RUNS = 20
MEMORY_RUNS = 5

# Gated autotest checks per platform; every other check is still computed and published.
AUTOTEST_GATES = {
    "macos": (
        "window visible and key",
        "native layer",
        "resize frames",
        "resize frames presented",
        "resize frames in the host transaction",
        "layout-only frames in the host transaction",
        "resize size mismatches",
        "events received by the layer",
        "hit test of the viewport grid",
        "readback deeper than 8 bits",
        "asynchronous presents in 3 s",
    ),
    # DirectComposition shares no transaction with GPUI's device: resize atomicity is published, W2 checks it.
    # Messages are posted to GPUI's HWND, so the window needs to be visible, not foreground.
    "windows": (
        "window visible",
        "native layer",
        "resize frames",
        "resize frames presented",
        "resize size mismatches",
        "events received by the layer",
        "hit test of the viewport grid",
        "readback deeper than 8 bits",
        "asynchronous presents in 3 s",
    ),
    # No resize, hit test or input driver on Wayland: L2 and L3 are manual.
    "wayland": (
        "window visible",
        "native layer",
        "events received by the layer",
        "readback deeper than 8 bits",
        "asynchronous presents in 3 s",
    ),
    # X11 has no below-parent child: the layer must be refused with its reason, and the window must still open (L7).
    "x11": ("window visible", "layer refused in an X11 session"),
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
    try:
        result = subprocess.run(args, cwd=ROOT, capture_output=True, text=True, check=False)
    except OSError:
        return ""
    return result.stdout.strip() if result.returncode == 0 else ""


def host_platform() -> str:
    """`macos`, `windows`, `wayland` or `x11`: where the layer runs. GPUI picks Wayland when `WAYLAND_DISPLAY` is set."""
    if sys.platform == "darwin":
        return "macos"
    if sys.platform == "win32":
        return "windows"
    if sys.platform.startswith("linux"):
        return "wayland" if os.environ.get("WAYLAND_DISPLAY") else "x11"
    return sys.platform


def read_text(path: str) -> str:
    try:
        return Path(path).read_text(encoding="utf-8", errors="replace")
    except OSError:
        return ""


def first_field(text: str, key: str, separator: str) -> str:
    for line in text.splitlines():
        name, found, value = line.partition(separator)
        if found and name.strip() == key:
            return value.strip().strip('"')
    return ""


def cpu_brand() -> str:
    if sys.platform == "darwin":
        return command("sysctl", "-n", "machdep.cpu.brand_string")
    if sys.platform == "win32":
        output = command("reg", "query", r"HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0", "/v", "ProcessorNameString")
        return output.rsplit("REG_SZ", 1)[-1].strip() if "REG_SZ" in output else ""
    return first_field(read_text("/proc/cpuinfo"), "model name", ":")


def machine() -> dict:
    """Hardware, OS and session, plus the runner's non-personal alias. No host or user name."""
    alias = os.environ.get("INFINITE_VIEWER_BENCH_MACHINE") or "-".join(
        part
        for part in (
            "local",
            sys.platform,
            platform.machine().lower(),
            re.sub(r"[^a-z0-9]+", "-", cpu_brand().lower()).strip("-"),
        )
        if part
    )
    identity = {"alias": alias, "arch": platform.machine(), "python": platform.python_version()}
    if sys.platform == "darwin":
        identity |= {
            "model": command("sysctl", "-n", "hw.model"),
            "cpu": cpu_brand(),
            "cores": command("sysctl", "-n", "hw.ncpu"),
            "memory_bytes": command("sysctl", "-n", "hw.memsize"),
            "os": f"macOS {command('sw_vers', '-productVersion')} ({command('sw_vers', '-buildVersion')})",
        }
    elif sys.platform == "win32":
        identity |= {
            "cpu": cpu_brand(),
            "cores": os.cpu_count(),
            "os": f"Windows {platform.release()} ({platform.version()})",
        }
    elif sys.platform.startswith("linux"):
        identity |= {
            "cpu": cpu_brand(),
            "cores": os.cpu_count(),
            "memory": first_field(read_text("/proc/meminfo"), "MemTotal", ":"),
            "os": first_field(read_text("/etc/os-release"), "PRETTY_NAME", "=") or "Linux",
            "kernel": platform.release(),
            "display_server": host_platform(),
            "session_type": os.environ.get("XDG_SESSION_TYPE"),
            "desktop": os.environ.get("XDG_CURRENT_DESKTOP"),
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


def require_binary(*paths: Path) -> None:
    for path in paths or (BINARY,):
        if not path.exists():
            raise SystemExit(f"missing {path.relative_to(ROOT)}: build it first (see the v2 profile)")


# ---- the person at the machine -----------------------------------------------------------------------------------
# The app these gates drive takes the foreground and floats above the other windows: it has to, to be drawn and to
# receive keys. It must never do that to someone who is using the machine, so a launch waits until the keyboard and
# the pointer have been idle, and the first input after it closes the app. macOS only: elsewhere idle time is not read.


def forced_focus() -> bool:
    """`INFINITE_VIEWER_V2_TAKE_FOCUS=1`: a machine nobody works on, or someone who asked for the run and waits."""
    return os.environ.get(TAKE_FOCUS_ENV) == "1"


def user_idle_seconds() -> float | None:
    """Seconds since the last keyboard or pointer input of the session, screen sharing included. The events the
    scripted run sends stay inside the app and do not count. `None` where it is not read."""
    if sys.platform != "darwin":
        return None
    import ctypes

    services = ctypes.cdll.LoadLibrary("/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices")
    since = services.CGEventSourceSecondsSinceLastEventType
    since.restype = ctypes.c_double
    since.argtypes = [ctypes.c_int32, ctypes.c_uint32]
    return since(0, 0xFFFFFFFF)  # the combined session state, any input event


def wait_for_idle() -> None:
    """Returns once nobody has touched the machine for `IDLE_BEFORE_S`; gives up after `IDLE_WAIT_S`."""
    if forced_focus():
        return
    deadline = time.monotonic() + IDLE_WAIT_S
    announced = False
    while (idle := user_idle_seconds()) is not None and idle < IDLE_BEFORE_S:
        if time.monotonic() >= deadline:
            raise SystemExit(f"NOT RUN: the machine stayed in use for {IDLE_WAIT_S:.0f} s; the app was not opened. "
                             f"Rerun when it is idle, or set {TAKE_FOCUS_ENV}=1 and leave it alone.")
        if not announced:
            print(f"waiting for {IDLE_BEFORE_S:.0f} s without keyboard or pointer input before the app takes the "
                  "foreground", flush=True)
            announced = True
        time.sleep(min(IDLE_BEFORE_S - idle, IDLE_POLL_S))


def close_app(process: subprocess.Popen, group: bool = False) -> None:
    """Ends a launch; with `group`, the whole process group, for an app started through a wrapper."""
    if group and os.name == "posix":
        os.killpg(process.pid, signal.SIGKILL)
    else:
        process.kill()
    process.communicate()


def yield_to_user(process: subprocess.Popen, launched: float, group: bool = False) -> None:
    """Closes the app and stops the gate when there was an input since `launched`."""
    if forced_focus() or (idle := user_idle_seconds()) is None:
        return
    if idle + IDLE_SLACK_S < time.monotonic() - launched:
        close_app(process, group)
        raise SystemExit("INTERRUPTED: keyboard or pointer input while the gate ran; the app was closed so that it "
                         "would not take the foreground back. Rerun when the machine is idle.")


def launch_app(arguments: list[str], **options) -> tuple[subprocess.Popen, float]:
    wait_for_idle()
    return subprocess.Popen(arguments, **options), time.monotonic()


def watch_app(process: subprocess.Popen, launched: float, seconds: float) -> None:
    """Lets the app run `seconds`, yielding to an input."""
    deadline = time.monotonic() + seconds
    while (remaining := deadline - time.monotonic()) > 0:
        time.sleep(min(remaining, IDLE_POLL_S / 4))
        yield_to_user(process, launched)


def run_app(arguments: list[str], *, timeout: float, capture_output: bool = False, group: bool = False,
            **options) -> subprocess.CompletedProcess:
    """`subprocess.run` for a launch that opens the app's window."""
    if capture_output:
        options |= {"stdout": subprocess.PIPE, "stderr": subprocess.PIPE}
    if group and os.name == "posix":
        options["start_new_session"] = True
    process, launched = launch_app(arguments, **options)
    try:
        while True:
            try:
                output, errors = process.communicate(timeout=IDLE_POLL_S / 4)
                return subprocess.CompletedProcess(arguments, process.returncode, output, errors)
            except subprocess.TimeoutExpired:
                yield_to_user(process, launched, group)
                if time.monotonic() - launched > timeout:
                    raise subprocess.TimeoutExpired(arguments, timeout) from None
    finally:
        if process.poll() is None:
            close_app(process, group)


def write_json(path: Path, value: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def check(name: str, ok: bool, value, expectation: str) -> dict:
    return {"check": name, "ok": bool(ok), "value": value, "expected": expectation}


# ---- corpus ---------------------------------------------------------------------------------------------------


def evaluate_corpus(report: dict, worker_path: dict, platform_name: str = "macos") -> tuple[list[dict], str]:
    """Checks of one conformance report on the corpus and of the worker's path on it, and whether the corpus was
    whole (`present`) or lacked files (`partial`). The floor on passing images holds on macOS with the whole corpus:
    elsewhere HEIC is not decoded yet, and a partial corpus cannot reach it."""
    summary = report.get("corpus", {}).get("summary") or {}
    counts = report.get("criterion3", {}).get("counts") or {}
    missing = summary.get("missing")
    state = "present" if missing == 0 else "partial"
    checks = [
        check("corpus files that are not the manifest's", summary.get("hashMismatches") == 0,
              summary.get("hashMismatches"), "0"),
        check("images measured", (counts.get("pass", 0) + counts.get("fail", 0)) > 0,
              counts.get("pass", 0) + counts.get("fail", 0), "> 0"),
        check("images that fail criterion 3", counts.get("fail") == 0, counts.get("fail"), "0"),
        check("images the worker's path decodes differently", worker_path.get("different") == 0,
              worker_path.get("different"), "0"),
        check("images the worker's path decodes the same", (worker_path.get("same") or 0) > 0,
              worker_path.get("same"), "> 0"),
    ]
    if platform_name == "macos" and state == "present":
        checks.append(check("images that meet criterion 3", counts.get("pass", 0) >= CRITERION3_PASS_MIN,
                            counts.get("pass"), f">= {CRITERION3_PASS_MIN}"))
    return checks, state


def parse_worker_path(output: str) -> dict:
    """The counts `v2-decode-conformance staged` prints last: `61 the same, 11 refused by both, 0 different`."""
    found = re.search(r"(\d+) the same, (\d+) refused by both, (\d+) different", output)
    if found is None:
        return {"same": None, "refusedByBoth": None, "different": None}
    same, refused, different = (int(value) for value in found.groups())
    return {"same": same, "refusedByBoth": refused, "different": different}


def corpus_report(state: str, extra: dict) -> dict:
    return {
        "schema": "infinite-viewer/v2/local-gates/corpus@1",
        "platform": host_platform(),
        **provenance(),
        "machine": machine(),
        "corpus": state,
        **extra,
    }


def run_corpus() -> int:
    target = OUT / f"corpus-gate-{sys.platform}.json"
    root = os.environ.get(CORPUS_ENV, "")
    if not root or not Path(root).is_dir():
        why = f"{CORPUS_ENV} is not set" if not root else f"{CORPUS_ENV} does not name a folder"
        write_json(target, corpus_report("absent", {"why": why, "notChecked": list(CORPUS_CHECKS)}))
        print(f"SKIPPED corpus: {why}. Not checked:")
        for item in CORPUS_CHECKS:
            print(f"  - {item}")
        print(f"Set {CORPUS_ENV} to the folder of tests/v2-corpus/manifest.json to check them.")
        return SKIPPED
    lacking = [tool for tool in ("djxl", "ffmpeg") if shutil.which(tool) is None]
    if lacking:
        print(f"FAIL corpus: {' and '.join(lacking)} not found; four corpus files are compared with their output")
        return 1
    CORPUS_REPORT.unlink(missing_ok=True)
    harness = subprocess.run(
        [sys.executable, str(ROOT / "scripts" / "v2-decode-conformance.py"), "--label", CORPUS_LABEL, "--corpus", root],
        cwd=ROOT, check=False,
    )
    if harness.returncode != 0 or not CORPUS_REPORT.exists():
        print(f"FAIL corpus: the conformance harness exited with {harness.returncode}")
        return 1
    report = json.loads(CORPUS_REPORT.read_text(encoding="utf-8"))
    require_binary(CONFORMANCE)
    staged = subprocess.run([str(CONFORMANCE), "staged", root], cwd=ROOT, capture_output=True, text=True, check=False)
    worker_path = parse_worker_path(staged.stdout)
    # A file that differs is named by its file name only; no path is printed.
    for line in staged.stdout.splitlines():
        print(f"worker path: {line}")
    platform_name = host_platform()
    checks, state = evaluate_corpus(report, worker_path, platform_name)
    summary = report["corpus"].get("summary") or {}
    write_json(target, corpus_report(state, {
        "images": summary.get("images"),
        "missing": summary.get("missing"),
        "decoded": summary.get("v2Decoded"),
        "criterion3": report.get("criterion3", {}).get("counts"),
        "workerPath": worker_path,
        "conformanceReport": str(CORPUS_REPORT.relative_to(ROOT)),
        "checks": checks,
    }))
    if state == "partial":
        print(f"corpus: {summary.get('missing')} of its files are missing; what follows covers the others only")
    passed = report_checks("corpus", checks)
    return 0 if passed and staged.returncode == 0 else 1


def gradient_png(width: int, height: int) -> bytes:
    """An 8-bit RGB PNG: red rises to the right, green downwards. No photo is needed to drive the camera."""

    def chunk(kind: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    red = bytes(x * 255 // max(width - 1, 1) for x in range(width))
    rows = bytearray()
    for y in range(height):
        row = bytearray(3 * width)
        row[0::3] = red
        row[1::3] = bytes([y * 255 // max(height - 1, 1)]) * width
        row[2::3] = bytes([96]) * width
        rows += b"\x00" + row
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(bytes(rows), 1)) + chunk(b"IEND", b"")


def evaluate_image(report: dict) -> tuple[list[dict], dict]:
    """Gated checks and published figures of the image an `autotest-image` run opened (lot A4).

    The latency is published without a budget: it is the time from a view command to the return of the present it
    caused, measured inside the app."""
    image = report.get("image") or {}
    latency = image.get("command_to_present_ms") or {}
    checks = [
        check(
            "image shown in the layer",
            image.get("requested") is True and image.get("shown") is True and image.get("calibration_drawn") is False,
            {key: image.get(key) for key in ("requested", "shown", "calibration_drawn")},
            "requested, shown, and the calibration pattern not drawn over it",
        ),
        check("native gallery modes", image.get("layouts") == [["grid", 2], ["canvas", 2], ["compare", 2], ["focus", 1]],
              image.get("layouts"), "two photos on the native layer in Grid, Canvas and Compare, one in Focus"),
        check(
            "view commands presented",
            (latency.get("samples") or 0) >= VIEW_COMMANDS_MIN,
            latency.get("samples"),
            f">= {VIEW_COMMANDS_MIN}",
        ),
    ]
    return checks, {"command_to_present_ms": latency, "zoom_percent": image.get("zoom_percent")}


def machine_load() -> dict:
    """The one-minute load average against the core count: GPUI's frame pacing slips on a busy machine. Windows has
    no load average: `busy` is then unknown (None)."""
    cores = os.cpu_count() or 1
    if not hasattr(os, "getloadavg"):
        return {"loadavg_1m": None, "cores": cores, "busy": None}
    one_minute = os.getloadavg()[0]
    return {"loadavg_1m": round(one_minute, 2), "cores": cores, "busy": one_minute > cores / 2}


def report_checks(gate: str, checks: list[dict]) -> bool:
    for item in checks:
        print(f"{'PASS' if item['ok'] else 'FAIL'} {gate}: {item['check']} = {item['value']} (expected {item['expected']})")
    return all(item["ok"] for item in checks)


# ---- autotest -------------------------------------------------------------------------------------------------


def evaluate_autotest(report: dict, platform_name: str = "macos") -> tuple[list[dict], dict]:
    """Gated checks and published figures of one `autotest.json` on `platform_name` (see `AUTOTEST_GATES`)."""
    phases = report.get("phases") or {}
    window = report.get("window") or {}
    resize = phases.get("resize_sweep") or {}
    sidebar = phases.get("sidebar_sweep") or {}
    animation = phases.get("animate_async") or {}
    hit = report.get("hit_test") or {}
    readback = ((report.get("readback") or {}).get("surface")) or {}
    surface_format = (report.get("surface") or {}).get("format")
    changes = resize.get("geometry_change_frames") or 0
    atomic = resize.get("geometry_change_with_host_transaction") or 0
    layout_changes = sidebar.get("geometry_change_frames") or 0
    layout_atomic = sidebar.get("geometry_change_with_host_transaction") or 0
    shown = changes - (resize.get("geometry_change_not_presented") or 0)
    error = report.get("error") or ""
    every = [
        check(
            "window visible and key",
            window.get("visible") is True and window.get("key") is True,
            window or None,
            "visible and key: run with the session unlocked and the screen awake",
        ),
        check(
            "window visible",
            window.get("visible") is True,
            window or None,
            "visible: run with the session unlocked and the screen awake",
        ),
        check("native layer", report.get("error") is None and report.get("surface") is not None, report.get("error"), "no error"),
        check(
            "layer refused in an X11 session",
            report.get("surface") is None and "X11 session" in error,
            report.get("error"),
            "no surface, error naming the X11 session",
        ),
        check("resize frames", changes >= RESIZE_FRAMES_MIN, changes, f">= {RESIZE_FRAMES_MIN}"),
        # A frame that never presented leaves the old image at the new geometry: the sweep showed nothing new.
        check(
            "resize frames presented",
            changes > 0 and shown / changes >= RESIZE_ATOMIC_MIN,
            f"{shown}/{changes}",
            f">= {RESIZE_ATOMIC_MIN:.0%}",
        ),
        check(
            "resize frames in the host transaction",
            changes > 0 and atomic / changes >= RESIZE_ATOMIC_MIN,
            f"{atomic}/{changes}",
            f">= {RESIZE_ATOMIC_MIN:.0%}",
        ),
        # D5: the viewport asks the patched GPUI to present layout-change frames in the transaction too.
        check(
            "layout-only frames in the host transaction",
            layout_changes > 0 and layout_atomic / layout_changes >= RESIZE_ATOMIC_MIN,
            f"{layout_atomic}/{layout_changes}",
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
    gated = set(AUTOTEST_GATES.get(platform_name, AUTOTEST_GATES["macos"]))
    # The depth check guards the f16 path. Off macOS an SDR format, or a surface that cannot be copied, is an open
    # HDR gap (W6, L6), not a regression.
    copyable = (report.get("surface") or {}).get("copy_src_supported", True)
    if platform_name != "macos" and (surface_format != "Rgba16Float" or not copyable):
        gated.discard("readback deeper than 8 bits")
    checks = [item for item in every if item["check"] in gated]
    sidebar_changes = sidebar.get("geometry_change_frames") or 0
    published = {
        "platform": platform_name,
        "hidden_phases": [
            entry.get("phase") for entry in report.get("visibility_by_phase") or [] if entry.get("visible") is False
        ],
        "window_events": window_events(report),
        "surface_format": surface_format,
        "not_gated": [item for item in every if item["check"] not in gated],
        "resize_atomic": f"{atomic}/{changes}",
        "layout_only_atomic": f"{sidebar.get('geometry_change_with_host_transaction') or 0}/{sidebar_changes}",
        "layout_only_note": "gated on macOS since D5 (third_party/gpui-fast-apple); published elsewhere",
        "requested_transactions": {
            "resize": resize.get("geometry_change_with_requested_transaction"),
            "layout_only": sidebar.get("geometry_change_with_requested_transaction"),
        },
        "resize_sync_cost_us": resize.get("sync_cost"),
        "async_present_interval_ms": animation.get("present_interval"),
    }
    return checks, published


def window_events(report: dict) -> list[str]:
    """When the window left the screen during the run, from the app's 100 ms watch of AppKit's state (macOS)."""
    events, before = [], {}
    for change in report.get("window_changes") or []:
        state = change.get("window") or {}
        for key, became, label in (
            ("app_active", False, "the app lost the foreground"),
            ("miniaturized", True, "the window was minimised"),
            ("ordered_in", False, "the window was ordered out"),
            ("on_active_space", False, "the window left the active Space"),
            ("app_hidden", True, "the app was hidden"),
        ):
            if state.get(key) is became and before.get(key) is not became:
                events.append(f"{label} at {change.get('ms')} ms ({change.get('phase')})")
        before = state
    return events


def run_autotest(with_image: bool = False) -> int:
    """The scripted scenario on the real app. With `with_image`, a fixture is opened first, so every phase runs with
    an image on the layer, and the camera phase is gated too (lot A4)."""
    name = "autotest-image" if with_image else "autotest"
    if with_image:
        require_binary(BINARY, WORKER)
    else:
        require_binary()
    platform_name = host_platform()
    out = OUT / f"{name}-{platform_name}"
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    with tempfile.TemporaryDirectory() as data:
        extra = {"VIEWPORT_SURFACE_AUTOTEST": "1", "VIEWPORT_SURFACE_OUT": str(out)}
        if with_image:
            image = Path(data) / "autotest-gradient.png"
            image.write_bytes(gradient_png(*AUTOTEST_IMAGE_SIZE))
            fixture = ROOT / "tests/fixtures/ffmpeg-av1-hlg-10bit-420-256x48.avif.b64"
            (Path(data) / "reference-hlg.avif").write_bytes(base64.b64decode(fixture.read_bytes()))
            extra["VIEWPORT_SURFACE_AUTOTEST_IMAGE"] = str(image)
        environment = isolated_environment(Path(data), extra)
        wait_for_idle()  # outside the duration: waiting for the machine is not part of the run
        started = time.perf_counter()
        process = run_app([str(BINARY), "--theme", "light"], env=environment, cwd=ROOT, timeout=180)
        duration = time.perf_counter() - started
    report_path = out / "autotest.json"
    if process.returncode != 0 or not report_path.exists():
        print(f"FAIL autotest: the app exited with {process.returncode} and wrote no report "
              "(was it built with `--features autotest`?)")
        return 1
    report = json.loads(report_path.read_text(encoding="utf-8"))
    checks, published = evaluate_autotest(report, platform_name)
    if with_image:
        image_checks, image_published = evaluate_image(report)
        checks += image_checks
        published["image"] = image_published
    passed = report_checks(f"{name} ({platform_name})", checks)
    load = machine_load()
    if not passed and published["hidden_phases"]:
        print(f"note: the window was not visible on screen when these phases began: {', '.join(published['hidden_phases'])}. "
              "macOS gives no drawable to a covered window, so nothing presented. Another window, a Space switch, "
              "the screen saver or a process that drives the desktop took it off screen: rerun without using the "
              "Mac and with no automation agent running. It stays red.")
    for event in published["window_events"]:
        print(f"note: {event}")
    if not passed and load["busy"]:
        print(f"note: the machine was busy (load {load['loadavg_1m']} on {load['cores']} cores); a red frame-pacing "
              "check may come from that load. It stays red: rerun on an idle machine before concluding.")
    write_json(
        OUT / f"{name}-gate-{platform_name}.json",
        {
            "schema": "infinite-viewer/v2/local-gates/autotest@1",
            "platform": platform_name,
            **provenance(),
            "machine": machine(),
            "duration_s": round(duration, 2),
            "load": load,
            "passed": passed,
            "checks": checks,
            "published": published,
        },
    )
    print(f"layout-only atomicity: {published['layout_only_atomic']}, requested by the viewport: "
          f"{published['requested_transactions']}")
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
        process = run_app(
            [str(BINARY), "--theme", "light", "--dump-ax", str(dump)],
            env=isolated_environment(Path(data)),
            cwd=ROOT,
            timeout=90,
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


# ---- keyboard focus as VoiceOver sees it ----------------------------------------------------------------------


def focus_name(node: dict | None) -> tuple[str | None, str | None]:
    node = node or {}
    return node.get("role"), node.get("label") or node.get("title")


def focus_lines(walk: dict) -> list[str]:
    """One line per step: the step and the element the application reports as focused."""
    lines = []
    for step in walk.get("steps") or []:
        role, name = focus_name((step.get("focus") or {}).get("element"))
        role = (role or "none").removeprefix("AX")
        lines.append(f"{step.get('step')}: {role}" + (f" {json.dumps(name, ensure_ascii=False)}" if name else ""))
    return lines


def evaluate_focus_walk(walk: dict) -> list[dict]:
    steps = walk.get("steps") or []
    focuses = [step.get("focus") or {} for step in steps]
    not_key = [step.get("step") for step, focus in zip(steps, focuses) if not focus.get("first_responder")]
    unnamed = [
        step.get("step")
        for step, focus in zip(steps, focuses)
        if focus_name(focus.get("element"))[0] in (None, "AXWindow") or not focus_name(focus.get("element"))[1]
    ]
    mismatched = [
        step.get("step")
        for step, focus in zip(steps, focuses)
        if focus_name(focus.get("element")) != focus_name(focus.get("content_view_focus"))
    ]
    find = next((focus for step, focus in zip(steps, focuses) if step.get("step") == "find"), {})
    return [
        check("steps recorded", len(steps) >= 4, len(steps), ">= 4"),
        check(
            "a window was key at every step",
            steps and not not_key,
            not_key or "all",
            "key window: run with the Mac idle and no other app taking the foreground",
        ),
        check("the focused element is a named control, never the window", steps and not unnamed, unnamed or "all", "none"),
        check(
            "the application reports the content view's focus",
            steps and not mismatched,
            mismatched or "all",
            "none (the window class forwards accessibilityFocusedUIElement)",
        ),
        check(
            "⌘F focuses the search field",
            focus_name(find.get("element")) == SEARCH_FIELD,
            focus_name(find.get("element")),
            f"{SEARCH_FIELD}",
        ),
    ]


def run_ax_focus(update: bool) -> int:
    require_binary()
    out = OUT / "ax-focus"
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    dump = out / "focus-walk.json"
    with tempfile.TemporaryDirectory() as data:
        process = run_app(
            [str(BINARY), "--theme", "light", "--dump-ax-focus", str(dump)],
            env=isolated_environment(Path(data)),
            cwd=ROOT,
            timeout=120,
        )
    if process.returncode != 0 or not dump.exists():
        print(f"FAIL ax-focus: the app exited with {process.returncode} and wrote no walk "
              "(was it built with `--features autotest`?)")
        return 1
    walk = json.loads(dump.read_text(encoding="utf-8"))
    actual = "\n".join(focus_lines(walk)) + "\n"
    (out / "shell.macos-focus.txt").write_text(actual, encoding="utf-8")
    checks = evaluate_focus_walk(walk)
    passed = report_checks("ax-focus", checks)
    reactivations = [step.get("step") for step in walk.get("steps") or [] if step.get("reactivated")]
    if reactivations:
        print(f"note: another app took the foreground; the walk brought the window back before: {', '.join(reactivations)}")
    if update:
        if not passed:
            print(f"not updating {AX_FOCUS_SNAPSHOT.relative_to(ROOT)}: a check failed, so the walk is not a reference")
            return 1
        AX_FOCUS_SNAPSHOT.write_text(actual, encoding="utf-8")
        print(f"updated {AX_FOCUS_SNAPSHOT.relative_to(ROOT)}: review the diff before committing")
        return 0
    if not AX_FOCUS_SNAPSHOT.exists():
        print(f"FAIL ax-focus: {AX_FOCUS_SNAPSHOT.relative_to(ROOT)} is missing; create it with --update")
        return 1
    difference = ax_diff(AX_FOCUS_SNAPSHOT.read_text(encoding="utf-8"), actual)
    if difference:
        print("FAIL ax-focus: the focus walk changed. Explain the diff, then rerun with --update:")
        print("\n".join(difference))
        return 1
    if passed:
        print(f"PASS ax-focus: {actual.count(chr(10))} steps match the versioned focus walk")
    return 0 if passed else 1


# ---- startup, memory and size ---------------------------------------------------------------------------------


def footprint_mib(pid: int) -> float | None:
    match = re.search(r"Physical footprint:\s+([0-9.]+)([KMG])", command("vmmap", "--summary", str(pid)))
    if not match:
        return None
    return float(match.group(1)) * {"K": 1 / 1024, "M": 1, "G": 1024}[match.group(2)]


def windows_memory_mib(pid: int) -> dict:
    """Working set and private commit (`PrivateUsage`) from `K32GetProcessMemoryInfo`."""
    import ctypes
    from ctypes import wintypes

    class Counters(ctypes.Structure):
        _fields_ = [
            ("cb", wintypes.DWORD),
            ("PageFaultCount", wintypes.DWORD),
            *((name, ctypes.c_size_t) for name in (
                "PeakWorkingSetSize", "WorkingSetSize", "QuotaPeakPagedPoolUsage", "QuotaPagedPoolUsage",
                "QuotaPeakNonPagedPoolUsage", "QuotaNonPagedPoolUsage", "PagefileUsage", "PeakPagefileUsage",
                "PrivateUsage",
            )),
        ]

    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.OpenProcess.restype = wintypes.HANDLE
    kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel32.K32GetProcessMemoryInfo.argtypes = [wintypes.HANDLE, ctypes.POINTER(Counters), wintypes.DWORD]
    kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
    query_limited_information, vm_read = 0x1000, 0x0010
    handle = kernel32.OpenProcess(query_limited_information | vm_read, False, pid)
    if not handle:
        return {}
    try:
        counters = Counters()
        counters.cb = ctypes.sizeof(Counters)
        if not kernel32.K32GetProcessMemoryInfo(handle, ctypes.byref(counters), counters.cb):
            return {}
        return {"rss": counters.WorkingSetSize / 2**20, "private": counters.PrivateUsage / 2**20}
    finally:
        kernel32.CloseHandle(handle)


def parse_smaps_rollup(text: str) -> dict:
    """RSS, PSS and private (USS) memory in MiB from the text of `/proc/<pid>/smaps_rollup`."""
    kib = {match.group(1): int(match.group(2)) for match in re.finditer(r"^(\w+):\s+(\d+) kB$", text, re.MULTILINE)}
    if "Rss" not in kib:
        return {}
    return {
        "rss": kib["Rss"] / 1024,
        "pss": kib.get("Pss", 0) / 1024,
        "private": (kib.get("Private_Clean", 0) + kib.get("Private_Dirty", 0)) / 1024,
    }


def linux_memory_mib(pid: int) -> dict:
    return parse_smaps_rollup(read_text(f"/proc/{pid}/smaps_rollup"))


def memory_sample(pid: int) -> dict:
    """One idle sample in MiB. `private` is the metric compared with the budget: the physical footprint on macOS
    (what Activity Monitor shows), private commit on Windows, private resident memory (USS) on Linux."""
    if sys.platform == "darwin":
        resident = command("ps", "-o", "rss=", "-p", str(pid))
        physical = footprint_mib(pid)
        return {
            **({"rss": int(resident) / 1024} if resident else {}),
            **({"private": physical} if physical is not None else {}),
        }
    if sys.platform == "win32":
        return windows_memory_mib(pid)
    return linux_memory_mib(pid)


MEMORY_METRIC = {
    "macos": "physical footprint (vmmap)",
    "windows": "private commit (PrivateUsage)",
    "wayland": "private resident memory, USS (smaps_rollup)",
    "x11": "private resident memory, USS (smaps_rollup)",
}


def evaluate_budgets(startup: dict, memory: dict, binary: dict, platform_name: str = "macos") -> list[dict]:
    """Each budget, with `gated` false where the macOS budgets only inform (see `BUDGET_PLATFORMS`)."""
    values = {
        "first_frame_p50_ms": startup["main_to_first_frame_ms"]["p50"],
        "first_frame_p95_ms": startup["main_to_first_frame_ms"]["p95"],
        "idle_physical_footprint_p50_mib": (memory.get("physical_footprint_mib") or {}).get("p50"),
        "stripped_binary_bytes": binary.get("stripped_bytes"),
        "stripped_worker_bytes": binary.get("decode_worker", {}).get("stripped_bytes"),
    }
    gated = platform_name in BUDGET_PLATFORMS
    return [
        check(name, values[name] is not None and values[name] <= budget, values[name], f"<= {budget}")
        | {"gated": gated}
        for name, budget in BUDGETS.items()
    ]


def evaluate_samples(startup: dict, memory: dict) -> list[dict]:
    """Gated everywhere: every launch reached its first frame and every idle sample was read."""
    first_frames = startup["main_to_first_frame_ms"]["count"]
    footprints = (memory.get("physical_footprint_mib") or {}).get("count", 0)
    return [
        check("launches that reached a first frame", first_frames == startup["runs"], first_frames, f"{startup['runs']}"),
        check("idle memory samples", footprints == memory["runs"], footprints, f"{memory['runs']}"),
    ]


def measure_startup(runs: int, data: Path) -> dict:
    in_process, wall = [], []
    started = time.perf_counter()
    for _ in range(runs):
        wait_for_idle()
        before = time.perf_counter()
        result = run_app(
            [str(BINARY), "--measure-startup", "--theme", "light"],
            env=isolated_environment(data),
            cwd=ROOT,
            capture_output=True,
            text=True,
            timeout=60,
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
    rss, footprint, pss = [], [], []
    started = time.perf_counter()
    for _ in range(runs):
        process, launched = launch_app(
            [str(BINARY), "--theme", "light"],
            env=isolated_environment(data),
            cwd=ROOT,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        watch_app(process, launched, settle_s)
        sample = memory_sample(process.pid)
        if "rss" in sample:
            rss.append(sample["rss"])
        if "private" in sample:
            footprint.append(sample["private"])
        if "pss" in sample:
            pss.append(sample["pss"])
        process.terminate()
        process.wait(timeout=10)
        time.sleep(0.5)
    duration = time.perf_counter() - started
    return {
        "note": f"main window 1200x780 over the HDR pattern, no catalogue, idle {settle_s} s after launch, one process",
        "runs": runs,
        "metric": MEMORY_METRIC.get(host_platform(), "private memory"),
        "rss_mib": summary(rss, "MiB", duration),
        "physical_footprint_mib": summary(footprint, "MiB", duration) if footprint else None,
        **({"pss_mib": summary(pss, "MiB", duration)} if pss else {}),
    }


def measure_binary(binary: Path) -> dict:
    if sys.platform == "win32":
        # MSVC links the symbols into a separate .pdb: the .exe as built is what packaging ships.
        size = binary.stat().st_size
        return {"release_bytes": size, "stripped_bytes": size, "note": "MSVC release .exe, symbols in the .pdb"}
    with tempfile.TemporaryDirectory() as scratch:
        stripped = Path(scratch) / "stripped"
        subprocess.run(["strip", "-o", str(stripped), str(binary)], check=True, capture_output=True)
        stripped_bytes = stripped.stat().st_size
    return {
        "release_bytes": binary.stat().st_size,
        "stripped_bytes": stripped_bytes,
        "note": "release profile as built, then a stripped copy (what packaging ships); budget on the stripped copy",
    }


def run_measure() -> int:
    require_binary(BINARY, WORKER)
    platform_name = host_platform()
    started = time.perf_counter()
    with tempfile.TemporaryDirectory() as data:
        startup = measure_startup(STARTUP_RUNS, Path(data))
        memory = measure_idle_memory(MEMORY_RUNS, 6.0, Path(data))
    binary = measure_binary(BINARY) | {"decode_worker": measure_binary(WORKER)}
    budgets = evaluate_budgets(startup, memory, binary, platform_name)
    samples = evaluate_samples(startup, memory)
    passed = report_checks("measure", samples + [item for item in budgets if item["gated"]])
    for item in budgets:
        if not item["gated"]:
            print(f"{'within' if item['ok'] else 'OVER'} provisional macOS budget (published, not gated on "
                  f"{platform_name}): {item['check']} = {item['value']} ({item['expected']})")
    write_json(
        OUT / f"startup-memory-size-{platform_name}.json",
        {
            "schema": "infinite-viewer/v2/local-gates/startup-memory-size@1",
            "platform": platform_name,
            **provenance(),
            "machine": machine(),
            "duration_s": round(time.perf_counter() - started, 2),
            "pin": {"gpui-kit": "=0.12.0", "gpui-fast": "=0.1.20", "wgpu": "=30.0.1"},
            "cargo_profile": PROFILE,
            "binary": binary,
            "startup": startup,
            "idle_memory": memory,
            "samples": samples,
            "budgets": budgets,
            "passed": passed,
        },
    )
    return 0 if passed else 1


def open_image() -> Path:
    """The 24 MP JPEG to open, generated once under `target/`."""
    width, height = OPEN_IMAGE_SIZE
    directory = ROOT / "target" / "v2-decode-bench" / f"{width}x{height}"
    index = directory / "sources.json"
    if not index.exists():
        require_binary(CONFORMANCE)
        subprocess.run(
            [str(CONFORMANCE), "bench-sources", str(directory), "--width", str(width), "--height", str(height)],
            cwd=ROOT,
            check=True,
        )
    for entry in json.loads(index.read_text(encoding="utf-8")):
        if entry["id"] == OPEN_IMAGE_ID:
            return directory / entry["file"]
    raise SystemExit(f"the bench sources hold no {OPEN_IMAGE_ID}")


def measure_openings(image: Path, runs: int, preview_cache: bool) -> tuple[list[float], str | None, float]:
    """Opens `image` `runs` times in one launch of the app. Answers the times from each opening to its first pixels
    on the GPU, what the app said went wrong, and the launch's duration."""
    arguments = [str(BINARY), "--theme", "light", "--measure-open", str(image), "--runs", str(runs)]
    if not preview_cache:
        arguments.append("--no-preview-cache")
    wait_for_idle()
    started = time.perf_counter()
    with tempfile.TemporaryDirectory() as data:
        result = run_app(
            arguments, env=isolated_environment(Path(data)), cwd=ROOT, capture_output=True, text=True, timeout=600,
        )
    duration = time.perf_counter() - started
    for line in reversed(result.stdout.splitlines()):
        if line.startswith("{") and "open_to_first_pixels_ms" in line:
            report = json.loads(line)
            return [float(value) for value in report["open_to_first_pixels_ms"]], report.get("error"), duration
    return [], f"the app exited with {result.returncode} and printed no measure", duration


def run_measure_open() -> int:
    """Published, not gated: no budget exists yet for the opening time."""
    require_binary(BINARY, WORKER)
    platform_name = host_platform()
    image = open_image()
    # Without the preview cache every opening waits for the decode. With it, the first opening writes the preview
    # and each later one shows it first: that first opening is left out.
    decoded, decode_error, decode_s = measure_openings(image, OPEN_RUNS, preview_cache=False)
    cached, cache_error, cache_s = measure_openings(image, OPEN_RUNS + 1, preview_cache=True)
    errors = [error for error in (decode_error, cache_error) if error]
    width, height = OPEN_IMAGE_SIZE
    report = {
        "schema": "infinite-viewer/v2/local-gates/open-time@1",
        "platform": platform_name,
        **provenance(),
        "machine": machine(),
        "load": machine_load(),
        "cargo_profile": PROFILE,
        "image": {"id": OPEN_IMAGE_ID, "width": width, "height": height, "megapixels": width * height / 1e6,
                  "bytes": image.stat().st_size, "generated": True},
        "note": "milliseconds from the open command to the first pixels on the GPU, measured inside the app; the "
                "present that follows and the display are not in it",
        "decode_every_time_ms": summary(decoded, "ms", decode_s),
        "cached_preview_first_ms": summary(cached[1:], "ms", cache_s),
        "errors": errors,
    }
    write_json(OUT / f"open-time-{platform_name}.json", report)
    for name in ("decode_every_time_ms", "cached_preview_first_ms"):
        measured = report[name]
        print(f"{name}: p50 {measured['p50']}, p95 {measured['p95']}, p99 {measured['p99']}, max {measured['max']} "
              f"({measured['count']} openings)")
    for error in errors:
        print(f"FAIL measure-open: {error}")
    return 1 if errors or len(decoded) < OPEN_RUNS or len(cached) < OPEN_RUNS + 1 else 0


def browse_folder() -> Path:
    """A folder of `BROWSE_PHOTOS` copies of the 24 MP JPEG, generated once under `target/`."""
    image = open_image()
    directory = image.parent.parent / f"browse-{OPEN_IMAGE_SIZE[0]}x{OPEN_IMAGE_SIZE[1]}"
    directory.mkdir(parents=True, exist_ok=True)
    for index in range(1, BROWSE_PHOTOS + 1):
        copy = directory / f"photo-{index:02}{image.suffix}"
        if not copy.exists():
            shutil.copyfile(image, copy)
    return directory


def measure_browsing(folder: Path, prefetch: bool) -> dict:
    """Walks `folder` in one launch of the app, without the preview cache so that every photo is decoded in full.
    Answers the times from each move to its first pixels on the GPU, the decodes asked of the worker, the app's
    peak memory where the platform's `time` gives it, and what went wrong."""
    arguments = [str(BINARY), "--theme", "light", "--measure-browse", str(folder), "--runs", str(BROWSE_MOVES),
                 "--no-preview-cache"]
    if not prefetch:
        arguments.append("--no-prefetch")
    timed = sys.platform == "darwin"
    wait_for_idle()
    started = time.perf_counter()
    with tempfile.TemporaryDirectory() as data:
        result = run_app(
            (["/usr/bin/time", "-l"] if timed else []) + arguments, env=isolated_environment(Path(data)), cwd=ROOT,
            capture_output=True, text=True, timeout=600, group=timed,
        )
    duration = time.perf_counter() - started
    peak = re.search(r"(\d+)\s+peak memory footprint", result.stderr) if timed else None
    measured = {"moves_ms": [], "opening_ms": None, "decodes": None,
                "error": f"the app exited with {result.returncode} and printed no measure"}
    for line in reversed(result.stdout.splitlines()):
        if line.startswith("{") and "move_to_first_pixels_ms" in line:
            report = json.loads(line)
            measured = {"moves_ms": [float(value) for value in report["move_to_first_pixels_ms"]],
                        "opening_ms": report.get("opening_ms"), "decodes": report.get("decodes"),
                        "error": report.get("error")}
            break
    return measured | {"duration_s": duration,
                       "app_peak_footprint_mib": round(int(peak.group(1)) / 2**20, 1) if peak else None}


def measure_shown_photo_memory(image: Path, runs: int, settle_s: float) -> dict:
    """The app's memory with `image` shown and nothing decoded ahead, `settle_s` after launch (decision D20: the
    idle budget is the empty window's; this is the first figure with a photo)."""
    footprint = []
    started = time.perf_counter()
    for _ in range(runs):
        with tempfile.TemporaryDirectory() as data:
            process, launched = launch_app(
                [str(BINARY), "--theme", "light", "--no-prefetch", "--no-preview-cache", str(image)],
                env=isolated_environment(Path(data)), cwd=ROOT, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            )
            watch_app(process, launched, settle_s)
            sample = memory_sample(process.pid)
            if "private" in sample:
                footprint.append(sample["private"])
            process.terminate()
            process.wait(timeout=10)
        time.sleep(0.5)
    return {
        "note": f"one photo shown in the main window, nothing decoded ahead, {settle_s} s after launch; the decode "
                "worker is another process",
        "runs": runs,
        "metric": MEMORY_METRIC.get(host_platform(), "private memory"),
        "app_memory_mib": summary(footprint, "MiB", time.perf_counter() - started),
    }


def run_measure_browse() -> int:
    """Published, not gated: no budget exists for the time to the next photo, nor for memory with photos shown."""
    require_binary(BINARY, WORKER)
    platform_name = host_platform()
    folder = browse_folder()
    launches = {True: [], False: []}
    for round_index in range(BROWSE_ROUNDS):
        for prefetch in ((True, False) if round_index % 2 == 0 else (False, True)):
            launches[prefetch].append(measure_browsing(folder, prefetch))
    errors = [launch["error"] for variant in launches.values() for launch in variant if launch["error"]]
    width, height = OPEN_IMAGE_SIZE

    def published(variant: list[dict]) -> dict:
        moves = [value for launch in variant for value in launch["moves_ms"]]
        peaks = [launch["app_peak_footprint_mib"] for launch in variant if launch["app_peak_footprint_mib"]]
        return {"move_to_first_pixels_ms": summary(moves, "ms", sum(launch["duration_s"] for launch in variant)),
                "opening_ms": [round(launch["opening_ms"], 2) for launch in variant if launch["opening_ms"]],
                "decodes_asked_of_the_worker": [launch["decodes"] for launch in variant],
                "app_peak_footprint_mib": max(peaks) if peaks else None}

    report = {
        "schema": "infinite-viewer/v2/local-gates/browse-time@1",
        "platform": platform_name,
        **provenance(),
        "machine": machine(),
        "load": machine_load(),
        "cargo_profile": PROFILE,
        "folder": {"photos": BROWSE_PHOTOS, "moves": BROWSE_MOVES, "launches": BROWSE_ROUNDS,
                   "image": OPEN_IMAGE_ID, "width": width,
                   "height": height, "megapixels": width * height / 1e6, "generated": True},
        "note": "milliseconds from the move to the next photo to its first pixels on the GPU, measured inside the "
                "app, without the preview cache; each move waits for the photo before it and for the decode ahead, "
                "then 300 ms. The two variants take turns to go first. The peak footprint is the app's alone: the "
                "decode worker is another process.",
        "decoding_ahead": published(launches[True]),
        "decoding_on_each_move": published(launches[False]),
        "one_photo_shown": measure_shown_photo_memory(open_image(), 3, 6.0),
        "errors": errors,
    }
    write_json(OUT / f"browse-time-{platform_name}.json", report)
    for name in ("decoding_ahead", "decoding_on_each_move"):
        measured = report[name]["move_to_first_pixels_ms"]
        print(f"{name}: p50 {measured['p50']}, p95 {measured['p95']}, max {measured['max']} ms "
              f"({measured['count']} moves), openings {report[name]['opening_ms']} ms, "
              f"decodes {report[name]['decodes_asked_of_the_worker']}, "
              f"app peak {report[name]['app_peak_footprint_mib']} MiB")
    shown = report["one_photo_shown"]["app_memory_mib"]
    print(f"one photo shown: app memory p50 {shown['p50']}, max {shown['max']} MiB ({shown['count']} launches)")
    for error in errors:
        print(f"FAIL measure-browse: {error}")
    complete = all(len(launch["moves_ms"]) == BROWSE_MOVES for variant in launches.values() for launch in variant)
    return 0 if complete and not errors else 1


def main(arguments: list[str]) -> int:
    modes = ("autotest", "autotest-image", "ax-snapshot", "ax-focus", "measure", "measure-open", "measure-browse",
             "corpus")
    if not arguments or arguments[0] not in modes:
        print(__doc__)
        return 2
    if arguments[0] in ("ax-snapshot", "ax-focus") and sys.platform != "darwin":
        print("the NSAccessibility snapshot is macOS only; Narrator (Windows) and Orca (Linux) passes are manual (A1-A11)")
        return 2
    if arguments[0] == "autotest":
        return run_autotest()
    if arguments[0] == "autotest-image":
        return run_autotest(with_image=True)
    if arguments[0] == "ax-snapshot":
        return run_ax_snapshot("--update" in arguments)
    if arguments[0] == "ax-focus":
        return run_ax_focus("--update" in arguments)
    if arguments[0] == "measure-open":
        return run_measure_open()
    if arguments[0] == "measure-browse":
        return run_measure_browse()
    if arguments[0] == "corpus":
        return run_corpus()
    return run_measure()


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
