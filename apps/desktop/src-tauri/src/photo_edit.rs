use crate::{
    ViewportState,
    file_manager::PhotoSelectionPayload,
    library_commands::catalog_database_path,
    media_worker_host::{MediaWorkerState, NativeDecodedMedia},
};
use atlas_media_protocol::{MediaJobKind, PhotoEditRecipe};
use image::ImageEncoder as _;
use rusqlite::{Connection, OptionalExtension as _, params};
use serde::Serialize;
use std::fs::{self, OpenOptions};
use std::path::Path;
use tauri::{AppHandle, Manager as _, State};
use tauri_plugin_dialog::DialogExt as _;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportCopyResult {
    width: u32,
    height: u32,
    file_name: String,
}

fn color_recipe_key(app: &AppHandle, payload: PhotoSelectionPayload) -> Result<String, String> {
    app.state::<crate::viewer_commands::ViewerSessionState>()
        .color_recipe_key(payload.asset_id)
        .map(|key| key.unwrap_or_else(|| payload.asset_id.to_string()))
}

fn color_connection(app: &AppHandle) -> Result<Connection, String> {
    let connection =
        Connection::open(catalog_database_path(app)?).map_err(|_| "Color settings could not be opened")?;
    connection
        .busy_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| "Color settings are busy")?;
    connection.execute("CREATE TABLE IF NOT EXISTS photo_color_recipes (asset_id TEXT PRIMARY KEY, exposure INTEGER NOT NULL, contrast INTEGER NOT NULL, saturation INTEGER NOT NULL)", []).map_err(|_| "Color settings could not be prepared")?;
    Ok(connection)
}

#[tauri::command]
pub async fn photo_edit_read(app: AppHandle, payload: PhotoSelectionPayload) -> Result<[i16; 3], String> {
    crate::native_work::run(app, move |app| async move {
        let state_app = app.clone();
        let state = state_app.state::<ViewportState>();
        let asset_id = color_recipe_key(&app, payload)?;
        let color = tokio::task::spawn_blocking(move || {
            color_connection(&app)?
                .query_row(
                    "SELECT exposure, contrast, saturation FROM photo_color_recipes WHERE asset_id = ?1",
                    [asset_id],
                    |row| Ok([row.get(0)?, row.get(1)?, row.get(2)?]),
                )
                .optional()
                .map(|color| color.unwrap_or([0, 1000, 1000]))
                .map_err(|_| "Color settings could not be read".to_owned())
        })
        .await
        .map_err(|_| "Color settings were interrupted")??;
        if !viewport_engine::valid_photo_color(color) {
            return Err("Invalid saved color settings".to_owned());
        }
        if let Some(host) = state.host.lock().await.as_mut() {
            host.set_resource_photo_color(payload.asset_id, payload.location_key, color)?;
        }
        Ok(color)
    })
    .await
}

#[tauri::command]
pub async fn photo_edit_preview(
    state: State<'_, ViewportState>,
    payload: PhotoSelectionPayload,
    color: [i16; 3],
) -> Result<(), String> {
    let _activity = state.board_writes.admission.activity()?;
    apply_photo_preview(state.inner(), payload, color).await
}
async fn apply_photo_preview(
    state: &ViewportState,
    payload: PhotoSelectionPayload,
    color: [i16; 3],
) -> Result<(), String> {
    state
        .host
        .lock()
        .await
        .as_mut()
        .ok_or("viewport is unavailable")?
        .set_resource_photo_color(payload.asset_id, payload.location_key, color)
}

#[tauri::command]
pub async fn photo_edit_save(
    app: AppHandle,
    payload: PhotoSelectionPayload,
    color: [i16; 3],
) -> Result<(), String> {
    crate::native_work::run(app, |app| async move {
    let state_app = app.clone();
    let state = state_app.state::<ViewportState>();
    if !viewport_engine::valid_photo_color(color) {
        return Err("Invalid color settings".to_owned());
    }
    let asset_id = color_recipe_key(&app, payload)?;
    tokio::task::spawn_blocking(move || color_connection(&app)?.execute("INSERT INTO photo_color_recipes(asset_id, exposure, contrast, saturation) VALUES (?1,?2,?3,?4) ON CONFLICT(asset_id) DO UPDATE SET exposure=excluded.exposure, contrast=excluded.contrast, saturation=excluded.saturation", params![asset_id,color[0],color[1],color[2]]).map(|_| ()).map_err(|_| "Color settings could not be saved".to_owned())).await.map_err(|_| "Color settings were interrupted")??;
    apply_photo_preview(state.inner(), payload, color).await
    }).await
}

