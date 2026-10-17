//! Semantic camera receipts only: no camera coordinates, node lists or pixels enter the chrome.
use crate::board_write_registry::CameraWriteReceipt;
use serde::Serialize;
use std::sync::Mutex;
use uuid::Uuid;

pub const EVENT: &str = "viewport://board-camera-saved";
const MAX_JS_INTEGER: u64 = 9_007_199_254_740_991;

/// Delivery is part of the producer acknowledgement. Failure retains its original envelope/receipt.
pub fn finish_publication(
    operation: crate::board_write_registry::BoardWriteGuard,
    notice: Option<CameraPublication>,
    emit: impl FnOnce(CameraPublication) -> Result<(), String>,
) -> Result<(), String> {
    if let Some(notice) = notice {
        emit(notice)?;
    }
    operation.finish().map_err(|error| error.to_string())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    board_id: Uuid,
    revision: u64,
    selected_count: usize,
    active_node_id: Option<Uuid>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraPublication {
    board_id: Uuid,
    previous_revision: u64,
    revision: u64,
    selection: Option<Selection>,
}
impl CameraPublication {
    pub fn new(
        board: Uuid,
        previous: u64,
        receipt: CameraWriteReceipt,
        selection: Option<(usize, Option<Uuid>)>,
    ) -> Result<Self, String> {
        if board.is_nil()
            || receipt.revision > MAX_JS_INTEGER
            || previous > MAX_JS_INTEGER
            || (receipt.revision != previous
                && !receipt
                    .proof
                    .is_some_and(|proof| proof.matches(board, previous, receipt.revision)))
            || selection
                .is_some_and(|(count, active)| count > 100_000 || active.is_some_and(|id| id.is_nil()))
        {
            return Err("invalid camera publication".into());
        }
        Ok(Self {
            board_id: board,
            previous_revision: previous,
            revision: receipt.revision,
            selection: selection.map(|(count, active)| Selection {
                board_id: board,
                revision: receipt.revision,
                selected_count: count,
                active_node_id: active.filter(|_| count > 0),
            }),
        })
    }
}
/// One recovery snapshot for listener setup; catalogue reads remain authoritative for other boards.
#[derive(Default)]
pub struct BoardPublicationState(Mutex<Option<CameraPublication>>);
impl BoardPublicationState {
    pub fn snapshot(
        &self,
        current: Option<crate::viewport_board_runtime::BoardContext>,
        selection: Option<(usize, Option<Uuid>)>,
    ) -> Result<Option<CameraPublication>, String> {
        if let Some(context) = current {
            // A delayed publication for a departed board may occupy the recovery slot.
            // The active native context is authoritative; a no-op step makes chrome read
            // metadata rather than infer any missed content revisions.
            return CameraPublication::new(
                context.id,
                context.revision,
                CameraWriteReceipt {
                    revision: context.revision,
                    proof: None,
                },
                selection,
            )
            .map(Some);
        }
        self.latest()
    }
    pub fn record(&self, notice: CameraPublication) -> Result<Option<CameraPublication>, String> {
        let mut current = self.0.lock().map_err(|_| "camera publication lock unavailable")?;
        if current
            .as_ref()
            .is_some_and(|old| old.board_id == notice.board_id && old.revision > notice.revision)
        {
            return Ok(None);
        }
        *current = Some(notice.clone());
        drop(current);
        Ok(Some(notice))
    }
    pub fn latest(&self) -> Result<Option<CameraPublication>, String> {
        self.0
            .lock()
            .map(|notice| notice.clone())
            .map_err(|_| "camera publication lock unavailable".into())
    }
}
#[tauri::command]
pub async fn viewport_board_camera_publication(
    state: tauri::State<'_, crate::ViewportState>,
) -> Result<Option<CameraPublication>, String> {
    let guard = state.host.lock().await;
    let context = guard
        .as_ref()
        .and_then(crate::viewport_host::ViewportHost::board_gesture_context);
    let selection = context.and_then(|context| {
        guard
            .as_ref()
            .and_then(|host| host.board_selection_state(context.id, context.revision))
    });
    drop(guard);
    state.board_publications.snapshot(context, selection)
}

#[cfg(test)]
#[path = "board-publication-bench.rs"]
mod bench;
#[cfg(test)]
#[path = "board-publication-tests.rs"]
mod tests;
