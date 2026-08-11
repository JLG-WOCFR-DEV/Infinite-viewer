use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use atlas_rename_core::{PreparedRenameOperation, RenameOperationLineage, RenameOperationState};
use atlas_rename_runtime::{
    BatchRenameSelection, PreparedBatchRename, RenameExecutionError, SystemJournalClock,
    execute_prepared_rename, prepare_batch_rename, prepare_batch_rename_undo, recover_forward_rename,
};
use catalog_store::{
    CatalogStore, CatalogStoreConfig, UserRenameOperation, UserRenameOperationAction,
    UserRenameOperationCursor,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use uuid::Uuid;

use crate::library_commands::catalog_database_path;

const MAX_PENDING_RENAME_PREVIEWS: usize = 16;
const RENAME_PREVIEW_TTL: Duration = Duration::from_mins(5);
const DEFAULT_RENAME_OPERATIONS_PAGE_SIZE: usize = 25;
const MAX_RENAME_OPERATIONS_PAGE_SIZE: usize = 100;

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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameUndoPreviewPayload {
    root_id: String,
    completed_operation_id: String,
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameOperationsListPayload {
    root_id: String,
    limit: Option<usize>,
    cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameOperationStatusPayload {
    root_id: String,
    operation_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameOperationSummaryPayload {
    operation_id: String,
    root_id: String,
    kind: &'static str,
    parent_operation_id: Option<String>,
    state: &'static str,
    entry_count: usize,
    revision: String,
    created_at_ms: String,
    updated_at_ms: String,
    available_action: Option<&'static str>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameOperationsPagePayload {
    operations: Vec<RenameOperationSummaryPayload>,
    next_cursor: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameExecutionResultPayload {
    operation_id: String,
    state: &'static str,
    renamed_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameCommandError {
    code: &'static str,
    message: &'static str,
}

impl RenameCommandError {
    const fn new(code: &'static str, message: &'static str) -> Self {
        Self { code, message }
    }

    const fn stale_preview() -> Self {
        Self::new(
            "stalePreview",
            "La confirmation ne correspond plus à l’aperçu affiché.",
        )
    }

    const fn expired_preview() -> Self {
        Self::new(
            "expiredPreview",
            "L’aperçu a expiré. Préparez à nouveau le renommage.",
        )
    }

    const fn unavailable() -> Self {
        Self::new(
            "unavailable",
            "Le service de renommage est temporairement indisponible.",
        )
    }

    const fn invalid_request() -> Self {
        Self::new(
            "invalidRequest",
            "La demande d’historique de renommage est invalide.",
        )
    }

    const fn indeterminate() -> Self {
        Self::new(
            "indeterminate",
            "La réponse du renommage a été interrompue. La même opération peut être reprise.",
        )
    }

    const fn manual_attention() -> Self {
        Self::new(
            "manualAttention",
            "Le renommage nécessite une vérification manuelle avant de continuer.",
        )
    }

    const fn undo_unavailable() -> Self {
        Self::new(
            "undoUnavailable",
            "L’annulation n’est plus disponible pour cette opération.",
        )
    }

    const fn undo_conflict() -> Self {
        Self::new(
            "undoConflict",
            "Les fichiers ont changé depuis le renommage. Aucun fichier n’a été modifié.",
        )
    }
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects AppHandle and deserializes the owned history request"
)]
pub async fn rename_operations_list(
    app: AppHandle,
    payload: RenameOperationsListPayload,
) -> Result<RenameOperationsPagePayload, RenameCommandError> {
    let root_id = parse_query_uuid(&payload.root_id)?;
    let limit = payload.limit.unwrap_or(DEFAULT_RENAME_OPERATIONS_PAGE_SIZE);
    if !(1..=MAX_RENAME_OPERATIONS_PAGE_SIZE).contains(&limit) {
        return Err(RenameCommandError::invalid_request());
    }
    let cursor = payload
        .cursor
        .as_deref()
        .map(|token| UserRenameOperationCursor::decode_token(root_id, token))
        .transpose()
        .map_err(|_| RenameCommandError::invalid_request())?;
    let database_path = catalog_database_path(&app).map_err(|_| RenameCommandError::unavailable())?;
    tokio::task::spawn_blocking(move || {
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|_| RenameCommandError::unavailable())?;
        let page = store
            .list_user_rename_operations(root_id, cursor, limit)
            .map_err(|_| RenameCommandError::unavailable())?;
        Ok(RenameOperationsPagePayload {
            operations: page
                .operations
                .into_iter()
                .map(|operation| rename_operation_summary_payload(root_id, operation))
                .collect(),
            next_cursor: page.next_cursor.map(UserRenameOperationCursor::encode_token),
        })
    })
    .await
    .map_err(|_| RenameCommandError::unavailable())?
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects AppHandle and deserializes the owned status request"
)]
pub async fn rename_operation_status(
    app: AppHandle,
    payload: RenameOperationStatusPayload,
) -> Result<Option<RenameOperationSummaryPayload>, RenameCommandError> {
    let root_id = parse_query_uuid(&payload.root_id)?;
    let operation_id = parse_query_uuid(&payload.operation_id)?;
    let database_path = catalog_database_path(&app).map_err(|_| RenameCommandError::unavailable())?;
    tokio::task::spawn_blocking(move || {
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|_| RenameCommandError::unavailable())?;
        store
            .rename_operation_status(root_id, operation_id)
            .map(|operation| operation.map(|operation| rename_operation_summary_payload(root_id, operation)))
            .map_err(|_| RenameCommandError::unavailable())
    })
    .await
    .map_err(|_| RenameCommandError::unavailable())?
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
    ) -> Result<Option<PreparedRenameOperation>, RenameCommandError> {
        self.remove_expired(now);
        let Some(pending) = self.pending.get(&preview_id) else {
            return Ok(None);
        };
        if encode_hash(pending.operation.plan_hash()) != plan_hash {
            return Err(RenameCommandError::stale_preview());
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
    reason = "Tauri injects AppHandle/State and deserializes the owned Undo preview request"
)]
pub async fn rename_undo_preview(
    app: AppHandle,
    state: State<'_, RenameCommandState>,
    payload: RenameUndoPreviewPayload,
) -> Result<RenamePreviewResultPayload, RenameCommandError> {
    let database_path = catalog_database_path(&app).map_err(|_| RenameCommandError::unavailable())?;
    let root_id = Uuid::parse_str(&payload.root_id).map_err(|_| RenameCommandError::undo_unavailable())?;
    let completed_operation_id = Uuid::parse_str(&payload.completed_operation_id)
        .map_err(|_| RenameCommandError::undo_unavailable())?;
    let undo_operation_id = Uuid::new_v4();
    let created_at_ms = epoch_ms().map_err(|_| RenameCommandError::unavailable())?;
    let prepared = tokio::task::spawn_blocking(move || {
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|_| RenameCommandError::unavailable())?;
        prepare_batch_rename_undo(
            &mut store,
            root_id,
            completed_operation_id,
            undo_operation_id,
            created_at_ms,
        )
        .map_err(|error| map_undo_preview_error(&error))
    })
    .await
    .map_err(|_| RenameCommandError::unavailable())??;

    let result = preview_payload(&prepared);
    state
        .previews
        .lock()
        .map_err(|_| RenameCommandError::unavailable())?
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
) -> Result<RenameExecutionResultPayload, RenameCommandError> {
    let preview_id = Uuid::parse_str(&payload.preview_id).map_err(|_| RenameCommandError::stale_preview())?;
    let requested_plan_hash = payload.plan_hash;
    let operation = state
        .previews
        .lock()
        .map_err(|_| RenameCommandError::unavailable())?
        .take_confirmed(preview_id, &requested_plan_hash, Instant::now())?;
    let database_path = catalog_database_path(&app).map_err(|_| RenameCommandError::unavailable())?;
    tokio::task::spawn_blocking(move || {
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|_| RenameCommandError::unavailable())?;
        if operation.is_none() {
            let persisted_plan_hash = store
                .rename_operation_plan_hash(preview_id)
                .map_err(|_| RenameCommandError::unavailable())?;
            validate_recovery_plan_hash(persisted_plan_hash, &requested_plan_hash)?;
        }
        if let Some(operation) = operation {
            let receipt = execute_prepared_rename(&mut store, &operation, &mut SystemJournalClock)
                .map_err(|error| map_execution_error(&error))?;
            return Ok(RenameExecutionResultPayload {
                operation_id: receipt.operation_id.to_string(),
                state: "completed",
                renamed_count: receipt.published_entries,
            });
        }
        match recover_forward_rename(&mut store, preview_id, &mut SystemJournalClock) {
            Ok(receipt) if receipt.state == RenameOperationState::Completed => {
                Ok(RenameExecutionResultPayload {
                    operation_id: receipt.operation_id.to_string(),
                    state: "completed",
                    renamed_count: receipt.published_entries,
                })
            }
            Err(RenameExecutionError::OperationNotFound) => Err(RenameCommandError::expired_preview()),
            Err(RenameExecutionError::RecoveryConflict | RenameExecutionError::RollbackConflict) => {
                Err(RenameCommandError::manual_attention())
            }
            Ok(_) | Err(_) => Err(RenameCommandError::indeterminate()),
        }
    })
    .await
    .map_err(|_| RenameCommandError::indeterminate())?
}

