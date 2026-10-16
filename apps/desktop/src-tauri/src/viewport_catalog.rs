use atlas_app::{ViewportContentContext, ViewportScenePayload};
#[cfg(test)]
use catalog_store::CatalogError;
use catalog_store::{BrowseClassificationFilter, BrowseLayoutAsset, CatalogStore, CatalogStoreConfig};
use tauri::AppHandle;
use uuid::Uuid;

use crate::library_commands::browse_sort_from_payload;

pub struct CatalogLayoutAsset {
    pub item_id: Uuid,
    pub root_id: Uuid,
    pub metadata: BrowseLayoutAsset,
}
impl CatalogLayoutAsset {
    pub fn display_aspect(&self) -> f64 {
        self.metadata.display_aspect()
    }
}

/// Revalidate even a cache hit and fence every catalogue writer through installation.
/// Database acquisition runs before the consumer acquires the host, preserving live camera input.
pub async fn with_current_query<T: Send + 'static>(
    app: &AppHandle,
    context: atlas_app::ViewportSourceQueryContext,
    consume: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let database_path = crate::library_commands::catalog_database_path(app)?;
    let query_id = Uuid::parse_str(&context.query_id).map_err(|error| error.to_string())?;
    let revision = context.revision;
    tokio::task::spawn_blocking(move || {
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|error| error.to_string())?;
        store
            .with_source_query_revision(query_id, revision, consume)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| format!("query revision task failed: {error}"))?
}

#[cfg(test)]
fn verify_query_revision(store: &CatalogStore, query_id: Uuid, expected: u64) -> Result<(), CatalogError> {
    let current = store.source_query(query_id)?;
    if current.revision != expected {
        return Err(CatalogError::SourceQueryRevisionConflict {
            query_id,
            expected,
            actual: current.revision,
        });
    }
    Ok(())
}

pub fn validate_query_resources(
    context: &ViewportContentContext,
    assets: &[CatalogLayoutAsset],
    payload: &ViewportScenePayload,
) -> Result<(), String> {
    if !matches!(context, ViewportContentContext::SourceQuery(_)) {
        return Ok(());
    }
    let bindings = assets
        .iter()
        .map(|asset| (asset.item_id.to_string(), asset))
        .collect::<std::collections::HashMap<_, _>>();
    for scene in &payload.assets {
        validate_query_resource(scene, bindings.get(&scene.item_id).copied())?;
    }
    Ok(())
}

pub fn validate_query_resource(
    scene: &atlas_app::ViewportSceneAsset,
    expected: Option<&CatalogLayoutAsset>,
) -> Result<(), String> {
    let Some(expected) = expected else {
        return Err("source query scene item is not in its current result".to_owned());
    };
    let Some(resource) = scene.resource.as_ref() else {
        return Err("source query scene requires its real catalogue resource identity".to_owned());
    };
    if Uuid::parse_str(&scene.asset_id).ok() != Some(expected.metadata.asset_id)
        || Uuid::parse_str(&resource.root_id).ok() != Some(expected.root_id)
        || Uuid::parse_str(&resource.location_key).ok() != Some(expected.metadata.location_key)
    {
        return Err("source query scene resource no longer matches its display item".to_owned());
    }
    Ok(())
}

/// Layout metadata stays in the native process. Texture residency remains independently paged.
pub async fn load(
    app: &AppHandle,
    context: ViewportContentContext,
) -> Result<(ViewportContentContext, Vec<CatalogLayoutAsset>), String> {
    let database_path = crate::library_commands::catalog_database_path(app)?;
    tokio::task::spawn_blocking(move || {
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|error| error.to_string())?;
        let assets = match &context {
            ViewportContentContext::Catalog(root) => load_root(&store, root)?,
            ViewportContentContext::Board(_) => {
                return Err("board documents use native spatial windows".to_owned());
            }
            ViewportContentContext::SourceQuery(query) => {
                let query_id = Uuid::parse_str(&query.query_id).map_err(|error| error.to_string())?;
                store
                    .source_query_layout(
                        query_id,
                        query.revision,
                        &BrowseClassificationFilter {
                            minimum_rating: query.filter.minimum_rating,
                            favorite_only: query.filter.favorite_only,
                            label: query.filter.label.clone(),
                        },
                        browse_sort_from_payload(query.sort),
                    )
                    .map_err(|error| error.to_string())?
                    .items
                    .into_iter()
                    .map(|item| CatalogLayoutAsset {
                        item_id: item.item_id,
                        root_id: item.root_id,
                        metadata: item.asset,
                    })
                    .collect()
            }
        };
        Ok((context, assets))
    })
    .await
    .map_err(|error| format!("layout metadata task failed: {error}"))?
}

