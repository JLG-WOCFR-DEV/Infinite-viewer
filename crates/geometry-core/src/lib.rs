use serde::{Deserialize, Serialize};
use thiserror::Error;

const BOUNDS_EPSILON: f64 = 1.0e-9;
const CROP_FIT_ITERATIONS: usize = 64;
pub const MAX_STRAIGHTEN_DEGREES: f64 = 45.0;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct NormalizedRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl NormalizedRect {
    /// Creates a normalized crop rectangle.
    ///
    /// # Errors
    ///
    /// Returns [`GeometryError::InvalidCrop`] when a coordinate is non-finite, an extent is not
    /// positive, or the rectangle lies outside the normalized image bounds.
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Result<Self, GeometryError> {
        let rect = Self { x, y, width, height };
        if rect.is_valid_with_tolerance() {
            Ok(rect.clamped())
        } else {
            Err(GeometryError::InvalidCrop)
        }
    }

    #[must_use]
    pub const fn full() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        }
    }

    #[must_use]
    pub fn is_valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.x >= 0.0
            && self.y >= 0.0
            && self.width > 0.0
            && self.height > 0.0
            && self.x + self.width <= 1.0 + BOUNDS_EPSILON
            && self.y + self.height <= 1.0 + BOUNDS_EPSILON
    }

    #[must_use]
    pub const fn left(self) -> f64 {
        self.x
    }

    #[must_use]
    pub fn right(self) -> f64 {
        self.x + self.width
    }

    #[must_use]
    pub const fn top(self) -> f64 {
        self.y
    }

    #[must_use]
    pub fn bottom(self) -> f64 {
        self.y + self.height
    }

    #[must_use]
    pub fn center(self) -> [f64; 2] {
        [self.x + self.width / 2.0, self.y + self.height / 2.0]
    }

    #[must_use]
    pub fn contains(self, point: [f64; 2]) -> bool {
        point[0] >= self.left() - BOUNDS_EPSILON
            && point[0] <= self.right() + BOUNDS_EPSILON
            && point[1] >= self.top() - BOUNDS_EPSILON
            && point[1] <= self.bottom() + BOUNDS_EPSILON
    }

    #[must_use]
    pub fn rotate_clockwise(self) -> Self {
        Self {
            x: 1.0 - (self.y + self.height),
            y: self.x,
            width: self.height,
            height: self.width,
        }
        .clamped()
    }

    #[must_use]
    pub fn rotate_counterclockwise(self) -> Self {
        Self {
            x: self.y,
            y: 1.0 - (self.x + self.width),
            width: self.height,
            height: self.width,
        }
        .clamped()
    }

    #[must_use]
    pub fn flip_horizontal(self) -> Self {
        Self {
            x: 1.0 - (self.x + self.width),
            ..self
        }
        .clamped()
    }

    #[must_use]
    pub fn flip_vertical(self) -> Self {
        Self {
            y: 1.0 - (self.y + self.height),
            ..self
        }
        .clamped()
    }

    #[must_use]
    pub fn aspect_ratio(self) -> f64 {
        self.width / self.height
    }

    #[must_use]
    pub fn pixel_aspect_ratio(self, source_size: PixelSize) -> f64 {
        self.aspect_ratio() * source_size.aspect_ratio()
    }

    fn scaled_about_center(self, scale: f64) -> Result<Self, GeometryError> {
        let center = self.center();
        let width = self.width * scale;
        let height = self.height * scale;
        Self::new(center[0] - width / 2.0, center[1] - height / 2.0, width, height)
    }

    fn is_valid_with_tolerance(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.x >= -BOUNDS_EPSILON
            && self.y >= -BOUNDS_EPSILON
            && self.width > 0.0
            && self.height > 0.0
            && self.x + self.width <= 1.0 + BOUNDS_EPSILON
            && self.y + self.height <= 1.0 + BOUNDS_EPSILON
    }

    fn clamped(self) -> Self {
        let width = self.width.clamp(BOUNDS_EPSILON, 1.0);
        let height = self.height.clamp(BOUNDS_EPSILON, 1.0);
        Self {
            x: self.x.clamp(0.0, 1.0 - width),
            y: self.y.clamp(0.0, 1.0 - height),
            width,
            height,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelSize {
    width: u32,
    height: u32,
}

impl PixelSize {
    /// Creates non-zero pixel dimensions.
    ///
    /// # Errors
    ///
    /// Returns [`GeometryError::InvalidDimensions`] when either dimension is zero.
    pub const fn new(width: u32, height: u32) -> Result<Self, GeometryError> {
        if width == 0 || height == 0 {
            return Err(GeometryError::InvalidDimensions { width, height });
        }
        Ok(Self { width, height })
    }

    #[must_use]
    pub const fn width(self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn height(self) -> u32 {
        self.height
    }

    #[must_use]
    pub const fn swapped(self) -> Self {
        Self {
            width: self.height,
            height: self.width,
        }
    }

    #[must_use]
    pub fn aspect_ratio(self) -> f64 {
        f64::from(self.width) / f64::from(self.height)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CropHandle {
    Move,
    NorthWest,
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
}

impl CropHandle {
    #[must_use]
    pub const fn resizes_left(self) -> bool {
        matches!(self, Self::NorthWest | Self::SouthWest | Self::West)
    }

    #[must_use]
    pub const fn resizes_right(self) -> bool {
        matches!(self, Self::NorthEast | Self::SouthEast | Self::East)
    }

    #[must_use]
    pub const fn resizes_top(self) -> bool {
        matches!(self, Self::NorthWest | Self::NorthEast | Self::North)
    }

    #[must_use]
    pub const fn resizes_bottom(self) -> bool {
        matches!(self, Self::SouthWest | Self::SouthEast | Self::South)
    }

    #[must_use]
    pub const fn is_corner(self) -> bool {
        matches!(
            self,
            Self::NorthWest | Self::NorthEast | Self::SouthEast | Self::SouthWest
        )
    }

    #[must_use]
    pub const fn is_horizontal_edge(self) -> bool {
        matches!(self, Self::East | Self::West)
    }

    #[must_use]
    pub const fn is_vertical_edge(self) -> bool {
        matches!(self, Self::North | Self::South)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct CropDragConstraints {
    pub minimum_size: [f64; 2],
    pub locked_pixel_aspect: Option<f64>,
    pub source_pixel_aspect: f64,
    pub snap_threshold: f64,
}

impl Default for CropDragConstraints {
    fn default() -> Self {
        Self {
            minimum_size: [0.01, 0.01],
            locked_pixel_aspect: None,
            source_pixel_aspect: 1.0,
            snap_threshold: 0.006,
        }
    }
}

impl CropDragConstraints {
    /// Validates crop-drag size, aspect-ratio, and snapping constraints.
    ///
    /// # Errors
    ///
    /// Returns [`GeometryError::InvalidCropConstraints`] when any constraint is non-finite or
    /// outside its supported range.
    pub fn validate(self) -> Result<(), GeometryError> {
        let minimum_width = self.minimum_size[0];
        let minimum_height = self.minimum_size[1];
        if !minimum_width.is_finite()
            || !minimum_height.is_finite()
            || minimum_width <= 0.0
            || minimum_height <= 0.0
            || minimum_width > 1.0
            || minimum_height > 1.0
        {
            return Err(GeometryError::InvalidCropConstraints);
        }
        if !self.source_pixel_aspect.is_finite() || self.source_pixel_aspect <= 0.0 {
            return Err(GeometryError::InvalidCropConstraints);
        }
        if self
            .locked_pixel_aspect
            .is_some_and(|ratio| !ratio.is_finite() || ratio <= 0.0)
        {
            return Err(GeometryError::InvalidCropConstraints);
        }
        if !self.snap_threshold.is_finite() || self.snap_threshold < 0.0 || self.snap_threshold > 0.25 {
            return Err(GeometryError::InvalidCropConstraints);
        }
        Ok(())
    }

    fn normalized_aspect(self) -> Option<f64> {
        self.locked_pixel_aspect
            .map(|pixel_aspect| pixel_aspect / self.source_pixel_aspect)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropDrag {
    start_crop: NormalizedRect,
    start_pointer: [f64; 2],
    handle: CropHandle,
    constraints: CropDragConstraints,
}

impl CropDrag {
    /// Starts a crop drag operation.
    ///
    /// # Errors
    ///
    /// Returns an error when the starting crop, pointer, or drag constraints are invalid.
    pub fn new(
        start_crop: NormalizedRect,
        start_pointer: [f64; 2],
        handle: CropHandle,
        constraints: CropDragConstraints,
    ) -> Result<Self, GeometryError> {
        if !start_crop.is_valid() {
            return Err(GeometryError::InvalidCrop);
        }
        if !is_finite_point(start_pointer) {
            return Err(GeometryError::InvalidPointer);
        }
        constraints.validate()?;
        Ok(Self {
            start_crop,
            start_pointer,
            handle,
            constraints,
        })
    }

    #[must_use]
    pub const fn handle(self) -> CropHandle {
        self.handle
    }

    /// Applies a pointer position to this crop drag.
    ///
    /// # Errors
    ///
    /// Returns [`GeometryError::InvalidPointer`] for a non-finite pointer, or a geometry error
    /// when the resulting constrained crop cannot be represented.
    pub fn update(self, pointer: [f64; 2]) -> Result<NormalizedRect, GeometryError> {
        if !is_finite_point(pointer) {
            return Err(GeometryError::InvalidPointer);
        }
        if self.handle == CropHandle::Move {
            return Ok(self.update_move(pointer));
        }
        self.constraints.normalized_aspect().map_or_else(
            || self.update_free(pointer),
            |normalized_aspect| self.update_locked(pointer, normalized_aspect),
        )
    }

    fn update_move(self, pointer: [f64; 2]) -> NormalizedRect {
        let delta = [
            pointer[0] - self.start_pointer[0],
            pointer[1] - self.start_pointer[1],
        ];
        let mut x = (self.start_crop.x + delta[0]).clamp(0.0, 1.0 - self.start_crop.width);
        let mut y = (self.start_crop.y + delta[1]).clamp(0.0, 1.0 - self.start_crop.height);

        x = snap_translation_axis(x, self.start_crop.width, self.constraints.snap_threshold);
        y = snap_translation_axis(y, self.start_crop.height, self.constraints.snap_threshold);

        NormalizedRect {
            x,
            y,
            ..self.start_crop
        }
    }

    fn update_free(self, pointer: [f64; 2]) -> Result<NormalizedRect, GeometryError> {
        let delta = [
            pointer[0] - self.start_pointer[0],
            pointer[1] - self.start_pointer[1],
        ];
        let mut left = self.start_crop.left();
        let mut right = self.start_crop.right();
        let mut top = self.start_crop.top();
        let mut bottom = self.start_crop.bottom();
        let minimum_width = self.constraints.minimum_size[0];
        let minimum_height = self.constraints.minimum_size[1];

        if self.handle.resizes_left() {
            left = snap_coordinate(self.start_crop.left() + delta[0], self.constraints.snap_threshold)
                .clamp(0.0, right - minimum_width);
        }
        if self.handle.resizes_right() {
            right = snap_coordinate(
                self.start_crop.right() + delta[0],
                self.constraints.snap_threshold,
            )
            .clamp(left + minimum_width, 1.0);
        }
        if self.handle.resizes_top() {
            top = snap_coordinate(self.start_crop.top() + delta[1], self.constraints.snap_threshold)
                .clamp(0.0, bottom - minimum_height);
        }
        if self.handle.resizes_bottom() {
            bottom = snap_coordinate(
                self.start_crop.bottom() + delta[1],
                self.constraints.snap_threshold,
            )
            .clamp(top + minimum_height, 1.0);
        }

        NormalizedRect::new(left, top, right - left, bottom - top)
    }

    fn update_locked(
        self,
        pointer: [f64; 2],
        normalized_aspect: f64,
    ) -> Result<NormalizedRect, GeometryError> {
        if self.handle.is_corner() {
            self.update_locked_corner(pointer, normalized_aspect)
        } else if self.handle.is_horizontal_edge() {
            self.update_locked_horizontal_edge(pointer, normalized_aspect)
        } else if self.handle.is_vertical_edge() {
            self.update_locked_vertical_edge(pointer, normalized_aspect)
        } else {
            Err(GeometryError::InvalidCropConstraints)
        }
    }

    fn update_locked_corner(
        self,
        pointer: [f64; 2],
        normalized_aspect: f64,
    ) -> Result<NormalizedRect, GeometryError> {
        let pointer = [
            snap_coordinate(pointer[0], self.constraints.snap_threshold),
            snap_coordinate(pointer[1], self.constraints.snap_threshold),
        ];
        let anchor_x = if self.handle.resizes_left() {
            self.start_crop.right()
        } else {
            self.start_crop.left()
        };
        let anchor_y = if self.handle.resizes_top() {
            self.start_crop.bottom()
        } else {
            self.start_crop.top()
        };
        let desired_width = (pointer[0] - anchor_x).abs();
        let desired_height = (pointer[1] - anchor_y).abs();
        let width_from_x = desired_width;
        let height_from_x = width_from_x / normalized_aspect;
        let height_from_y = desired_height;
        let width_from_y = height_from_y * normalized_aspect;
        let error_from_x = square(width_from_x - desired_width) + square(height_from_x - desired_height);
        let error_from_y = square(width_from_y - desired_width) + square(height_from_y - desired_height);
        let desired_locked_width = if error_from_x <= error_from_y {
            width_from_x
        } else {
            width_from_y
        };

        let horizontal_available = if self.handle.resizes_left() {
            anchor_x
        } else {
            1.0 - anchor_x
        };
        let vertical_available = if self.handle.resizes_top() {
            anchor_y
        } else {
            1.0 - anchor_y
        };
        let minimum_width = minimum_locked_width(self.constraints, normalized_aspect);
        let maximum_width = horizontal_available.min(vertical_available * normalized_aspect);
        let width = clamp_locked_extent(desired_locked_width, minimum_width, maximum_width)?;
        let height = width / normalized_aspect;

        let left = if self.handle.resizes_left() {
            anchor_x - width
        } else {
            anchor_x
        };
        let top = if self.handle.resizes_top() {
            anchor_y - height
        } else {
            anchor_y
        };
        NormalizedRect::new(left, top, width, height)
    }

    fn update_locked_horizontal_edge(
        self,
        pointer: [f64; 2],
        normalized_aspect: f64,
    ) -> Result<NormalizedRect, GeometryError> {
        let pointer_x = snap_coordinate(pointer[0], self.constraints.snap_threshold);
        let anchor_x = if self.handle.resizes_left() {
            self.start_crop.right()
        } else {
            self.start_crop.left()
        };
        let center_y = self.start_crop.center()[1];
        let desired_width = (pointer_x - anchor_x).abs();
        let horizontal_available = if self.handle.resizes_left() {
            anchor_x
        } else {
            1.0 - anchor_x
        };
        let vertical_available = 2.0 * center_y.min(1.0 - center_y);
        let minimum_width = minimum_locked_width(self.constraints, normalized_aspect);
        let maximum_width = horizontal_available.min(vertical_available * normalized_aspect);
        let width = clamp_locked_extent(desired_width, minimum_width, maximum_width)?;
        let height = width / normalized_aspect;
        let left = if self.handle.resizes_left() {
            anchor_x - width
        } else {
            anchor_x
        };
        NormalizedRect::new(left, center_y - height / 2.0, width, height)
    }

    fn update_locked_vertical_edge(
        self,
        pointer: [f64; 2],
        normalized_aspect: f64,
    ) -> Result<NormalizedRect, GeometryError> {
        let pointer_y = snap_coordinate(pointer[1], self.constraints.snap_threshold);
        let anchor_y = if self.handle.resizes_top() {
            self.start_crop.bottom()
        } else {
            self.start_crop.top()
        };
        let center_x = self.start_crop.center()[0];
        let desired_height = (pointer_y - anchor_y).abs();
        let vertical_available = if self.handle.resizes_top() {
            anchor_y
        } else {
            1.0 - anchor_y
        };
        let horizontal_available = 2.0 * center_x.min(1.0 - center_x);
        let minimum_height = minimum_locked_height(self.constraints, normalized_aspect);
        let maximum_height = vertical_available.min(horizontal_available / normalized_aspect);
        let height = clamp_locked_extent(desired_height, minimum_height, maximum_height)?;
        let width = height * normalized_aspect;
        let top = if self.handle.resizes_top() {
            anchor_y - height
        } else {
            anchor_y
        };
        NormalizedRect::new(center_x - width / 2.0, top, width, height)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GeometryEdit {
    pub quarter_turns: u8,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    pub straighten_degrees: f64,
    pub crop: Option<NormalizedRect>,
    pub revision: u64,
}

impl Default for GeometryEdit {
    fn default() -> Self {
        Self {
            quarter_turns: 0,
            flip_horizontal: false,
            flip_vertical: false,
            straighten_degrees: 0.0,
            crop: None,
            revision: 0,
        }
    }
}

impl GeometryEdit {
    /// Validates every persisted geometry edit field.
    ///
    /// # Errors
    ///
    /// Returns an error for unsupported quarter turns, straighten angles, or crop bounds.
    pub fn validate(&self) -> Result<(), GeometryError> {
        if self.quarter_turns > 3 {
            return Err(GeometryError::InvalidQuarterTurns(self.quarter_turns));
        }
        validate_straighten(self.straighten_degrees)?;
        if self.crop.is_some_and(|rect| !rect.is_valid()) {
            return Err(GeometryError::InvalidCrop);
        }
        Ok(())
    }

    #[must_use]
    pub fn rotate_clockwise(mut self) -> Self {
        self.quarter_turns = (self.quarter_turns + 1) % 4;
        self.crop = self.crop.map(NormalizedRect::rotate_clockwise);
        self.bump_revision();
        self
    }

    #[must_use]
    pub fn rotate_counterclockwise(mut self) -> Self {
        self.quarter_turns = (self.quarter_turns + 3) % 4;
        self.crop = self.crop.map(NormalizedRect::rotate_counterclockwise);
        self.bump_revision();
        self
    }

    #[must_use]
    pub fn toggle_flip_horizontal(mut self) -> Self {
        self.flip_horizontal = !self.flip_horizontal;
        self.crop = self.crop.map(NormalizedRect::flip_horizontal);
        self.bump_revision();
        self
    }

    #[must_use]
    pub fn toggle_flip_vertical(mut self) -> Self {
        self.flip_vertical = !self.flip_vertical;
        self.crop = self.crop.map(NormalizedRect::flip_vertical);
        self.bump_revision();
        self
    }

    /// Updates the straighten angle.
    ///
    /// # Errors
    ///
    /// Returns [`GeometryError::InvalidStraighten`] when `degrees` is non-finite or outside the
    /// supported range.
    pub fn set_straighten(&mut self, degrees: f64) -> Result<(), GeometryError> {
        validate_straighten(degrees)?;
        if (self.straighten_degrees - degrees).abs() > f64::EPSILON {
            self.straighten_degrees = degrees;
            self.bump_revision();
        }
        Ok(())
    }

    /// Updates the straighten angle while preserving as much of the current crop as possible.
    ///
    /// # Errors
    ///
    /// Returns an error when the angle or current crop is invalid, or the adjusted crop cannot be
    /// represented.
    pub fn set_straighten_preserving_crop(
        &mut self,
        source_size: PixelSize,
        degrees: f64,
    ) -> Result<(), GeometryError> {
        self.set_crop_and_straighten(source_size, self.crop, degrees)
    }

    /// Updates the crop and straighten angle as one geometry operation.
    ///
    /// # Errors
    ///
    /// Returns an error when the angle or crop is invalid, or the crop cannot be fitted inside the
    /// rotated image.
    pub fn set_crop_and_straighten(
        &mut self,
        source_size: PixelSize,
        crop: Option<NormalizedRect>,
        degrees: f64,
    ) -> Result<(), GeometryError> {
        validate_straighten(degrees)?;
        if crop.is_some_and(|rect| !rect.is_valid()) {
            return Err(GeometryError::InvalidCrop);
        }

        let oriented_size = self.effective_dimensions(source_size);
        let next_crop = match crop {
            Some(crop) => Some(fit_crop_inside_rotation(oriented_size, crop, degrees)?),
            None if degrees.abs() > f64::EPSILON => Some(largest_centered_crop(
                oriented_size,
                oriented_size.aspect_ratio(),
                degrees,
            )?),
            None => None,
        };

        if (self.straighten_degrees - degrees).abs() > f64::EPSILON || self.crop != next_crop {
            self.straighten_degrees = degrees;
            self.crop = next_crop;
            self.bump_revision();
        }
        Ok(())
    }

    /// Updates or clears the normalized crop.
    ///
    /// # Errors
    ///
    /// Returns [`GeometryError::InvalidCrop`] when the supplied crop is outside normalized bounds.
    pub fn set_crop(&mut self, crop: Option<NormalizedRect>) -> Result<(), GeometryError> {
        if crop.is_some_and(|rect| !rect.is_valid()) {
            return Err(GeometryError::InvalidCrop);
        }
        if self.crop != crop {
            self.crop = crop;
            self.bump_revision();
        }
        Ok(())
    }

    /// Sets the largest centered crop matching a pixel aspect ratio.
    ///
    /// # Errors
    ///
    /// Returns an error when the aspect ratio or current straighten angle is invalid, or when the
    /// crop cannot be represented.
    pub fn set_centered_crop_for_aspect(
        &mut self,
        source_size: PixelSize,
        aspect_ratio: f64,
    ) -> Result<(), GeometryError> {
        let oriented_size = self.effective_dimensions(source_size);
        let crop = largest_centered_crop(oriented_size, aspect_ratio, self.straighten_degrees)?;
        self.set_crop(Some(crop))
    }

    #[must_use]
    pub const fn effective_dimensions(&self, source_size: PixelSize) -> PixelSize {
        if self.quarter_turns % 2 == 1 {
            source_size.swapped()
        } else {
            source_size
        }
    }

    #[must_use]
    pub fn reset(mut self) -> Self {
        let next_revision = self.revision.saturating_add(1);
        self = Self::default();
        self.revision = next_revision;
        self
    }

    const fn bump_revision(&mut self) {
        self.revision = self.revision.saturating_add(1);
    }
}

#[must_use]
pub fn hit_test_crop_handle(crop: NormalizedRect, point: [f64; 2], handle_radius: f64) -> Option<CropHandle> {
    if !crop.is_valid() || !is_finite_point(point) || !handle_radius.is_finite() || handle_radius <= 0.0 {
        return None;
    }

    let center = crop.center();
    let handles = [
        (CropHandle::NorthWest, [crop.left(), crop.top()]),
        (CropHandle::NorthEast, [crop.right(), crop.top()]),
        (CropHandle::SouthEast, [crop.right(), crop.bottom()]),
        (CropHandle::SouthWest, [crop.left(), crop.bottom()]),
        (CropHandle::North, [center[0], crop.top()]),
        (CropHandle::East, [crop.right(), center[1]]),
        (CropHandle::South, [center[0], crop.bottom()]),
        (CropHandle::West, [crop.left(), center[1]]),
    ];

    handles
        .into_iter()
        .find_map(|(handle, handle_point)| {
            (distance_squared(point, handle_point) <= square(handle_radius)).then_some(handle)
        })
        .or_else(|| crop.contains(point).then_some(CropHandle::Move))
}

/// Computes the largest centered crop for an aspect ratio and straighten angle.
///
/// # Errors
///
/// Returns an error when the aspect ratio or straighten angle is invalid, or the resulting crop
/// cannot be represented.
pub fn largest_centered_crop(
    oriented_size: PixelSize,
    aspect_ratio: f64,
    straighten_degrees: f64,
) -> Result<NormalizedRect, GeometryError> {
    if !aspect_ratio.is_finite() || aspect_ratio <= 0.0 {
        return Err(GeometryError::InvalidAspectRatio(aspect_ratio));
    }
    validate_straighten(straighten_degrees)?;

    let width = f64::from(oriented_size.width());
    let height = f64::from(oriented_size.height());
    let radians = straighten_degrees.abs().to_radians();
    let (sin, cos) = radians.sin_cos();

    let crop_height = (height / aspect_ratio.mul_add(sin, cos)).min(width / aspect_ratio.mul_add(cos, sin));
    let crop_width = aspect_ratio * crop_height;

    NormalizedRect::new(
        (width - crop_width) / (2.0 * width),
        (height - crop_height) / (2.0 * height),
        crop_width / width,
        crop_height / height,
    )
}

/// Reports whether a crop remains inside the image after straightening.
///
/// # Errors
///
/// Returns an error when the crop or straighten angle is invalid.
pub fn crop_fits_straighten(
    oriented_size: PixelSize,
    crop: NormalizedRect,
    straighten_degrees: f64,
) -> Result<bool, GeometryError> {
    if !crop.is_valid() {
        return Err(GeometryError::InvalidCrop);
    }
    validate_straighten(straighten_degrees)?;
    if straighten_degrees.abs() <= f64::EPSILON {
        return Ok(true);
    }

    let width = f64::from(oriented_size.width());
    let height = f64::from(oriented_size.height());
    let center_x = width / 2.0;
    let center_y = height / 2.0;
    let radians = -straighten_degrees.to_radians();
    let (sin, cos) = radians.sin_cos();

    Ok(crop_pixel_corners(crop, width, height).into_iter().all(|[x, y]| {
        let translated_x = x - center_x;
        let translated_y = y - center_y;
        let rotated_x = sin.mul_add(-translated_y, cos * translated_x) + center_x;
        let rotated_y = cos.mul_add(translated_y, sin * translated_x) + center_y;
        rotated_x >= -BOUNDS_EPSILON
            && rotated_x <= width + BOUNDS_EPSILON
            && rotated_y >= -BOUNDS_EPSILON
            && rotated_y <= height + BOUNDS_EPSILON
    }))
}

/// Shrinks a crop around its center until it fits the straightened image.
///
/// # Errors
///
/// Returns an error when the crop or straighten angle is invalid, or an intermediate crop cannot
/// be represented.
pub fn fit_crop_inside_rotation(
    oriented_size: PixelSize,
    crop: NormalizedRect,
    straighten_degrees: f64,
) -> Result<NormalizedRect, GeometryError> {
    if crop_fits_straighten(oriented_size, crop, straighten_degrees)? {
        return Ok(crop);
    }

    let smallest = crop.scaled_about_center(BOUNDS_EPSILON)?;
    if !crop_fits_straighten(oriented_size, smallest, straighten_degrees)? {
        return largest_centered_crop(
            oriented_size,
            crop.pixel_aspect_ratio(oriented_size),
            straighten_degrees,
        );
    }

    let mut low: f64 = 0.0;
    let mut high: f64 = 1.0;
    for _ in 0..CROP_FIT_ITERATIONS {
        let middle = f64::midpoint(low, high);
        let candidate = crop.scaled_about_center(middle.max(BOUNDS_EPSILON))?;
        if crop_fits_straighten(oriented_size, candidate, straighten_degrees)? {
            low = middle;
        } else {
            high = middle;
        }
    }
    crop.scaled_about_center(low.max(BOUNDS_EPSILON))
}

fn validate_straighten(degrees: f64) -> Result<(), GeometryError> {
    if degrees.is_finite() && degrees.abs() <= MAX_STRAIGHTEN_DEGREES {
        Ok(())
    } else {
        Err(GeometryError::InvalidStraighten(degrees))
    }
}

const fn is_finite_point(point: [f64; 2]) -> bool {
    point[0].is_finite() && point[1].is_finite()
}

fn distance_squared(left: [f64; 2], right: [f64; 2]) -> f64 {
    square(left[0] - right[0]) + square(left[1] - right[1])
}

fn square(value: f64) -> f64 {
    value * value
}

fn snap_coordinate(value: f64, threshold: f64) -> f64 {
    [0.0, 0.5, 1.0]
        .into_iter()
        .find(|target| (value - target).abs() <= threshold)
        .unwrap_or(value)
}

fn snap_translation_axis(position: f64, extent: f64, threshold: f64) -> f64 {
    let maximum = 1.0 - extent;
    let center_position = 0.5 - extent / 2.0;
    [0.0, center_position, maximum]
        .into_iter()
        .find(|target| (position - target).abs() <= threshold)
        .unwrap_or(position)
        .clamp(0.0, maximum)
}

fn minimum_locked_width(constraints: CropDragConstraints, normalized_aspect: f64) -> f64 {
    constraints.minimum_size[0].max(constraints.minimum_size[1] * normalized_aspect)
}

fn minimum_locked_height(constraints: CropDragConstraints, normalized_aspect: f64) -> f64 {
    constraints.minimum_size[1].max(constraints.minimum_size[0] / normalized_aspect)
}

fn clamp_locked_extent(desired: f64, minimum: f64, maximum: f64) -> Result<f64, GeometryError> {
    if maximum + BOUNDS_EPSILON < minimum {
        return Err(GeometryError::CropTooSmallForConstraints);
    }
    Ok(desired.clamp(minimum, maximum.max(minimum)))
}

fn crop_pixel_corners(crop: NormalizedRect, width: f64, height: f64) -> [[f64; 2]; 4] {
    [
        [crop.left() * width, crop.top() * height],
        [crop.right() * width, crop.top() * height],
        [crop.left() * width, crop.bottom() * height],
        [crop.right() * width, crop.bottom() * height],
    ]
}

#[derive(Debug, Error, PartialEq)]
pub enum GeometryError {
    #[error("crop rectangle must remain inside normalized image bounds")]
    InvalidCrop,
    #[error("crop pointer coordinates must be finite")]
    InvalidPointer,
    #[error("crop drag constraints are invalid")]
    InvalidCropConstraints,
    #[error("the available image area is smaller than the minimum crop constraints")]
    CropTooSmallForConstraints,
    #[error("quarter turns must be between 0 and 3, received {0}")]
    InvalidQuarterTurns(u8),
    #[error("straighten angle must be finite and between -45° and 45°, received {0}")]
    InvalidStraighten(f64),
    #[error("aspect ratio must be finite and greater than zero, received {0}")]
    InvalidAspectRatio(f64),
    #[error("pixel dimensions must be non-zero, received {width}×{height}")]
    InvalidDimensions { width: u32, height: u32 },
}

#[cfg(test)]
mod tests {
    use super::{
        CropDrag, CropDragConstraints, CropHandle, GeometryEdit, GeometryError, NormalizedRect, PixelSize,
        crop_fits_straighten, fit_crop_inside_rotation, hit_test_crop_handle, largest_centered_crop,
    };

    fn close(left: f64, right: f64) -> bool {
        (left - right).abs() < 1.0e-9
    }

    fn crop() -> Result<NormalizedRect, GeometryError> {
        NormalizedRect::new(0.2, 0.2, 0.6, 0.6)
    }

    #[test]
    fn quarter_turns_wrap_and_preserve_crop_pixels() -> Result<(), GeometryError> {
        let crop = NormalizedRect::new(0.1, 0.2, 0.3, 0.4)?;
        let mut edit = GeometryEdit::default();
        edit.set_crop(Some(crop))?;
        let edit = edit.rotate_clockwise();
        let rotated = edit.crop.ok_or(GeometryError::InvalidCrop)?;

        assert_eq!(edit.quarter_turns, 1);
        assert!(close(rotated.x, 0.4));
        assert!(close(rotated.y, 0.1));
        assert!(close(rotated.width, 0.4));
        assert!(close(rotated.height, 0.3));

        let edit = edit.rotate_clockwise().rotate_clockwise().rotate_clockwise();
        let restored = edit.crop.ok_or(GeometryError::InvalidCrop)?;
        assert_eq!(edit.quarter_turns, 0);
        assert!(close(restored.x, crop.x));
        assert!(close(restored.y, crop.y));
        assert!(close(restored.width, crop.width));
        assert!(close(restored.height, crop.height));
        Ok(())
    }

    #[test]
    fn flips_transform_existing_crop() -> Result<(), GeometryError> {
        let crop = NormalizedRect::new(0.1, 0.2, 0.3, 0.4)?;
        let mut edit = GeometryEdit::default();
        edit.set_crop(Some(crop))?;
        let edit = edit.toggle_flip_horizontal().toggle_flip_vertical();
        let transformed = edit.crop.ok_or(GeometryError::InvalidCrop)?;

        assert!(close(transformed.x, 0.6));
        assert!(close(transformed.y, 0.4));
        assert!(edit.flip_horizontal);
        assert!(edit.flip_vertical);
        Ok(())
    }

    #[test]
    fn centered_crop_matches_requested_ratio() -> Result<(), GeometryError> {
        let crop = largest_centered_crop(PixelSize::new(4000, 3000)?, 16.0 / 9.0, 0.0)?;
        let pixel_ratio = (crop.width * 4000.0) / (crop.height * 3000.0);

        assert!(close(pixel_ratio, 16.0 / 9.0));
        assert!(close(crop.width, 1.0));
        assert!(crop.height < 1.0);
        Ok(())
    }

    #[test]
    fn centered_crop_survives_quarter_turns() -> Result<(), GeometryError> {
        let source = PixelSize::new(80, 60)?;
        let mut edit = GeometryEdit::default().rotate_clockwise();
        edit.set_centered_crop_for_aspect(source, 1.0)?;
        let portrait_crop = edit.crop.ok_or(GeometryError::InvalidCrop)?;
        let portrait = edit.effective_dimensions(source);
        let portrait_ratio = portrait_crop.width * f64::from(portrait.width())
            / (portrait_crop.height * f64::from(portrait.height()));
        assert!(close(portrait_ratio, 1.0));

        let restored = edit.rotate_counterclockwise();
        let restored_crop = restored.crop.ok_or(GeometryError::InvalidCrop)?;
        let restored_size = restored.effective_dimensions(source);
        let restored_ratio = restored_crop.width * f64::from(restored_size.width())
            / (restored_crop.height * f64::from(restored_size.height()));
        assert!(close(restored_ratio, 1.0));
        Ok(())
    }

    #[test]
    fn fine_rotation_produces_valid_inner_crop() -> Result<(), GeometryError> {
        let crop = largest_centered_crop(PixelSize::new(6000, 4000)?, 3.0 / 2.0, 17.5)?;
        assert!(crop.is_valid());
        assert!(crop.width < 1.0);
        assert!(crop.height < 1.0);
        assert!(crop_fits_straighten(PixelSize::new(6000, 4000)?, crop, 17.5,)?);
        Ok(())
    }

    #[test]
    fn hit_testing_prioritizes_handles_before_move() -> Result<(), GeometryError> {
        let crop = crop()?;
        assert_eq!(
            hit_test_crop_handle(crop, [0.2, 0.2], 0.03),
            Some(CropHandle::NorthWest)
        );
        assert_eq!(
            hit_test_crop_handle(crop, [0.5, 0.2], 0.03),
            Some(CropHandle::North)
        );
        assert_eq!(
            hit_test_crop_handle(crop, [0.5, 0.5], 0.03),
            Some(CropHandle::Move)
        );
        assert_eq!(hit_test_crop_handle(crop, [0.05, 0.05], 0.03), None);
        Ok(())
    }

    #[test]
    fn moving_crop_clamps_and_snaps_to_center() -> Result<(), GeometryError> {
        let drag = CropDrag::new(
            NormalizedRect::new(0.1, 0.1, 0.4, 0.4)?,
            [0.3, 0.3],
            CropHandle::Move,
            CropDragConstraints::default(),
        )?;
        let centered = drag.update([0.5, 0.5])?;
        assert!(close(centered.x, 0.3));
        assert!(close(centered.y, 0.3));

        let clamped = drag.update([-10.0, -10.0])?;
        assert!(close(clamped.x, 0.0));
        assert!(close(clamped.y, 0.0));
        Ok(())
    }

    #[test]
    fn free_corner_drag_respects_minimum_size() -> Result<(), GeometryError> {
        let drag = CropDrag::new(
            crop()?,
            [0.2, 0.2],
            CropHandle::NorthWest,
            CropDragConstraints {
                minimum_size: [0.1, 0.1],
                snap_threshold: 0.0,
                ..CropDragConstraints::default()
            },
        )?;
        let resized = drag.update([0.79, 0.79])?;
        assert!(close(resized.width, 0.1));
        assert!(close(resized.height, 0.1));
        assert!(close(resized.right(), 0.8));
        assert!(close(resized.bottom(), 0.8));
        Ok(())
    }

    #[test]
    fn locked_corner_drag_preserves_pixel_aspect() -> Result<(), GeometryError> {
        let source = PixelSize::new(6000, 4000)?;
        let constraints = CropDragConstraints {
            locked_pixel_aspect: Some(16.0 / 9.0),
            source_pixel_aspect: source.aspect_ratio(),
            snap_threshold: 0.0,
            ..CropDragConstraints::default()
        };
        let drag = CropDrag::new(crop()?, [0.8, 0.8], CropHandle::SouthEast, constraints)?;
        let resized = drag.update([0.9, 0.72])?;
        assert!(close(resized.pixel_aspect_ratio(source), 16.0 / 9.0));
        assert!(close(resized.left(), 0.2));
        assert!(close(resized.top(), 0.2));
        Ok(())
    }

    #[test]
    fn locked_edge_drag_grows_around_opposite_axis_center() -> Result<(), GeometryError> {
        let constraints = CropDragConstraints {
            locked_pixel_aspect: Some(1.0),
            source_pixel_aspect: 1.0,
            snap_threshold: 0.0,
            ..CropDragConstraints::default()
        };
        let drag = CropDrag::new(crop()?, [0.8, 0.5], CropHandle::East, constraints)?;
        let resized = drag.update([0.9, 0.5])?;
        assert!(close(resized.width, resized.height));
        assert!(close(resized.center()[1], 0.5));
        assert!(close(resized.left(), 0.2));
        Ok(())
    }

    #[test]
    fn crop_edges_snap_to_canvas_and_center_guides() -> Result<(), GeometryError> {
        let drag = CropDrag::new(
            crop()?,
            [0.2, 0.5],
            CropHandle::West,
            CropDragConstraints {
                snap_threshold: 0.02,
                ..CropDragConstraints::default()
            },
        )?;
        let canvas = drag.update([0.01, 0.5])?;
        assert!(close(canvas.left(), 0.0));

        let center = drag.update([0.49, 0.5])?;
        assert!(close(center.left(), 0.5));
        Ok(())
    }

    #[test]
    fn arbitrary_crop_is_shrunk_to_fit_fine_rotation() -> Result<(), GeometryError> {
        let size = PixelSize::new(6000, 4000)?;
        let source = NormalizedRect::new(0.05, 0.05, 0.75, 0.75)?;
        assert!(!crop_fits_straighten(size, source, 21.0)?);

        let fitted = fit_crop_inside_rotation(size, source, 21.0)?;
        assert!(crop_fits_straighten(size, fitted, 21.0)?);
        assert!(fitted.width < source.width);
        assert!(close(
            fitted.pixel_aspect_ratio(size),
            source.pixel_aspect_ratio(size),
        ));
        Ok(())
    }

    #[test]
    fn straighten_preserving_crop_bumps_revision_once() -> Result<(), GeometryError> {
        let size = PixelSize::new(6000, 4000)?;
        let mut edit = GeometryEdit::default();
        edit.set_crop(Some(NormalizedRect::new(0.05, 0.05, 0.75, 0.75)?))?;
        let before = edit.revision;
        edit.set_straighten_preserving_crop(size, 18.0)?;

        assert_eq!(edit.revision, before + 1);
        assert!(crop_fits_straighten(
            edit.effective_dimensions(size),
            edit.crop.ok_or(GeometryError::InvalidCrop)?,
            edit.straighten_degrees,
        )?);
        Ok(())
    }

    #[test]
    fn crop_and_straighten_commit_is_atomic() -> Result<(), GeometryError> {
        let size = PixelSize::new(6000, 4000)?;
        let mut edit = GeometryEdit::default();
        let crop = NormalizedRect::new(0.1, 0.1, 0.7, 0.7)?;
        edit.set_crop_and_straighten(size, Some(crop), 12.0)?;

        assert_eq!(edit.revision, 1);
        assert!(crop_fits_straighten(
            edit.effective_dimensions(size),
            edit.crop.ok_or(GeometryError::InvalidCrop)?,
            edit.straighten_degrees,
        )?);
        edit.set_crop_and_straighten(size, edit.crop, edit.straighten_degrees)?;
        assert_eq!(edit.revision, 1);
        Ok(())
    }

    #[test]
    fn rejects_non_finite_geometry() -> Result<(), GeometryError> {
        let result = NormalizedRect::new(f64::NAN, 0.0, 1.0, 1.0);
        assert!(matches!(result, Err(GeometryError::InvalidCrop)));

        let result = largest_centered_crop(PixelSize::new(10, 10)?, f64::INFINITY, 0.0);
        assert!(matches!(result, Err(GeometryError::InvalidAspectRatio(_))));

        let result = CropDrag::new(
            crop()?,
            [0.5, 0.5],
            CropHandle::Move,
            CropDragConstraints {
                source_pixel_aspect: f64::NAN,
                ..CropDragConstraints::default()
            },
        );
        assert!(matches!(result, Err(GeometryError::InvalidCropConstraints)));
        Ok(())
    }
}
