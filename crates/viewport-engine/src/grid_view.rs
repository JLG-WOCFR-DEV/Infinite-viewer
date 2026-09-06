//! Ordered Grid result with identity-stable anchors, independent of texture residency.
//!
//! `GridLayout` speaks in indices. This view maps those indices to location keys so a rename,
//! filter revision or renderer rebuild can restore the same thumbnail rather than the old slot.

use super::{GridAnchor, GridDirection, GridLayout, GridNavigation, GridOptions};

#[derive(Debug, Clone, PartialEq)]
pub struct GridIdentityAnchor {
    pub location_key: String,
    pub screen_top: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GridView {
    identities: Vec<String>,
    aspects: Vec<f64>,
    layout: GridLayout,
    intended_x: Option<f64>,
}

impl GridView {
    #[must_use]
    pub fn new(identities: Vec<String>, aspects: Vec<f64>, options: GridOptions) -> Self {
        let (identities, aspects) = aligned_result(identities, aspects);
        let layout = GridLayout::new(&aspects, options);
        Self {
            identities,
            aspects,
            layout,
            intended_x: None,
        }
    }

    #[must_use]
    pub const fn layout(&self) -> &GridLayout {
        &self.layout
    }

    #[must_use]
    pub fn identities(&self) -> &[String] {
        &self.identities
    }

    #[must_use]
    pub fn index_of(&self, location_key: &str) -> Option<usize> {
        self.identities
            .iter()
            .position(|identity| identity == location_key)
    }

    #[must_use]
    pub fn identity_at(&self, index: usize) -> Option<&str> {
        self.identities.get(index).map(String::as_str)
    }

    #[must_use]
    pub fn capture_anchor(
        &self,
        active_identity: Option<&str>,
        scroll: f64,
        viewport_height: f64,
    ) -> Option<GridIdentityAnchor> {
        let active = active_identity.and_then(|identity| self.index_of(identity));
        let anchor = self.layout.anchor(active, scroll, viewport_height)?;
        Some(GridIdentityAnchor {
            location_key: self.identity_at(anchor.index)?.to_owned(),
            screen_top: anchor.screen_top,
        })
    }

    #[must_use]
    pub fn restore_anchor(&self, anchor: &GridIdentityAnchor, viewport_height: f64) -> f64 {
        self.index_of(&anchor.location_key).map_or_else(
            || self.layout.clamp_scroll(0.0, viewport_height),
            |index| {
                self.layout.restore_anchor(
                    GridAnchor {
                        index,
                        screen_top: anchor.screen_top,
                    },
                    viewport_height,
                )
            },
        )
    }

    /// Rebuild geometry after density or usable-width changes, keeping the same identity on screen.
    pub fn reflow(
        &mut self,
        options: GridOptions,
        viewport_height: f64,
        scroll: f64,
        active_identity: Option<&str>,
    ) -> f64 {
        let anchor = self.capture_anchor(active_identity, scroll, viewport_height);
        self.layout = GridLayout::new(&self.aspects, options);
        restore_or_keep_scroll(self, anchor.as_ref(), scroll, viewport_height)
    }

    /// Replace the ordered result. Same collection/filter keeps the identity; a new result starts
    /// at the origin. Missing identities keep the previous scroll, clamped.
    pub fn replace_result(
        &mut self,
        identities: Vec<String>,
        aspects: Vec<f64>,
        options: GridOptions,
        viewport_height: f64,
        scroll: f64,
        active_identity: Option<&str>,
        preserve_scroll_identity: bool,
    ) -> f64 {
        let anchor = self.capture_anchor(active_identity, scroll, viewport_height);
        let (identities, aspects) = aligned_result(identities, aspects);
        self.identities = identities;
        self.aspects = aspects;
        self.layout = GridLayout::new(&self.aspects, options);
        self.intended_x = None;
        if !preserve_scroll_identity {
            return self.layout.clamp_scroll(0.0, viewport_height);
        }
        restore_or_keep_scroll(self, anchor.as_ref(), scroll, viewport_height)
    }

    pub const fn clear_intended_x(&mut self) {
        self.intended_x = None;
    }

