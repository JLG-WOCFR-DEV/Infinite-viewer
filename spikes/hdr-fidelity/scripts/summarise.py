"""Prints the tables used in REPORT.md from the evidence JSON (stdlib only).

Usage: python3 -I scripts/summarise.py <evidence-dir>
"""

import json
import sys
from pathlib import Path

evidence = Path(sys.argv[1] if len(sys.argv) > 1 else "evidence")
fidelity = json.loads((evidence / "fidelity.json").read_text())

print("## Accuracy cases (in-gamut patches)")
print("| file | output | target | in-gamut | max ΔE00 | mean ΔE00 | decode ΔE00 |")
print("|---|---|---|---|---|---|---|")
for c in fidelity["cases"]:
    print(
        f"| {c['file']} | {c['transformName']} | {c['target']} | {c['inGamutPatches']}/{len(c['patches'])} "
        f"| {c['maxDeltaE2000']:.3f} | {c['meanDeltaE2000']:.3f} | {c['maxDecodeDeltaE2000']:.4f} |"
    )

print("\n## PQ / HLG achromatic ramp, 1-1000 cd/m², max relative luminance error")
print("| file | output | target | max error | worst patch |")
print("|---|---|---|---|---|")
for c in fidelity["cases"] + fidelity.get("apple", {}).get("cases", []):
    if not c["fixture"].startswith("pq-ramp"):
        continue
    ramp = [p for p in c["patches"] if p["name"].endswith("nits")]
    worst = max(ramp, key=lambda p: p["relativeLuminanceError"])
    print(
        f"| {c['file']} | {c['transformName']} | {c['target']} | {worst['relativeLuminanceError'] * 100:.3f} % "
        f"| {worst['name']} |"
    )

print("\n## Banding")
print("| ramp | storage | output | levels | max band step / 12-bit-PQ JND | max step ΔE00 | max error ΔE00 |")
print("|---|---|---|---|---|---|---|")
for b in fidelity["banding"]:
    print(
        f"| {b['ramp']} | {b['storage']} | {b['output']} | {b['distinctLevels']} | {b['maxStepOverPq12Jnd']:.2f} "
        f"| {b['maxStepDeltaE2000']:.3f} | {b['maxErrorVsIdealDeltaE2000']:.3f} |"
    )

print("\n## Gain maps")
print("| file | writer → reader | display headroom (log2) | weight | max ΔE00 | max lum. error |")
print("|---|---|---|---|---|---|")
for g in fidelity["gainMaps"] + fidelity.get("apple", {}).get("gainMaps", []):
    h = g["displayHeadroomLog2"]
    print(
        f"| {g['file']} | {g['writer']} | {'n/a' if h is None else h} | {g['weight']:.2f} "
        f"| {g['maxDeltaE2000']:.3f} | {g['maxRelativeLuminanceError'] * 100:.2f} % |"
    )

costs_path = evidence / "costs.json"
if costs_path.exists():
    costs = json.loads(costs_path.read_text())
    print(f"\n## Costs ({costs['machine']}, {costs['gitSha'][:10]}, contended={costs['contended']}, load {costs['loadAverageStart']} → {costs['loadAverageEnd']})")
    print("| scenario | n | p50 ms | p95 ms | p99 ms | max ms | peak heap MiB | details |")
    print("|---|---|---|---|---|---|---|---|")
    for s in costs["scenarios"]:
        d = s["details"]
        detail = ""
        if isinstance(d, dict):
            keep = {k: v for k, v in d.items() if k != "quality" and v is not None}
            detail = ", ".join(f"{k}={v:.2f}" if isinstance(v, float) else f"{k}={v}" for k, v in keep.items())
            if "quality" in d and isinstance(d["quality"], dict):
                q = d["quality"]
                detail += f", ΔE00 p50/p95/p99 {q['deltaE2000P50']:.2f}/{q['deltaE2000P95']:.2f}/{q['deltaE2000P99']:.2f}"
        print(
            f"| {s['name']} | {s['sampleCount']} | {s['p50Us'] / 1e3:.1f} | {s['p95Us'] / 1e3:.1f} | {s['p99Us'] / 1e3:.1f} "
            f"| {s['maxUs'] / 1e3:.1f} | {s['peakHeapBytes'] / 1048576:.1f} | {detail} |"
        )
    for n in costs["notes"]:
        print(f"- {n}")
