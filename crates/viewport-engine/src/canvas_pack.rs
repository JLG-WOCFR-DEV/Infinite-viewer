//! Deterministic Canvas placement with a stable neighbour margin.
//!
//! Rectangles keep their displayed size. The solver only translates them, and only inside a
//! spatial neighbourhood, so a camera move or a distant cluster is left alone.

use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;

use super::{SceneNode, SpatialHash, WorldRect};

/// Canvas-space gap kept between displayed edges after a drop, import or restore.
pub const CANVAS_GAP: f64 = 24.0;
/// Row width used by the initial Canvas composition.
pub const CANVAS_FLOW_ROW_WIDTH: f64 = 1_600.0;
/// Target displayed height for an unpositioned Canvas item, before extreme ratios expand width.
pub const CANVAS_TARGET_HEIGHT: f64 = 164.0;

const MAX_SEPARATION_ITERS: u32 = 80;
const OVERLAP_EPSILON: f64 = 1e-6;

#[derive(Debug, Clone, PartialEq)]
pub struct CanvasPackedItem {
    pub id: String,
    pub bounds: WorldRect,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CanvasLayoutInput {
    pub id: String,
    pub aspect: f64,
    pub bounds: Option<WorldRect>,
}

#[must_use]
pub fn pack_canvas_flow(sizes: &[(String, f64, f64)], gap: f64, row_width: f64) -> Vec<CanvasPackedItem> {
    let gap = finite_or(gap, CANVAS_GAP).max(0.0);
    let row_width = finite_or(row_width, CANVAS_FLOW_ROW_WIDTH).max(1.0);
    let mut items = Vec::with_capacity(sizes.len());
    let mut cursor_x = 0.0;
    let mut cursor_y = 0.0;
    let mut row_height = 0.0;
    for (id, width, height) in sizes {
        let width = finite_or(*width, 1.0).max(1.0);
        let height = finite_or(*height, 1.0).max(1.0);
        if cursor_x > 0.0 && cursor_x + width > row_width {
            cursor_x = 0.0;
            cursor_y += row_height + gap;
            row_height = 0.0;
        }
        items.push(CanvasPackedItem {
            id: id.clone(),
            bounds: WorldRect {
                min_x: cursor_x,
                min_y: cursor_y,
                max_x: cursor_x + width,
                max_y: cursor_y + height,
            },
        });
        cursor_x += width + gap;
        row_height = row_height.max(height);
    }
    center_on_origin(items)
}

/// Push neighbours so inflated rectangles of `gap / 2` no longer overlap.
/// Pinned identities keep their translation; only the neighbourhood of those pins is rewritten.
#[must_use]
pub fn resolve_canvas_neighborhood<S: BuildHasher>(
    items: &[CanvasPackedItem],
    pinned_ids: &HashSet<String, S>,
    gap: f64,
) -> Vec<CanvasPackedItem> {
    if items.len() < 2 {
        return items.to_vec();
    }
    let gap = finite_or(gap, CANVAS_GAP).max(0.0);
    let mut next = items.to_vec();
    let neighbourhood = neighbourhood_indices(items, pinned_ids, gap);
    if neighbourhood.len() < 2 {
        return next;
    }
    for _ in 0..MAX_SEPARATION_ITERS {
        if !separate_once(&mut next, &neighbourhood, pinned_ids, gap) {
            break;
        }
    }
    next
}

#[must_use]
pub fn canvas_display_size(aspect: f64) -> (f64, f64) {
    let aspect = finite_or(aspect, 4.0 / 3.0).clamp(0.05, 40.0);
    let max_height = CANVAS_TARGET_HEIGHT;
    let max_width = CANVAS_TARGET_HEIGHT * 2.5;
    if aspect >= max_width / max_height {
        (max_width, max_width / aspect)
    } else {
        (max_height * aspect, max_height)
    }
}

/// Compose persisted Canvas rectangles with a flow pack for identities that still lack a rect.
///
/// Camera motion is not an input. Distant persisted clusters stay put. A catalogue that already
/// has rectangles is restored per inflated-overlap component instead of being returned as-is.
/// Missing items are inserted beside the occupied union, then the insertion neighbourhood is
/// separated.
#[must_use]
pub fn layout_canvas_items(inputs: &[CanvasLayoutInput], gap: f64) -> Vec<CanvasPackedItem> {
    let gap = finite_or(gap, CANVAS_GAP).max(0.0);
    let mut positioned = Vec::new();
    let mut unpositioned = Vec::new();
    for input in inputs {
        if let Some(bounds) = input.bounds {
            positioned.push(CanvasPackedItem {
                id: input.id.clone(),
                bounds,
            });
        } else {
            let (width, height) = canvas_display_size(input.aspect);
            unpositioned.push((input.id.clone(), width, height));
        }
    }
    if unpositioned.is_empty() {
        return restore_overlapping_canvas_items(&positioned, gap);
    }
    let packed = pack_canvas_flow(&unpositioned, gap, CANVAS_FLOW_ROW_WIDTH);
    if positioned.is_empty() {
        return packed;
    }
    let incoming_ids = packed.iter().map(|item| item.id.clone()).collect::<HashSet<_>>();
    let combined = place_group_beside(&positioned, packed, gap);
    resolve_canvas_neighborhood(&combined, &incoming_ids, gap)
}

/// After a drop, keep the dragged identities pinned, compact the origin hole, then separate the
/// destination neighbourhood. Distant clusters stay outside the spatial query.
#[must_use]
pub fn resolve_canvas_drop<S: BuildHasher>(
    items: &[CanvasPackedItem],
    pinned_ids: &HashSet<String, S>,
    origin_bounds: Option<WorldRect>,
    gap: f64,
) -> Vec<CanvasPackedItem> {
    let gap = finite_or(gap, CANVAS_GAP).max(0.0);
    let mut next = items.to_vec();
    if let Some(origin) = origin_bounds {
        let query = origin.expanded(gap);
        let movable = next
            .iter()
            .filter(|item| !pinned_ids.contains(&item.id) && item.bounds.intersects(query))
            .map(|item| item.id.clone())
            .collect::<HashSet<_>>();
        if movable.len() >= 2 {
            next = compact_movable(&next, &movable, gap);
        }
    }
    resolve_canvas_neighborhood(&next, pinned_ids, gap)
}

#[must_use]
pub fn canvas_gaps_satisfied(items: &[CanvasPackedItem], gap: f64) -> bool {
    let gap = finite_or(gap, CANVAS_GAP).max(0.0);
    items.iter().enumerate().all(|(index, item)| {
        items
            .iter()
            .skip(index + 1)
            .all(|other| inflated_overlap(item.bounds, other.bounds, gap).is_none())
    })
}

fn center_on_origin(mut items: Vec<CanvasPackedItem>) -> Vec<CanvasPackedItem> {
    let Some(first) = items.first() else {
        return items;
    };
    let mut min_x = first.bounds.min_x;
    let mut min_y = first.bounds.min_y;
    let mut max_x = first.bounds.max_x;
    let mut max_y = first.bounds.max_y;
    for item in items.iter().skip(1) {
        min_x = min_x.min(item.bounds.min_x);
        min_y = min_y.min(item.bounds.min_y);
        max_x = max_x.max(item.bounds.max_x);
        max_y = max_y.max(item.bounds.max_y);
    }
    let delta_x = -f64::midpoint(min_x, max_x);
    let delta_y = -f64::midpoint(min_y, max_y);
    for item in &mut items {
        item.bounds = item.bounds.translated(delta_x, delta_y);
    }
    items
}

/// Separate persisted overlaps inside each inflated-overlap component.
///
/// Empty pins on the whole catalogue would translate every cluster. Restore only rewrites
/// components with at least two members, so a distant board stays put and a camera pan is a no-op.
fn restore_overlapping_canvas_items(items: &[CanvasPackedItem], gap: f64) -> Vec<CanvasPackedItem> {
    if items.len() < 2 {
        return items.to_vec();
    }
    let mut next = items.to_vec();
    let empty_pins = HashSet::<String>::new();
    for component in overlapping_components(items, gap) {
        if component.len() < 2 {
            continue;
        }
        let subset = component
            .iter()
            .map(|&index| next[index].clone())
            .collect::<Vec<_>>();
        let resolved = resolve_canvas_neighborhood(&subset, &empty_pins, gap);
        for (resolved_item, &index) in resolved.into_iter().zip(&component) {
            next[index] = resolved_item;
        }
    }
    next
}

fn overlapping_components(items: &[CanvasPackedItem], gap: f64) -> Vec<Vec<usize>> {
    let count = items.len();
    let mut parent = (0..count).collect::<Vec<_>>();
    let nodes = items
        .iter()
        .enumerate()
        .map(|(index, item)| SceneNode {
            id: u64::try_from(index).unwrap_or(u64::MAX),
            bounds: item.bounds.expanded(gap * 0.5),
            z_index: 0.0,
        })
        .collect::<Vec<_>>();
    let mut hash = SpatialHash::new((gap * 2.0).max(64.0));
    hash.rebuild(&nodes);
    let mut found = Vec::new();
    for (index, item) in items.iter().enumerate() {
        hash.query_into(&nodes, item.bounds.expanded(gap * 0.5), &mut found);
        for &other in &found {
            if other <= index {
                continue;
            }
            if inflated_overlap(items[index].bounds, items[other].bounds, gap).is_some() {
                union_index(&mut parent, index, other);
            }
        }
    }
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for index in 0..count {
        groups
            .entry(find_index(&mut parent, index))
            .or_default()
            .push(index);
    }
    let mut components = groups.into_values().collect::<Vec<_>>();
    for component in &mut components {
        component.sort_unstable();
    }
    components.sort_unstable_by_key(|component| component.first().copied().unwrap_or(0));
    components
}

fn find_index(parent: &mut [usize], mut index: usize) -> usize {
    while parent[index] != index {
        parent[index] = parent[parent[index]];
        index = parent[index];
    }
    index
}

fn union_index(parent: &mut [usize], left: usize, right: usize) {
    let left_root = find_index(parent, left);
    let right_root = find_index(parent, right);
    if left_root == right_root {
        return;
    }
    if left_root < right_root {
        parent[right_root] = left_root;
    } else {
        parent[left_root] = right_root;
    }
}

fn neighbourhood_indices<S: BuildHasher>(
    items: &[CanvasPackedItem],
    pinned_ids: &HashSet<String, S>,
    gap: f64,
) -> Vec<usize> {
    if pinned_ids.is_empty() {
        return (0..items.len()).collect();
    }
    let mut search = None;
    for item in items {
        if !pinned_ids.contains(&item.id) {
            continue;
        }
        search = Some(search.map_or(item.bounds, |bounds| union(bounds, item.bounds)));
    }
    let Some(search) = search else {
        return Vec::new();
    };
    let reach = items
        .iter()
        .filter(|item| pinned_ids.contains(&item.id))
        .fold(gap * 4.0, |reach, item| {
            reach.max(gap.mul_add(2.0, item.bounds.width().max(item.bounds.height())))
        });
    let query = search.expanded(reach);
    // This index would be built for one query and immediately discarded. Scan
    // once instead of allocating buckets for every rectangle in the scene;
    // enumeration preserves the solver's original ascending candidate order.
    items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| item.bounds.intersects(query).then_some(index))
        .collect()
}

