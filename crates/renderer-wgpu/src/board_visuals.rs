//! Native document surfaces share the image instance order, geometry and picking index.
use super::{HashMap, HashSet, LayoutMode, RenderError, RenderInstance, SceneAsset, SyntheticRenderer};

const NOTE_FLAG: u32 = 2048;
const GROUP_FLAG: u32 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardVisualKind {
    Note,
    Group,
}

impl SyntheticRenderer {
    /// Installs native-only document kinds without changing image resource identities.
    ///
    /// # Errors
    /// Rejects duplicate or foreign visual identities and scenes exceeding renderer capacity.
    /// The previous scene remains intact on rejection.
    pub fn set_board_scene(
        &mut self,
        queue: &wgpu::Queue,
        assets: &[SceneAsset],
        visuals: &[(u128, BoardVisualKind)],
    ) -> Result<(), RenderError> {
        let ids = assets.iter().map(|asset| asset.asset_key).collect::<HashSet<_>>();
        let kinds = visuals.iter().copied().collect::<HashMap<_, _>>();
        if assets.len() > self.capacity as usize
            || ids.len() != assets.len()
            || kinds.len() != visuals.len()
            || kinds.keys().any(|key| !ids.contains(key))
        {
            return Err(RenderError::InvalidBoardVisuals);
        }
        self.board_visuals = kinds;
        self.set_scene_content(queue, assets);
        Ok(())
    }

    pub fn set_board_light_theme(&mut self, queue: &wgpu::Queue, light: bool) {
        if self.board_light_theme != light {
            self.board_light_theme = light;
            if !self.board_visuals.is_empty() {
                self.rebuild_scene_instances(queue, self.stats.instance_count.max(1));
            }
        }
    }

    pub(super) fn apply_board_visuals(&self, instances: &mut [RenderInstance]) {
        if self.layout_mode != LayoutMode::Canvas || self.board_visuals.is_empty() {
            return;
        }
        // Canvas generation emits one instance per source row in the same z order.
        for (asset, instance) in self.scene_assets.iter().zip(instances) {
            let Some(kind) = self.board_visuals.get(&asset.asset_key) else {
                continue;
            };
            // Selection/active flags remain; photo texture, crop and color processing do not apply.
            instance.texture_info = [
                0,
                (instance.texture_info[1] & (2 | 32))
                    | match kind {
                        BoardVisualKind::Note => NOTE_FLAG,
                        BoardVisualKind::Group => GROUP_FLAG,
                    },
            ];
            let fill = if self.board_light_theme { 0.94 } else { 0.055 };
            instance.color = [fill, fill, fill, 1.0];
            // Unused texture coordinates carry the neutral border ink in this surface branch.
            let ink = if self.board_light_theme { 0.32 } else { 0.38 };
            instance.uv_rect = [ink, ink, ink, 1.0];
        }
    }
}
