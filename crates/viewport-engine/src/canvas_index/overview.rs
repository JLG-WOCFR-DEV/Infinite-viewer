//! Cached bounds, count and representative for spatially adjacent groups of the initial grid.
//! A committed move updates only the ancestors of its leaf, even when it leaves the grid.
use super::{CanvasWindow, WorldRect, initial};

#[derive(Clone, Copy)]
struct Group {
    bounds: WorldRect,
    id: usize,
    count: usize,
}
impl Group {
    fn union(self, other: Self) -> Self {
        let a = self.bounds;
        let b = other.bounds;
        Self {
            bounds: WorldRect {
                min_x: a.min_x.min(b.min_x),
                min_y: a.min_y.min(b.min_y),
                max_x: a.max_x.max(b.max_x),
                max_y: a.max_y.max(b.max_y),
            },
            id: self.id.min(other.id),
            count: self.count + other.count,
        }
    }
}
struct Node {
    group: Group,
    parent: Option<usize>,
    children: Option<[usize; 2]>,
}
pub(super) struct Overview {
    nodes: Vec<Node>,
    leaves: Vec<usize>,
    root: Option<usize>,
}
impl Overview {
    pub(super) fn new(total: usize, columns: usize) -> Self {
        let mut tree = Self {
            nodes: Vec::with_capacity(total.saturating_mul(2)),
            leaves: vec![0; total],
            root: None,
        };
        tree.root = tree.build(columns, [0, columns, 0, total.div_ceil(columns)]);
        tree
    }
    fn build(&mut self, columns: usize, [x, end_x, y, end_y]: [usize; 4]) -> Option<usize> {
        let id = y * columns + x;
        if id >= self.leaves.len() {
            return None;
        }
        if end_x - x == 1 && end_y - y == 1 {
            let at = self.nodes.len();
            self.leaves[id] = at;
            self.nodes.push(Node {
                group: Group {
                    bounds: initial(id, columns),
                    id,
                    count: 1,
                },
                parent: None,
                children: None,
            });
            return Some(at);
        }
        let (left, right) = if end_x - x >= end_y - y {
            let mid = usize::midpoint(x, end_x);
            ([x, mid, y, end_y], [mid, end_x, y, end_y])
        } else {
            let mid = usize::midpoint(y, end_y);
            ([x, end_x, y, mid], [x, end_x, mid, end_y])
        };
        let a = self.build(columns, left)?;
        let Some(b) = self.build(columns, right) else {
            return Some(a);
        };
        let at = self.nodes.len();
        self.nodes[a].parent = Some(at);
        self.nodes[b].parent = Some(at);
        self.nodes.push(Node {
            group: self.nodes[a].group.union(self.nodes[b].group),
            parent: None,
            children: Some([a, b]),
        });
        Some(at)
    }
    pub(super) const fn len(&self) -> usize {
        self.leaves.len()
    }
    pub(super) fn update(&mut self, id: usize, bounds: WorldRect) {
        let mut at = self.leaves[id];
        self.nodes[at].group.bounds = bounds;
        while let Some(p) = self.nodes[at].parent {
            if let Some([a, b]) = self.nodes[p].children {
                self.nodes[p].group = self.nodes[a].group.union(self.nodes[b].group);
            }
            at = p;
        }
    }
    pub(super) fn extent(&self) -> WorldRect {
        self.root.map_or_else(
            || WorldRect::from_xywh(0.0, 0.0, 1.0, 1.0),
            |i| self.nodes[i].group.bounds,
        )
    }
    pub(super) fn query(&self, view: WorldRect) -> CanvasWindow {
        let mut cells = [None; 96];
        if let Some(i) = self.root {
            self.collect(i, view, &mut cells);
        }
        let mut output = CanvasWindow {
            overview: true,
            ..CanvasWindow::default()
        };
        for group in cells.into_iter().flatten() {
            output.boxes.insert(group.id, group.bounds);
            output.count += group.count;
        }
        output
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "viewport coordinates are clipped to a 12 by 8 grid"
    )]
    fn collect(&self, node: usize, view: WorldRect, cells: &mut [Option<Group>; 96]) {
        let node = &self.nodes[node];
        let b = node.group.bounds;
        if !b.intersects(view) {
            return;
        }
        let clipped = WorldRect {
            min_x: b.min_x.max(view.min_x),
            min_y: b.min_y.max(view.min_y),
            max_x: b.max_x.min(view.max_x),
            max_y: b.max_y.min(view.max_y),
        };
        let bin = |x, y| {
            let col = ((x - view.min_x) / view.width() * 12.0_f64) as usize;
            let row = ((y - view.min_y) / view.height() * 8.0_f64) as usize;
            row.min(7) * 12 + col.min(11)
        };
        if let Some([a, b]) = node.children
            && (clipped != node.group.bounds
                || bin(clipped.min_x, clipped.min_y) != bin(clipped.max_x, clipped.max_y))
        {
            self.collect(a, view, cells);
            self.collect(b, view, cells);
        } else {
            let [x, y] = clipped.center();
            let slot = &mut cells[bin(x, y)];
            let group = Group {
                bounds: clipped,
                ..node.group
            };
            *slot = Some(slot.map_or(group, |previous| previous.union(group)));
        }
    }
}
