use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use atlas_rename_core::{
    PreparedRenameOperation, RenameEntryState, RenameOperationLineage, RenameOperationState, RenameOwner,
};
use atlas_rename_runtime::{
    BatchRenameSelection, PreparedBatchRename, RenameExecutionError, RenameOperationReport,
    SystemJournalClock, execute_prepared_rename, prepare_batch_rename, prepare_batch_rename_undo,
    recover_forward_rename, rename_operation_report as load_rename_operation_report, rollback_forward_rename,
};
use catalog_store::{
    CatalogStore, CatalogStoreConfig, UserRenameOperation, UserRenameOperationAction,
    UserRenameOperationCursor,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use tokio::sync::Mutex as AsyncMutex;
use uuid::Uuid;

use crate::library_commands::catalog_database_path;
use crate::library_watcher::LibraryWatchState;

#[cfg(test)]
mod mutation_permit_bench;

const MAX_PENDING_RENAME_PREVIEWS: usize = 16;
const RENAME_PREVIEW_TTL: Duration = Duration::from_mins(5);
const MAX_PENDING_RENAME_RESUMES: usize = 16;
const RENAME_RESUME_TTL: Duration = Duration::from_mins(5);
const DEFAULT_RENAME_OPERATIONS_PAGE_SIZE: usize = 25;
const MAX_RENAME_OPERATIONS_PAGE_SIZE: usize = 100;

#[derive(Default)]
pub struct RenameCommandState {
    previews: Arc<Mutex<RenamePreviewRegistry>>,
    resumes: Arc<Mutex<RenameResumeRegistry>>,
    mutations: Arc<AsyncMutex<()>>,
    #[cfg(feature = "e2e")]
    e2e_interrupt_after_prepare: std::sync::atomic::AtomicBool,
}

impl RenameCommandState {
    pub(super) fn mutation_gate(&self) -> Arc<AsyncMutex<()>> {
        Arc::clone(&self.mutations)
    }

    #[cfg(feature = "e2e")]
    pub(super) fn interrupt_after_prepare(&self) -> bool {
        self.e2e_interrupt_after_prepare
            .load(std::sync::atomic::Ordering::SeqCst)
    }
}

pub async fn run_rename_mutation<T, F>(
    admission: Arc<crate::native_admission::NativeAdmission>,
    mutations: Arc<AsyncMutex<()>>,
    scan_gate: Arc<AsyncMutex<()>>,
    operation: F,
) -> Result<T, RenameCommandError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, RenameCommandError> + Send + 'static,
{
    let activity = admission
        .activity()
        .map_err(|_| RenameCommandError::unavailable())?;
    tokio::spawn(async move {
        let mutation_permit = mutations.lock_owned().await;
        let scan_permit = scan_gate.lock_owned().await;
        tokio::task::spawn_blocking(move || {
            // Ownership starts before either queue and ends after journal work, independent of IPC.
            let _permits = (activity, mutation_permit, scan_permit);
            operation()
        })
        .await
        .map_err(|_| RenameCommandError::indeterminate())?
    })
    .await
    .map_err(|_| RenameCommandError::indeterminate())?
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct RenameResumeBinding {
    root_id: Uuid,
    operation_id: Uuid,
    revision: u64,
    plan_hash: [u8; 32],
    expected_state: RenameOperationState,
}

#[derive(Default)]
struct RenameResumeRegistry {
    pending: HashMap<Uuid, PendingRenameResume>,
    order: VecDeque<Uuid>,
}

struct PendingRenameResume {
    binding: RenameResumeBinding,
    state: RenameResumeCapabilityState,
    updated_at: Instant,
}

enum RenameResumeCapabilityState {
    Pending,
    Completed(RenameResumeResultPayload),
}

enum RenameResumeAuthorization {
    Execute(RenameResumeBinding),
    Replay(RenameResumeResultPayload),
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameResumePreparePayload {
    root_id: String,
    operation_id: String,
    revision: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameResumeExecutePayload {
    root_id: String,
    operation_id: String,
    revision: String,
    resume_token: String,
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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameOperationReportEntryPayload {
    entry_index: usize,
    asset_id: String,
    location_key: String,
    source_name: String,
    target_name: String,
    state: &'static str,
    updated_at_ms: String,
    attention_required: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameOperationReportPayload {
    operation_id: String,
    root_id: String,
    state: &'static str,
    revision: String,
    updated_at_ms: String,
    attention_required: bool,
    entry_count: usize,
    entries: Vec<RenameOperationReportEntryPayload>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameExecutionResultPayload {
    operation_id: String,
    state: &'static str,
    renamed_count: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameResumePrepareResultPayload {
    resume_token: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameResumeResultPayload {
    operation_id: String,
    root_id: String,
    state: &'static str,
    revision: String,
    entry_count: usize,
    location_keys: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameCommandError {
    code: &'static str,
    message: &'static str,
}

impl RenameCommandError {
    pub(super) const fn new(code: &'static str, message: &'static str) -> Self {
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

    pub(super) const fn unavailable() -> Self {
        Self::new(
            "unavailable",
            "Le service de renommage est temporairement indisponible.",
        )
    }

    pub(super) const fn invalid_request() -> Self {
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

    const fn resume_unavailable() -> Self {
        Self::new(
            "resumeUnavailable",
            "Cette opération ne peut plus être reprise automatiquement.",
        )
    }

    const fn stale_resume() -> Self {
        Self::new(
            "staleResume",
            "L’état du renommage a changé. Actualisez son statut avant de reprendre.",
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

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects AppHandle and deserializes the owned report request"
)]
pub async fn rename_operation_report(
    app: AppHandle,
    payload: RenameOperationStatusPayload,
) -> Result<Option<RenameOperationReportPayload>, RenameCommandError> {
    let root_id = parse_query_uuid(&payload.root_id)?;
    let operation_id = parse_query_uuid(&payload.operation_id)?;
    let database_path = catalog_database_path(&app).map_err(|_| RenameCommandError::unavailable())?;
    tokio::task::spawn_blocking(move || {
        let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|_| RenameCommandError::unavailable())?;
        load_rename_operation_report(&mut store, root_id, operation_id)
            .map(|report| report.map(rename_operation_report_payload))
            .map_err(|_| RenameCommandError::unavailable())
    })
    .await
    .map_err(|_| RenameCommandError::unavailable())?
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects AppHandle/State and deserializes the owned resume request"
)]
pub async fn rename_resume_prepare(
    app: AppHandle,
    state: State<'_, RenameCommandState>,
    payload: RenameResumePreparePayload,
) -> Result<RenameResumePrepareResultPayload, RenameCommandError> {
    let root_id = parse_query_uuid(&payload.root_id)?;
    let operation_id = parse_query_uuid(&payload.operation_id)?;
    let revision = parse_revision(&payload.revision)?;
    let database_path = catalog_database_path(&app).map_err(|_| RenameCommandError::unavailable())?;
    let binding = tokio::task::spawn_blocking(move || {
        let store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
            .map_err(|_| RenameCommandError::unavailable())?;
        load_resume_binding(&store, root_id, operation_id, revision)
    })
    .await
    .map_err(|_| RenameCommandError::unavailable())??;
    let token = Uuid::new_v4();
    state
        .resumes
        .lock()
        .map_err(|_| RenameCommandError::unavailable())?
        .insert(token, binding, Instant::now());
    Ok(RenameResumePrepareResultPayload {
        resume_token: token.to_string(),
    })
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects AppHandle/State and deserializes the owned resume confirmation"
)]
pub async fn rename_resume_execute(
    app: AppHandle,
    state: State<'_, RenameCommandState>,
    payload: RenameResumeExecutePayload,
) -> Result<RenameResumeResultPayload, RenameCommandError> {
    let root_id = parse_query_uuid(&payload.root_id)?;
    let operation_id = parse_query_uuid(&payload.operation_id)?;
    let revision = parse_revision(&payload.revision)?;
    let token = parse_resume_token(&payload.resume_token)?;
    let database_path = catalog_database_path(&app).map_err(|_| RenameCommandError::unavailable())?;
    let resumes = Arc::clone(&state.resumes);
    let mutations = Arc::clone(&state.mutations);
    let scan_gate = app.state::<LibraryWatchState>().shared_scan_gate();
    run_rename_mutation(
        crate::native_work::admission(&app),
        mutations,
        scan_gate,
        move || {
            let authorization = resumes
                .lock()
                .map_err(|_| RenameCommandError::unavailable())?
                .authorize(token, root_id, operation_id, revision, Instant::now())?;
            let binding = match authorization {
                RenameResumeAuthorization::Execute(binding) => binding,
                RenameResumeAuthorization::Replay(result) => return Ok(result),
            };
            let execution = resume_authorized_operation(database_path, binding);
            let mut registry = resumes.lock().map_err(|_| RenameCommandError::indeterminate())?;
            match execution {
                Ok(result) => {
                    registry.complete(token, binding, result.clone(), Instant::now());
                    drop(registry);
                    Ok(result)
                }
                Err(error) => {
                    registry.restore(token, binding, Instant::now());
                    drop(registry);
                    Err(error)
                }
            }
        },
    )
    .await
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects State for a feature-gated E2E arming command that never exists in production"
)]
pub fn rename_e2e_arm_interrupt_after_prepare(state: State<'_, RenameCommandState>) {
    state
        .e2e_interrupt_after_prepare
        .store(true, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(feature = "e2e")]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameE2EStartupRecoveryPayload {
    recovered: usize,
    cancelled: usize,
    rolled_back: usize,
    attention_required: usize,
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects AppHandle for a feature-gated command that replays the same startup recovery as process launch"
)]
pub fn rename_e2e_run_startup_recovery(app: AppHandle) -> Result<RenameE2EStartupRecoveryPayload, String> {
    let database_path = catalog_database_path(&app)?;
    let report = crate::rename_recovery::recover_startup_renames(&database_path)
        .map_err(crate::rename_recovery::StartupRenameRecoveryError::diagnostic_message)?;
    Ok(RenameE2EStartupRecoveryPayload {
        recovered: report.recovered,
        cancelled: report.cancelled,
        rolled_back: report.rolled_back,
        attention_required: report.attention_required,
    })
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
        if !matches!(pending.operation.owner(), RenameOwner::Root(_)) {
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

impl RenameResumeRegistry {
    fn insert(&mut self, token: Uuid, binding: RenameResumeBinding, now: Instant) {
        self.upsert(token, binding, RenameResumeCapabilityState::Pending, now);
    }

    fn authorize(
        &mut self,
        token: Uuid,
        root_id: Uuid,
        operation_id: Uuid,
        revision: u64,
        now: Instant,
    ) -> Result<RenameResumeAuthorization, RenameCommandError> {
        self.remove_expired(now);
        let pending = self
            .pending
            .get_mut(&token)
            .ok_or_else(RenameCommandError::resume_unavailable)?;
        if pending.binding.root_id != root_id
            || pending.binding.operation_id != operation_id
            || pending.binding.revision != revision
        {
            return Err(RenameCommandError::stale_resume());
        }
        pending.updated_at = now;
        let authorization = match &pending.state {
            RenameResumeCapabilityState::Pending => RenameResumeAuthorization::Execute(pending.binding),
            RenameResumeCapabilityState::Completed(result) => {
                RenameResumeAuthorization::Replay(result.clone())
            }
        };
        self.order.retain(|candidate| *candidate != token);
        self.order.push_back(token);
        Ok(authorization)
    }

    fn complete(
        &mut self,
        token: Uuid,
        binding: RenameResumeBinding,
        result: RenameResumeResultPayload,
        now: Instant,
    ) {
        self.upsert(
            token,
            binding,
            RenameResumeCapabilityState::Completed(result),
            now,
        );
    }

    fn restore(&mut self, token: Uuid, binding: RenameResumeBinding, now: Instant) {
        self.upsert(token, binding, RenameResumeCapabilityState::Pending, now);
    }

    fn upsert(
        &mut self,
        token: Uuid,
        binding: RenameResumeBinding,
        state: RenameResumeCapabilityState,
        now: Instant,
    ) {
        self.remove_expired(now);
        self.pending.insert(
            token,
            PendingRenameResume {
                binding,
                state,
                updated_at: now,
            },
        );
        self.order.retain(|candidate| *candidate != token);
        self.order.push_back(token);
        while self.pending.len() > MAX_PENDING_RENAME_RESUMES {
            let Some(evicted) = self.order.pop_front() else {
                break;
            };
            self.pending.remove(&evicted);
        }
    }

    fn remove_expired(&mut self, now: Instant) {
        self.pending
            .retain(|_, pending| now.saturating_duration_since(pending.updated_at) <= RENAME_RESUME_TTL);
        self.order.retain(|token| self.pending.contains_key(token));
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
    let database_path = catalog_database_path(&app).map_err(|_| RenameCommandError::unavailable())?;
    let previews = Arc::clone(&state.previews);
    let mutations = Arc::clone(&state.mutations);
    let scan_gate = app.state::<LibraryWatchState>().shared_scan_gate();
    #[cfg(feature = "e2e")]
    let interrupt_after_prepare = state
        .e2e_interrupt_after_prepare
        .load(std::sync::atomic::Ordering::SeqCst);
    run_rename_mutation(
        crate::native_work::admission(&app),
        mutations,
        scan_gate,
        move || {
            let operation = previews
                .lock()
                .map_err(|_| RenameCommandError::unavailable())?
                .take_confirmed(preview_id, &requested_plan_hash, Instant::now())?;
            let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
                .map_err(|_| RenameCommandError::unavailable())?;
            if operation.is_none() {
                validate_root_replay_owner(&store, preview_id)?;
                let persisted_plan_hash = store
                    .rename_operation_plan_hash(preview_id)
                    .map_err(|_| RenameCommandError::unavailable())?;
                validate_recovery_plan_hash(persisted_plan_hash, &requested_plan_hash)?;
            }
            if let Some(operation) = operation {
                #[cfg(feature = "e2e")]
                if interrupt_after_prepare {
                    store
                        .prepare_rename_operation(&operation)
                        .map_err(|_| RenameCommandError::unavailable())?;
                    return Err(RenameCommandError::indeterminate());
                }
                let receipt = execute_prepared_rename(&mut store, &operation, &mut SystemJournalClock)
                    .map_err(|error| map_execution_error(&error))?;
                return Ok(RenameExecutionResultPayload {
                    operation_id: receipt.operation_id.to_string(),
                    state: "completed",
                    renamed_count: receipt.published_entries,
                });
            }
            #[cfg(feature = "e2e")]
            if interrupt_after_prepare {
                return Err(RenameCommandError::indeterminate());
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
        },
    )
    .await
}

pub fn validate_root_replay_owner(
    store: &CatalogStore,
    operation_id: Uuid,
) -> Result<(), RenameCommandError> {
    match store
        .rename_operation_owner(operation_id)
        .map_err(|_| RenameCommandError::unavailable())?
    {
        Some(RenameOwner::Root(_)) => Ok(()),
        Some(RenameOwner::SourceQuery(_)) => Err(RenameCommandError::stale_preview()),
        None => Err(RenameCommandError::expired_preview()),
    }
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

fn load_resume_binding(
    store: &CatalogStore,
    root_id: Uuid,
    operation_id: Uuid,
    revision: u64,
) -> Result<RenameResumeBinding, RenameCommandError> {
    let operation = store
        .rename_operation_status(root_id, operation_id)
        .map_err(|_| RenameCommandError::unavailable())?
        .ok_or_else(RenameCommandError::resume_unavailable)?;
    if operation.revision != revision || operation.action != UserRenameOperationAction::Resume {
        return Err(RenameCommandError::stale_resume());
    }
    if !matches!(
        operation.state,
        RenameOperationState::Prepared
            | RenameOperationState::Staging
            | RenameOperationState::Publishing
            | RenameOperationState::CatalogPending
            | RenameOperationState::RollingBack
    ) {
        return Err(RenameCommandError::resume_unavailable());
    }
    let plan_hash = store
        .rename_operation_plan_hash(operation_id)
        .map_err(|_| RenameCommandError::unavailable())?
        .ok_or_else(RenameCommandError::resume_unavailable)?;
    Ok(RenameResumeBinding {
        root_id,
        operation_id,
        revision,
        plan_hash,
        expected_state: operation.state,
    })
}

fn resume_authorized_operation(
    database_path: std::path::PathBuf,
    authorization: RenameResumeBinding,
) -> Result<RenameResumeResultPayload, RenameCommandError> {
    let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(database_path))
        .map_err(|_| RenameCommandError::unavailable())?;
    let operation = store
        .rename_operation_status(authorization.root_id, authorization.operation_id)
        .map_err(|_| RenameCommandError::unavailable())?
        .ok_or_else(RenameCommandError::resume_unavailable)?;
    let current_plan_hash = store
        .rename_operation_plan_hash(authorization.operation_id)
        .map_err(|_| RenameCommandError::unavailable())?
        .ok_or_else(RenameCommandError::resume_unavailable)?;
    validate_resume_continuation(authorization, operation, current_plan_hash)?;
    if let Some(result) = resume_terminal_result(&store, authorization.root_id, authorization.operation_id)? {
        return Ok(result);
    }
    if operation.action != UserRenameOperationAction::Resume {
        return Err(RenameCommandError::stale_resume());
    }

    let recovery = if operation.state == RenameOperationState::RollingBack {
        rollback_forward_rename(&mut store, authorization.operation_id, &mut SystemJournalClock).map(|_| ())
    } else {
        recover_forward_rename(&mut store, authorization.operation_id, &mut SystemJournalClock).map(|_| ())
    };
    match recovery {
        Ok(()) => resume_terminal_result(&store, authorization.root_id, authorization.operation_id)?
            .ok_or_else(RenameCommandError::indeterminate),
        Err(error) => {
            if let Some(result) =
                resume_terminal_result(&store, authorization.root_id, authorization.operation_id)?
            {
                return Ok(result);
            }
            match error {
                RenameExecutionError::RecoveryConflict | RenameExecutionError::RollbackConflict => {
                    Err(RenameCommandError::manual_attention())
                }
                RenameExecutionError::OperationNotFound => Err(RenameCommandError::resume_unavailable()),
                _ => Err(RenameCommandError::indeterminate()),
            }
        }
    }
}

fn validate_resume_continuation(
    authorization: RenameResumeBinding,
    operation: UserRenameOperation,
    current_plan_hash: [u8; 32],
) -> Result<(), RenameCommandError> {
    let same_revision_changed_state = match operation.revision.cmp(&authorization.revision) {
        std::cmp::Ordering::Equal => operation.state != authorization.expected_state,
        std::cmp::Ordering::Less | std::cmp::Ordering::Greater => false,
    };
    if current_plan_hash != authorization.plan_hash
        || operation.revision < authorization.revision
        || same_revision_changed_state
    {
        return Err(RenameCommandError::stale_resume());
    }
    Ok(())
}

fn resume_terminal_result(
    store: &CatalogStore,
    root_id: Uuid,
    operation_id: Uuid,
) -> Result<Option<RenameResumeResultPayload>, RenameCommandError> {
    let Some(operation) = store
        .rename_operation_status(root_id, operation_id)
        .map_err(|_| RenameCommandError::unavailable())?
    else {
        return Ok(None);
    };
    let Some(state) = resume_terminal_state_payload(operation.state) else {
        return Ok(None);
    };
    let location_ids = store
        .rename_operation_location_ids(root_id, operation_id)
        .map_err(|_| RenameCommandError::unavailable())?
        .ok_or_else(RenameCommandError::resume_unavailable)?;
    if location_ids.len() != operation.entry_count || location_ids.len() > 10_000 {
        return Err(RenameCommandError::indeterminate());
    }
    Ok(Some(RenameResumeResultPayload {
        operation_id: operation_id.to_string(),
        root_id: root_id.to_string(),
        state,
        revision: operation.revision.to_string(),
        entry_count: operation.entry_count,
        location_keys: location_ids
            .into_iter()
            .map(|location_id| location_id.to_string())
            .collect(),
    }))
}

const fn resume_terminal_state_payload(state: RenameOperationState) -> Option<&'static str> {
    match state {
        RenameOperationState::Completed => Some("completed"),
        RenameOperationState::RolledBack => Some("rolledBack"),
        RenameOperationState::Cancelled => Some("cancelled"),
        RenameOperationState::NeedsAttention => Some("needsAttention"),
        _ => None,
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
            UserRenameOperationAction::None | UserRenameOperationAction::ReviewSourceQuery => None,
        },
    }
}

pub const fn rename_operation_state_payload(state: RenameOperationState) -> &'static str {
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

fn rename_operation_report_payload(report: RenameOperationReport) -> RenameOperationReportPayload {
    let entry_count = report.entries.len();
    RenameOperationReportPayload {
        operation_id: report.operation_id.to_string(),
        root_id: report.root_id.to_string(),
        state: rename_operation_state_payload(report.state),
        revision: report.revision.to_string(),
        updated_at_ms: report.updated_at_ms.to_string(),
        attention_required: report.attention_required,
        entry_count,
        entries: report
            .entries
            .into_iter()
            .map(|entry| RenameOperationReportEntryPayload {
                entry_index: entry.entry_index,
                asset_id: entry.asset_id.to_string(),
                location_key: entry.location_id.to_string(),
                source_name: entry.source_name,
                target_name: entry.target_name,
                state: rename_entry_state_payload(entry.state),
                updated_at_ms: entry.updated_at_ms.to_string(),
                attention_required: entry.attention_required,
            })
            .collect(),
    }
}

pub const fn rename_entry_state_payload(state: RenameEntryState) -> &'static str {
    match state {
        RenameEntryState::Planned => "planned",
        RenameEntryState::Staged => "staged",
        RenameEntryState::Published => "published",
        RenameEntryState::Catalogued => "catalogued",
        RenameEntryState::RollingBack => "rollingBack",
        RenameEntryState::RolledBack => "rolledBack",
        RenameEntryState::Completed => "completed",
        RenameEntryState::Cancelled => "cancelled",
        RenameEntryState::NeedsAttention => "needsAttention",
    }
}

pub fn parse_query_uuid(value: &str) -> Result<Uuid, RenameCommandError> {
    Uuid::parse_str(value)
        .ok()
        .filter(|identifier| !identifier.is_nil())
        .ok_or_else(RenameCommandError::invalid_request)
}

pub fn parse_revision(value: &str) -> Result<u64, RenameCommandError> {
    value
        .parse::<u64>()
        .ok()
        .filter(|revision| revision.to_string() == value)
        .ok_or_else(RenameCommandError::invalid_request)
}

fn parse_resume_token(value: &str) -> Result<Uuid, RenameCommandError> {
    Uuid::parse_str(value)
        .ok()
        .filter(|token| !token.is_nil() && token.to_string() == value)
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

pub fn epoch_ms() -> Result<i64, String> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "L’horloge système est indisponible.".to_owned())?;
    i64::try_from(elapsed.as_millis()).map_err(|_| "L’horloge système est hors limites.".to_owned())
}

pub fn encode_hash(value: [u8; 32]) -> String {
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

    fn resume_binding() -> RenameResumeBinding {
        RenameResumeBinding {
            root_id: Uuid::new_v4(),
            operation_id: Uuid::new_v4(),
            revision: 7,
            plan_hash: [0x5a; 32],
            expected_state: RenameOperationState::Publishing,
        }
    }

    fn resume_result(binding: RenameResumeBinding) -> RenameResumeResultPayload {
        RenameResumeResultPayload {
            operation_id: binding.operation_id.to_string(),
            root_id: binding.root_id.to_string(),
            state: "completed",
            revision: "8".to_owned(),
            entry_count: 1,
            location_keys: vec![Uuid::new_v4().to_string()],
        }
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
    fn resume_registry_binds_root_operation_and_revision_without_consuming_on_mismatch() {
        let now = Instant::now();
        let token = Uuid::new_v4();
        let binding = resume_binding();
        let mut registry = RenameResumeRegistry::default();
        registry.insert(token, binding, now);

        for (root_id, operation_id, revision) in [
            (Uuid::new_v4(), binding.operation_id, binding.revision),
            (binding.root_id, Uuid::new_v4(), binding.revision),
            (binding.root_id, binding.operation_id, binding.revision + 1),
        ] {
            assert!(matches!(
                registry.authorize(token, root_id, operation_id, revision, now),
                Err(RenameCommandError {
                    code: "staleResume",
                    ..
                })
            ));
        }
        assert!(matches!(
            registry.authorize(
                Uuid::new_v4(),
                binding.root_id,
                binding.operation_id,
                binding.revision,
                now
            ),
            Err(RenameCommandError {
                code: "resumeUnavailable",
                ..
            })
        ));
        assert!(matches!(
            registry
                .authorize(
                    token,
                    binding.root_id,
                    binding.operation_id,
                    binding.revision,
                    now
                )
                .unwrap_or_else(|error| unreachable!("exact resume must be authorized: {error:?}")),
            RenameResumeAuthorization::Execute(candidate) if candidate == binding
        ));
    }

    #[test]
    fn resume_registry_keeps_an_abandoned_token_retryable_and_replays_the_terminal_receipt() {
        let now = Instant::now();
        let token = Uuid::new_v4();
        let binding = resume_binding();
        let result = resume_result(binding);
        let mut registry = RenameResumeRegistry::default();
        registry.insert(token, binding, now);
        assert!(matches!(
            registry.authorize(
                token,
                binding.root_id,
                binding.operation_id,
                binding.revision,
                now
            ),
            Ok(RenameResumeAuthorization::Execute(candidate)) if candidate == binding
        ));
        assert!(matches!(
            registry.authorize(
                token,
                binding.root_id,
                binding.operation_id,
                binding.revision,
                now
            ),
            Ok(RenameResumeAuthorization::Execute(candidate)) if candidate == binding
        ));
        registry.complete(token, binding, result.clone(), now);
        assert!(matches!(
            registry.authorize(
                token,
                binding.root_id,
                binding.operation_id,
                binding.revision,
                now
            ),
            Ok(RenameResumeAuthorization::Replay(candidate)) if candidate == result
        ));
        assert!(matches!(
            registry.authorize(
                token,
                binding.root_id,
                binding.operation_id,
                binding.revision,
                now + RENAME_RESUME_TTL + Duration::from_millis(1)
            ),
            Err(RenameCommandError {
                code: "resumeUnavailable",
                ..
            })
        ));
    }

    #[test]
    fn resume_binding_accepts_monotonically_advanced_journal_revision_after_a_lost_response() {
        let binding = resume_binding();
        let advanced = UserRenameOperation {
            operation_id: binding.operation_id,
            lineage: RenameOperationLineage::Forward,
            state: RenameOperationState::CatalogPending,
            entry_count: 1,
            revision: binding.revision + 3,
            created_at_ms: 1,
            updated_at_ms: 2,
            action: UserRenameOperationAction::Resume,
        };
        assert!(validate_resume_continuation(binding, advanced, binding.plan_hash).is_ok());
        assert!(matches!(
            validate_resume_continuation(binding, advanced, [0x11; 32]),
            Err(RenameCommandError {
                code: "staleResume",
                ..
            })
        ));
        let contradictory_same_revision = UserRenameOperation {
            revision: binding.revision,
            ..advanced
        };
        assert!(matches!(
            validate_resume_continuation(binding, contradictory_same_revision, binding.plan_hash),
            Err(RenameCommandError {
                code: "staleResume",
                ..
            })
        ));
    }

    #[test]
    fn sixteen_abandoned_resume_attempts_do_not_exhaust_the_bounded_registry() {
        let now = Instant::now();
        let mut registry = RenameResumeRegistry::default();
        let mut tokens = Vec::new();
        for _ in 0..=MAX_PENDING_RENAME_RESUMES {
            let token = Uuid::new_v4();
            let binding = resume_binding();
            tokens.push(token);
            registry.insert(token, binding, now);
            assert!(matches!(
                registry.authorize(
                    token,
                    binding.root_id,
                    binding.operation_id,
                    binding.revision,
                    now
                ),
                Ok(RenameResumeAuthorization::Execute(candidate)) if candidate == binding
            ));
        }
        assert!(!registry.pending.contains_key(&tokens[0]));
        let newest = *tokens
            .last()
            .unwrap_or_else(|| unreachable!("newest resume token must exist"));
        let newest_binding = registry
            .pending
            .get(&newest)
            .unwrap_or_else(|| unreachable!("newest resume token must be retained"))
            .binding;
        assert!(matches!(
            registry.authorize(
                newest,
                newest_binding.root_id,
                newest_binding.operation_id,
                newest_binding.revision,
                now + RENAME_RESUME_TTL + Duration::from_millis(1)
            ),
            Err(RenameCommandError {
                code: "resumeUnavailable",
                ..
            })
        ));
    }

    #[tokio::test]
    async fn dropping_the_caller_handle_keeps_the_detached_mutation_lease_alive() {
        let mutations = Arc::new(AsyncMutex::new(()));
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        let detached_mutations = Arc::clone(&mutations);
        let detached = tokio::spawn(async move {
            let _guard = detached_mutations.lock_owned().await;
            let _ = started_tx.send(());
            let _ = release_rx.await;
        });
        started_rx
            .await
            .unwrap_or_else(|_| unreachable!("detached task must acquire the mutation lease"));
        drop(detached);
        assert!(mutations.try_lock().is_err());
        let _ = release_tx.send(());
        let _guard = mutations.lock().await;
    }

    #[tokio::test]
    async fn cancelling_the_ipc_caller_keeps_both_permits_until_blocking_work_finishes()
    -> Result<(), Box<dyn std::error::Error>> {
        let mutations = Arc::new(AsyncMutex::new(()));
        let watches = LibraryWatchState::default();
        let scan_gate = watches.shared_scan_gate();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        let (finished_tx, finished_rx) = tokio::sync::oneshot::channel();
        let caller = tokio::spawn(run_rename_mutation(
            Arc::new(crate::native_admission::NativeAdmission::default()),
            Arc::clone(&mutations),
            Arc::clone(&scan_gate),
            move || {
                let _ = started_tx.send(());
                release_rx
                    .blocking_recv()
                    .map_err(|_| RenameCommandError::indeterminate())?;
                let _ = finished_tx.send(());
                Ok(())
            },
        ));
        tokio::time::timeout(Duration::from_secs(2), started_rx).await??;
        caller.abort();
        assert!(caller.await.is_err_and(|error| error.is_cancelled()));
        let mutation_still_held = mutations.try_lock().is_err();
        let scan_still_held = scan_gate.try_lock().is_err();
        let _ = release_tx.send(());
        tokio::time::timeout(Duration::from_secs(2), finished_rx).await??;
        let _scan = tokio::time::timeout(Duration::from_secs(2), watches.acquire_scan_permit()).await?;
        let _mutation = tokio::time::timeout(Duration::from_secs(2), mutations.lock()).await?;
        assert!(
            mutation_still_held,
            "blocking rename must retain the mutation permit"
        );
        assert!(
            scan_still_held,
            "blocking rename must retain the shared scan permit"
        );
        Ok(())
    }

    #[tokio::test]
    async fn closed_application_admission_never_consumes_a_rename_confirmation()
    -> Result<(), Box<dyn std::error::Error>> {
        let admission = Arc::new(crate::native_admission::NativeAdmission::default());
        let closing = admission.depart()?;
        let invoked = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let operation_invoked = Arc::clone(&invoked);
        assert!(
            run_rename_mutation(
                Arc::clone(&admission),
                Arc::new(AsyncMutex::new(())),
                Arc::new(AsyncMutex::new(())),
                move || {
                    operation_invoked.store(true, std::sync::atomic::Ordering::SeqCst);
                    Ok(())
                },
            )
            .await
            .is_err()
        );
        assert!(!invoked.load(std::sync::atomic::Ordering::SeqCst));
        drop(closing.drain(Duration::from_secs(1)).await?);
        Ok(())
    }

    #[tokio::test]
    async fn shutdown_waits_for_a_queued_rename_after_its_ipc_disappears()
    -> Result<(), Box<dyn std::error::Error>> {
        use std::future::Future as _;
        let admission = Arc::new(crate::native_admission::NativeAdmission::default());
        let watches = LibraryWatchState::default();
        let scan = watches.acquire_scan_permit().await;
        let (finished_tx, finished_rx) = tokio::sync::oneshot::channel();
        {
            let mut caller = std::pin::pin!(run_rename_mutation(
                Arc::clone(&admission),
                Arc::new(AsyncMutex::new(())),
                watches.shared_scan_gate(),
                move || {
                    let _ = finished_tx.send(());
                    Ok(())
                },
            ));
            assert!(
                std::future::poll_fn(|cx| std::task::Poll::Ready(caller.as_mut().poll(cx).is_pending()))
                    .await
            );
        }
        let departure = admission.depart()?;
        let premature = departure.drain(Duration::ZERO).await.is_ok();
        drop(scan);
        tokio::time::timeout(Duration::from_secs(2), finished_rx).await??;
        drop(departure.drain(Duration::from_secs(2)).await?);
        assert!(
            !premature,
            "shutdown must retain a rename already queued behind a scan"
        );
        Ok(())
    }

    #[tokio::test]
    async fn shutdown_waits_for_a_running_rename_after_its_ipc_disappears()
    -> Result<(), Box<dyn std::error::Error>> {
        let admission = Arc::new(crate::native_admission::NativeAdmission::default());
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel();
        let (finished_tx, finished_rx) = tokio::sync::oneshot::channel();
        let caller = tokio::spawn(run_rename_mutation(
            Arc::clone(&admission),
            Arc::new(AsyncMutex::new(())),
            Arc::new(AsyncMutex::new(())),
            move || {
                let _ = started_tx.send(());
                release_rx
                    .blocking_recv()
                    .map_err(|_| RenameCommandError::indeterminate())?;
                let _ = finished_tx.send(());
                Ok(())
            },
        ));
        tokio::time::timeout(Duration::from_secs(2), started_rx).await??;
        caller.abort();
        assert!(caller.await.is_err_and(|e| e.is_cancelled()));
        let departure = admission.depart()?;
        let premature = departure.drain(Duration::ZERO).await.is_ok();
        let _ = release_tx.send(());
        tokio::time::timeout(Duration::from_secs(2), finished_rx).await??;
        drop(departure.drain(Duration::from_secs(2)).await?);
        assert!(!premature, "shutdown must retain the blocking rename producer");
        Ok(())
    }

    #[tokio::test]
    async fn rename_publication_waits_for_the_shared_scan_permit() -> Result<(), Box<dyn std::error::Error>> {
        let watches = LibraryWatchState::default();
        let scan = watches.acquire_scan_permit().await;
        let (started_tx, mut started_rx) = tokio::sync::oneshot::channel();
        let caller = tokio::spawn(run_rename_mutation(
            Arc::new(crate::native_admission::NativeAdmission::default()),
            Arc::new(AsyncMutex::new(())),
            watches.shared_scan_gate(),
            move || {
                let _ = started_tx.send(());
                Ok(())
            },
        ));
        let started_before_release = tokio::time::timeout(Duration::from_millis(20), &mut started_rx)
            .await
            .is_ok();
        drop(scan);
        let result = tokio::time::timeout(Duration::from_secs(2), caller).await??;
        assert!(result.is_ok());
        assert!(!started_before_release, "rename must wait for the active scan");
        Ok(())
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
    fn resume_payloads_are_strict_and_never_transport_a_plan_hash() {
        let root_id = Uuid::new_v4().to_string();
        let operation_id = Uuid::new_v4().to_string();
        let resume_token = Uuid::new_v4().to_string();
        let prepare = serde_json::from_value::<RenameResumePreparePayload>(serde_json::json!({
            "rootId": root_id,
            "operationId": operation_id,
            "revision": "7",
        }))
        .unwrap_or_else(|error| unreachable!("valid resume prepare payload must decode: {error}"));
        assert_eq!(prepare.root_id, root_id);
        assert_eq!(prepare.operation_id, operation_id);
        assert_eq!(prepare.revision, "7");
        let execute = serde_json::from_value::<RenameResumeExecutePayload>(serde_json::json!({
            "rootId": root_id,
            "operationId": operation_id,
            "revision": "7",
            "resumeToken": resume_token,
        }))
        .unwrap_or_else(|error| unreachable!("valid resume execute payload must decode: {error}"));
        assert_eq!(execute.resume_token, resume_token);
        for payload in [
            serde_json::json!({
                "rootId": root_id,
                "operationId": operation_id,
                "revision": "7",
                "planHash": "11".repeat(32),
            }),
            serde_json::json!({
                "rootId": root_id,
                "operationId": operation_id,
                "revision": "7",
                "resumeToken": resume_token,
                "path": "/private/native/path.png",
            }),
        ] {
            assert!(
                serde_json::from_value::<RenameResumePreparePayload>(payload.clone()).is_err()
                    || serde_json::from_value::<RenameResumeExecutePayload>(payload).is_err()
            );
        }
        assert!(parse_revision("7").is_ok());
        for invalid in ["", "07", "+7", "-1", "18446744073709551616"] {
            assert!(parse_revision(invalid).is_err());
        }
        assert_eq!(
            parse_resume_token(&resume_token)
                .unwrap_or_else(|error| unreachable!("canonical resume token must parse: {error:?}"))
                .to_string(),
            resume_token
        );
        for invalid in [
            "",
            "not-a-token",
            &Uuid::nil().to_string(),
            &resume_token.to_uppercase(),
        ] {
            assert!(parse_resume_token(invalid).is_err());
        }
    }

    #[test]
    fn resume_terminal_payload_contains_only_redacted_refresh_identifiers() {
        let binding = resume_binding();
        let result = resume_result(binding);
        let serialized = serde_json::to_value(result)
            .unwrap_or_else(|error| unreachable!("resume result must serialize: {error}"));
        assert_eq!(
            serialized,
            serde_json::json!({
                "operationId": binding.operation_id.to_string(),
                "rootId": binding.root_id.to_string(),
                "state": "completed",
                "revision": "8",
                "entryCount": 1,
                "locationKeys": [serialized["locationKeys"][0].clone()],
            })
        );
        let encoded = serialized.to_string().to_ascii_lowercase();
        for forbidden in [
            "path",
            "name",
            "fingerprint",
            "failure",
            "planhash",
            "analysishash",
        ] {
            assert!(!encoded.contains(forbidden));
        }
        for (state, expected) in [
            (RenameOperationState::Completed, Some("completed")),
            (RenameOperationState::RolledBack, Some("rolledBack")),
            (RenameOperationState::Cancelled, Some("cancelled")),
            (RenameOperationState::NeedsAttention, Some("needsAttention")),
            (RenameOperationState::Prepared, None),
            (RenameOperationState::RollingBack, None),
        ] {
            assert_eq!(resume_terminal_state_payload(state), expected);
        }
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
    fn operation_report_snapshot_contains_only_display_leaves_and_redacted_status() {
        let operation_id = Uuid::from_u128(21);
        let root_id = Uuid::from_u128(22);
        let payload = rename_operation_report_payload(RenameOperationReport {
            operation_id,
            root_id,
            state: RenameOperationState::NeedsAttention,
            revision: u64::MAX,
            updated_at_ms: i64::MAX,
            attention_required: true,
            entries: vec![atlas_rename_runtime::RenameOperationReportEntry {
                entry_index: 0,
                asset_id: Uuid::from_u128(23),
                location_id: Uuid::from_u128(24),
                source_name: "avant.png".to_owned(),
                target_name: "après.png".to_owned(),
                state: RenameEntryState::Staged,
                updated_at_ms: 1_000,
                attention_required: false,
            }],
        });
        let serialized = serde_json::to_value(payload)
            .unwrap_or_else(|error| unreachable!("redacted report payload must serialize: {error}"));
        assert_eq!(
            serialized,
            serde_json::json!({
                "operationId": operation_id.to_string(),
                "rootId": root_id.to_string(),
                "state": "needsAttention",
                "revision": u64::MAX.to_string(),
                "updatedAtMs": i64::MAX.to_string(),
                "attentionRequired": true,
                "entryCount": 1,
                "entries": [{
                    "entryIndex": 0,
                    "assetId": Uuid::from_u128(23).to_string(),
                    "locationKey": Uuid::from_u128(24).to_string(),
                    "sourceName": "avant.png",
                    "targetName": "après.png",
                    "state": "staged",
                    "updatedAtMs": "1000",
                    "attentionRequired": false,
                }],
            })
        );
        let encoded = serialized.to_string().to_ascii_lowercase();
        for forbidden in [
            "path",
            "fingerprint",
            "failure",
            "planhash",
            "analysishash",
            ".iv-stage",
        ] {
            assert!(!encoded.contains(forbidden));
        }
        for (state, expected) in [
            (RenameEntryState::Planned, "planned"),
            (RenameEntryState::Staged, "staged"),
            (RenameEntryState::Published, "published"),
            (RenameEntryState::Catalogued, "catalogued"),
            (RenameEntryState::RollingBack, "rollingBack"),
            (RenameEntryState::RolledBack, "rolledBack"),
            (RenameEntryState::Completed, "completed"),
            (RenameEntryState::Cancelled, "cancelled"),
            (RenameEntryState::NeedsAttention, "needsAttention"),
        ] {
            assert_eq!(rename_entry_state_payload(state), expected);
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
