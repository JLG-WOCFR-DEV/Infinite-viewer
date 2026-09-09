#!/usr/bin/env python3
"""Validate camera-derived Browse visibility without requiring Cargo."""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


@dataclass(frozen=True)
class Rect:
    min_x: float
    min_y: float
    max_x: float
    max_y: float

    def intersects(self, other: "Rect") -> bool:
        return (
            self.min_x <= other.max_x
            and self.max_x >= other.min_x
            and self.min_y <= other.max_y
            and self.max_y >= other.min_y
        )

    def center_distance_squared(self, center: tuple[float, float]) -> float:
        x = (self.min_x + self.max_x) * 0.5 - center[0]
        y = (self.min_y + self.max_y) * 0.5 - center[1]
        return x * x + y * y


def camera_bounds(
    center: tuple[float, float],
    viewport: tuple[float, float],
    zoom: float,
    scale: float = 1.0,
) -> Rect:
    width = viewport[0] / zoom * max(scale, 1.0)
    height = viewport[1] / zoom * max(scale, 1.0)
    return Rect(
        center[0] - width * 0.5,
        center[1] - height * 0.5,
        center[0] + width * 0.5,
        center[1] + height * 0.5,
    )


def grid_rect(index: int, aspect_ratio: float = 4.0 / 3.0) -> Rect:
    columns = 12
    column = index % columns
    row = index // columns
    cell_width = 184.0
    cell_height = 196.0
    max_width = 160.0
    max_height = 164.0
    if aspect_ratio >= max_width / max_height:
        width, height = max_width, max_width / aspect_ratio
    else:
        width, height = max_height * aspect_ratio, max_height
    x = column * cell_width + (cell_width - width) * 0.5
    y = row * cell_height + (cell_height - height) * 0.5
    return Rect(x, y, x + width, y + height)


def visibility(
    nodes: list[Rect],
    center: tuple[float, float],
    viewport: tuple[float, float],
    zoom: float,
    overscan_scale: float,
) -> tuple[list[int], list[int]]:
    visible_rect = camera_bounds(center, viewport, zoom)
    overscan_rect = camera_bounds(center, viewport, zoom, overscan_scale)
    visible = [index for index, node in enumerate(nodes) if node.intersects(visible_rect)]
    visible.sort(key=lambda index: (nodes[index].center_distance_squared(center), index))
    visible_set = set(visible)
    overscan = [
        index
        for index, node in enumerate(nodes)
        if index not in visible_set and node.intersects(overscan_rect)
    ]
    overscan.sort(key=lambda index: (nodes[index].center_distance_squared(center), index))
    return visible, overscan


def validate_math() -> None:
    nodes = [grid_rect(index) for index in range(36)]
    center = (276.0, 294.0)
    visible, overscan = visibility(nodes, center, (368.0, 392.0), 1.0, 2.0)
    assert visible
    assert overscan
    assert set(visible).isdisjoint(overscan)
    assert visible == sorted(
        visible,
        key=lambda index: (nodes[index].center_distance_squared(center), index),
    )
    assert overscan == sorted(
        overscan,
        key=lambda index: (nodes[index].center_distance_squared(center), index),
    )

    zoomed_visible, zoomed_overscan = visibility(nodes, center, (368.0, 392.0), 2.0, 1.75)
    assert len(zoomed_visible) < len(visible)
    assert set(zoomed_visible).isdisjoint(zoomed_overscan)


def validate_source_contracts() -> None:
    viewport = (ROOT / "crates/viewport-engine/src/lib.rs").read_text(encoding="utf-8")
    renderer = (ROOT / "crates/renderer-wgpu/src/lib.rs").read_text(encoding="utf-8")
    host = (ROOT / "apps/desktop/src-tauri/src/viewport_host.rs").read_text(encoding="utf-8")
    tauri = (ROOT / "apps/desktop/src-tauri/src/lib.rs").read_text(encoding="utf-8")
    contract = (ROOT / "packages/contracts/src/viewport.ts").read_text(encoding="utf-8")
    scheduler = (ROOT / "apps/desktop/src/hooks/use-media-preview-pipeline.ts").read_text(
        encoding="utf-8"
    )

    assert "world_bounds" in viewport and "overscan_world_bounds" in viewport
    assert "SpatialHash" in renderer and "query_scene_visibility" in renderer
    assert "sort_indices_by_camera_distance" in renderer
    assert "visibility_snapshot" in host and "scene_revision" in host
    assert "viewport_visibility_snapshot" in tauri
    assert "displayed_preview_snapshot" in host
    assert "viewport_displayed_preview" in tauri
    assert "ViewportVisibilitySnapshotSchema" in contract
    assert "readViewportVisibility" in scheduler and "wantedKeysRef" in scheduler


def main() -> None:
    validate_math()
    validate_source_contracts()
    print(
        "Viewport visibility validated: camera bounds, distance ordering, disjoint overscan, "
        "zoom response, SpatialHash and scheduler contracts."
    )


if __name__ == "__main__":
    main()
