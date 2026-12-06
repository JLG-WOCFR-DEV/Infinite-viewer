//! Native geometry for a vertically browsed, justified image list.
//!
//! The input is the ordered aspect-ratio metadata of the complete result, independent of texture
//! residency. Rendering, picking, page requests and keyboard navigation share these rectangles.

use std::ops::Range;

use crate::WorldRect;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridOptions {
    pub width: f64,
    pub target_height: f64,
    pub gap: f64,
    pub padding: f64,
}

impl Default for GridOptions {
    fn default() -> Self {
        Self {
            width: 1_024.0,
            target_height: 164.0,
            gap: 16.0,
            padding: 24.0,
        }
    }
}

impl GridOptions {
    fn normalized(self) -> Self {
        let width = finite_or(self.width, 1_024.0).clamp(1.0, 65_536.0);
        Self {
            width,
            target_height: finite_or(self.target_height, 164.0).clamp(32.0, 1_024.0),
            gap: finite_or(self.gap, 16.0).clamp(1.0, width.mul_add(0.25, 1.0)),
            padding: finite_or(self.padding, 24.0).clamp(0.0, width * 0.25),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GridRow {
    pub items: Range<usize>,
    pub top: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridAnchor {
    /// The caller maps this ordered position to an item identity when the result itself changes.
    pub index: usize,
    /// Item top relative to the viewport top, in logical pixels.
    pub screen_top: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GridDirection {
    Previous,
    Next,
    Up,
    Down,
    PageUp,
    PageDown,
    First,
    Last,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridNavigation {
    pub index: usize,
    /// Carry through successive vertical moves; clear on pointer or horizontal selection.
    pub intended_x: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GridLayout {
    options: GridOptions,
    rects: Vec<WorldRect>,
    rows: Vec<GridRow>,
    height: f64,
}

impl GridLayout {
    /// Build once per metadata, density or usable-width change, never once per frame or page.
    #[must_use]
    pub fn new(aspect_ratios: &[f64], options: GridOptions) -> Self {
        let options = options.normalized();
        let available = (-2.0_f64).mul_add(options.padding, options.width);
        let mut rects = Vec::with_capacity(aspect_ratios.len());
        let mut rows = Vec::new();
        let mut start = 0;
        let mut top = options.padding;
        while start < aspect_ratios.len() {
            let (end, ratio_sum, gaps) = row_end(aspect_ratios, start, available, options);
            let fitted_height = (available - gaps) / ratio_sum;
            // An incomplete last row must not magnify a lone thumbnail to the entire window.
            let height = if end == aspect_ratios.len() {
                fitted_height.min(options.target_height)
            } else {
                fitted_height
            };
            let mut left = options.padding;
            for &aspect in &aspect_ratios[start..end] {
                let width = valid_aspect(aspect) * height;
                rects.push(WorldRect {
                    min_x: left,
                    min_y: top,
                    max_x: left + width,
                    max_y: top + height,
                });
                left += width + options.gap;
            }
            rows.push(GridRow {
                items: start..end,
                top,
                height,
            });
            top += height + options.gap;
            start = end;
        }
        let height = rows
            .last()
            .map_or(0.0, |row| row.top + row.height + options.padding);
        Self {
            options,
            rects,
            rows,
            height,
        }
    }

    #[must_use]
    pub const fn options(&self) -> GridOptions {
        self.options
    }

    #[must_use]
    pub fn rects(&self) -> &[WorldRect] {
        &self.rects
    }

    #[must_use]
    pub fn rows(&self) -> &[GridRow] {
        &self.rows
    }

    #[must_use]
    pub const fn content_height(&self) -> f64 {
        self.height
    }

    #[must_use]
    pub fn clamp_scroll(&self, scroll: f64, viewport_height: f64) -> f64 {
        let max_scroll = (self.height - finite_or(viewport_height, 1.0).max(1.0)).max(0.0);
        finite_or(scroll, 0.0).clamp(0.0, max_scroll)
    }

    /// Ordered half-open item range intersecting a vertical window; O(log rows).
    #[must_use]
    pub fn visible_range(&self, top: f64, bottom: f64) -> Range<usize> {
        if !top.is_finite() || !bottom.is_finite() || bottom < top {
            return 0..0;
        }
        let first = self.rows.partition_point(|row| row.top + row.height < top);
        let end = self.rows.partition_point(|row| row.top <= bottom);
        if first >= end {
            let index = self
                .rows
                .get(first)
                .map_or(self.rects.len(), |row| row.items.start);
            return index..index;
        }
        self.rows[first].items.start..self.rows[end - 1].items.end
    }

    /// Capture the active item if visible, otherwise the first intersecting row's first item.
    #[must_use]
    pub fn anchor(&self, active: Option<usize>, scroll: f64, viewport_height: f64) -> Option<GridAnchor> {
        let visible = self.visible_range(scroll, scroll + viewport_height);
        let index = active
            .filter(|index| visible.contains(index))
            .unwrap_or(visible.start);
        self.rects.get(index).map(|rect| GridAnchor {
            index,
            screen_top: rect.min_y - scroll,
        })
    }

    #[must_use]
    pub fn restore_anchor(&self, anchor: GridAnchor, viewport_height: f64) -> f64 {
        let top = self
            .rects
            .get(anchor.index)
            .map_or(0.0, |rect| rect.min_y - anchor.screen_top);
        self.clamp_scroll(top, viewport_height)
    }

    /// Minimal reveal. A thumbnail taller than the viewport aligns its top only if outside the view.
    #[must_use]
    pub fn reveal(&self, index: usize, scroll: f64, viewport_height: f64) -> f64 {
        let Some(rect) = self.rects.get(index) else {
            return self.clamp_scroll(scroll, viewport_height);
        };
        let height = finite_or(viewport_height, 1.0).max(1.0);
        let margin = self.options.padding.min(height * 0.1);
        let next = if rect.min_y < scroll + margin {
            rect.min_y - margin
        } else if rect.max_y > scroll + height - margin {
            if rect.max_y - rect.min_y > (-2.0_f64).mul_add(margin, height) {
                rect.min_y - margin
            } else {
                rect.max_y - height + margin
            }
        } else {
            scroll
        };
        self.clamp_scroll(next, height)
    }

    /// Resolve on geometry rather than a fixed column count. No texture residency is consulted.
    #[must_use]
    pub fn navigate(
        &self,
        current: Option<usize>,
        direction: GridDirection,
        intended_x: Option<f64>,
        viewport_height: f64,
    ) -> Option<GridNavigation> {
        let last = self.rects.len().checked_sub(1)?;
        let Some(current) = current else {
            return Some(GridNavigation {
                index: if matches!(direction, GridDirection::Last) {
                    last
                } else {
                    0
                },
                intended_x: None,
            });
        };
        let current = current.min(last);
        let horizontal_target = match direction {
            GridDirection::Previous => Some(current.saturating_sub(1)),
            GridDirection::Next => Some((current + 1).min(last)),
            GridDirection::First => Some(0),
            GridDirection::Last => Some(last),
            _ => None,
        };
        if let Some(index) = horizontal_target {
            return Some(GridNavigation {
                index,
                intended_x: None,
            });
        }
        let row_index = self.rows.partition_point(|row| row.items.end <= current);
        let row = &self.rows[row_index];
        let rect = self.rects[current];
        let x = intended_x
            .filter(|x| x.is_finite())
            .unwrap_or_else(|| f64::midpoint(rect.min_x, rect.max_x));
        let target_row = match direction {
            GridDirection::Up => row_index.saturating_sub(1),
            GridDirection::Down => (row_index + 1).min(self.rows.len() - 1),
            GridDirection::PageUp | GridDirection::PageDown => {
                let delta = finite_or(viewport_height, 1.0).max(1.0);
                let center = row.height.mul_add(0.5, row.top);
                let target = if direction == GridDirection::PageUp {
                    center - delta
                } else {
                    center + delta
                };
                let next = self.nearest_row(target);
                if direction == GridDirection::PageUp {
                    next.min(row_index.saturating_sub(1))
                } else {
                    next.max((row_index + 1).min(self.rows.len() - 1))
                }
            }
            _ => row_index,
        };
        let index = if target_row == row_index {
            current
        } else {
            self.nearest_item(target_row, x)
        };
        Some(GridNavigation {
            index,
            intended_x: Some(x),
        })
    }

    fn nearest_row(&self, y: f64) -> usize {
        let after = self
            .rows
            .partition_point(|row| row.height.mul_add(0.5, row.top) < y);
        let next = after.min(self.rows.len() - 1);
        let previous = next.saturating_sub(1);
        let distance = |index: usize| (self.rows[index].height.mul_add(0.5, self.rows[index].top) - y).abs();
        if distance(previous) <= distance(next) {
            previous
        } else {
            next
        }
    }

    fn nearest_item(&self, row: usize, x: f64) -> usize {
        self.rows[row]
            .items
            .clone()
            .min_by(|&left, &right| {
                let distance = |index: usize| {
                    let rect = self.rects[index];
                    (f64::midpoint(rect.min_x, rect.max_x) - x).abs()
                };
                distance(left).total_cmp(&distance(right))
            })
            .unwrap_or(self.rows[row].items.start)
    }
}

fn row_end(aspects: &[f64], start: usize, available: f64, options: GridOptions) -> (usize, f64, f64) {
    let mut end = start + 1;
    let mut sum = valid_aspect(aspects[start]);
    let mut gaps = 0.0;
    while end < aspects.len() && (available - gaps) / sum > options.target_height {
        let next_sum = sum + valid_aspect(aspects[end]);
        let next_gaps = gaps + options.gap;
        if next_gaps >= available {
            break;
        }
        let current_error = ((available - gaps) / sum - options.target_height).abs();
        let next_height = (available - next_gaps) / next_sum;
        if next_height < options.target_height && current_error < (next_height - options.target_height).abs()
        {
            break;
        }
        sum = next_sum;
        gaps = next_gaps;
        end += 1;
    }
    (end, sum, gaps)
}

const fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

fn valid_aspect(value: f64) -> f64 {
    finite_or(value, 4.0 / 3.0).clamp(0.000_1, 10_000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 0.000_001, "{actual} != {expected}");
    }

    fn mixed_aspects(count: usize) -> Vec<f64> {
        [0.5, 1.5, 4.0, 1.0, 0.75, 2.0, 1.333_333]
            .into_iter()
            .cycle()
            .take(count)
            .collect()
    }

    #[test]
    fn justified_rows_cover_portrait_square_landscape_and_panorama() {
        let aspects = [0.5, 1.0, 1.5, 4.0]
            .into_iter()
            .cycle()
            .take(32)
            .collect::<Vec<_>>();
        let grid = GridLayout::new(&aspects, GridOptions::default());
        assert!(grid.rows.len() > 1);
        for row in grid.rows.iter().take(grid.rows.len() - 1) {
            near(grid.rects[row.items.start].min_x, grid.options.padding);
            near(
                grid.rects[row.items.end - 1].max_x,
                grid.options.width - grid.options.padding,
            );
        }
        for (index, aspect) in aspects.iter().enumerate() {
            let rect = grid.rects[index];
            near((rect.max_x - rect.min_x) / (rect.max_y - rect.min_y), *aspect);
        }
    }

    #[test]
    fn justified_rows_preserve_ratios_fill_width_and_keep_gaps() {
        let aspects = mixed_aspects(67);
        let grid = GridLayout::new(&aspects, GridOptions::default());
        assert!(
            grid.rows
                .windows(2)
                .any(|rows| rows[0].items.len() != rows[1].items.len())
        );
        for row in &grid.rows {
            near(grid.rects[row.items.start].min_x, grid.options.padding);
            if row.items.end != aspects.len() {
                near(
                    grid.rects[row.items.end - 1].max_x,
                    grid.options.width - grid.options.padding,
                );
            }
            for index in row.items.clone() {
                let rect = grid.rects[index];
                near(
                    (rect.max_x - rect.min_x) / (rect.max_y - rect.min_y),
                    aspects[index],
                );
                near(rect.min_y, row.top);
                near(rect.max_y - rect.min_y, row.height);
                if index > row.items.start {
                    near(rect.min_x - grid.rects[index - 1].max_x, grid.options.gap);
                }
            }
        }
        for rows in grid.rows.windows(2) {
            near(rows[1].top - rows[0].top - rows[0].height, grid.options.gap);
        }
    }

    #[test]
    fn sparse_last_row_does_not_stretch_or_center_thumbnails() {
        let grid = GridLayout::new(&[0.5, 1.5], GridOptions::default());
        assert_eq!(grid.rows.len(), 1);
        near(grid.rows[0].height, 164.0);
        near(grid.rects[0].min_x, 24.0);
        assert!(grid.rects[1].max_x < 1_000.0);
    }

    #[test]
    fn extreme_aspects_and_narrow_windows_have_finite_positive_nonoverlapping_rects() {
        for width in [1.0, 20.0, 100.0, 1_024.0, 65_536.0] {
            let grid = GridLayout::new(
                &[0.000_1, 10_000.0, f64::NAN, -1.0, f64::INFINITY],
                GridOptions {
                    width,
                    ..GridOptions::default()
                },
            );
            for rect in &grid.rects {
                assert!(rect.max_x.is_finite() && rect.max_y.is_finite());
                assert!(rect.max_x > rect.min_x && rect.max_y > rect.min_y);
                assert!(rect.min_x >= 0.0 && rect.max_x <= width + 0.000_001);
            }
            for (index, rect) in grid.rects.iter().enumerate() {
                assert!(
                    grid.rects[index + 1..]
                        .iter()
                        .all(|other| !rect.intersects(*other))
                );
            }
        }
    }

    #[test]
    fn empty_and_invalid_options_remain_bounded() {
        let grid = GridLayout::new(
            &[],
            GridOptions {
                width: f64::NAN,
                gap: f64::NEG_INFINITY,
                target_height: 0.0,
                padding: -99.0,
            },
        );
        assert_eq!(grid.rows, []);
        near(grid.content_height(), 0.0);
        assert_eq!(grid.visible_range(0.0, 1_000.0), 0..0);
        assert!(grid.navigate(None, GridDirection::Next, None, 500.0).is_none());
        near(grid.clamp_scroll(99.0, 500.0), 0.0);
    }

    #[test]
    fn navigation_direction_uses_camel_case_wire_names() -> Result<(), serde_json::Error> {
        assert_eq!(serde_json::to_string(&GridDirection::PageUp)?, "\"pageUp\"");
        assert_eq!(
            serde_json::from_str::<GridDirection>("\"pageDown\"")?,
            GridDirection::PageDown
        );
        Ok(())
    }

    #[test]
    fn width_and_density_reflow_while_restoring_the_visible_active_anchor() -> Result<(), &'static str> {
        let aspects = mixed_aspects(500);
        let before = GridLayout::new(&aspects, GridOptions::default());
        let scroll = before.rects[130].min_y - 75.0;
        let anchor = before.anchor(Some(130), scroll, 500.0).ok_or("visible anchor")?;
        assert_eq!(anchor.index, 130);
        near(anchor.screen_top, 75.0);
        for options in [
            GridOptions {
                width: 1_240.0,
                ..GridOptions::default()
            },
            GridOptions {
                target_height: 100.0,
                ..GridOptions::default()
            },
        ] {
            let after = GridLayout::new(&aspects, options);
            assert_ne!(before.rows[0].items, after.rows[0].items);
            let restored = after.restore_anchor(anchor, 500.0);
            near(after.rects[130].min_y - restored, 75.0);
        }
        let fallback = before
            .anchor(Some(499), scroll, 500.0)
            .ok_or("visible fallback")?;
        assert_ne!(fallback.index, 499);
        assert!(
            before
                .visible_range(scroll, scroll + 500.0)
                .contains(&fallback.index)
        );
        Ok(())
    }

    #[test]
    fn vertical_navigation_retains_intended_x_across_unequal_rows_and_reverses() -> Result<(), &'static str> {
        let grid = GridLayout::new(&mixed_aspects(200), GridOptions::default());
        let start = grid.rows[1].items.end - 1;
        let down = grid
            .navigate(Some(start), GridDirection::Down, None, 500.0)
            .ok_or("down")?;
        assert!(grid.rows[2].items.contains(&down.index));
        let again = grid
            .navigate(Some(down.index), GridDirection::Down, down.intended_x, 500.0)
            .ok_or("down again")?;
        near(again.intended_x.ok_or("x")?, down.intended_x.ok_or("x")?);
        let back = grid
            .navigate(Some(down.index), GridDirection::Up, down.intended_x, 500.0)
            .ok_or("up")?;
        assert_eq!(back.index, start);
        let horizontal = grid
            .navigate(Some(down.index), GridDirection::Next, down.intended_x, 500.0)
            .ok_or("next")?;
        assert!(horizontal.intended_x.is_none());
        assert_eq!(horizontal.index, down.index + 1);
        Ok(())
    }

    #[test]
    fn page_and_boundary_navigation_span_the_complete_result() -> Result<(), &'static str> {
        let grid = GridLayout::new(&mixed_aspects(50_000), GridOptions::default());
        let page = grid
            .navigate(Some(0), GridDirection::PageDown, None, 600.0)
            .ok_or("page")?;
        assert!(grid.rects[page.index].min_y > 300.0);
        assert!(grid.rects[page.index].min_y < 900.0);
        let last = grid
            .navigate(Some(page.index), GridDirection::Last, None, 600.0)
            .ok_or("last")?;
        assert_eq!(last.index, 49_999);
        assert_eq!(
            grid.navigate(Some(last.index), GridDirection::Down, None, 600.0)
                .ok_or("edge")?
                .index,
            last.index
        );
        assert_eq!(
            grid.navigate(Some(0), GridDirection::Previous, None, 600.0)
                .ok_or("edge")?
                .index,
            0
        );
        assert_eq!(
            grid.navigate(None, GridDirection::Next, None, 600.0)
                .ok_or("initial")?
                .index,
            0
        );
        Ok(())
    }

    #[test]
    fn visibility_uses_rows_and_is_independent_of_resident_pages() {
        let grid = GridLayout::new(&mixed_aspects(50_000), GridOptions::default());
        let row = &grid.rows[400];
        assert_eq!(
            grid.visible_range(row.top + 1.0, row.top + row.height - 1.0),
            row.items
        );
        let gap = row.top + row.height + 1.0;
        assert!(grid.visible_range(gap, gap + 1.0).is_empty());
        assert!(
            grid.visible_range(grid.height + 1.0, grid.height + 500.0)
                .is_empty()
        );
        assert!(grid.visible_range(f64::NAN, 10.0).is_empty());
    }

    #[test]
    fn reveal_is_minimal_and_scroll_is_bounded_at_both_ends() {
        let grid = GridLayout::new(&mixed_aspects(500), GridOptions::default());
        near(grid.reveal(0, 0.0, 500.0), 0.0);
        let index = grid.rows[30].items.start;
        let visible = grid.rects[index].min_y - 30.0;
        near(grid.reveal(index, visible, 500.0), visible);
        let reveal = grid.reveal(index, 0.0, 500.0);
        near(reveal, grid.rects[index].max_y - 500.0 + grid.options.padding);
        near(grid.clamp_scroll(-100.0, 500.0), 0.0);
        near(grid.clamp_scroll(f64::MAX, 500.0), grid.height - 500.0);
    }
}
