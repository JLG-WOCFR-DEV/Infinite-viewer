#!/usr/bin/env python3
"""Validate Atlas CI YAML and non-negotiable quality evidence contracts."""

from __future__ import annotations

import json
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".github" / "workflows"


def main() -> None:
    parsed: dict[str, object] = {}
    for path in sorted(WORKFLOWS.glob("*.yml")):
        payload = yaml.safe_load(path.read_text(encoding="utf-8"))
        assert isinstance(payload, dict), path
        jobs = payload.get("jobs")
        assert isinstance(jobs, dict) and jobs, f"{path}: jobs missing"
        parsed[path.name] = payload

    quality = (WORKFLOWS / "quality.yml").read_text(encoding="utf-8")
    for token in (
        "cargo fmt --all -- --check",
        "cargo clippy --locked --workspace",
        "cargo nextest run --locked",
        "--all-features",
        "taplo fmt --check",
        "taplo check",
        "cargo llvm-cov",
        "npm run format:check",
        "npm run lint",
        "npm run typecheck",
        "npm run test:e2e:browser",
        "npm ci",
        "actions/setup-python@v6",
        "python -m pip install -r requirements-dev.txt",
        "npm run validate:artifact-safety",
    ):
        assert token in quality, token
    assert "cargo run --locked -p atlas-delivery-lab -- smoke-local" in quality
    assert "cargo run --locked -p atlas-hdr-lab -- inspect-synthetic" in quality
    assert "cargo test --locked -p atlas-desktop --lib --all-features" in quality
    assert "node scripts/cargo-doc.mjs --exclude atlas-desktop" in quality
    assert "node scripts/cargo-doc.mjs --package atlas-desktop" in quality
    assert "cargo generate-lockfile" not in quality
    assert "npm install" not in quality
    assert "continue-on-error: true" not in quality
    assert "actions/upload-artifact@v4" in quality
    assert "path: artifacts/coverage/frontend" in quality

    native = (WORKFLOWS / "native-e2e.yml").read_text(encoding="utf-8")
    assert "macos-15" in native and "windows-2025" in native
    assert "npm run build:e2e:desktop" in native
    assert "VITE_ATLAS_E2E" in native
    assert "npm run test:e2e:desktop" in native
    assert "npm run validate:artifact-safety" in native

    performance = (WORKFLOWS / "performance.yml").read_text(encoding="utf-8")
    assert "--release" in performance
    assert "--gate" in performance
    assert "smoke.json" in performance
    assert "write-benchmark-summary.mjs" in performance
    assert "npm run validate:artifact-safety" in performance
    assert "npm run bench:corpus" in performance
    assert "github-ubuntu-latest-corpus" in performance

    nightly = (WORKFLOWS / "nightly.yml").read_text(encoding="utf-8")
    assert "smoke-core.mjs --strict" in nightly
    assert "--profile ci" in nightly
    assert "npm run validate:artifact-safety" in nightly

    dependabot = yaml.safe_load((ROOT / ".github" / "dependabot.yml").read_text(encoding="utf-8"))
    ecosystems = {entry["package-ecosystem"] for entry in dependabot["updates"]}
    assert {"npm", "cargo", "github-actions"}.issubset(ecosystems)

    e2e_config = json.loads((ROOT / "tests/e2e/tauri.e2e.conf.json").read_text(encoding="utf-8"))
    capabilities = e2e_config["app"]["security"]["capabilities"]
    assert capabilities[0] == "default"
    permissions = set(capabilities[1]["permissions"])
    assert {"wdio:default", "wdio-webdriver:default"}.issubset(permissions)

    print(
        f"CI workflows validated: {len(parsed)} YAML files, blocking Rust/frontend gates, "
        "native macOS/Windows E2E and optimized percentile evidence."
    )


if __name__ == "__main__":
    main()