pub async fn current_recipe(
    app: &AppHandle,
    payload: PhotoSelectionPayload,
) -> Result<PhotoEditRecipe, String> {
    app.state::<ViewportState>()
        .host
        .lock()
        .await
        .as_mut()
        .and_then(|host| {
            let item_id = host
                .resource_item_id(payload.asset_id, payload.location_key)?
                .to_owned();
            host.photo_edit_recipe(&item_id)
        })
        .ok_or_else(|| "The selected photo is no longer displayed".to_owned())
}

#[tauri::command]
pub async fn photo_export_copy(
    app: AppHandle,
    payload: PhotoSelectionPayload,
) -> Result<Option<ExportCopyResult>, String> {
    let recipe = current_recipe(&app, payload).await?;
    let dialog_app = app.clone();
    let selected = tokio::task::spawn_blocking(move || {
        dialog_app
            .dialog()
            .file()
            .set_title("Exporter une copie PNG")
            .set_file_name("photo-export.png")
            .add_filter("Image PNG", &["png"])
            .blocking_save_file()
    })
    .await
    .map_err(|_| "Export dialog was interrupted")?;
    let Some(selected) = selected else {
        return Ok(None);
    };
    let destination = selected
        .into_path()
        .map_err(|_| "Export destination is unavailable")?;
    export_to_path(app, payload, recipe, &destination).await.map(Some)
}

async fn export_to_path(
    app: AppHandle,
    payload: PhotoSelectionPayload,
    recipe: PhotoEditRecipe,
    destination: &Path,
) -> Result<ExportCopyResult, String> {
    let destination = destination.to_owned();
    crate::native_work::run(app, |app| async move {
        // Refuse replacement even when the picker offers it: source and existing copies stay intact.
        if destination.exists() {
            return Err("Ce fichier existe déjà. Choisissez un nouveau nom pour la copie.".to_owned());
        }
        let decoded = app
            .state::<MediaWorkerState>()
            .request_native_media(
                payload.asset_id,
                payload.location_key,
                MediaJobKind::DecodeEditedImage { recipe },
            )
            .await?;
        let NativeDecodedMedia::Image(image) = decoded else {
            return Err("Export image is unavailable".to_owned());
        };
        tokio::task::spawn_blocking(move || {
            let media = app.state::<MediaWorkerState>();
            let result = (|| {
                let bytes = media.read_verified_lease(
                    &image.lease,
                    image.asset_id,
                    u64::from(image.image.stride_bytes) * u64::from(image.image.height),
                )?;
                // Native identity is checked again immediately before publishing the copy.
                let _source = media.source_path(payload.asset_id, payload.location_key)?;
                publish_png_copy(&destination, image.image.width, image.image.height, &bytes.bytes)?;
                Ok(ExportCopyResult {
                    width: image.image.width,
                    height: image.image.height,
                    file_name: destination
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                })
            })();
            let released = media.release_lease(image.lease.lease_id);
            match (result, released) {
                (Ok(result), Ok(())) => Ok(result),
                (Err(error), _) | (_, Err(error)) => Err(error),
            }
        })
        .await
        .map_err(|_| "Export was interrupted")?
    })
    .await
}

fn publish_png_copy(destination: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let parent = destination.parent().ok_or("Invalid export destination")?;
    let temporary = parent.join(format!(".infinite-viewer-export-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|_| "La copie ne peut pas être écrite dans ce dossier")?;
        image::codecs::png::PngEncoder::new(&mut file)
            .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
            .map_err(|_| "L’encodage PNG a échoué")?;
        file.sync_all()
            .map_err(|_| "La copie n’a pas pu être finalisée")?;
        // Same-directory publication is atomic and cannot replace an existing file.
        fs::hard_link(&temporary, destination)
            .map_err(|_| "Ce nom existe déjà ou le dossier ne permet pas la publication de la copie")?;
        Ok(())
    })();
    let _cleanup = fs::remove_file(temporary);
    result
}

#[cfg(feature = "e2e")]
#[tauri::command]
pub async fn photo_e2e_export_copy(
    app: AppHandle,
    payload: PhotoSelectionPayload,
    destination: String,
) -> Result<ExportCopyResult, String> {
    let recipe = current_recipe(&app, payload).await?;
    export_to_path(app, payload, recipe, Path::new(&destination)).await
}

#[cfg(test)]
mod tests {
    #[test]
    fn export_never_replaces_an_existing_source_or_copy() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let destination = directory.path().join("original.png");
        std::fs::write(&destination, b"original source bytes")?;
        assert!(super::publish_png_copy(&destination, 1, 1, &[22, 33, 44, 128]).is_err());
        assert_eq!(std::fs::read(&destination)?, b"original source bytes");
        let copy = directory.path().join("copy.png");
        super::publish_png_copy(&copy, 1, 1, &[22, 33, 44, 128])?;
        assert_eq!(image::open(copy)?.to_rgba8().into_raw(), [22, 33, 44, 128]);
        assert_eq!(std::fs::read_dir(directory.path())?.count(), 2);
        Ok(())
    }
}
