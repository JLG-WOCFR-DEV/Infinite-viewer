use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use atlas_rename_core::{PreparedRenameOperation, RenameOperationState};
use atlas_rename_runtime::{
    BatchRenameSelection, PreparedBatchRename, SystemJournalClock, execute_prepared_rename,
    prepare_batch_rename,
};
use catalog_store::{CatalogStore, CatalogStoreConfig};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use uuid::Uuid;

use crate::library_commands::catalog_database_path;

const MAX_PENDING_RENAME_PREVIEWS: usize = 16;
const RENAME_PREVIEW_TTL: Duration = Duration::from_mins(5);

#[derive(Default)]
pub struct RenameCommandState {
    previews: Mutex<RenamePreviewRegistry>,
}

#[derive(Default)]
struct RenamePreviewRegistry {
    pending: HashMap<Uuid, PendingRenamePreview>,
    order: VecDeque<Uuid>,
}

struct PendingRenamePreview {
    operation: PreparedRenameOperation,
    created_at: Instant,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameSelectionPayload {
    asset_id: String,
    location_key: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenamePreviewPayload {
    root_id: String,
    template: String,
    selections: Vec<RenameSelectionPayload>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenamePreviewEntryPayload {
    asset_id: String,
    location_key: String,
    source_name: String,
    target_name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenamePreviewResultPayload {
    preview_id: String,
    plan_hash: String,
    analysis_hash: String,
    entry_count: usize,
    entries: Vec<RenamePreviewEntryPayload>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameExecutePayload {
    preview_id: String,
    plan_hash: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameExecutionResultPayload {
    operation_id: String,
    state: &'static str,
    renamed_count: usize,
}

impl RenamePreviewRegistry {
    fn insert(&mut self, prepared: PreparedBatchRename, now: Instant) {
        self.insert_operation(prepared.into_operation(), now);
    }

    fn insert_operation(&mut self, operation: PreparedRenameOperation, now: Instant) {
        self.remove_expired(now);
        let operation_id = operation.operation_id();
        self.pending.insert(
            operation_id,
            PendingRenamePreview {
                operation,
                created_at: now,
            },
        );
        self.order.retain(|candidate| *candidate != operation_id);
        self.order.push_back(operation_id);
        while self.pending.len() > MAX_PENDING_RENAME_PREVIEWS {
            if let Some(oldest) = self.order.pop_front() {
                self.pending.remove(&oldest);
            }
        }
    }

    fn take_confirmed(
        &mut self,
        preview_id: Uuid,
        plan_hash: &str,
        now: Instant,
    ) -> Result<Option<PreparedRenameOperation>, String> {
        self.remove_expired(now);
        let Some(pending) = self.pending.get(&preview_id) else {
            return Ok(None);
        };
        if encode_hash(pending.operation.plan_hash()) != plan_hash {
            return Err("La confirmation ne correspond plus à l’aperçu affiché.".to_owned());
        }
        self.order.retain(|candidate| *candidate != preview_id);
        Ok(self.pending.remove(&preview_id).map(|preview| preview.operation))
    }

    fn remove_expired(&mut self, now: Instant) {
        self.pending
            .retain(|_, preview| now.saturating_duration_since(preview.created_at) <= RENAME_PREVIEW_TTL);
        self.order
            .retain(|preview_id| self.pending.contains_key(preview_id));
    }
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects AppHandle/State and deserializes the owned preview request"
)]
pub async fn rename_preview(
    app: AppHandle,
    state: State<'_, RenameCommandState>,
    payload: RenamePreviewPayload,
) -> Result<RenamePreviewResultPayload, String> {
    let database_path = catalog_database_path(&app)?;
    let root_id = parse_uuid(&payload.root_id, "racine")?;
    let selections = payload
        .selections
        .into_iter()
        .map(|selection| {
            Ok(BatchRenameSelection {
                asset_id: parse_uuid(&selection.asset_id, "asset")?,
                location_id: parse_uuid(&selection.location_key, "localisation")?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let operation_id = Uuid::new_v4();
    let created_at_ms = epoch_ms()?;
    let template = payload.template;
    let prepared = tokio::task::spawn_blocking(move || {
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|_| "Le catalogue de renommage est indisponible.".to_owned())?;
        prepare_batch_rename(
            &store,
            root_id,
            &selections,
            &template,
            operation_id,
            created_at_ms,
        )
        .map_err(|_| "L’aperçu ne peut pas être validé sur les fichiers actuels.".to_owned())
    })
    .await
    .map_err(|_| "La préparation du renommage a été interrompue.".to_owned())??;

    let result = preview_payload(&prepared);
    state
        .previews
        .lock()
        .map_err(|_| "Le registre d’aperçus est indisponible.".to_owned())?
        .insert(prepared, Instant::now());
    Ok(result)
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects AppHandle/State and deserializes the owned confirmation request"
)]
pub async fn rename_execute(
    app: AppHandle,
    state: State<'_, RenameCommandState>,
    payload: RenameExecutePayload,
) -> Result<RenameExecutionResultPayload, String> {
    let preview_id = parse_uuid(&payload.preview_id, "aperçu")?;
    let operation = state
        .previews
        .lock()
        .map_err(|_| "Le registre d’aperçus est indisponible.".to_owned())?
        .take_confirmed(preview_id, &payload.plan_hash, Instant::now())?;
    let database_path = catalog_database_path(&app)?;
    tokio::task::spawn_blocking(move || {
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|_| "Le catalogue de renommage est indisponible.".to_owned())?;
        if let Some(operation) = operation {
            let receipt = execute_prepared_rename(&mut store, &operation, &mut SystemJournalClock)
                .map_err(|_| "Le renommage a été interrompu et sera repris en sécurité.".to_owned())?;
            return Ok(RenameExecutionResultPayload {
                operation_id: receipt.operation_id.to_string(),
                state: "completed",
                renamed_count: receipt.published_entries,
            });
        }
        match store
            .terminal_rename_operation(preview_id)
            .map_err(|_| "Le journal de renommage est indisponible.".to_owned())?
        {
            Some(terminal) if terminal.state == RenameOperationState::Completed => {
                Ok(RenameExecutionResultPayload {
                    operation_id: terminal.operation_id.to_string(),
                    state: "completed",
                    renamed_count: terminal.entry_count,
                })
            }
            _ => Err("L’aperçu a expiré. Préparez à nouveau le renommage.".to_owned()),
        }
    })
    .await
    .map_err(|_| "L’exécution du renommage a été interrompue.".to_owned())?
}

fn preview_payload(prepared: &PreparedBatchRename) -> RenamePreviewResultPayload {
    RenamePreviewResultPayload {
        preview_id: prepared.operation_id().to_string(),
        plan_hash: encode_hash(prepared.plan_hash()),
        analysis_hash: encode_hash(prepared.analysis_hash()),
        entry_count: prepared.entries().len(),
        entries: prepared
            .entries()
            .iter()
            .map(|entry| RenamePreviewEntryPayload {
                asset_id: entry.asset_id.to_string(),
                location_key: entry.location_id.to_string(),
                source_name: entry.source_name.clone(),
                target_name: entry.target_name.clone(),
            })
            .collect(),
    }
}

fn parse_uuid(value: &str, kind: &str) -> Result<Uuid, String> {
    Uuid::parse_str(value).map_err(|_| format!("Identifiant {kind} invalide."))
}

fn epoch_ms() -> Result<i64, String> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "L’horloge système est indisponible.".to_owned())?;
    i64::try_from(elapsed.as_millis()).map_err(|_| "L’horloge système est hors limites.".to_owned())
}

fn encode_hash(value: [u8; 32]) -> String {
    blake3::Hash::from_bytes(value).to_hex().to_string()
}

#[cfg(test)]
mod tests {
    use atlas_native_file_id::{NativeFileIdKey, NativeFileIdParts};
    use atlas_native_path_key::NativePathKey;
    use atlas_rename_core::{
        NativeTimestamp, PreparedRenameEntry, PreparedRenameOperation, RenameFingerprint, TransitionKind,
    };

    use super::*;

    fn prepared_operation(operation_id: Uuid, plan_hash: [u8; 32]) -> PreparedRenameOperation {
        #[cfg(unix)]
        let (source_path, target_path, staging_path, file_id_parts) = (
            "/tmp/source.png",
            "/tmp/target.png",
            "/tmp/.iv-stage",
            NativeFileIdParts::Unix { device: 1, inode: 2 },
        );
        #[cfg(windows)]
        let (source_path, target_path, staging_path, file_id_parts) = (
            r"C:\source.png",
            r"C:\target.png",
            r"C:\.iv-stage",
            NativeFileIdParts::Windows {
                volume_serial: 1,
                file_id: [1; 16],
            },
        );
        let source = NativePathKey::from_absolute_path(std::path::Path::new(source_path))
            .unwrap_or_else(|error| unreachable!("test path must be valid: {error}"));
        let target = NativePathKey::from_absolute_path(std::path::Path::new(target_path))
            .unwrap_or_else(|error| unreachable!("test path must be valid: {error}"));
        let staging = NativePathKey::from_absolute_path(std::path::Path::new(staging_path))
            .unwrap_or_else(|error| unreachable!("test path must be valid: {error}"));
        let file_id = NativeFileIdKey::from_parts(file_id_parts)
            .unwrap_or_else(|error| unreachable!("test file ID must be valid: {error}"));
        let timestamp =
            NativeTimestamp::new(1, 0).unwrap_or_else(|| unreachable!("test timestamp must be valid"));
        PreparedRenameOperation::new(
            operation_id,
            Uuid::new_v4(),
            plan_hash,
            [0x22; 32],
            0,
            vec![PreparedRenameEntry::new(
                Uuid::new_v4(),
                Uuid::new_v4(),
                source,
                target,
                staging,
                RenameFingerprint::new(file_id, 1, timestamp),
                TransitionKind::Rename,
                None,
                None,
                0,
            )],
        )
        .unwrap_or_else(|error| unreachable!("test operation must be valid: {error}"))
    }

    #[test]
    fn registry_requires_the_exact_hash_without_consuming_the_preview() -> Result<(), String> {
        let now = Instant::now();
        let preview_id = Uuid::new_v4();
        let mut registry = RenamePreviewRegistry::default();
        registry.insert_operation(prepared_operation(preview_id, [0x11; 32]), now);

        assert!(
            registry
                .take_confirmed(preview_id, &encode_hash([0x12; 32]), now)
                .is_err()
        );
        assert!(
            registry
                .take_confirmed(preview_id, &encode_hash([0x11; 32]), now)?
                .is_some()
        );
        assert!(
            registry
                .take_confirmed(preview_id, &encode_hash([0x11; 32]), now)?
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn registry_expires_and_bounds_native_preview_capabilities() -> Result<(), String> {
        let now = Instant::now();
        let mut registry = RenamePreviewRegistry::default();
        let mut ids = Vec::new();
        for index in 0..=MAX_PENDING_RENAME_PREVIEWS {
            let preview_id = Uuid::new_v4();
            ids.push(preview_id);
            let hash_byte = u8::try_from(index).map_err(|_| "preview index overflow".to_owned())?;
            registry.insert_operation(prepared_operation(preview_id, [hash_byte; 32]), now);
        }
        assert!(
            registry
                .take_confirmed(ids[0], &encode_hash([0; 32]), now)?
                .is_none()
        );
        let newest = *ids.last().ok_or_else(|| "missing newest preview".to_owned())?;
        let newest_hash =
            u8::try_from(MAX_PENDING_RENAME_PREVIEWS).map_err(|_| "preview limit overflow".to_owned())?;
        assert!(
            registry
                .take_confirmed(
                    newest,
                    &encode_hash([newest_hash; 32]),
                    now + RENAME_PREVIEW_TTL + Duration::from_millis(1),
                )?
                .is_none()
        );
        Ok(())
    }
}
