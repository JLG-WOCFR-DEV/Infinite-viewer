#!/usr/bin/env python3
"""Validate Atlas crop, rotate, straighten, and handle geometry without Rust."""

from __future__ import annotations

import math
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
EPSILON = 1.0e-9
MAX_STRAIGHTEN = 45.0


@dataclass(frozen=True)
class Rect:
    x: float
    y: float
    width: float
    height: float

    @property
    def left(self) -> float:
        return self.x

    @property
    def right(self) -> float:
        return self.x + self.width

    @property
    def top(self) -> float:
        return self.y

    @property
    def bottom(self) -> float:
        return self.y + self.height

    @property
    def center(self) -> tuple[float, float]:
        return self.x + self.width / 2.0, self.y + self.height / 2.0

    def corners(self) -> tuple[tuple[float, float], ...]:
        return (
            (self.left, self.top),
            (self.right, self.top),
            (self.left, self.bottom),
            (self.right, self.bottom),
        )

    def pixel_aspect(self, width: int, height: int) -> float:
        return self.width * width / (self.height * height)

    def scaled(self, scale: float) -> "Rect":
        center_x, center_y = self.center
        width = self.width * scale
        height = self.height * scale
        rect = Rect(center_x - width / 2.0, center_y - height / 2.0, width, height)
        validate_rect(rect)
        return rect


def close(left: float, right: float, epsilon: float = EPSILON) -> bool:
    return math.isclose(left, right, rel_tol=0.0, abs_tol=epsilon)


def validate_rect(rect: Rect) -> None:
    assert all(math.isfinite(value) for value in (rect.x, rect.y, rect.width, rect.height))
    assert rect.width > 0 and rect.height > 0
    assert rect.x >= -EPSILON and rect.y >= -EPSILON
    assert rect.right <= 1 + EPSILON
    assert rect.bottom <= 1 + EPSILON


def snap(value: float, threshold: float) -> float:
    for target in (0.0, 0.5, 1.0):
        if abs(value - target) <= threshold:
            return target
    return value


def largest_centered_crop(
    width: int,
    height: int,
    aspect_ratio: float,
    straighten_degrees: float = 0.0,
) -> Rect:
    assert width > 0 and height > 0
    assert math.isfinite(aspect_ratio) and aspect_ratio > 0
    assert math.isfinite(straighten_degrees) and abs(straighten_degrees) <= MAX_STRAIGHTEN

    radians = math.radians(abs(straighten_degrees))
    sin_value = math.sin(radians)
    cos_value = math.cos(radians)
    crop_height = min(
        height / (aspect_ratio * sin_value + cos_value),
        width / (aspect_ratio * cos_value + sin_value),
    )
    crop_width = aspect_ratio * crop_height
    rect = Rect(
        (width - crop_width) / (2.0 * width),
        (height - crop_height) / (2.0 * height),
        crop_width / width,
        crop_height / height,
    )
    validate_rect(rect)
    return rect


def rotate_clockwise(rect: Rect) -> Rect:
    rotated = Rect(1.0 - rect.bottom, rect.x, rect.height, rect.width)
    validate_rect(rotated)
    return rotated


def inverse_quarter_turn(point: tuple[float, float], quarter_turns: int) -> tuple[float, float]:
    x, y = point
    match quarter_turns % 4:
        case 1:
            return y, 1.0 - x
        case 2:
            return 1.0 - x, 1.0 - y
        case 3:
            return 1.0 - y, x
        case _:
            return x, y


def normalized_points(points: tuple[tuple[float, float], ...]) -> set[tuple[float, float]]:
    return {(round(x, 9), round(y, 9)) for x, y in points}


