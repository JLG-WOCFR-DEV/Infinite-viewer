#!/usr/bin/env python3
"""Self-test of scripts/v2-gates.py: each gate passes a good report and fails each kind of bad one."""

import copy
import importlib.util
import os
import subprocess
import sys
import time
from pathlib import Path

spec = importlib.util.spec_from_file_location("v2_gates", Path(__file__).with_name("v2-gates.py"))
gates = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gates)

GOOD = {
    "error": None,
    "surface": {"format": "Rgba16Float"},
    "window": {"visible": True, "key": True},
    "input": {"layer_events_received": 0},
    "hit_test": {"gpui": 400, "layer": 0, "other": 0},
    "readback": {"surface": {"ramp_max_value": 3.98, "banding_unique_f16": 954, "banding_unique_8bit": 80}},
    "phases": {
        "resize_sweep": {
            "geometry_change_frames": 236,
            "geometry_change_with_host_transaction": 234,
            "size_mismatch_frames": 0,
        },
        "sidebar_sweep": {
            "geometry_change_frames": 110,
            "geometry_change_with_host_transaction": 110,
            "geometry_change_with_requested_transaction": 110,
        },
        "animate_async": {"presented": 177},
    },
}


def failed(report):
    checks, _ = gates.evaluate_autotest(report)
    return sorted(item["check"] for item in checks if not item["ok"])


def failed_on(report, platform_name):
    checks, _ = gates.evaluate_autotest(report, platform_name)
    return sorted(item["check"] for item in checks if not item["ok"])


def broken(path, value):
    report = copy.deepcopy(GOOD)
    target = report
    for key in path[:-1]:
        target = target[key]
    target[path[-1]] = value
    return report


assert failed(GOOD) == [], failed(GOOD)

# Lot A4: an `autotest-image` run also gates the image on the layer and the camera's presents.
IMAGE = {
    "requested": True,
    "shown": True,
    "calibration_drawn": False,
    "zoom_percent": 100.0,
    "layouts": [["grid", 2], ["canvas", 2], ["compare", 2], ["focus", 1]],
    "command_to_present_ms": {"samples": 120, "p50": 1.2, "p95": 2.5, "p99": 4.0, "max": 6.1, "unit": "ms"},
}


def image_failures(**changes):
    checks, _ = gates.evaluate_image({"image": IMAGE | changes})
    return [item["check"] for item in checks if not item["ok"]]