    #[must_use]
    pub fn navigate(
        &mut self,
        current_identity: Option<&str>,
        direction: GridDirection,
        viewport_height: f64,
    ) -> Option<GridNavigation> {
        let current = current_identity.and_then(|identity| self.index_of(identity));
        let intended_x = match direction {
            GridDirection::Up | GridDirection::Down | GridDirection::PageUp | GridDirection::PageDown => {
                self.intended_x
            }
            _ => None,
        };
        let navigation = self
            .layout
            .navigate(current, direction, intended_x, viewport_height)?;
        self.intended_x = navigation.intended_x;
        Some(navigation)
    }
}

fn aligned_result(mut identities: Vec<String>, mut aspects: Vec<f64>) -> (Vec<String>, Vec<f64>) {
    let len = identities.len().min(aspects.len());
    identities.truncate(len);
    aspects.truncate(len);
    (identities, aspects)
}

fn restore_or_keep_scroll(
    view: &GridView,
    anchor: Option<&GridIdentityAnchor>,
    previous_scroll: f64,
    viewport_height: f64,
) -> f64 {
    match anchor {
        Some(anchor) if view.index_of(&anchor.location_key).is_some() => {
            view.restore_anchor(anchor, viewport_height)
        }
        _ => view.layout.clamp_scroll(previous_scroll, viewport_height),
    }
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

    fn keys(count: usize) -> Vec<String> {
        (0..count).map(|index| format!("item-{index}")).collect()
    }

    fn view(count: usize) -> GridView {
        GridView::new(keys(count), mixed_aspects(count), GridOptions::default())
    }

    #[test]
    fn reorder_translates_the_anchor_by_identity_not_slot() {
        let mut grid = view(200);
        let scroll = grid.layout.rects()[80].min_y - 40.0;
        let after_keys: Vec<String> = (0..200).rev().map(|index| format!("item-{index}")).collect();
        let restored = grid.replace_result(
            after_keys,
            mixed_aspects(200),
            GridOptions::default(),
            500.0,
            scroll,
            Some("item-80"),
            true,
        );
        assert_eq!(grid.index_of("item-80"), Some(119));
        near(grid.layout.rects()[119].min_y - restored, 40.0);
    }

    #[test]
    fn missing_identity_keeps_the_previous_scroll() {
        let mut grid = view(80);
        let scroll = grid.layout.rects()[40].min_y - 20.0;
        let restored = grid.replace_result(
            keys(80).into_iter().filter(|key| key != "item-40").collect(),
            mixed_aspects(79),
            GridOptions::default(),
            400.0,
            scroll,
            Some("item-40"),
            true,
        );
        near(restored, grid.layout.clamp_scroll(scroll, 400.0));
        assert!(grid.index_of("item-40").is_none());
    }

    #[test]
    fn a_new_filter_or_library_does_not_reuse_the_old_scroll() {
        let mut grid = view(40);
        let scroll = grid.layout.rects()[20].min_y;
        let restored = grid.replace_result(
            (1_000..1_040).map(|index| format!("other-{index}")).collect(),
            mixed_aspects(40),
            GridOptions::default(),
            500.0,
            scroll,
            Some("item-20"),
            false,
        );
        near(restored, 0.0);
    }

    #[test]
    fn height_only_resize_keeps_the_identity_screen_offset() -> Result<(), &'static str> {
        let grid = view(300);
        let scroll = grid.layout.rects()[90].min_y - 55.0;
        let anchor = grid
            .capture_anchor(Some("item-90"), scroll, 480.0)
            .ok_or("anchor")?;
        near(anchor.screen_top, 55.0);
        let restored = grid.restore_anchor(&anchor, 820.0);
        near(grid.layout.rects()[90].min_y - restored, 55.0);
        near(
            grid.layout.options().width,
            GridLayout::new(&mixed_aspects(300), GridOptions::default())
                .options()
                .width,
        );
        Ok(())
    }

    #[test]
    fn width_reflow_finds_the_same_identity_at_the_previous_offset() -> Result<(), &'static str> {
        let mut grid = view(400);
        let scroll = grid.layout.rects()[150].min_y - 30.0;
        let restored = grid.reflow(
            GridOptions {
                width: 1_280.0,
                ..GridOptions::default()
            },
            500.0,
            scroll,
            Some("item-150"),
        );
        let index = grid.index_of("item-150").ok_or("identity")?;
        near(grid.layout.rects()[index].min_y - restored, 30.0);
        assert_ne!(
            grid.layout.rows()[0].items.len(),
            GridLayout::new(&mixed_aspects(400), GridOptions::default()).rows()[0]
                .items
                .len()
        );
        Ok(())
    }

    #[test]
    fn vertical_navigation_uses_geometry_and_retains_intended_x() -> Result<(), &'static str> {
        let mut grid = view(200);
        let start = grid.layout.rows()[1].items.end - 1;
        let identity = grid.identity_at(start).ok_or("start")?.to_owned();
        let down = grid
            .navigate(Some(&identity), GridDirection::Down, 500.0)
            .ok_or("down")?;
        assert!(grid.layout.rows()[2].items.contains(&down.index));
        let down_id = grid.identity_at(down.index).ok_or("down id")?.to_owned();
        let again = grid
            .navigate(Some(&down_id), GridDirection::Down, 500.0)
            .ok_or("again")?;
        near(again.intended_x.ok_or("x")?, down.intended_x.ok_or("x")?);
        let back = grid
            .navigate(Some(&down_id), GridDirection::Up, 500.0)
            .ok_or("up")?;
        assert_eq!(back.index, start);
        grid.clear_intended_x();
        let horizontal = grid
            .navigate(Some(&down_id), GridDirection::Next, 500.0)
            .ok_or("next")?;
        assert!(horizontal.intended_x.is_none());
        Ok(())
    }

    #[test]
    fn page_and_bounds_span_the_complete_identity_list() -> Result<(), &'static str> {
        let mut grid = view(5_000);
        let page = grid
            .navigate(Some("item-0"), GridDirection::PageDown, 600.0)
            .ok_or("page")?;
        assert!(page.index > 0);
        let page_id = grid.identity_at(page.index).ok_or("page id")?.to_owned();
        let last = grid
            .navigate(Some(&page_id), GridDirection::Last, 600.0)
            .ok_or("last")?;
        assert_eq!(last.index, 4_999);
        assert_eq!(grid.identity_at(last.index), Some("item-4999"));
        assert_eq!(
            grid.navigate(Some("item-4999"), GridDirection::Down, 600.0)
                .ok_or("edge")?
                .index,
            4_999
        );
        Ok(())
    }

    #[test]
    fn identity_anchor_survives_a_fifty_thousand_item_reorder() {
        let mut grid = view(50_000);
        let scroll = grid.layout.rects()[12_000].min_y - 36.0;
        let mut after_keys = keys(50_000);
        after_keys.swap(12_000, 40_000);
        let restored = grid.replace_result(
            after_keys,
            mixed_aspects(50_000),
            GridOptions::default(),
            720.0,
            scroll,
            Some("item-12000"),
            true,
        );
        assert_eq!(grid.index_of("item-12000"), Some(40_000));
        near(grid.layout.rects()[40_000].min_y - restored, 36.0);
    }
}
