"""Collect only numeric measurements and public AX names from the N2 macOS probe."""
import hashlib
import json
import math
import os
import platform
import re
import selectors
import subprocess
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def command(*args):
    return subprocess.check_output(args, text=True, cwd=ROOT).strip()


def summary(values):
    ordered = sorted(values)
    return dict(sample_count=len(ordered), maximum=max(ordered), **{
        f"p{q}": ordered[math.ceil(len(ordered) * q / 100) - 1] for q in (50, 95, 99)})


def roles(node):
    names = {node.get("label"), node.get("title"), node.get("value")}
    names = names.intersection({"Bibliothèque", "Recherche", "Réglages"})
    return [(node.get("role"), sorted(names))] + [
        pair for child in node.get("children", []) for pair in roles(child)]


def measure(binary):
    load_before = os.getloadavg()
    start = time.perf_counter()
    with subprocess.Popen([binary], stdout=subprocess.PIPE, text=True) as proc:
        try:
            with selectors.DefaultSelector() as ready:
                ready.register(proc.stdout, selectors.EVENT_READ)
                if not ready.select(60) or proc.stdout.readline().strip() != "N2_READY":
                    raise RuntimeError("The first viewport presentation was not observed")
            first = (time.perf_counter() - start) * 1000
            time.sleep(0.5)
            vm = command("/usr/bin/vmmap", "--summary", str(proc.pid))
            match = re.search(r"Physical footprint:\s+([0-9.]+)([KMG])", vm)
            if not match:
                raise RuntimeError("No idle physical footprint")
            footprint = float(match[1]) * {"K": 1/1024, "M": 1, "G": 1024}[match[2]]
            output, _ = proc.communicate(timeout=90)
            if proc.returncode:
                raise RuntimeError(f"Native probe exited with status {proc.returncode}")
            data = json.loads(output)
        finally:
            if proc.poll() is None:
                proc.kill()
    def topology(node):
        return [roles(node)[0][0], [topology(child) for child in node.get("children", [])]]

    root = data.pop("tree")
    data["ax_role_tree"] = topology(root)
    tree = roles(root)
    data["ax_nodes"] = len(tree)
    data["controls"] = [item for item in tree if item[1]]
    data["focus"] = [roles(focus["element"])[0] if focus.get("element") else None
                     for focus in data["focus"]]
    data["load_average_before"] = load_before
    data["load_average_after"] = os.getloadavg()
    data["launch_to_present_ms"] = first
    data["idle_footprint_mib"] = footprint
    return data


def main():
    target = Path(os.environ.get("CARGO_TARGET_DIR", HERE / "target"))
    binary = target / "release/n2-native-shell"
    start = time.monotonic()
    runs = [measure(binary) for _ in range(5)]
    report = dict(profile="release", git_sha=command("git", "rev-parse", "HEAD"),
                  fixture_sha256={n: hashlib.sha256((HERE / n).read_bytes()).hexdigest()
                                  for n in ("src/main.rs", "Cargo.lock", "Cargo.toml", "measure.py")},
                  measurement_date=time.strftime("%Y-%m-%d"), rust_toolchain=command("rustc", "+1.99.0", "--version"), nsh_version="0.4.0", upstream_commit="e626a8dd8f8d8b277b9507cfd5ac74d0e67020f3",
                  machine=dict(model=command("sysctl", "-n", "hw.model"), arch=platform.machine(),
                               macos=platform.mac_ver()[0]), duration_s=time.monotonic()-start,
                  summary={k:summary([run[k] for run in runs])
                           for k in ("launch_to_present_ms", "idle_footprint_mib", "binary_bytes")},
                  runs=runs)
    directory = ROOT / "artifacts/v2/n2-2026-11-18"
    directory.mkdir(parents=True, exist_ok=True)
    (directory / "report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps(report["summary"]))


if __name__ == "__main__":
    main()