fn separate_once<S: BuildHasher>(
    items: &mut [CanvasPackedItem],
    neighbourhood: &[usize],
    pinned_ids: &HashSet<String, S>,
    gap: f64,
) -> bool {
    let mut pairs = Vec::new();
    for (offset, &left) in neighbourhood.iter().enumerate() {
        for &right in neighbourhood.iter().skip(offset + 1) {
            let Some((overlap_x, overlap_y)) = inflated_overlap(items[left].bounds, items[right].bounds, gap)
            else {
                continue;
            };
            pairs.push((
                items[left].id.clone(),
                items[right].id.clone(),
                left,
                right,
                overlap_x,
                overlap_y,
            ));
        }
    }
    if pairs.is_empty() {
        return false;
    }
    pairs.sort_unstable_by(|left, right| left.0.cmp(&right.0).then_with(|| left.1.cmp(&right.1)));
    let mut translations: HashMap<usize, [f64; 2]> = HashMap::new();
    if let Some(obstacle) = pinned_union(items, neighbourhood, pinned_ids) {
        for &index in neighbourhood {
            if pinned_ids.contains(&items[index].id) {
                continue;
            }
            let [delta_x, delta_y] = translation_to_clear(items[index].bounds, obstacle, gap);
            if delta_x.abs() > OVERLAP_EPSILON || delta_y.abs() > OVERLAP_EPSILON {
                add_translation(&mut translations, index, delta_x, delta_y);
            }
        }
    }
    for (_, _, left, right, overlap_x, overlap_y) in pairs {
        let left_pinned = pinned_ids.contains(&items[left].id);
        let right_pinned = pinned_ids.contains(&items[right].id);
        if left_pinned || right_pinned {
            continue;
        }
        let (axis_x, axis_y, overlap) = if overlap_x <= overlap_y {
            (1.0, 0.0, overlap_x)
        } else {
            (0.0, 1.0, overlap_y)
        };
        let left_center = items[left].bounds.center();
        let right_center = items[right].bounds.center();
        let mut dir_x = right_center[0] - left_center[0];
        let mut dir_y = right_center[1] - left_center[1];
        if dir_x.abs() < OVERLAP_EPSILON && dir_y.abs() < OVERLAP_EPSILON {
            dir_x = axis_x;
            dir_y = axis_y;
        }
        if dir_y.mul_add(axis_y, dir_x * axis_x) < 0.0 {
            dir_x = -axis_x;
            dir_y = -axis_y;
        } else {
            dir_x = axis_x;
            dir_y = axis_y;
        }
        let half = (overlap + OVERLAP_EPSILON) * 0.5;
        add_translation(&mut translations, left, -dir_x * half, -dir_y * half);
        add_translation(&mut translations, right, dir_x * half, dir_y * half);
    }
    if translations.is_empty() {
        return false;
    }
    for (index, delta) in translations {
        items[index].bounds = items[index].bounds.translated(delta[0], delta[1]);
    }
    true
}