assert image_failures() == []
png = gates.gradient_png(5, 3)
assert png.startswith(b"\x89PNG\r\n\x1a\n") and png[12:16] == b"IHDR" and png.endswith(b"IEND\xaeB`\x82")
assert png[16:24] == (5).to_bytes(4, "big") + (3).to_bytes(4, "big"), "the header carries the size"
assert gates.evaluate_image({"image": IMAGE})[1]["command_to_present_ms"]["p95"] == 2.5
assert image_failures(layouts=[["grid", 1]]) == ["native gallery modes"]
assert image_failures(shown=False) == ["image shown in the layer"]
assert image_failures(calibration_drawn=True) == ["image shown in the layer"], "the pattern must not hide the image"
assert image_failures(requested=False) == ["image shown in the layer"]
assert image_failures(command_to_present_ms={"samples": 99}) == ["view commands presented"]
assert [item["check"] for item in gates.evaluate_image(GOOD)[0] if not item["ok"]] == [
    "image shown in the layer",
    "native gallery modes",
    "view commands presented",
], "a report without an image fails closed"
_, published = gates.evaluate_autotest(GOOD)
assert published["layout_only_atomic"] == "110/110"
assert published["requested_transactions"]["layout_only"] == 110
assert failed(broken(["phases", "sidebar_sweep", "geometry_change_with_host_transaction"], 0)) == [
    "layout-only frames in the host transaction"
], "without D5 a layout change seams on macOS"
assert failed_on(broken(["phases", "sidebar_sweep", "geometry_change_with_host_transaction"], 0), "windows") == []
assert failed(broken(["window", "visible"], False)) == ["window visible and key"], "a locked session must fail"
assert failed(broken(["phases", "resize_sweep", "geometry_change_with_host_transaction"], 230)) == [
    "resize frames in the host transaction"
], "230/236 is below 99 %"
assert failed(broken(["phases", "resize_sweep", "geometry_change_frames"], 0)) == [
    "resize frames",
    "resize frames in the host transaction",
    "resize frames presented",
], "a sweep without frames must fail, not divide by zero"
# P1.9: an occluded window presents nothing; the old summary still counted those frames as atomic.
hidden = broken(["phases", "resize_sweep", "geometry_change_not_presented"], 236)
hidden["phases"]["resize_sweep"]["geometry_change_with_host_transaction"] = 0
hidden["visibility_by_phase"] = [{"phase": "readback", "visible": True}, {"phase": "resize_sweep", "visible": False}]
assert failed(hidden) == ["resize frames in the host transaction", "resize frames presented"], failed(hidden)
assert gates.evaluate_autotest(hidden)[1]["hidden_phases"] == ["resize_sweep"]
hidden["window_changes"] = [
    {"ms": 0, "phase": "interactive", "window": {"app_active": True, "miniaturized": False}},
    {"ms": 1449, "phase": "animate_async", "window": {"app_active": False, "miniaturized": False}},
    {"ms": 5318, "phase": "sidebar_sweep", "window": {"app_active": False, "miniaturized": True}},
]
assert gates.window_events(hidden) == [
    "the app lost the foreground at 1449 ms (animate_async)",
    "the window was minimised at 5318 ms (sidebar_sweep)",
], gates.window_events(hidden)
assert gates.window_events(GOOD) == []
assert failed_on(hidden, "windows") == ["resize frames presented"], failed_on(hidden, "windows")
assert failed(broken(["phases", "resize_sweep", "geometry_change_not_presented"], 2)) == [], "2/236 unpresented is within 99 %"
assert failed(broken(["input", "layer_events_received"], 1)) == ["events received by the layer"]
assert failed(broken(["hit_test", "layer"], 3)) == ["hit test of the viewport grid"]
assert failed(broken(["readback", "surface", "banding_unique_f16"], 80)) == ["readback deeper than 8 bits"]
assert failed(broken(["error"], "native layer: x")) == ["native layer"]
assert "hit test of the viewport grid" in failed({key: value for key, value in GOOD.items() if key != "hit_test"})
assert "window visible and key" in failed({}), "an empty report fails closed"

tree = {
    "role": "AXWindow",
    "title": "Infinite Viewer Preview",
    "child_count": 3,
    "children": [
        {"role": "AXButton", "label": "Barre latérale", "value": "1", "child_count": 0, "children": []},
        {"role": "AXGroup", "subrole": "AXApplicationStatus", "focused": True, "child_count": 0, "children": []},
    ],
}
lines = gates.ax_lines(tree)
assert lines == [
    'Window title="Infinite Viewer Preview" +1 more',
    '  Button label="Barre latérale" value="1"',
    "  Group/ApplicationStatus FOCUSED",
], lines
text = "\n".join(lines) + "\n"
status = {
    "role": "AXStaticText",
    "value": "Rgba16Float · ExtendedSrgbLinear · headroom 1.00 (potential 16.00) · frames 4 · sync 1738 µs",
}
assert gates.ax_lines(status) == ['StaticText value="<surface diagnostics>"'], "volatile status text is masked"
assert gates.ax_lines({"role": "AXStaticText", "value": "paliers 0,5 1"}) == ['StaticText value="paliers 0,5 1"']
assert gates.ax_diff(text, text) == []
assert any(line.startswith("+") and "Thème" in line for line in gates.ax_diff(text, text + "Button label=\"Thème\"\n"))

def focus_step(step, role, name, responder="GPUIView", view=None):
    element = {"role": role, "label": name} if role else None
    return {"step": step, "focus": {"element": element, "first_responder": responder,
                                     "content_view_focus": view if view is not None else element, "ancestors": []}}


walk = {"steps": [
    focus_step("start", "AXImage", "Viewport"),
    focus_step("find", "AXTextField", "Filtrer les sources"),
    focus_step("tab 1", "AXCheckBox", "Animation"),
    focus_step("shift-tab 1", "AXTextField", "Filtrer les sources"),
]}
assert all(item["ok"] for item in gates.evaluate_focus_walk(walk)), gates.evaluate_focus_walk(walk)
assert gates.focus_lines(walk) == [
    'start: Image "Viewport"',
    'find: TextField "Filtrer les sources"',
    'tab 1: CheckBox "Animation"',
    'shift-tab 1: TextField "Filtrer les sources"',
]


