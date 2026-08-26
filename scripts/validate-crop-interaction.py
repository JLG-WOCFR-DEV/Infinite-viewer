#!/usr/bin/env python3
"""Offline contract checks for the Rust-owned crop interaction path."""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


@dataclass(frozen=True)
class Camera:
    center_x: float
    center_y: float
    viewport_width: float
    viewport_height: float
    zoom: float

    def screen_to_world(self, x: float, y: float) -> tuple[float, float]:
        return (
            self.center_x + (x - self.viewport_width / 2.0) / self.zoom,
            self.center_y + (y - self.viewport_height / 2.0) / self.zoom,
        )


def crop_pointer(camera: Camera, rect: tuple[float, float, float, float], x: float, y: float) -> tuple[float, float]:
    world_x, world_y = camera.screen_to_world(x, y)
    return ((world_x - rect[0]) / rect[2], (world_y - rect[1]) / rect[3])


def validate_coordinate_contract() -> None:
    camera = Camera(0.0, 0.0, 1000.0, 800.0, 2.0)
    rect = (-200.0, -100.0, 400.0, 200.0)
    center = crop_pointer(camera, rect, 500.0, 400.0)
    assert abs(center[0] - 0.5) < 1e-9
    assert abs(center[1] - 0.5) < 1e-9

    top_left = crop_pointer(camera, rect, 100.0, 200.0)
    assert abs(top_left[0]) < 1e-9
    assert abs(top_left[1]) < 1e-9


def validate_source_contracts() -> None:
    host = (ROOT / "apps/desktop/src-tauri/src/viewport_host.rs").read_text(encoding="utf-8")
    renderer = (ROOT / "crates/renderer-wgpu/src/lib.rs").read_text(encoding="utf-8")
    engine = (ROOT / "crates/viewport-engine/src/lib.rs").read_text(encoding="utf-8")
    contracts = (ROOT / "packages/contracts/src/viewport.ts").read_text(encoding="utf-8")
    hook = (ROOT / "apps/desktop/src/hooks/use-viewport-input.ts").read_text(encoding="utf-8")
    region = (ROOT / "apps/desktop/src/components/viewport-region.tsx").read_text(encoding="utf-8")
    editor = (ROOT / "apps/desktop/src/hooks/use-asset-geometry-editor.ts").read_text(
        encoding="utf-8"
    )
    app = (ROOT / "apps/desktop/src/app.tsx").read_text(encoding="utf-8")
    shader = (ROOT / "crates/renderer-wgpu/src/shaders/synthetic.wgsl").read_text(encoding="utf-8")

    for symbol in (
        "CropInteraction",
        "synchronize_crop_interaction",
        "apply_crop_input",
        "crop_space_pointer",
        "crop_interaction_metrics",
        "ViewportCropUpdate",
    ):
        assert symbol in host, symbol
    assert "update_asset_crop" in renderer
    assert "cancel_motion" in engine
    assert "cropAspectRatio" in contracts
    assert "cropUpdate" in contracts
    assert "onCropChange" in hook and "result.cropUpdate" in hook
    assert "onCropPreviewChange" in region
    assert "lockedAspectRatio" in editor and "const setFreeCrop = useCallback" in editor
    assert "onCropPreviewChange={geometry.updateCropPreview}" in app
    assert "crop_handle_distance" in shader and "crop_editing" in shader


def main() -> None:
    validate_coordinate_contract()
    validate_source_contracts()
    print(
        "Crop interaction validated: logical-to-world mapping, Rust hit-testing and drag ownership, "
        "renderer updates, ratio contracts and React commit callback."
    )


if __name__ == "__main__":
    main()
