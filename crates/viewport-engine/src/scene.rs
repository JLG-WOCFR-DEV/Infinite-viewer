#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use std::collections::HashMap;

const MAX_CELLS_PER_NODE: u64 = 4_096;
const MAX_BUCKET_ENTRIES: usize = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldRect {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

impl WorldRect {
    #[must_use]
    pub fn from_xywh(x: f64, y: f64, width: f64, height: f64) -> Self {
        let width = width.max(0.0);
        let height = height.max(0.0);
        Self {
            min_x: x,
            min_y: y,
            max_x: x + width,
            max_y: y + height,
        }
    }

    #[must_use]
    pub fn to_xywh(self) -> [f64; 4] {
        [self.min_x, self.min_y, self.width(), self.height()]
    }

    #[must_use]
    pub fn from_center_size(center: [f64; 2], size: [f64; 2]) -> Self {
        let half_width = size[0].max(0.0) * 0.5;
        let half_height = size[1].max(0.0) * 0.5;
        Self {
            min_x: center[0] - half_width,
            min_y: center[1] - half_height,
            max_x: center[0] + half_width,
            max_y: center[1] + half_height,
        }
    }

    #[must_use]
    pub fn intersects(self, other: Self) -> bool {
        self.min_x <= other.max_x
            && self.max_x >= other.min_x
            && self.min_y <= other.max_y
            && self.max_y >= other.min_y
    }

    #[must_use]
    pub fn expanded(self, margin: f64) -> Self {
        let margin = margin.max(0.0);
        Self {
            min_x: self.min_x - margin,
            min_y: self.min_y - margin,
            max_x: self.max_x + margin,
            max_y: self.max_y + margin,
        }
    }

    #[must_use]
    pub fn width(self) -> f64 {
        (self.max_x - self.min_x).max(0.0)
    }

    #[must_use]
    pub fn height(self) -> f64 {
        (self.max_y - self.min_y).max(0.0)
    }

    #[must_use]
    pub const fn center(self) -> [f64; 2] {
        [
            f64::midpoint(self.min_x, self.max_x),
            f64::midpoint(self.min_y, self.max_y),
        ]
    }

    #[must_use]
    pub fn translated(self, delta_x: f64, delta_y: f64) -> Self {
        Self {
            min_x: self.min_x + delta_x,
            min_y: self.min_y + delta_y,
            max_x: self.max_x + delta_x,
            max_y: self.max_y + delta_y,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneNode {
    pub id: u64,
    pub bounds: WorldRect,
    pub z_index: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct CellKey {
    x: i64,
    y: i64,
}

#[derive(Debug)]
pub struct SpatialHash {
    cell_size: f64,
    buckets: HashMap<CellKey, Vec<usize>>,
    marks: Vec<u32>,
    generation: u32,
    max_cells_per_query: u64,
    oversized: Vec<usize>,
    bucket_entries: usize,
}

impl SpatialHash {
    #[must_use]
    pub fn new(cell_size: f64) -> Self {
        Self {
            cell_size: cell_size.max(1.0),
            buckets: HashMap::new(),
            marks: Vec::new(),
            generation: 0,
            max_cells_per_query: 65_536,
            oversized: Vec::new(),
            bucket_entries: 0,
        }
    }

    pub fn rebuild(&mut self, nodes: &[SceneNode]) {
        self.buckets.clear();
        self.marks.clear();
        self.marks.resize(nodes.len(), 0);
        self.generation = 0;
        self.oversized.clear();
        self.bucket_entries = 0;

        for (index, node) in nodes.iter().enumerate() {
            let range = self.cell_range(node.bounds);
            let cells = range.cell_count();
            // Keep large objects and exhausted-budget objects in a linear fallback.
            // Every object remains queryable without allocating its whole world area.
            if cells > MAX_CELLS_PER_NODE || cells > (MAX_BUCKET_ENTRIES - self.bucket_entries) as u64 {
                self.oversized.push(index);
                continue;
            }
            self.bucket_entries += cells as usize;
            for y in range.min_y..=range.max_y {
                for x in range.min_x..=range.max_x {
                    self.buckets.entry(CellKey { x, y }).or_default().push(index);
                }
            }
        }
    }

    pub fn query_into(&mut self, nodes: &[SceneNode], viewport: WorldRect, output: &mut Vec<usize>) {
        output.clear();
        if nodes.is_empty() {
            return;
        }
        if self.marks.len() != nodes.len() {
            self.rebuild(nodes);
        }

        let range = self.cell_range(viewport);
        if range.cell_count() > self.max_cells_per_query {
            output.extend(
                nodes
                    .iter()
                    .enumerate()
                    .filter_map(|(index, node)| node.bounds.intersects(viewport).then_some(index)),
            );
            return;
        }

        self.next_generation();
        output.extend(
            self.oversized
                .iter()
                .copied()
                .filter(|&index| nodes[index].bounds.intersects(viewport)),
        );
        for y in range.min_y..=range.max_y {
            for x in range.min_x..=range.max_x {
                let Some(indices) = self.buckets.get(&CellKey { x, y }) else {
                    continue;
                };
                for &index in indices {
                    if self.marks[index] == self.generation {
                        continue;
                    }
                    self.marks[index] = self.generation;
                    if nodes[index].bounds.intersects(viewport) {
                        output.push(index);
                    }
                }
            }
        }
    }

    #[must_use]
    pub fn bucket_count(&self) -> usize {
        self.buckets.len()
    }

    #[must_use]
    pub const fn bucket_entry_count(&self) -> usize {
        self.bucket_entries
    }

    #[must_use]
    pub const fn oversized_node_count(&self) -> usize {
        self.oversized.len()
    }

    fn next_generation(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        if self.generation == 0 {
            self.marks.fill(0);
            self.generation = 1;
        }
    }

    fn cell_range(&self, rect: WorldRect) -> CellRange {
        CellRange {
            min_x: (rect.min_x / self.cell_size).floor() as i64,
            min_y: (rect.min_y / self.cell_size).floor() as i64,
            max_x: (rect.max_x / self.cell_size).floor() as i64,
            max_y: (rect.max_y / self.cell_size).floor() as i64,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CellRange {
    min_x: i64,
    min_y: i64,
    max_x: i64,
    max_y: i64,
}

impl CellRange {
    fn cell_count(self) -> u64 {
        let width = self.max_x.saturating_sub(self.min_x).saturating_add(1);
        let height = self.max_y.saturating_sub(self.min_y).saturating_add(1);
        u64::try_from(width)
            .unwrap_or(u64::MAX)
            .saturating_mul(u64::try_from(height).unwrap_or(u64::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_BUCKET_ENTRIES, SceneNode, SpatialHash, WorldRect};

    #[test]
    fn world_sized_nodes_remain_queryable_without_world_sized_allocation() {
        let nodes = [
            SceneNode {
                id: 1,
                bounds: WorldRect::from_xywh(
                    -1_000_000_000.0,
                    -1_000_000_000.0,
                    2_000_000_000.0,
                    2_000_000_000.0,
                ),
                z_index: 0.0,
            },
            SceneNode {
                id: 2,
                bounds: WorldRect::from_xywh(-100.0, -100.0, 20.0, 20.0),
                z_index: 1.0,
            },
        ];
        let mut spatial = SpatialHash::new(64.0);
        spatial.rebuild(&nodes);
        assert_eq!(spatial.oversized_node_count(), 1);
        assert!(spatial.bucket_entry_count() <= 4);
        let mut output = Vec::new();
        for viewport in [
            WorldRect::from_xywh(-95.0, -95.0, 2.0, 2.0),
            WorldRect::from_xywh(900_000_000.0, 900_000_000.0, 1.0, 1.0),
            WorldRect::from_xywh(1_100_000_000.0, 0.0, 1.0, 1.0),
            WorldRect::from_xywh(
                -1_000_000_000.0,
                -1_000_000_000.0,
                2_000_000_000.0,
                2_000_000_000.0,
            ),
        ] {
            spatial.query_into(&nodes, viewport, &mut output);
            output.sort_unstable();
            let expected: Vec<_> = nodes
                .iter()
                .enumerate()
                .filter_map(|(i, node)| node.bounds.intersects(viewport).then_some(i))
                .collect();
            assert_eq!(output, expected);
        }
        spatial.rebuild(&nodes[1..]);
        assert_eq!(spatial.oversized_node_count(), 0);
        spatial.query_into(&nodes[1..], nodes[1].bounds, &mut output);
        assert_eq!(output, vec![0]);
        spatial.rebuild(&[]);
        assert_eq!(spatial.bucket_entry_count(), 0);
        assert_eq!(spatial.bucket_count(), 0);
    }

    #[test]
    fn aggregate_bucket_budget_preserves_every_overlapping_node() {
        let nodes: Vec<_> = (0..300)
            .map(|id| SceneNode {
                id,
                bounds: WorldRect::from_xywh(0.0, 0.0, 63.0, 63.0),
                z_index: 0.0,
            })
            .collect();
        let mut spatial = SpatialHash::new(1.0);
        spatial.rebuild(&nodes);
        assert!(spatial.bucket_entry_count() <= MAX_BUCKET_ENTRIES);
        assert_eq!(spatial.bucket_count(), 4_096);
        assert_eq!(spatial.oversized_node_count(), 56);
        let mut output = Vec::new();
        spatial.query_into(&nodes, WorldRect::from_xywh(31.0, 31.0, 1.0, 1.0), &mut output);
        output.sort_unstable();
        assert_eq!(output, (0..nodes.len()).collect::<Vec<_>>());
        // Generation wrap must not suppress indexed nodes or duplicate fallback nodes.
        spatial.generation = u32::MAX;
        spatial.query_into(&nodes, WorldRect::from_xywh(31.0, 31.0, 1.0, 1.0), &mut output);
        output.sort_unstable();
        assert_eq!(output, (0..nodes.len()).collect::<Vec<_>>());
    }

    #[test]
    fn query_returns_only_intersecting_nodes_without_duplicates() {
        let nodes = vec![
            SceneNode {
                id: 1,
                bounds: WorldRect::from_center_size([0.0, 0.0], [100.0, 100.0]),
                z_index: 0.0,
            },
            SceneNode {
                id: 2,
                bounds: WorldRect::from_center_size([900.0, 900.0], [100.0, 100.0]),
                z_index: 1.0,
            },
        ];
        let mut index = SpatialHash::new(64.0);
        index.rebuild(&nodes);
        let mut visible = Vec::new();
        index.query_into(
            &nodes,
            WorldRect::from_center_size([0.0, 0.0], [300.0, 300.0]),
            &mut visible,
        );

        assert_eq!(visible, vec![0]);
    }

    #[test]
    fn handles_fifty_thousand_nodes_and_reuses_output_storage() {
        let nodes: Vec<_> = (0..50_000)
            .map(|index| {
                let column = index % 250;
                let row = index / 250;
                SceneNode {
                    id: index as u64,
                    bounds: WorldRect::from_center_size(
                        [f64::from(column) * 140.0, f64::from(row) * 100.0],
                        [124.0, 88.0],
                    ),
                    z_index: 0.0,
                }
            })
            .collect();
        let mut spatial = SpatialHash::new(256.0);
        spatial.rebuild(&nodes);
        let mut visible = Vec::with_capacity(4_096);
        spatial.query_into(
            &nodes,
            WorldRect::from_center_size([7_000.0, 5_000.0], [4_000.0, 3_000.0]),
            &mut visible,
        );
        let first_capacity = visible.capacity();
        assert_ne!(visible, [] as [usize; 0]);
        assert!(visible.len() < nodes.len());

        spatial.query_into(
            &nodes,
            WorldRect::from_center_size([8_000.0, 6_000.0], [4_000.0, 3_000.0]),
            &mut visible,
        );
        assert_eq!(visible.capacity(), first_capacity);
    }
}