def focus_failures(steps):
    return [item["check"] for item in gates.evaluate_focus_walk({"steps": steps}) if not item["ok"]]


# Gap 3: the inner editor had no node, so the window was announced.
assert focus_failures(walk["steps"][:1] + [focus_step("find", "AXWindow", "Infinite Viewer Preview")] + walk["steps"][2:]) == [
    "the focused element is a named control, never the window",
    "⌘F focuses the search field",
]
# Without the forwarder the application answers with the window while the content view knows the control.
window = {"role": "AXWindow", "label": "Infinite Viewer Preview"}
unforwarded = [focus_step(s["step"], "AXWindow", "Infinite Viewer Preview", view=s["focus"]["element"]) for s in walk["steps"]]
assert "the application reports the content view's focus" in focus_failures(unforwarded)
assert focus_failures([focus_step(s["step"], None, None, responder=None) for s in walk["steps"]])[:2] == [
    "a window was key at every step",
    "the focused element is a named control, never the window",
], "another app in front: no key window"
assert focus_failures([]) == [
    "steps recorded",
    "a window was key at every step",
    "the focused element is a named control, never the window",
    "the application reports the content view's focus",
    "⌘F focuses the search field",
], "an empty walk fails closed"


def series(values):
    return gates.summary(values, "ms", 1.0)

startup = {"main_to_first_frame_ms": series([170.0] * 19 + [590.0])}
memory = {"physical_footprint_mib": series([41.6] * 5)}
def weighing(app, worker=8_379_032):
    return {"stripped_bytes": app, "decode_worker": {"stripped_bytes": worker}}


assert all(item["ok"] for item in gates.evaluate_budgets(startup, memory, weighing(19_261_536)))
slow = {"main_to_first_frame_ms": series([300.0] * 20)}
assert [item["check"] for item in gates.evaluate_budgets(slow, memory, weighing(1)) if not item["ok"]] == [
    "first_frame_p50_ms"
]
assert not gates.evaluate_budgets(startup, {"physical_footprint_mib": None}, weighing(1))[2]["ok"], (
    "a missing footprint fails the budget"
)
assert gates.evaluate_budgets(startup, memory, weighing(25_000_001))[3]["ok"] is False
# D14: the app and the decode worker each have their budget, and a worker that was not weighed fails closed.
assert gates.evaluate_budgets(startup, memory, weighing(1, 10_000_000))[4]["ok"] is True
assert gates.evaluate_budgets(startup, memory, weighing(1, 10_000_001))[4]["ok"] is False
assert gates.evaluate_budgets(startup, memory, {"stripped_bytes": 1})[4]["ok"] is False
assert gates.percentile([1.0, 2.0, 3.0, 4.0], 50) == 2.5
assert set(gates.machine_load()) == {"loadavg_1m", "cores", "busy"}
assert gates.summary([], "ms", 0.0)["p50"] is None

# Windows: DirectComposition has no host transaction, and posted messages need a visible window, not a foreground one.
windows = broken(["phases", "resize_sweep", "geometry_change_with_host_transaction"], 0)
windows["window"]["key"] = False
assert failed_on(windows, "windows") == [], failed_on(windows, "windows")
assert failed_on(broken(["window", "visible"], False), "windows") == ["window visible"]
assert failed_on(broken(["hit_test", "other"], 2), "windows") == ["hit test of the viewport grid"]
assert failed_on(broken(["phases", "resize_sweep", "geometry_change_frames"], 0), "windows") == [
    "resize frames",
    "resize frames presented",
]
_, published = gates.evaluate_autotest(windows, "windows")
assert "resize frames in the host transaction" in [item["check"] for item in published["not_gated"]], published