const fn map_undo_preview_error(error: &RenameExecutionError) -> RenameCommandError {
    match error {
        RenameExecutionError::UndoPreflight(_) => RenameCommandError::undo_conflict(),
        RenameExecutionError::OperationNotFound
        | RenameExecutionError::InvalidSelectionIdentity
        | RenameExecutionError::InvalidUndoOperationIdentity
        | RenameExecutionError::InvalidUndoEvidence
        | RenameExecutionError::UndoPlan(_) => RenameCommandError::undo_unavailable(),
        _ => RenameCommandError::unavailable(),
    }
}

const fn map_execution_error(error: &RenameExecutionError) -> RenameCommandError {
    match error {
        RenameExecutionError::ExecutionPreviewStale => RenameCommandError::stale_preview(),
        _ => RenameCommandError::indeterminate(),
    }
}

fn rename_operation_summary_payload(
    root_id: Uuid,
    operation: UserRenameOperation,
) -> RenameOperationSummaryPayload {
    let (kind, parent_operation_id) = match operation.lineage {
        RenameOperationLineage::Legacy => ("legacy", None),
        RenameOperationLineage::Forward => ("forward", None),
        RenameOperationLineage::Undo { parent_operation_id } => {
            ("undo", Some(parent_operation_id.to_string()))
        }
    };
    RenameOperationSummaryPayload {
        operation_id: operation.operation_id.to_string(),
        root_id: root_id.to_string(),
        kind,
        parent_operation_id,
        state: rename_operation_state_payload(operation.state),
        entry_count: operation.entry_count,
        revision: operation.revision.to_string(),
        created_at_ms: operation.created_at_ms.to_string(),
        updated_at_ms: operation.updated_at_ms.to_string(),
        available_action: match operation.action {
            UserRenameOperationAction::Undo => Some("undo"),
            UserRenameOperationAction::Resume => Some("resume"),
            UserRenameOperationAction::ReviewRoot => Some("reviewRoot"),
            UserRenameOperationAction::None => None,
        },
    }
}