fn load_root(
    store: &CatalogStore,
    context: &atlas_app::ViewportCatalogContext,
) -> Result<Vec<CatalogLayoutAsset>, String> {
    let root_id = Uuid::parse_str(&context.root_id).map_err(|error| error.to_string())?;
    let collection_id = context
        .collection_id
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|error| error.to_string())?;
    let assets = store
        .list_sorted_browse_layout(
            root_id,
            collection_id,
            &BrowseClassificationFilter {
                minimum_rating: context.filter.minimum_rating,
                favorite_only: context.filter.favorite_only,
                label: context.filter.label.clone(),
            },
            browse_sort_from_payload(context.sort),
            context.folder_prefix.as_deref(),
        )
        .map_err(|error| error.to_string())?;
    Ok(assets
        .into_iter()
        .map(|metadata| CatalogLayoutAsset {
            item_id: metadata.location_key,
            root_id,
            metadata,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use atlas_app::{BrowseClassificationFilterPayload, BrowseSortPayload, ViewportSourceQueryContext};

    #[test]
    fn cached_query_revision_rejects_membership_changes_and_source_retirement()
    -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let mut store = CatalogStore::open_in_memory(false)?;
        let root = Uuid::new_v4();
        store.upsert_root(&catalog_store::RootRecord {
            id: root,
            path: directory.path().canonicalize()?,
            volume_id: None,
            created_at: 1,
        })?;
        let other = Uuid::new_v4();
        let other_path = directory.path().join("other");
        std::fs::create_dir(&other_path)?;
        store.upsert_root(&catalog_store::RootRecord {
            id: other,
            path: other_path.canonicalize()?,
            volume_id: None,
            created_at: 1,
        })?;
        store.choose_sources(&[(root, "Source".to_owned()), (other, "Other".to_owned())], 1)?;
        let query = store.create_source_query(&[root, other], 1)?;
        verify_query_revision(&store, query.query_id, query.revision)?;
        let next = store.set_source_query_members(query.query_id, query.revision, &[other], 2)?;
        assert!(matches!(
            verify_query_revision(&store, query.query_id, query.revision),
            Err(CatalogError::SourceQueryRevisionConflict { .. })
        ));
        verify_query_revision(&store, next.query_id, next.revision)?;
        store.remove_chosen_source(other, 3)?;
        assert!(matches!(
            verify_query_revision(&store, next.query_id, next.revision),
            Err(CatalogError::SourceQueryRevisionConflict { .. })
        ));
        Ok(())
    }

    #[test]
    fn query_resources_cannot_alias_display_ids_or_another_roots_location()
    -> Result<(), Box<dyn std::error::Error>> {
        let item = CatalogLayoutAsset {
            item_id: Uuid::new_v4(),
            root_id: Uuid::new_v4(),
            metadata: BrowseLayoutAsset {
                asset_id: Uuid::new_v4(),
                location_key: Uuid::new_v4(),
                width: Some(400),
                height: Some(200),
                quarter_turns: 0,
                crop_width: 1.0,
                crop_height: 1.0,
                canvas_rect: None,
            },
        };
        let context = ViewportContentContext::SourceQuery(ViewportSourceQueryContext {
            query_id: Uuid::new_v4().to_string(),
            revision: 1,
            filter: BrowseClassificationFilterPayload {
                minimum_rating: None,
                favorite_only: false,
                label: None,
            },
            sort: BrowseSortPayload::default(),
        });
        let mut payload: ViewportScenePayload = serde_json::from_value(
            serde_json::json!({"sourceQueryContext": match &context { ViewportContentContext::SourceQuery(query) => query, _ => return Err("unexpected fixture scope".into()) },"totalAssets":1,"windowOffset":0,"windowLimit":32,"assets":[{"itemId":item.item_id,"assetId":item.metadata.asset_id,"resource":{"rootId":item.root_id,"locationKey":item.metadata.location_key},"layoutIndex":0,"aspectRatio":2.0,"quarterTurns":0,"straightenDegrees":0.0,"cropRect":[0,0,1,1],"cropEditing":false,"cropAspectRatio":null,"canvasRect":null,"selected":true,"active":true,"accessibilityLabel":"Image"}]}),
        )?;
        assert!(validate_query_resources(&context, std::slice::from_ref(&item), &payload).is_ok());
        payload.assets[0]
            .resource
            .as_mut()
            .ok_or("resource absent")?
            .location_key = item.item_id.to_string();
        assert!(validate_query_resources(&context, std::slice::from_ref(&item), &payload).is_err());
        payload.assets[0].resource = None;
        assert!(validate_query_resources(&context, std::slice::from_ref(&item), &payload).is_err());
        Ok(())
    }
}