# Wayland: no driver, so no resize, hit test or key; an SDR format leaves the depth check to L6.
wayland = {key: value for key, value in GOOD.items() if key != "hit_test"}
wayland["phases"] = {"animate_async": {"presented": 179}}
wayland["window"] = {"visible": True, "key": False}
assert failed_on(wayland, "wayland") == [], failed_on(wayland, "wayland")
sdr = copy.deepcopy(wayland) | {"surface": {"format": "Bgra8Unorm"}, "readback": {"surface": {"banding_unique_f16": 80, "banding_unique_8bit": 80}}}
assert failed_on(sdr, "wayland") == [], "an SDR Wayland surface is an open HDR gap (L6), not a failure"
assert failed_on(copy.deepcopy(wayland) | {"readback": {"surface": {"banding_unique_f16": 80}}}, "wayland") == [
    "readback deeper than 8 bits"
], "an f16 surface that reads back 8-bit levels fails everywhere"
refused = copy.deepcopy(wayland) | {"error": "native layer: the compositor has no wl_subcompositor", "surface": None}
assert failed_on(refused, "wayland") == ["native layer"], failed_on(refused, "wayland")
assert failed_on(broken(["phases", "animate_async", "presented"], 3) | {"hit_test": None}, "wayland") == [
    "asynchronous presents in 3 s"
]

# X11: the layer must be refused for the right reason, with the window open (L7).
x11 = {
    "error": "no native viewport layer on this platform: X11 session: no below-parent native child exists",
    "surface": None,
    "window": {"visible": True, "key": True},
    "input": {"layer_events_received": 0},
}
assert failed_on(x11, "x11") == [], failed_on(x11, "x11")
assert failed_on(GOOD, "x11") == ["layer refused in an X11 session"], "a layer under X11 means the wrong session"
assert failed_on(x11 | {"error": "native layer: x"}, "x11") == ["layer refused in an X11 session"]
assert failed_on(x11 | {"window": {"visible": False}}, "x11") == ["window visible"]

# Budgets gate macOS only; launches and samples are gated everywhere.
published_budgets = gates.evaluate_budgets(slow, memory, weighing(1), "windows")
assert [item["gated"] for item in published_budgets] == [False] * 5 and published_budgets[0]["ok"] is False
assert all(item["gated"] for item in gates.evaluate_budgets(startup, memory, weighing(1)))
startup_runs = {"runs": 20, **startup}
memory_runs = {"runs": 5, **memory}
assert all(item["ok"] for item in gates.evaluate_samples(startup_runs, memory_runs))
assert [item["check"] for item in gates.evaluate_samples(startup_runs | {"runs": 21}, memory_runs | {"physical_footprint_mib": None}) if not item["ok"]] == [
    "launches that reached a first frame",
    "idle memory samples",
]
rollup = """55d1c0000000-7ffd5a7fe000 ---p 00000000 00:00 0                          [rollup]
Rss:              101376 kB
Pss:               80128 kB
Private_Clean:      2048 kB
Private_Dirty:     59392 kB
"""
assert gates.parse_smaps_rollup(rollup) == {"rss": 99.0, "pss": 78.25, "private": 60.0}, gates.parse_smaps_rollup(rollup)
assert gates.parse_smaps_rollup("") == {}
assert gates.host_platform() in {"macos", "windows", "wayland", "x11"}

# Lot C2: the corpus gate. A whole corpus on macOS must keep the 46 images of phase 2; a partial one is named so,
# and cannot be held to that floor; nothing that fails criterion 3 or differs on the worker's path passes.
CORPUS = {
    "corpus": {"summary": {"images": 68, "missing": 0, "hashMismatches": 0, "v2Decoded": 61}},
    "criterion3": {"counts": {"pass": 46, "fail": 0, "see-tolerance": 3, "not-measurable": 1}},
}
WORKER_PATH = {"same": 61, "refusedByBoth": 11, "different": 0}


def corpus_failures(report=CORPUS, worker_path=WORKER_PATH, platform_name="macos"):
    checks, state = gates.evaluate_corpus(report, worker_path, platform_name)
    return state, [item["check"] for item in checks if not item["ok"]]


def corpus_with(summary=None, counts=None):
    report = copy.deepcopy(CORPUS)
    report["corpus"]["summary"] |= summary or {}
    report["criterion3"]["counts"] |= counts or {}
    return report


assert corpus_failures() == ("present", [])
assert corpus_failures(corpus_with(counts={"pass": 45})) == ("present", ["images that meet criterion 3"])
assert corpus_failures(corpus_with(counts={"pass": 45, "fail": 1})) == (
    "present", ["images that fail criterion 3", "images that meet criterion 3"])