fn pinned_union<S: BuildHasher>(
    items: &[CanvasPackedItem],
    neighbourhood: &[usize],
    pinned_ids: &HashSet<String, S>,
) -> Option<WorldRect> {
    let mut bounds = None;
    for &index in neighbourhood {
        if !pinned_ids.contains(&items[index].id) {
            continue;
        }
        bounds = Some(bounds.map_or_else(
            || items[index].bounds,
            |existing| union(existing, items[index].bounds),
        ));
    }
    bounds
}

fn translation_to_clear(mover: WorldRect, obstacle: WorldRect, gap: f64) -> [f64; 2] {
    let Some((overlap_x, overlap_y)) = inflated_overlap(mover, obstacle, gap) else {
        return [0.0, 0.0];
    };
    let mover_center = mover.center();
    let obstacle_center = obstacle.center();
    if overlap_x <= overlap_y {
        let direction = if mover_center[0] + OVERLAP_EPSILON < obstacle_center[0] {
            -1.0
        } else {
            1.0
        };
        [direction * (overlap_x + OVERLAP_EPSILON), 0.0]
    } else {
        let direction = if mover_center[1] + OVERLAP_EPSILON < obstacle_center[1] {
            -1.0
        } else {
            1.0
        };
        [0.0, direction * (overlap_y + OVERLAP_EPSILON)]
    }
}

