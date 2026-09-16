use atlas_app::ViewportCatalogContext;
use catalog_store::{BrowseClassificationFilter, BrowseLayoutAsset, CatalogStore, CatalogStoreConfig};
use tauri::AppHandle;
use uuid::Uuid;

use crate::library_commands::browse_sort_from_payload;

/// Layout metadata stays in the native process. Texture residency remains independently paged.
pub async fn load(
    app: &AppHandle,
    context: ViewportCatalogContext,
) -> Result<(ViewportCatalogContext, Vec<BrowseLayoutAsset>), String> {
    let database_path = crate::library_commands::catalog_database_path(app)?;
    tokio::task::spawn_blocking(move || {
        let root_id = Uuid::parse_str(&context.root_id).map_err(|error| error.to_string())?;
        let collection_id = context
            .collection_id
            .as_deref()
            .map(Uuid::parse_str)
            .transpose()
            .map_err(|error| error.to_string())?;
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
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
        Ok((context, assets))
    })
    .await
    .map_err(|error| format!("layout metadata task failed: {error}"))?
}
