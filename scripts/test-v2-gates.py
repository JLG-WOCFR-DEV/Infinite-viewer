#!/usr/bin/env python3
"""Self-test of scripts/v2-gates.py: each gate passes a good report and fails each kind of bad one."""

import copy
import importlib.util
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
        "sidebar_sweep": {"geometry_change_frames": 110, "geometry_change_with_host_transaction": 0},
        "animate_async": {"presented": 177},
    },
}


def failed(report):
    checks, _ = gates.evaluate_autotest(report)
    return sorted(item["check"] for item in checks if not item["ok"])


def broken(path, value):
    report = copy.deepcopy(GOOD)
    target = report
    for key in path[:-1]:
        target = target[key]
    target[path[-1]] = value
    return report


assert failed(GOOD) == [], failed(GOOD)
_, published = gates.evaluate_autotest(GOOD)
assert published["layout_only_atomic"] == "0/110", "layout-only atomicity is published, not gated"
assert failed(broken(["window", "visible"], False)) == ["window visible and key"], "a locked session must fail"
assert failed(broken(["phases", "resize_sweep", "geometry_change_with_host_transaction"], 230)) == [
    "resize frames in the host transaction"
], "230/236 is below 99 %"
assert failed(broken(["phases", "resize_sweep", "geometry_change_frames"], 0)) == [
    "resize frames",
    "resize frames in the host transaction",
], "a sweep without frames must fail, not divide by zero"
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

def series(values):
    return gates.summary(values, "ms", 1.0)

startup = {"main_to_first_frame_ms": series([170.0] * 19 + [590.0])}
memory = {"physical_footprint_mib": series([41.6] * 5)}
assert all(item["ok"] for item in gates.evaluate_budgets(startup, memory, {"stripped_bytes": 19_261_536}))
slow = {"main_to_first_frame_ms": series([300.0] * 20)}
assert [item["check"] for item in gates.evaluate_budgets(slow, memory, {"stripped_bytes": 1}) if not item["ok"]] == [
    "first_frame_p50_ms"
]
assert not gates.evaluate_budgets(startup, {"physical_footprint_mib": None}, {"stripped_bytes": 1})[2]["ok"], (
    "a missing footprint fails the budget"
)
assert gates.evaluate_budgets(startup, memory, {"stripped_bytes": 25_000_001})[3]["ok"] is False
assert gates.percentile([1.0, 2.0, 3.0, 4.0], 50) == 2.5
assert set(gates.machine_load()) == {"loadavg_1m", "cores", "busy"}
assert gates.summary([], "ms", 0.0)["p50"] is None

print("v2 gates self-test: autotest checks, AX snapshot lines and diff, budgets and percentiles passed")