def crop_fits_rotation(width: int, height: int, crop: Rect, degrees: float) -> bool:
    validate_rect(crop)
    assert abs(degrees) <= MAX_STRAIGHTEN
    if close(degrees, 0.0):
        return True

    center_x = width / 2.0
    center_y = height / 2.0
    radians = math.radians(-degrees)
    sin_value = math.sin(radians)
    cos_value = math.cos(radians)
    for normalized_x, normalized_y in crop.corners():
        x = normalized_x * width - center_x
        y = normalized_y * height - center_y
        rotated_x = cos_value * x - sin_value * y + center_x
        rotated_y = sin_value * x + cos_value * y + center_y
        if (
            rotated_x < -EPSILON
            or rotated_x > width + EPSILON
            or rotated_y < -EPSILON
            or rotated_y > height + EPSILON
        ):
            return False
    return True


def fit_crop_inside_rotation(width: int, height: int, crop: Rect, degrees: float) -> Rect:
    if crop_fits_rotation(width, height, crop, degrees):
        return crop

    smallest = crop.scaled(EPSILON)
    if not crop_fits_rotation(width, height, smallest, degrees):
        return largest_centered_crop(width, height, crop.pixel_aspect(width, height), degrees)

    low = 0.0
    high = 1.0
    for _ in range(64):
        middle = (low + high) / 2.0
        candidate = crop.scaled(max(middle, EPSILON))
        if crop_fits_rotation(width, height, candidate, degrees):
            low = middle
        else:
            high = middle
    return crop.scaled(max(low, EPSILON))


def free_resize(
    crop: Rect,
    handle: str,
    delta_x: float,
    delta_y: float,
    minimum: tuple[float, float] = (0.01, 0.01),
    snap_threshold: float = 0.006,
) -> Rect:
    left, right, top, bottom = crop.left, crop.right, crop.top, crop.bottom
    if "west" in handle:
        left = min(max(snap(crop.left + delta_x, snap_threshold), 0.0), right - minimum[0])
    if "east" in handle:
        right = min(max(snap(crop.right + delta_x, snap_threshold), left + minimum[0]), 1.0)
    if "north" in handle:
        top = min(max(snap(crop.top + delta_y, snap_threshold), 0.0), bottom - minimum[1])
    if "south" in handle:
        bottom = min(max(snap(crop.bottom + delta_y, snap_threshold), top + minimum[1]), 1.0)
    resized = Rect(left, top, right - left, bottom - top)
    validate_rect(resized)
    return resized


def locked_corner_resize(
    crop: Rect,
    handle: str,
    pointer: tuple[float, float],
    pixel_aspect: float,
    source_aspect: float,
) -> Rect:
    normalized_aspect = pixel_aspect / source_aspect
    left_handle = "west" in handle
    top_handle = "north" in handle
    anchor_x = crop.right if left_handle else crop.left
    anchor_y = crop.bottom if top_handle else crop.top
    desired_width = abs(pointer[0] - anchor_x)
    desired_height = abs(pointer[1] - anchor_y)
    width_from_x = desired_width
    height_from_x = width_from_x / normalized_aspect
    height_from_y = desired_height
    width_from_y = height_from_y * normalized_aspect
    error_from_x = (width_from_x - desired_width) ** 2 + (height_from_x - desired_height) ** 2
    error_from_y = (width_from_y - desired_width) ** 2 + (height_from_y - desired_height) ** 2
    width = width_from_x if error_from_x <= error_from_y else width_from_y
    horizontal_available = anchor_x if left_handle else 1.0 - anchor_x
    vertical_available = anchor_y if top_handle else 1.0 - anchor_y
    width = min(width, horizontal_available, vertical_available * normalized_aspect)
    height = width / normalized_aspect
    result = Rect(
        anchor_x - width if left_handle else anchor_x,
        anchor_y - height if top_handle else anchor_y,
        width,
        height,
    )
    validate_rect(result)
    return result


def validate_presets() -> None:
    presets = (1.0, 4.0 / 5.0, 3.0 / 2.0, 16.0 / 9.0)
    for width, height in ((6000, 4000), (4000, 6000), (4032, 3024), (3024, 4032)):
        for ratio in presets:
            crop = largest_centered_crop(width, height, ratio)
            assert close(crop.pixel_aspect(width, height), ratio)