fn add_translation(translations: &mut HashMap<usize, [f64; 2]>, index: usize, delta_x: f64, delta_y: f64) {
    let entry = translations.entry(index).or_insert([0.0, 0.0]);
    entry[0] += delta_x;
    entry[1] += delta_y;
}

fn inflated_overlap(left: WorldRect, right: WorldRect, gap: f64) -> Option<(f64, f64)> {
    let pad = gap * 0.5;
    let overlap_x = (left.max_x + pad).min(right.max_x + pad) - (left.min_x - pad).max(right.min_x - pad);
    let overlap_y = (left.max_y + pad).min(right.max_y + pad) - (left.min_y - pad).max(right.min_y - pad);
    if overlap_x > OVERLAP_EPSILON && overlap_y > OVERLAP_EPSILON {
        Some((overlap_x, overlap_y))
    } else {
        None
    }
}

fn place_group_beside(
    existing: &[CanvasPackedItem],
    incoming: Vec<CanvasPackedItem>,
    gap: f64,
) -> Vec<CanvasPackedItem> {
    if existing.is_empty() {
        return incoming;
    }
    if incoming.is_empty() {
        return existing.to_vec();
    }
    let occupied = existing
        .iter()
        .fold(existing[0].bounds, |bounds, item| union(bounds, item.bounds));
    let incoming_union = incoming
        .iter()
        .fold(incoming[0].bounds, |bounds, item| union(bounds, item.bounds));
    let delta_x = occupied.max_x + gap - incoming_union.min_x;
    let delta_y = occupied.center()[1] - incoming_union.center()[1];
    let mut placed = incoming;
    for item in &mut placed {
        item.bounds = item.bounds.translated(delta_x, delta_y);
    }
    let mut combined = existing.to_vec();
    combined.extend(placed);
    combined
}

fn compact_movable(items: &[CanvasPackedItem], movable: &HashSet<String>, gap: f64) -> Vec<CanvasPackedItem> {
    let mut subset = Vec::new();
    let mut origin = None;
    for item in items {
        if !movable.contains(&item.id) {
            continue;
        }
        origin = Some(origin.map_or(item.bounds, |bounds| union(bounds, item.bounds)));
        subset.push((item.id.clone(), item.bounds.width(), item.bounds.height()));
    }
    let Some(origin) = origin else {
        return items.to_vec();
    };
    if subset.len() < 2 {
        return items.to_vec();
    }
    let widest = subset.iter().map(|(_, width, _)| *width).fold(0.0, f64::max);
    let row_width = origin.width().max(gap.mul_add(2.0, widest)).max(1.0);
    let packed = pack_canvas_flow(&subset, gap, row_width);
    let Some(first) = packed.first() else {
        return items.to_vec();
    };
    let packed_union = packed
        .iter()
        .skip(1)
        .fold(first.bounds, |bounds, item| union(bounds, item.bounds));
    let delta_x = origin.center()[0] - packed_union.center()[0];
    let delta_y = origin.center()[1] - packed_union.center()[1];
    let by_id = packed
        .into_iter()
        .map(|item| (item.id, item.bounds.translated(delta_x, delta_y)))
        .collect::<HashMap<_, _>>();
    items
        .iter()
        .map(|item| CanvasPackedItem {
            id: item.id.clone(),
            bounds: by_id.get(&item.id).copied().unwrap_or(item.bounds),
        })
        .collect()
}

