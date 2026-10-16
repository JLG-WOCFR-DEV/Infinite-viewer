//! Resident display targets are separate from capabilities identifying real media.
use std::collections::HashMap;

use atlas_app::ViewportSceneAsset;
use uuid::Uuid;

/// A source tuple occupies a separate namespace from placement identities.
#[must_use]
pub fn media_key(asset_id: Uuid, location_key: Uuid) -> u128 {
    let mut hash = blake3::Hasher::new();
    hash.update(b"infinite-viewer-media-v1");
    hash.update(asset_id.as_bytes());
    hash.update(location_key.as_bytes());
    let bytes = hash.finalize();
    let mut key = [0; 16];
    key.copy_from_slice(&bytes.as_bytes()[..16]);
    u128::from_le_bytes(key)
}

#[must_use]
pub fn scene_media_key(asset: &ViewportSceneAsset) -> Option<u128> {
    let location = asset
        .resource
        .as_ref()
        .map_or(asset.item_id.as_str(), |r| r.location_key.as_str());
    let asset_id = Uuid::parse_str(&asset.asset_id).ok()?;
    let location_key = Uuid::parse_str(location).ok()?;
    if asset_id.is_nil() || location_key.is_nil() {
        return None;
    }
    Some(media_key(asset_id, location_key))
}

#[derive(Default)]
pub struct ResidentResourceBindings {
    targets: HashMap<(Uuid, Uuid), Vec<String>>,
}

impl ResidentResourceBindings {
    pub fn from_scene(assets: &[ViewportSceneAsset]) -> Self {
        let mut bindings = Self::default();
        for asset in assets {
            let location = asset
                .resource
                .as_ref()
                .map_or(asset.item_id.as_str(), |resource| resource.location_key.as_str());
            if let (Ok(asset_id), Ok(location_key)) =
                (Uuid::parse_str(&asset.asset_id), Uuid::parse_str(location))
            {
                if asset_id.is_nil() || location_key.is_nil() {
                    continue;
                }
                bindings
                    .targets
                    .entry((asset_id, location_key))
                    .or_default()
                    .push(asset.item_id.clone());
            }
        }
        bindings
    }

    pub fn media_key(&self, asset_id: Uuid, location_key: Uuid) -> Option<u128> {
        self.targets
            .contains_key(&(asset_id, location_key))
            .then(|| media_key(asset_id, location_key))
    }

    pub fn contains_target(&self, asset_id: Uuid, location_key: Uuid, item_id: &str) -> bool {
        self.targets
            .get(&(asset_id, location_key))
            .is_some_and(|targets| targets.iter().any(|target| target == item_id))
    }

    /// Root/query views contain one occurrence per real location. Board occurrences will
    /// require an explicit instance target; never choose an arbitrary occurrence here.
    pub fn unique_target(&self, asset_id: Uuid, location_key: Uuid) -> Option<&str> {
        let targets = self.targets.get(&(asset_id, location_key))?;
        (targets.len() == 1).then(|| targets[0].as_str())
    }
}

#[cfg(test)]
#[path = "viewport_resources_bench.rs"]
mod bench;

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn scene(
        item: Uuid,
        asset: Uuid,
        location: Option<Uuid>,
    ) -> Result<ViewportSceneAsset, serde_json::Error> {
        serde_json::from_value(serde_json::json!({
            "itemId":item,"assetId":asset,
            "resource":location.map(|location| serde_json::json!({"rootId":Uuid::new_v4(),"locationKey":location})),
            "layoutIndex":0,"aspectRatio":1,"quarterTurns":0,"straightenDegrees":0,
            "cropRect":[0,0,1,1],"cropEditing":false,"cropAspectRatio":null,"canvasRect":null,
            "selected":true,"active":true,"accessibilityLabel":"Image"
        }))
    }

    #[test]
    fn real_resource_routes_to_query_display_identity_and_rejects_aliases()
    -> Result<(), Box<dyn std::error::Error>> {
        let item = Uuid::new_v4();
        let asset = Uuid::new_v4();
        let location = Uuid::new_v4();
        let bindings = ResidentResourceBindings::from_scene(&[scene(item, asset, Some(location))?]);
        assert_eq!(
            bindings.unique_target(asset, location),
            Some(item.to_string().as_str())
        );
        assert!(bindings.unique_target(asset, item).is_none());
        assert!(bindings.unique_target(Uuid::new_v4(), location).is_none());
        Ok(())
    }

    #[test]
    fn representative_replacement_retires_old_resource_and_legacy_keeps_location_identity()
    -> Result<(), Box<dyn std::error::Error>> {
        let item = Uuid::new_v4();
        let asset = Uuid::new_v4();
        let old = Uuid::new_v4();
        let new = Uuid::new_v4();
        let before = ResidentResourceBindings::from_scene(&[scene(item, asset, Some(old))?]);
        assert!(before.unique_target(asset, old).is_some());
        let after = ResidentResourceBindings::from_scene(&[scene(item, asset, Some(new))?]);
        assert!(after.unique_target(asset, old).is_none());
        assert_eq!(after.unique_target(asset, new), Some(item.to_string().as_str()));
        let legacy = ResidentResourceBindings::from_scene(&[scene(old, asset, None)?]);
        assert_eq!(legacy.unique_target(asset, old), Some(old.to_string().as_str()));
        Ok(())
    }

    #[test]
    fn shared_media_binding_survives_one_removal_and_rejects_replaced_source()
    -> Result<(), Box<dyn std::error::Error>> {
        let asset = Uuid::new_v4();
        let location = Uuid::new_v4();
        let first = scene(Uuid::new_v4(), asset, Some(location))?;
        let second = scene(Uuid::new_v4(), asset, Some(location))?;
        let bindings = ResidentResourceBindings::from_scene(&[first.clone(), second.clone()]);
        assert_eq!(scene_media_key(&first), scene_media_key(&second));
        assert_eq!(bindings.media_key(asset, location), scene_media_key(&first));
        assert!(bindings.unique_target(asset, location).is_none());
        assert!(bindings.contains_target(asset, location, &second.item_id));
        let remaining = ResidentResourceBindings::from_scene(std::slice::from_ref(&second));
        assert_eq!(
            remaining.media_key(asset, location),
            bindings.media_key(asset, location)
        );
        let replaced = scene(Uuid::parse_str(&second.item_id)?, asset, Some(Uuid::new_v4()))?;
        let next = ResidentResourceBindings::from_scene(std::slice::from_ref(&replaced));
        assert!(next.media_key(asset, location).is_none());
        assert_ne!(scene_media_key(&replaced), scene_media_key(&second));
        assert!(
            ResidentResourceBindings::from_scene(&[])
                .media_key(asset, location)
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn multiple_occurrences_require_an_explicit_instance_target() -> Result<(), Box<dyn std::error::Error>> {
        let asset = Uuid::new_v4();
        let location = Uuid::new_v4();
        let bindings = ResidentResourceBindings::from_scene(&[
            scene(Uuid::new_v4(), asset, Some(location))?,
            scene(Uuid::new_v4(), asset, Some(location))?,
        ]);
        assert!(bindings.unique_target(asset, location).is_none());
        Ok(())
    }
}