assert corpus_failures(corpus_with(summary={"hashMismatches": 2})) == (
    "present", ["corpus files that are not the manifest's"])
assert corpus_failures(worker_path=WORKER_PATH | {"different": 1}) == (
    "present", ["images the worker's path decodes differently"])
# Counts that could not be read are not a pass.
assert corpus_failures(worker_path=gates.parse_worker_path("no summary")) == (
    "present", ["images the worker's path decodes differently", "images the worker's path decodes the same"])
# A partial corpus is named, and held to what it has: no failure, no difference, something measured.
assert corpus_failures(corpus_with(summary={"missing": 30}, counts={"pass": 20})) == ("partial", [])
assert corpus_failures(corpus_with(summary={"missing": 68}, counts={"pass": 0})) == ("partial", ["images measured"])
# Elsewhere than macOS HEIC is not decoded yet: the floor is not applied, the other checks are.
assert corpus_failures(corpus_with(counts={"pass": 30}), platform_name="windows") == ("present", [])
assert corpus_failures(corpus_with(counts={"pass": 30, "fail": 2}), platform_name="x11")[1] == [
    "images that fail criterion 3"]
# A report without a corpus section, as a run without the corpus writes it, passes nothing.
assert corpus_failures({"corpus": {"status": "skipped"}})[1] != []
assert gates.parse_worker_path("a.heic: the pixels differ\n61 the same, 11 refused by both, 1 different\n") == {
    "same": 61, "refusedByBoth": 11, "different": 1}
assert gates.SKIPPED == 77 and gates.CRITERION3_PASS_MIN == 46
assert len(gates.CORPUS_CHECKS) == 2



# ---- the person at the machine: no gate takes the foreground from someone using it ------------------------------
def raised(action):
    try:
        action()
    except (SystemExit, subprocess.TimeoutExpired) as error:
        return str(error)
    return None


APP = [sys.executable, "-c", "import time; print('ran'); time.sleep(float(__import__('sys').argv[1]))"]
os.environ.pop(gates.TAKE_FOCUS_ENV, None)
gates.IDLE_BEFORE_S, gates.IDLE_WAIT_S, gates.IDLE_POLL_S = 1.0, 0.4, 0.2

# Someone keeps typing: the app is not opened.
gates.user_idle_seconds = lambda: 0.0
launches = []
popen, gates.subprocess.Popen = gates.subprocess.Popen, lambda *a, **k: launches.append(a)
assert raised(lambda: gates.run_app([*APP, "0"], timeout=30)).startswith("NOT RUN") and launches == []
gates.subprocess.Popen = popen

# An idle machine: the app runs to the end and its output comes back.
gates.user_idle_seconds = lambda: 1000.0
done = gates.run_app([*APP, "0.8"], timeout=30, capture_output=True, text=True)
assert done.returncode == 0 and done.stdout.strip() == "ran"
assert raised(lambda: gates.run_app([*APP, "30"], timeout=0.5)) is not None

# An input while it runs: the app is closed at once and the gate does not pass.
started = time.monotonic()
gates.user_idle_seconds = lambda: 1000.0 if time.monotonic() - started < 1.0 else 0.0
assert raised(lambda: gates.run_app([*APP, "30"], timeout=60)).startswith("INTERRUPTED")
assert time.monotonic() - started < 10
started = time.monotonic()
process, launched = gates.launch_app([*APP, "30"], stdout=subprocess.DEVNULL)
assert raised(lambda: gates.watch_app(process, launched, 20)).startswith("INTERRUPTED") and process.poll() is not None

# Asked for explicitly, or where idle time is not read: no wait, no interruption.
gates.user_idle_seconds = lambda: 0.0
os.environ[gates.TAKE_FOCUS_ENV] = "1"
assert gates.run_app([*APP, "0.8"], timeout=30).returncode == 0
del os.environ[gates.TAKE_FOCUS_ENV]
gates.user_idle_seconds = lambda: None
assert gates.run_app([*APP, "0.8"], timeout=30).returncode == 0

print("v2 gates self-test: autotest checks per platform, AX snapshot lines and diff, budgets, samples, percentiles, "
      "the corpus gate and the yield to the person at the machine passed")