const fn union(left: WorldRect, right: WorldRect) -> WorldRect {
    WorldRect {
        min_x: left.min_x.min(right.min_x),
        min_y: left.min_y.min(right.min_y),
        max_x: left.max_x.max(right.max_x),
        max_y: left.max_y.max(right.max_y),
    }
}

const fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 0.05, "{actual} != {expected}");
    }

    fn item(id: &str, x: f64, y: f64, width: f64, height: f64) -> CanvasPackedItem {
        CanvasPackedItem {
            id: id.to_owned(),
            bounds: WorldRect {
                min_x: x,
                min_y: y,
                max_x: x + width,
                max_y: y + height,
            },
        }
    }

    fn edge_gap(left: WorldRect, right: WorldRect) -> f64 {
        let overlap_x = left.max_x.min(right.max_x) - left.min_x.max(right.min_x);
        let overlap_y = left.max_y.min(right.max_y) - left.min_y.max(right.min_y);
        if overlap_x > 0.0 && overlap_y > 0.0 {
            return -overlap_x.min(overlap_y);
        }
        if overlap_x > 0.0 {
            return if left.max_y <= right.min_y {
                right.min_y - left.max_y
            } else {
                left.min_y - right.max_y
            };
        }
        if overlap_y > 0.0 {
            return if left.max_x <= right.min_x {
                right.min_x - left.max_x
            } else {
                left.min_x - right.max_x
            };
        }
        let dx = if left.max_x < right.min_x {
            right.min_x - left.max_x
        } else {
            left.min_x - right.max_x
        };
        let dy = if left.max_y < right.min_y {
            right.min_y - left.max_y
        } else {
            left.min_y - right.max_y
        };
        dx.hypot(dy)
    }

    #[test]
    fn flow_pack_keeps_the_configured_gap_and_preserves_extreme_ratios() -> Result<(), &'static str> {
        let packed = pack_canvas_flow(
            &[
                ("portrait".to_owned(), 80.0, 240.0),
                ("square".to_owned(), 160.0, 160.0),
                ("panorama".to_owned(), 480.0, 80.0),
                ("wide".to_owned(), 220.0, 120.0),
            ],
            CANVAS_GAP,
            520.0,
        );
        assert_eq!(packed.len(), 4);
        assert!(canvas_gaps_satisfied(&packed, CANVAS_GAP));
        let portrait = packed
            .iter()
            .find(|item| item.id == "portrait")
            .ok_or("portrait")?
            .bounds;
        let panorama = packed
            .iter()
            .find(|item| item.id == "panorama")
            .ok_or("panorama")?
            .bounds;
        near(portrait.width() / portrait.height(), 80.0 / 240.0);
        near(panorama.width() / panorama.height(), 480.0 / 80.0);
        Ok(())
    }

    #[test]
    fn dropping_onto_an_occupied_rect_moves_only_the_neighbourhood() {
        let items = vec![
            item("anchor", 0.0, 0.0, 120.0, 80.0),
            item("neighbour", 10.0, 10.0, 120.0, 80.0),
            item("cluster", 40.0, 8.0, 90.0, 70.0),
            item("distant", 4_000.0, 3_000.0, 140.0, 90.0),
        ];
        let distant_before = items[3].bounds;
        let pinned = HashSet::from(["anchor".to_owned()]);
        let resolved = resolve_canvas_neighborhood(&items, &pinned, CANVAS_GAP);
        assert!(canvas_gaps_satisfied(&resolved, CANVAS_GAP));
        assert_eq!(resolved[0].bounds, items[0].bounds);
        assert_eq!(resolved[3].bounds, distant_before);
        assert_ne!(resolved[1].bounds, items[1].bounds);
    }

    #[test]
    fn a_restored_overlap_and_a_multi_move_keep_the_margin() {
        let overlapping = vec![
            item("a", 0.0, 0.0, 200.0, 80.0),
            item("b", 20.0, 10.0, 60.0, 240.0),
            item("c", 40.0, 20.0, 400.0, 70.0),
        ];
        let restored = resolve_canvas_neighborhood(&overlapping, &HashSet::new(), CANVAS_GAP);
        assert!(canvas_gaps_satisfied(&restored, CANVAS_GAP));

        let moved = vec![
            item("held-a", 800.0, 0.0, 100.0, 80.0),
            item("held-b", 810.0, 10.0, 100.0, 80.0),
            item("host", 780.0, -20.0, 140.0, 120.0),
        ];
        let pinned = HashSet::from(["held-a".to_owned(), "held-b".to_owned()]);
        let resolved = resolve_canvas_neighborhood(&moved, &pinned, CANVAS_GAP);
        assert_eq!(resolved[0].bounds, moved[0].bounds);
        assert_eq!(resolved[1].bounds, moved[1].bounds);
        assert!(edge_gap(resolved[2].bounds, resolved[0].bounds) >= CANVAS_GAP - 0.05);
        assert!(edge_gap(resolved[2].bounds, resolved[1].bounds) >= CANVAS_GAP - 0.05);
    }

    fn bounds_named(by_id: &HashMap<&str, WorldRect>, id: &'static str) -> Result<WorldRect, &'static str> {
        by_id.get(id).copied().ok_or(id)
    }

    #[test]
    fn import_into_an_occupied_canvas_inserts_beside_neighbours_without_moving_a_distant_cluster()
    -> Result<(), &'static str> {
        let laid_out = layout_canvas_items(
            &[
                CanvasLayoutInput {
                    id: "existing".to_owned(),
                    aspect: 4.0 / 3.0,
                    bounds: Some(WorldRect::from_xywh(0.0, 0.0, 160.0, 120.0)),
                },
                CanvasLayoutInput {
                    id: "distant".to_owned(),
                    aspect: 1.0,
                    bounds: Some(WorldRect::from_xywh(5_000.0, 4_000.0, 140.0, 90.0)),
                },
                CanvasLayoutInput {
                    id: "incoming".to_owned(),
                    aspect: 3.0 / 4.0,
                    bounds: None,
                },
            ],
            CANVAS_GAP,
        );
        let by_id = laid_out
            .iter()
            .map(|item| (item.id.as_str(), item.bounds))
            .collect::<HashMap<_, _>>();
        let existing = bounds_named(&by_id, "existing")?;
        let distant = bounds_named(&by_id, "distant")?;
        let incoming = bounds_named(&by_id, "incoming")?;
        assert_eq!(distant, WorldRect::from_xywh(5_000.0, 4_000.0, 140.0, 90.0));
        assert!(edge_gap(existing, incoming) >= CANVAS_GAP - 0.05);
        assert!(canvas_gaps_satisfied(
            &[
                CanvasPackedItem {
                    id: "existing".to_owned(),
                    bounds: existing,
                },
                CanvasPackedItem {
                    id: "incoming".to_owned(),
                    bounds: incoming,
                },
            ],
            CANVAS_GAP
        ));
        Ok(())
    }

    #[test]
    fn restoring_a_persisted_overlap_keeps_extreme_ratios_and_a_distant_cluster() -> Result<(), &'static str>
    {
        let distant = WorldRect::from_xywh(8_000.0, 8_000.0, 140.0, 90.0);
        let inputs = [
            CanvasLayoutInput {
                id: "panorama".to_owned(),
                aspect: 400.0 / 70.0,
                bounds: Some(WorldRect::from_xywh(0.0, 0.0, 400.0, 70.0)),
            },
            CanvasLayoutInput {
                id: "portrait".to_owned(),
                aspect: 60.0 / 240.0,
                bounds: Some(WorldRect::from_xywh(20.0, 10.0, 60.0, 240.0)),
            },
            CanvasLayoutInput {
                id: "square".to_owned(),
                aspect: 1.0,
                bounds: Some(WorldRect::from_xywh(40.0, 20.0, 120.0, 120.0)),
            },
            CanvasLayoutInput {
                id: "distant".to_owned(),
                aspect: 140.0 / 90.0,
                bounds: Some(distant),
            },
        ];
        let restored = layout_canvas_items(&inputs, CANVAS_GAP);
        let by_id = restored
            .iter()
            .map(|item| (item.id.as_str(), item.bounds))
            .collect::<HashMap<_, _>>();
        let panorama = *by_id.get("panorama").ok_or("panorama")?;
        let portrait = *by_id.get("portrait").ok_or("portrait")?;
        let square = *by_id.get("square").ok_or("square")?;
        assert_eq!(*by_id.get("distant").ok_or("distant")?, distant);
        near(panorama.width(), 400.0);
        near(panorama.height(), 70.0);
        near(portrait.width() / portrait.height(), 60.0 / 240.0);
        near(square.width(), 120.0);
        near(square.height(), 120.0);
        assert!(canvas_gaps_satisfied(
            &[
                CanvasPackedItem {
                    id: "panorama".to_owned(),
                    bounds: panorama,
                },
                CanvasPackedItem {
                    id: "portrait".to_owned(),
                    bounds: portrait,
                },
                CanvasPackedItem {
                    id: "square".to_owned(),
                    bounds: square,
                },
            ],
            CANVAS_GAP
        ));
        assert_eq!(layout_canvas_items(&inputs, CANVAS_GAP), restored);
        let gapped_inputs = restored
            .iter()
            .map(|item| CanvasLayoutInput {
                id: item.id.clone(),
                aspect: item.bounds.width() / item.bounds.height(),
                bounds: Some(item.bounds),
            })
            .collect::<Vec<_>>();
        assert_eq!(layout_canvas_items(&gapped_inputs, CANVAS_GAP), restored);
        Ok(())
    }

    #[test]
    fn a_gapped_persisted_board_is_stable_across_repeated_layout_passes() -> Result<(), &'static str> {
        let inputs = [
            CanvasLayoutInput {
                id: "near-a".to_owned(),
                aspect: 1.5,
                bounds: Some(WorldRect::from_xywh(0.0, 0.0, 120.0, 80.0)),
            },
            CanvasLayoutInput {
                id: "near-b".to_owned(),
                aspect: 1.5,
                bounds: Some(WorldRect::from_xywh(144.0, 0.0, 120.0, 80.0)),
            },
            CanvasLayoutInput {
                id: "distant".to_owned(),
                aspect: 1.5,
                bounds: Some(WorldRect::from_xywh(8_000.0, 8_000.0, 120.0, 80.0)),
            },
        ];
        let first = layout_canvas_items(&inputs, CANVAS_GAP);
        let by_id = first
            .iter()
            .map(|item| (item.id.as_str(), item.bounds))
            .collect::<HashMap<_, _>>();
        assert_eq!(
            *by_id.get("near-a").ok_or("near-a")?,
            WorldRect::from_xywh(0.0, 0.0, 120.0, 80.0)
        );
        assert_eq!(
            *by_id.get("near-b").ok_or("near-b")?,
            WorldRect::from_xywh(144.0, 0.0, 120.0, 80.0)
        );
        assert_eq!(
            *by_id.get("distant").ok_or("distant")?,
            WorldRect::from_xywh(8_000.0, 8_000.0, 120.0, 80.0)
        );
        assert_eq!(layout_canvas_items(&inputs, CANVAS_GAP), first);
        Ok(())
    }

    #[test]
    fn packing_the_same_catalog_twice_does_not_drift() {
        let inputs = [
            CanvasLayoutInput {
                id: "a".to_owned(),
                aspect: 4.0 / 3.0,
                bounds: Some(WorldRect::from_xywh(12.0, -8.0, 160.0, 120.0)),
            },
            CanvasLayoutInput {
                id: "b".to_owned(),
                aspect: 1.0,
                bounds: Some(WorldRect::from_xywh(200.0, 0.0, 140.0, 140.0)),
            },
            CanvasLayoutInput {
                id: "incoming".to_owned(),
                aspect: 3.0 / 4.0,
                bounds: None,
            },
        ];
        let first = layout_canvas_items(&inputs, CANVAS_GAP);
        let second = layout_canvas_items(&inputs, CANVAS_GAP);
        assert_eq!(first, second);
    }

    #[test]
    fn extracting_from_a_cluster_compacts_the_origin_and_keeps_the_destination_margin()
    -> Result<(), &'static str> {
        let origin = vec![
            item("left", 0.0, 0.0, 120.0, 80.0),
            item("extracted", 144.0, 0.0, 120.0, 80.0),
            item("right", 288.0, 0.0, 120.0, 80.0),
        ];
        let origin_bounds = union(origin[0].bounds, origin[2].bounds);
        let mut dropped = origin;
        dropped[1].bounds = WorldRect::from_xywh(900.0, 40.0, 120.0, 80.0);
        dropped.push(item("host", 880.0, 20.0, 140.0, 120.0));
        dropped.push(item("distant", 4_000.0, 3_000.0, 160.0, 90.0));
        let distant_before = dropped[4].bounds;
        let pinned = HashSet::from(["extracted".to_owned()]);
        let resolved = resolve_canvas_drop(&dropped, &pinned, Some(origin_bounds), CANVAS_GAP);
        let by_id = resolved
            .iter()
            .map(|item| (item.id.as_str(), item.bounds))
            .collect::<HashMap<_, _>>();
        let left = bounds_named(&by_id, "left")?;
        let right = bounds_named(&by_id, "right")?;
        let extracted = bounds_named(&by_id, "extracted")?;
        let host = bounds_named(&by_id, "host")?;
        assert_eq!(bounds_named(&by_id, "distant")?, distant_before);
        assert_eq!(extracted, dropped[1].bounds);
        assert!(edge_gap(left, right) >= CANVAS_GAP - 0.05);
        assert!(edge_gap(left, right) < 120.0);
        assert!(edge_gap(extracted, host) >= CANVAS_GAP - 0.05);
        Ok(())
    }

    #[test]
    fn a_marquee_query_selects_nearby_items_and_skips_a_distant_cluster() {
        let packed = layout_canvas_items(
            &[
                CanvasLayoutInput {
                    id: "near-a".to_owned(),
                    aspect: 1.5,
                    bounds: Some(WorldRect::from_xywh(0.0, 0.0, 120.0, 80.0)),
                },
                CanvasLayoutInput {
                    id: "near-b".to_owned(),
                    aspect: 1.5,
                    bounds: Some(WorldRect::from_xywh(144.0, 0.0, 120.0, 80.0)),
                },
                CanvasLayoutInput {
                    id: "distant".to_owned(),
                    aspect: 1.5,
                    bounds: Some(WorldRect::from_xywh(8_000.0, 8_000.0, 120.0, 80.0)),
                },
            ],
            CANVAS_GAP,
        );
        let query = WorldRect::from_xywh(-20.0, -20.0, 400.0, 200.0);
        let selected = packed
            .iter()
            .filter(|item| item.bounds.intersects(query))
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(selected, ["near-a", "near-b"]);
    }

    #[test]
    fn drop_neighbourhood_keeps_edge_contacts_and_large_rectangles_in_scene_order() {
        let items = vec![
            item("far", 5_000.0, 5_000.0, 100.0, 80.0),
            item("edge", 248.0, 10.0, 50.0, 50.0),
            item("anchor", 0.0, 0.0, 100.0, 80.0),
            item("large", -10_000.0, -20.0, 10_001.0, 50.0),
            item("outside", 248.01, 10.0, 50.0, 50.0),
        ];
        let pinned = HashSet::from(["anchor".to_owned()]);
        // Reach is 100 + 2 * CANVAS_GAP = 148: touching x=248 counts.
        assert_eq!(neighbourhood_indices(&items, &pinned, CANVAS_GAP), [1, 2, 3]);
        assert!(neighbourhood_indices(&items, &HashSet::from(["missing".to_owned()]), CANVAS_GAP).is_empty());
        assert_eq!(
            neighbourhood_indices(&items, &HashSet::new(), CANVAS_GAP),
            [0, 1, 2, 3, 4]
        );
    }

    #[test]
    fn ten_thousand_item_drop_stays_local_and_finishes_quickly() {
        use std::collections::HashSet;
        use std::time::Instant;

        let inputs = (0..10_000)
            .map(|index| CanvasLayoutInput {
                id: format!("item-{index:05}"),
                aspect: 4.0 / 3.0,
                bounds: None,
            })
            .collect::<Vec<_>>();
        let started = Instant::now();
        let mut items = layout_canvas_items(&inputs, CANVAS_GAP);
        let packed = started.elapsed();
        let anchor = 511;
        let neighbour = 510;
        let origin = items[anchor].bounds;
        let pinned = HashSet::from([items[anchor].id.clone(), items[neighbour].id.clone()]);
        items[anchor].bounds = items[anchor].bounds.translated(40.0, 20.0);
        items[neighbour].bounds = items[neighbour].bounds.translated(40.0, 20.0);
        let started = Instant::now();
        let resolved = resolve_canvas_drop(&items, &pinned, Some(origin), CANVAS_GAP);
        let dropped = started.elapsed();
        assert_eq!(resolved.len(), 10_000);
        assert!(
            packed.as_millis() < 500,
            "packing 10 000 canvas items took {packed:?}"
        );
        assert!(
            dropped.as_millis() < 500,
            "dropping two items in a 10 000 canvas took {dropped:?}"
        );
        let moved = resolved
            .iter()
            .zip(&items)
            .filter(|(after, before)| {
                let left = after.bounds.to_xywh();
                let right = before.bounds.to_xywh();
                left.iter()
                    .zip(right)
                    .any(|(left, right)| (left - right).abs() >= 0.05)
            })
            .count();
        assert!(moved < 64, "a local drop rewrote {moved} items");
    }
}
