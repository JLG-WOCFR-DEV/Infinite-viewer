//! Explicit aggregate mutation capabilities, separate from legacy root confirmations.

mod authorization;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use atlas_app::{BrowseSortDirectionPayload, BrowseSortFieldPayload, BrowseSortPayload};
use atlas_rename_core::{
    PreparedRenameOperation, RenameOperationState, RenameOwner, SourceQueryRenameContext,
};
use atlas_rename_runtime::{
    BatchRenameSelection, PreparedBatchRename, RenameExecutionError, SystemJournalClock,
    execute_prepared_rename, prepare_source_query_batch_rename, prepare_source_query_batch_rename_undo,
    recover_forward_rename, rollback_forward_rename,
};
use catalog_store::{
    BrowseClassificationFilter, CatalogStore, CatalogStoreConfig, UserRenameOperation,
    UserRenameOperationAction,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use uuid::Uuid;

use crate::library_commands::{browse_sort_from_payload, catalog_database_path, validate_label};
use crate::library_watcher::LibraryWatchState;
use crate::rename_commands::{
    RenameCommandError, RenameCommandState, encode_hash, epoch_ms, parse_query_uuid, parse_revision,
    rename_operation_state_payload, run_rename_mutation,
};
use authorization::{PreviewBinding, PreviewRegistry, ResumeBinding, ResumeRegistry};

type CommandResult<T> = Result<T, RenameCommandError>;
const MAX_SELECTION: usize = 10_000;
const RESOLVE_CHUNK: usize = 5_000;

#[derive(Default)]
pub struct SourceQueryRenameCommandState {
    previews: Arc<Mutex<PreviewRegistry>>,
    resumes: Arc<Mutex<ResumeRegistry>>,
}

fn error(code: &'static str) -> RenameCommandError {
    let message = match code {
        "invalidRequest" => "La demande de renommage multi-sources est invalide.",
        "stalePreview" => "La confirmation ne correspond plus à l’aperçu affiché.",
        "expiredPreview" => "L’aperçu a expiré. Préparez à nouveau le renommage.",
        "staleResume" => "L’état du renommage a changé. Actualisez son statut avant de reprendre.",
        "resumeUnavailable" => "Cette opération ne peut plus être reprise automatiquement.",
        "undoUnavailable" => "L’annulation n’est plus disponible pour cette opération.",
        "undoConflict" => "Les fichiers ont changé depuis le renommage. Aucun fichier n’a été modifié.",
        "manualAttention" => "Le renommage nécessite une vérification manuelle avant de continuer.",
        "indeterminate" => "La réponse du renommage a été interrompue. La même opération peut être reprise.",
        _ => "Le service de renommage est temporairement indisponible.",
    };
    RenameCommandError::new(code, message)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueryRenameFilter {
    minimum_rating: Option<u8>,
    favorite_only: bool,
    label: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueryRenameSort {
    field: BrowseSortFieldPayload,
    direction: BrowseSortDirectionPayload,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueryRenamePreviewRequest {
    query_id: String,
    expected_revision: String,
    item_ids: Vec<String>,
    filter: QueryRenameFilter,
    sort: QueryRenameSort,
    template: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueryRenameUndoRequest {
    query_id: String,
    expected_revision: String,
    completed_operation_id: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueryRenameExecuteRequest {
    query_id: String,
    expected_revision: String,
    operation_id: String,
    preview_token: String,
    plan_hash: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueryRenameResumeRequest {
    query_id: String,
    operation_id: String,
    revision: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueryRenameResumeExecuteRequest {
    query_id: String,
    operation_id: String,
    revision: String,
    resume_token: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryRenamePreviewEntry {
    root_id: String,
    asset_id: String,
    location_key: String,
    source_name: String,
    target_name: String,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryRenamePreviewResult {
    query_id: String,
    expected_revision: String,
    operation_id: String,
    preview_token: String,
    plan_hash: String,
    analysis_hash: String,
    entry_count: usize,
    entries: Vec<QueryRenamePreviewEntry>,
}
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct QueryRenameMutationResult {
    query_id: String,
    operation_id: String,
    state: &'static str,
    revision: String,
    entry_count: usize,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryRenameResumeResult {
    query_id: String,
    operation_id: String,
    revision: String,
    resume_token: String,
}

fn context(query_id: &str, revision: &str) -> CommandResult<SourceQueryRenameContext> {
    let expected_revision = parse_revision(revision)?;
    if expected_revision > i64::MAX.unsigned_abs() {
        return Err(error("invalidRequest"));
    }
    Ok(SourceQueryRenameContext {
        query_id: parse_query_uuid(query_id)?,
        expected_revision,
    })
}
fn hash(value: &str) -> CommandResult<[u8; 32]> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        return Err(error("invalidRequest"));
    }
    let mut result = [0; 32];
    for (index, byte) in result.iter_mut().enumerate() {
        *byte =
            u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).map_err(|_| error("invalidRequest"))?;
    }
    Ok(result)
}

fn prepare_preview(
    store: &mut CatalogStore,
    request: QueryRenamePreviewRequest,
) -> CommandResult<PreparedBatchRename> {
    let context = context(&request.query_id, &request.expected_revision)?;
    let item_ids = validate_preview_input(&request)?;
    let filter = BrowseClassificationFilter {
        minimum_rating: request.filter.minimum_rating,
        favorite_only: request.filter.favorite_only,
        label: request.filter.label,
    };
    let sort = browse_sort_from_payload(BrowseSortPayload {
        field: request.sort.field,
        direction: request.sort.direction,
    });
    let mut selections = Vec::with_capacity(item_ids.len());
    for chunk in item_ids.chunks(RESOLVE_CHUNK) {
        let items = store
            .source_query_items(context.query_id, context.expected_revision, &filter, sort, chunk)
            .map_err(|_| error("stalePreview"))?;
        selections.extend(items.into_iter().map(|item| BatchRenameSelection {
            asset_id: item.asset.asset_id,
            location_id: item.asset.location_key,
        }));
    }
    prepare_source_query_batch_rename(
        store,
        context,
        &selections,
        &request.template,
        Uuid::new_v4(),
        epoch_ms().map_err(|_| error("unavailable"))?,
    )
    .map_err(|_| error("stalePreview"))
}

fn validate_preview_input(request: &QueryRenamePreviewRequest) -> CommandResult<Vec<Uuid>> {
    context(&request.query_id, &request.expected_revision)?;
    if request.item_ids.is_empty()
        || request.item_ids.len() > MAX_SELECTION
        || request.template.is_empty()
        || request.template.len() > 4096
        || request
            .filter
            .minimum_rating
            .is_some_and(|rating| !(1..=5).contains(&rating))
    {
        return Err(error("invalidRequest"));
    }
    validate_label(request.filter.label.as_deref()).map_err(|_| error("invalidRequest"))?;
    let ids = request
        .item_ids
        .iter()
        .map(|id| parse_query_uuid(id))
        .collect::<CommandResult<Vec<_>>>()?;
    if ids.iter().copied().collect::<HashSet<_>>().len() != ids.len() {
        return Err(error("invalidRequest"));
    }
    Ok(ids)
}

fn register_preview(
    registry: &mut PreviewRegistry,
    prepared: PreparedBatchRename,
) -> CommandResult<QueryRenamePreviewResult> {
    let plan_hash = encode_hash(prepared.plan_hash());
    let analysis_hash = encode_hash(prepared.analysis_hash());
    let rows = prepared.entries().to_vec();
    let operation = prepared.into_operation();
    let entries = rows
        .into_iter()
        .map(|row| {
            Ok(QueryRenamePreviewEntry {
                root_id: operation
                    .entry_root(row.location_id)
                    .ok_or_else(|| error("unavailable"))?
                    .to_string(),
                asset_id: row.asset_id.to_string(),
                location_key: row.location_id.to_string(),
                source_name: row.source_name,
                target_name: row.target_name,
            })
        })
        .collect::<CommandResult<Vec<_>>>()?;
    let (token, binding) = registry.insert(operation, Instant::now())?;
    Ok(QueryRenamePreviewResult {
        query_id: binding.context.query_id.to_string(),
        expected_revision: binding.context.expected_revision.to_string(),
        operation_id: binding.operation_id.to_string(),
        preview_token: token.to_string(),
        plan_hash,
        analysis_hash,
        entry_count: entries.len(),
        entries,
    })
}

async fn read_catalog<T: Send + 'static>(
    app: &AppHandle,
    operation: impl FnOnce(&mut CatalogStore) -> CommandResult<T> + Send + 'static,
) -> CommandResult<T> {
    let path = catalog_database_path(app).map_err(|_| error("unavailable"))?;
    tokio::task::spawn_blocking(move || {
        let mut store =
            CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|_| error("unavailable"))?;
        operation(&mut store)
    })
    .await
    .map_err(|_| error("unavailable"))?
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri owns the command arguments")]
pub async fn rename_source_query_preview(
    app: AppHandle,
    state: State<'_, SourceQueryRenameCommandState>,
    payload: QueryRenamePreviewRequest,
) -> CommandResult<QueryRenamePreviewResult> {
    validate_preview_input(&payload)?;
    let prepared = read_catalog(&app, move |store| prepare_preview(store, payload)).await?;
    register_preview(
        &mut *state.previews.lock().map_err(|_| error("unavailable"))?,
        prepared,
    )
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri owns the command arguments")]
pub async fn rename_source_query_undo_preview(
    app: AppHandle,
    state: State<'_, SourceQueryRenameCommandState>,
    payload: QueryRenameUndoRequest,
) -> CommandResult<QueryRenamePreviewResult> {
    let context = context(&payload.query_id, &payload.expected_revision)?;
    let operation_id = parse_query_uuid(&payload.completed_operation_id)?;
    let prepared = read_catalog(&app, move |store| {
        prepare_source_query_batch_rename_undo(
            store,
            context,
            operation_id,
            Uuid::new_v4(),
            epoch_ms().map_err(|_| error("unavailable"))?,
        )
        .map_err(|e| match e {
            RenameExecutionError::UndoPreflight(_) => error("undoConflict"),
            _ => error("undoUnavailable"),
        })
    })
    .await?;
    register_preview(
        &mut *state.previews.lock().map_err(|_| error("unavailable"))?,
        prepared,
    )
}

fn status(store: &CatalogStore, query_id: Uuid, operation_id: Uuid) -> CommandResult<UserRenameOperation> {
    store
        .source_query_rename_operation_status(query_id, operation_id)
        .map_err(|_| error("unavailable"))?
        .ok_or_else(|| error("resumeUnavailable"))
}
fn mutation_result(query_id: Uuid, operation: UserRenameOperation) -> QueryRenameMutationResult {
    QueryRenameMutationResult {
        query_id: query_id.to_string(),
        operation_id: operation.operation_id.to_string(),
        state: rename_operation_state_payload(operation.state),
        revision: operation.revision.to_string(),
        entry_count: operation.entry_count,
    }
}
fn validate_durable_binding(store: &CatalogStore, binding: PreviewBinding) -> CommandResult<()> {
    if store
        .rename_operation_owner(binding.operation_id)
        .map_err(|_| error("unavailable"))?
        != Some(RenameOwner::SourceQuery(binding.context))
        || store
            .rename_operation_plan_hash(binding.operation_id)
            .map_err(|_| error("unavailable"))?
            != Some(binding.plan_hash)
    {
        return Err(error("stalePreview"));
    }
    Ok(())
}

fn execute_confirmation(
    store: &mut CatalogStore,
    operation: Option<PreparedRenameOperation>,
    binding: PreviewBinding,
    interrupt: bool,
) -> CommandResult<QueryRenameMutationResult> {
    if let Some(operation) = operation {
        if interrupt {
            store
                .prepare_rename_operation(&operation)
                .map_err(|_| error("stalePreview"))?;
            return Err(error("indeterminate"));
        }
        execute_prepared_rename(store, &operation, &mut SystemJournalClock).map_err(|e| match e {
            RenameExecutionError::ExecutionPreviewStale => error("stalePreview"),
            _ => error("indeterminate"),
        })?;
    } else {
        validate_durable_binding(store, binding)?;
        let current = status(store, binding.context.query_id, binding.operation_id)?;
        if !current.state.is_terminal() && current.state != RenameOperationState::NeedsAttention {
            recover_forward_rename(store, binding.operation_id, &mut SystemJournalClock)
                .map_err(|_| error("indeterminate"))?;
        }
    }
    Ok(mutation_result(
        binding.context.query_id,
        status(store, binding.context.query_id, binding.operation_id)?,
    ))
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri owns the command arguments")]
pub async fn rename_source_query_execute(
    app: AppHandle,
    state: State<'_, SourceQueryRenameCommandState>,
    rename: State<'_, RenameCommandState>,
    payload: QueryRenameExecuteRequest,
) -> CommandResult<QueryRenameMutationResult> {
    let binding = PreviewBinding {
        context: context(&payload.query_id, &payload.expected_revision)?,
        operation_id: parse_query_uuid(&payload.operation_id)?,
        plan_hash: hash(&payload.plan_hash)?,
    };
    let token = parse_query_uuid(&payload.preview_token)?;
    let path = catalog_database_path(&app).map_err(|_| error("unavailable"))?;
    let previews = Arc::clone(&state.previews);
    #[cfg(feature = "e2e")]
    let interrupt = rename.interrupt_after_prepare();
    #[cfg(not(feature = "e2e"))]
    let interrupt = false;
    run_rename_mutation(
        crate::native_work::admission(&app),
        rename.mutation_gate(),
        app.state::<LibraryWatchState>().shared_scan_gate(),
        move || {
            let operation = previews.lock().map_err(|_| error("unavailable"))?.authorize(
                token,
                binding,
                Instant::now(),
            )?;
            let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(path))
                .map_err(|_| error("unavailable"))?;
            execute_confirmation(&mut store, operation, binding, interrupt)
        },
    )
    .await
}

fn resume_binding(
    store: &CatalogStore,
    query_id: Uuid,
    operation_id: Uuid,
    revision: u64,
) -> CommandResult<ResumeBinding> {
    let current = status(store, query_id, operation_id)?;
    if current.revision != revision || current.action != UserRenameOperationAction::Resume {
        return Err(error("staleResume"));
    }
    let plan_hash = store
        .rename_operation_plan_hash(operation_id)
        .map_err(|_| error("unavailable"))?
        .ok_or_else(|| error("resumeUnavailable"))?;
    Ok(ResumeBinding {
        query_id,
        operation_id,
        revision,
        plan_hash,
        state: current.state,
    })
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri owns the command arguments")]
pub async fn rename_source_query_resume_prepare(
    app: AppHandle,
    state: State<'_, SourceQueryRenameCommandState>,
    payload: QueryRenameResumeRequest,
) -> CommandResult<QueryRenameResumeResult> {
    let query_id = parse_query_uuid(&payload.query_id)?;
    let operation_id = parse_query_uuid(&payload.operation_id)?;
    let revision = parse_revision(&payload.revision)?;
    let binding = read_catalog(&app, move |store| {
        resume_binding(store, query_id, operation_id, revision)
    })
    .await?;
    let token = state
        .resumes
        .lock()
        .map_err(|_| error("unavailable"))?
        .insert(binding, Instant::now());
    Ok(QueryRenameResumeResult {
        query_id: query_id.to_string(),
        operation_id: operation_id.to_string(),
        revision: revision.to_string(),
        resume_token: token.to_string(),
    })
}

fn resume_operation(
    store: &mut CatalogStore,
    binding: ResumeBinding,
) -> CommandResult<QueryRenameMutationResult> {
    let current = status(store, binding.query_id, binding.operation_id)?;
    if current.revision < binding.revision
        || (current.revision == binding.revision && current.state != binding.state)
        || store
            .rename_operation_plan_hash(binding.operation_id)
            .map_err(|_| error("unavailable"))?
            != Some(binding.plan_hash)
    {
        return Err(error("staleResume"));
    }
    if !current.state.is_terminal() && current.state != RenameOperationState::NeedsAttention {
        let result = if current.state == RenameOperationState::RollingBack {
            rollback_forward_rename(store, binding.operation_id, &mut SystemJournalClock).map(|_| ())
        } else {
            recover_forward_rename(store, binding.operation_id, &mut SystemJournalClock).map(|_| ())
        };
        if result.is_err() {
            let updated = status(store, binding.query_id, binding.operation_id)?;
            if !updated.state.is_terminal() && updated.state != RenameOperationState::NeedsAttention {
                return Err(error("indeterminate"));
            }
        }
    }
    Ok(mutation_result(
        binding.query_id,
        status(store, binding.query_id, binding.operation_id)?,
    ))
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri owns the command arguments")]
pub async fn rename_source_query_resume_execute(
    app: AppHandle,
    state: State<'_, SourceQueryRenameCommandState>,
    rename: State<'_, RenameCommandState>,
    payload: QueryRenameResumeExecuteRequest,
) -> CommandResult<QueryRenameMutationResult> {
    let query_id = parse_query_uuid(&payload.query_id)?;
    let operation_id = parse_query_uuid(&payload.operation_id)?;
    let revision = parse_revision(&payload.revision)?;
    let token = parse_query_uuid(&payload.resume_token)?;
    let resumes = Arc::clone(&state.resumes);
    let path = catalog_database_path(&app).map_err(|_| error("unavailable"))?;
    run_rename_mutation(
        crate::native_work::admission(&app),
        rename.mutation_gate(),
        app.state::<LibraryWatchState>().shared_scan_gate(),
        move || {
            let binding = resumes.lock().map_err(|_| error("unavailable"))?.authorize(
                token,
                query_id,
                operation_id,
                revision,
                Instant::now(),
            )?;
            let mut store = CatalogStore::open(&CatalogStoreConfig::local_default(path))
                .map_err(|_| error("unavailable"))?;
            resume_operation(&mut store, binding)
        },
    )
    .await
}