const fn rename_operation_state_payload(state: RenameOperationState) -> &'static str {
    match state {
        RenameOperationState::Prepared => "prepared",
        RenameOperationState::Staging => "staging",
        RenameOperationState::Publishing => "publishing",
        RenameOperationState::CatalogPending => "catalogPending",
        RenameOperationState::RollingBack => "rollingBack",
        RenameOperationState::Completed => "completed",
        RenameOperationState::RolledBack => "rolledBack",
        RenameOperationState::Cancelled => "cancelled",
        RenameOperationState::NeedsAttention => "needsAttention",
    }
}

fn parse_query_uuid(value: &str) -> Result<Uuid, RenameCommandError> {
    Uuid::parse_str(value)
        .ok()
        .filter(|identifier| !identifier.is_nil())
        .ok_or_else(RenameCommandError::invalid_request)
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

fn validate_recovery_plan_hash(
    persisted_plan_hash: Option<[u8; 32]>,
    requested_plan_hash: &str,
) -> Result<(), RenameCommandError> {
    let persisted_plan_hash = persisted_plan_hash.ok_or_else(RenameCommandError::expired_preview)?;
    if encode_hash(persisted_plan_hash) != requested_plan_hash {
        return Err(RenameCommandError::stale_preview());
    }
    Ok(())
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
    fn registry_requires_the_exact_hash_without_consuming_the_preview() {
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
                .take_confirmed(preview_id, &encode_hash([0x11; 32]), now)
                .unwrap_or_else(|error| unreachable!("matching preview must be accepted: {error:?}"))
                .is_some()
        );
        assert!(
            registry
                .take_confirmed(preview_id, &encode_hash([0x11; 32]), now)
                .unwrap_or_else(|error| unreachable!("consumed preview lookup must succeed: {error:?}"))
                .is_none()
        );
    }

    #[test]
    fn registry_expires_and_bounds_native_preview_capabilities() {
        let now = Instant::now();
        let mut registry = RenamePreviewRegistry::default();
        let mut ids = Vec::new();
        for index in 0..=MAX_PENDING_RENAME_PREVIEWS {
            let preview_id = Uuid::new_v4();
            ids.push(preview_id);
            let hash_byte =
                u8::try_from(index).unwrap_or_else(|_| unreachable!("preview index must fit in u8"));
            registry.insert_operation(prepared_operation(preview_id, [hash_byte; 32]), now);
        }
        assert!(
            registry
                .take_confirmed(ids[0], &encode_hash([0; 32]), now)
                .unwrap_or_else(|error| unreachable!("evicted preview lookup must succeed: {error:?}"))
                .is_none()
        );
        let newest = *ids
            .last()
            .unwrap_or_else(|| unreachable!("newest preview must exist"));
        let newest_hash = u8::try_from(MAX_PENDING_RENAME_PREVIEWS)
            .unwrap_or_else(|_| unreachable!("preview limit must fit in u8"));
        assert!(
            registry
                .take_confirmed(
                    newest,
                    &encode_hash([newest_hash; 32]),
                    now + RENAME_PREVIEW_TTL + Duration::from_millis(1),
                )
                .unwrap_or_else(|error| unreachable!("expired preview lookup must succeed: {error:?}"))
                .is_none()
        );
    }

    #[test]
    fn consumed_preview_recovery_requires_the_persisted_plan_hash() {
        let plan_hash = [0x31; 32];
        assert!(validate_recovery_plan_hash(Some(plan_hash), &encode_hash(plan_hash)).is_ok());
        assert!(matches!(
            validate_recovery_plan_hash(Some(plan_hash), &encode_hash([0x32; 32])),
            Err(RenameCommandError {
                code: "stalePreview",
                ..
            })
        ));
        assert!(matches!(
            validate_recovery_plan_hash(None, &encode_hash(plan_hash)),
            Err(RenameCommandError {
                code: "expiredPreview",
                ..
            })
        ));
    }

    #[test]
    fn undo_preview_payload_is_camel_case_and_rejects_unknown_fields() {
        let root_id = Uuid::new_v4().to_string();
        let completed_operation_id = Uuid::new_v4().to_string();
        let payload = serde_json::from_value::<RenameUndoPreviewPayload>(serde_json::json!({
            "rootId": root_id,
            "completedOperationId": completed_operation_id,
        }))
        .unwrap_or_else(|error| unreachable!("valid Undo preview payload must decode: {error}"));
        assert_eq!(payload.root_id, root_id);
        assert_eq!(payload.completed_operation_id, completed_operation_id);
        assert!(
            serde_json::from_value::<RenameUndoPreviewPayload>(serde_json::json!({
                "rootId": Uuid::new_v4().to_string(),
                "completedOperationId": Uuid::new_v4().to_string(),
                "path": "/private/native/path.png",
            }))
            .is_err()
        );
    }

    #[test]
    fn history_payloads_are_strict_root_scoped_and_optional() {
        let root_id = Uuid::new_v4().to_string();
        let operation_id = Uuid::new_v4().to_string();
        let list = serde_json::from_value::<RenameOperationsListPayload>(serde_json::json!({
            "rootId": root_id,
        }))
        .unwrap_or_else(|error| unreachable!("valid history payload must decode: {error}"));
        assert_eq!(list.root_id, root_id);
        assert_eq!(list.limit, None);
        assert_eq!(list.cursor, None);

        let status = serde_json::from_value::<RenameOperationStatusPayload>(serde_json::json!({
            "rootId": root_id,
            "operationId": operation_id,
        }))
        .unwrap_or_else(|error| unreachable!("valid status payload must decode: {error}"));
        assert_eq!(status.root_id, root_id);
        assert_eq!(status.operation_id, operation_id);
        assert!(
            serde_json::from_value::<RenameOperationsListPayload>(serde_json::json!({
                "rootId": root_id,
                "path": "/private/root",
            }))
            .is_err()
        );
        assert!(
            serde_json::from_value::<RenameOperationStatusPayload>(serde_json::json!({
                "rootId": root_id,
                "operationId": operation_id,
                "failureCode": "private_failure",
            }))
            .is_err()
        );
    }

    #[test]
    fn history_summary_snapshot_contains_only_redacted_transport_fields() {
        let root_id = Uuid::from_u128(1);
        let operation_id = Uuid::from_u128(2);
        let parent_operation_id = Uuid::from_u128(3);
        let payload = RenameOperationsPagePayload {
            operations: vec![rename_operation_summary_payload(
                root_id,
                UserRenameOperation {
                    operation_id,
                    lineage: RenameOperationLineage::Undo { parent_operation_id },
                    state: RenameOperationState::CatalogPending,
                    entry_count: 2,
                    revision: u64::MAX,
                    created_at_ms: 1_000,
                    updated_at_ms: i64::MAX,
                    action: UserRenameOperationAction::Resume,
                },
            )],
            next_cursor: None,
        };
        let serialized = serde_json::to_value(payload)
            .unwrap_or_else(|error| unreachable!("redacted history payload must serialize: {error}"));
        assert_eq!(
            serialized,
            serde_json::json!({
                "operations": [{
                    "operationId": operation_id.to_string(),
                    "rootId": root_id.to_string(),
                    "kind": "undo",
                    "parentOperationId": parent_operation_id.to_string(),
                    "state": "catalogPending",
                    "entryCount": 2,
                    "revision": u64::MAX.to_string(),
                    "createdAtMs": "1000",
                    "updatedAtMs": i64::MAX.to_string(),
                    "availableAction": "resume",
                }],
                "nextCursor": null,
            })
        );
        let encoded = serialized.to_string();
        for forbidden in [
            "path",
            "name",
            "fingerprint",
            "failure",
            "planHash",
            "analysisHash",
        ] {
            assert!(
                !encoded
                    .to_ascii_lowercase()
                    .contains(&forbidden.to_ascii_lowercase())
            );
        }
    }

    #[test]
    fn history_summary_maps_every_closed_state_and_action() {
        for (state, expected) in [
            (RenameOperationState::Prepared, "prepared"),
            (RenameOperationState::Staging, "staging"),
            (RenameOperationState::Publishing, "publishing"),
            (RenameOperationState::CatalogPending, "catalogPending"),
            (RenameOperationState::RollingBack, "rollingBack"),
            (RenameOperationState::Completed, "completed"),
            (RenameOperationState::RolledBack, "rolledBack"),
            (RenameOperationState::Cancelled, "cancelled"),
            (RenameOperationState::NeedsAttention, "needsAttention"),
        ] {
            assert_eq!(rename_operation_state_payload(state), expected);
        }
        for (action, expected) in [
            (UserRenameOperationAction::Undo, Some("undo")),
            (UserRenameOperationAction::Resume, Some("resume")),
            (UserRenameOperationAction::ReviewRoot, Some("reviewRoot")),
            (UserRenameOperationAction::None, None),
        ] {
            let payload = rename_operation_summary_payload(
                Uuid::from_u128(10),
                UserRenameOperation {
                    operation_id: Uuid::from_u128(11),
                    lineage: RenameOperationLineage::Forward,
                    state: RenameOperationState::Completed,
                    entry_count: 1,
                    revision: 0,
                    created_at_ms: 1,
                    updated_at_ms: 1,
                    action,
                },
            );
            assert_eq!(payload.available_action, expected);
            assert_eq!(payload.parent_operation_id, None);
            assert_eq!(payload.kind, "forward");
        }
    }

    #[test]
    fn execution_preview_stale_is_non_retryable_while_unknown_boundaries_are_indeterminate() {
        assert!(matches!(
            map_execution_error(&RenameExecutionError::ExecutionPreviewStale),
            RenameCommandError {
                code: "stalePreview",
                ..
            }
        ));
        assert!(matches!(
            map_execution_error(&RenameExecutionError::OperationNotFound),
            RenameCommandError {
                code: "indeterminate",
                ..
            }
        ));
        assert!(matches!(
            map_undo_preview_error(&RenameExecutionError::OperationNotFound),
            RenameCommandError {
                code: "undoUnavailable",
                ..
            }
        ));
        assert!(matches!(
            map_undo_preview_error(&RenameExecutionError::InvalidSelectionIdentity),
            RenameCommandError {
                code: "undoUnavailable",
                ..
            }
        ));
    }
}
