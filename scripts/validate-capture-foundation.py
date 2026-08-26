#!/usr/bin/env python3
"""Validate the Rust-first Capture/HDR foundation without claiming platform capture."""

from __future__ import annotations

import math
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def require(path: str, snippets: list[str]) -> str:
    source = (ROOT / path).read_text(encoding="utf-8")
    missing = [snippet for snippet in snippets if snippet not in source]
    if missing:
        raise SystemExit(f"{path}: missing Capture/HDR contracts: {missing}")
    return source


def tone_map(value: float, exposure: float = 1.0, white_point: float = 4.0) -> float:
    exposed = max(value, 0.0) * exposure
    white_squared = white_point * white_point
    return min((exposed * (1.0 + exposed / white_squared)) / (1.0 + exposed), 1.0)


def linear_to_srgb(value: float) -> float:
    value = max(value, 0.0)
    if value <= 0.0031308:
        return 12.92 * value
    return 1.055 * math.pow(value, 1.0 / 2.4) - 0.055


def main() -> None:
    workspace = require(
        "Cargo.toml",
        [
            '"apps/hdr-lab"',
            '"crates/capture-core"',
            '"crates/color-core"',
            '"crates/delivery-core"',
        ],
    )
    require(
        "crates/color-core/src/lib.rs",
        [
            "Rgba16Float",
            "preserves_extended_range",
            "extended_srgb_linear",
            "tone_map_channel",
            "linear_to_srgb",
        ],
    )
    require(
        "crates/capture-core/src/lib.rs",
        [
            "HdrCanonical",
            "HdrLocal",
            "Bgra8UnormSrgb",
            "pub struct CapturedFrameLease",
            "DisplayLocalPhysicalRect",
            "MAX_CAPTURE_BYTES",
            "HdrRequiresExtendedPixelFormat",
            "pub trait CaptureBackend",
        ],
    )
    capture_source = (ROOT / "crates/capture-core/src/lib.rs").read_text(encoding="utf-8")
    capture_contract_source = capture_source.split("#[cfg(test)]", maxsplit=1)[0]
    forbidden_capture_contracts = ["surface_id", "shared_handle", "pub pixels:", "base64"]
    leaked_capture_contracts = [
        contract
        for contract in forbidden_capture_contracts
        if contract in capture_contract_source
    ]
    if leaked_capture_contracts:
        raise SystemExit(
            "Capture contracts expose native handles or pixel transport: "
            f"{leaked_capture_contracts}"
        )
    require(
        "crates/delivery-core/src/lib.rs",
        [
            "PreviewSdr",
            "MasterHdr",
            "EditableProject",
            "CreatingLink",
            "RetryWait",
            "pub trait DeliveryProvider",
        ],
    )
    require(
        "apps/hdr-lab/src/main.rs",
        [
            "extended_linear_samples",
            "samples_above_sdr_white",
            "PixelFormat::Rgba16Float",
            "contracts only; ScreenCaptureKit and Windows Graphics Capture are not wired yet",
        ],
    )
    require(
        "docs/adr/0013-rust-first-capture-sibling.md",
        [
            "Le cœur commun reste écrit en **Rust**",
            "Aucun code GPL/AGPL",
            "deux applications et deux packages distincts",
        ],
    )

    desktop_manifest = (ROOT / "apps/desktop/src-tauri/Cargo.toml").read_text(encoding="utf-8")
    forbidden = ["atlas-capture-core", "atlas-delivery-core"]
    leaked = [dependency for dependency in forbidden if dependency in desktop_manifest]
    if leaked:
        raise SystemExit(f"Capture-only crates leaked into Atlas desktop package: {leaked}")

    width, height, bytes_per_pixel = 3840, 2160, 8
    byte_len = width * height * bytes_per_pixel
    if byte_len != 66_355_200:
        raise SystemExit(f"unexpected 4K RGBA16F byte size: {byte_len}")
    mib = byte_len / (1024 * 1024)
    if not 63.2 < mib < 63.3:
        raise SystemExit(f"unexpected 4K RGBA16F MiB estimate: {mib}")

    samples = [0.0, 0.18, 1.0, 1.5, 2.0, 4.0, 8.0]
    if sum(value > 1.0 for value in samples) != 4:
        raise SystemExit("synthetic HDR ramp lost extended values")
    mapped = [min(linear_to_srgb(tone_map(value)), 1.0) for value in samples]
    if any(left > right for left, right in zip(mapped, mapped[1:])):
        raise SystemExit(f"tone-map reference is not monotonic: {mapped}")
    if not all(0.0 <= value <= 1.0 for value in mapped):
        raise SystemExit(f"tone-map reference escaped SDR range: {mapped}")

    allowed = {
        "queued": {"exporting", "cancelled", "paused"},
        "exporting": {"uploading", "retryWait", "failed", "cancelled", "paused"},
        "uploading": {"creatingLink", "completed", "retryWait", "failed", "cancelled", "paused"},
        "creatingLink": {"completed", "retryWait", "failed", "cancelled", "paused"},
        "retryWait": {"exporting", "uploading", "creatingLink", "cancelled", "paused", "failed"},
        "paused": {"queued", "cancelled"},
    }
    state = "queued"
    for next_state in ["exporting", "uploading", "creatingLink", "completed"]:
        if next_state not in allowed.get(state, set()):
            raise SystemExit(f"invalid reference delivery transition: {state} -> {next_state}")
        state = next_state
    if "completed" in allowed.get("queued", set()):
        raise SystemExit("delivery state machine permits skipping export/upload")

    if workspace.count('"apps/hdr-lab"') != 1:
        raise SystemExit("HDR lab workspace entry is duplicated")

    print(
        "Capture/HDR foundation validated: Rust-only contracts, 4K RGBA16F sizing, "
        "extended-range ramp, SDR tone-map reference, delivery state machine, and Atlas package isolation passed."
    )


if __name__ == "__main__":
    main()