def validate_rotation_preserves_region() -> None:
    source = largest_centered_crop(6000, 4000, 4.0 / 5.0)
    rotated = rotate_clockwise(source)
    mapped_back = tuple(inverse_quarter_turn(point, 1) for point in rotated.corners())
    assert normalized_points(mapped_back) == normalized_points(source.corners())

    restored = rotated
    for _ in range(3):
        restored = rotate_clockwise(restored)
    assert close(restored.x, source.x)
    assert close(restored.y, source.y)
    assert close(restored.width, source.width)
    assert close(restored.height, source.height)


def validate_free_crop_interactions() -> None:
    crop = Rect(0.2, 0.2, 0.6, 0.6)
    resized = free_resize(crop, "north-west", 0.59, 0.59, minimum=(0.1, 0.1), snap_threshold=0.0)
    assert close(resized.width, 0.1)
    assert close(resized.height, 0.1)
    assert close(resized.right, 0.8)
    assert close(resized.bottom, 0.8)

    snapped = free_resize(crop, "west", -0.19, 0.0, snap_threshold=0.02)
    assert close(snapped.left, 0.0)
    centered = free_resize(crop, "west", 0.29, 0.0, snap_threshold=0.02)
    assert close(centered.left, 0.5)

    locked = locked_corner_resize(crop, "south-east", (0.9, 0.72), 16.0 / 9.0, 1.5)
    assert close(locked.pixel_aspect(6000, 4000), 16.0 / 9.0)
    assert close(locked.left, crop.left)
    assert close(locked.top, crop.top)


def validate_straighten_fit() -> None:
    width, height = 6000, 4000
    centered = largest_centered_crop(width, height, 3.0 / 2.0, 17.5)
    assert crop_fits_rotation(width, height, centered, 17.5)

    arbitrary = Rect(0.05, 0.05, 0.75, 0.75)
    assert not crop_fits_rotation(width, height, arbitrary, 21.0)
    fitted = fit_crop_inside_rotation(width, height, arbitrary, 21.0)
    assert crop_fits_rotation(width, height, fitted, 21.0)
    assert fitted.width < arbitrary.width
    assert close(fitted.pixel_aspect(width, height), arbitrary.pixel_aspect(width, height))


def validate_source_contracts() -> None:
    geometry = (ROOT / "crates/geometry-core/src/lib.rs").read_text(encoding="utf-8")
    shader = (ROOT / "crates/renderer-wgpu/src/shaders/synthetic.wgsl").read_text(encoding="utf-8")
    catalog = "\n".join(
        path.read_text(encoding="utf-8") for path in sorted((ROOT / "crates/catalog-store/src").rglob("*.rs"))
    )

    for symbol in (
        "CropHandle",
        "CropDragConstraints",
        "CropDrag",
        "hit_test_crop_handle",
        "crop_fits_straighten",
        "fit_crop_inside_rotation",
        "set_straighten_preserving_crop",
        "set_centered_crop_for_aspect",
    ):
        assert symbol in geometry, symbol
    assert "rotate_clockwise" in geometry and "rotate_counterclockwise" in geometry
    assert "crop_rect" in shader and "inverse_straighten" in shader
    assert "crop_handle_distance" in shader and "crop_editing" in shader
    assert "set_asset_crop_aspect" in catalog and "set_asset_geometry" in catalog


def main() -> None:
    validate_presets()
    validate_rotation_preserves_region()
    validate_free_crop_interactions()
    validate_straighten_fit()
    validate_source_contracts()
    print(
        "Geometry validated: presets, free and locked handles, snapping, quarter turns, "
        "fine-rotation crop fitting, catalogue and shader contracts."
    )


if __name__ == "__main__":
    main()
