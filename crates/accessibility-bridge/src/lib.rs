use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VirtualAccessibilityNode {
    pub asset_id: String,
    pub label: String,
    pub selected: bool,
    pub focused: bool,
    pub position_in_set: usize,
    pub set_size: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VirtualAccessibilitySnapshot {
    pub nodes: Vec<VirtualAccessibilityNode>,
    pub scene_revision: u64,
    pub total_assets: usize,
}

#[derive(Debug, Default)]
pub struct VirtualAccessibilityTree {
    nodes: Vec<VirtualAccessibilityNode>,
}

impl VirtualAccessibilityTree {
    #[must_use]
    pub fn visible_nodes(&self) -> &[VirtualAccessibilityNode] {
        &self.nodes
    }

    pub fn replace_visible_nodes(&mut self, nodes: Vec<VirtualAccessibilityNode>) {
        self.nodes = nodes;
    }

    #[must_use]
    pub fn snapshot(&self, scene_revision: u64, total_assets: usize) -> VirtualAccessibilitySnapshot {
        VirtualAccessibilitySnapshot {
            nodes: self.nodes.clone(),
            scene_revision,
            total_assets,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{VirtualAccessibilityNode, VirtualAccessibilityTree};

    #[test]
    fn snapshot_preserves_visible_semantics() {
        let mut tree = VirtualAccessibilityTree::default();
        tree.replace_visible_nodes(vec![VirtualAccessibilityNode {
            asset_id: "asset-1".to_owned(),
            label: "coast.png".to_owned(),
            selected: true,
            focused: true,
            position_in_set: 2,
            set_size: 10,
        }]);

        let snapshot = tree.snapshot(4, 10);
        assert_eq!(snapshot.scene_revision, 4);
        assert_eq!(snapshot.total_assets, 10);
        assert_eq!(snapshot.nodes[0].position_in_set, 2);
        assert!(snapshot.nodes[0].focused);
    }
}
