//! Read-only selection at pointer release; no camera, bounds or occurrence arrays cross IPC.
use crate::{ViewportState, viewport_board_runtime::BoardContext, viewport_host::MarqueeEnd};
use catalog_store::{BoardMarqueeMode, CatalogStore, CatalogStoreConfig};
use serde::Deserialize;
use std::sync::atomic::Ordering;
use tauri::Manager;
use uuid::Uuid;

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SelectionMode {
    #[default]
    Replace,
    Add,
    Toggle,
}
impl From<SelectionMode> for BoardMarqueeMode {
    fn from(value: SelectionMode) -> Self {
        match value {
            SelectionMode::Replace => Self::Replace,
            SelectionMode::Add => Self::Add,
            SelectionMode::Toggle => Self::Toggle,
        }
    }
}

pub async fn finish(
    app: &tauri::AppHandle,
    state: &ViewportState,
    context: BoardContext,
    interaction: Uuid,
) -> Result<Option<serde_json::Value>, String> {
    let end = {
        let mut host = state.host.lock().await;
        let end = host
            .as_mut()
            .ok_or("viewport unavailable")?
            .finish_board_marquee(context, interaction)?;
        if matches!(end, MarqueeEnd::Replay(_)) {
            host.as_mut()
                .ok_or("viewport unavailable")?
                .render_board_gesture()?;
        }
        drop(host);
        end
    };
    let request = match end {
        MarqueeEnd::None => return Ok(None),
        MarqueeEnd::Replay(answer) => {
            return Ok(Some(answer));
        }
        MarqueeEnd::Read(request) => request,
    };
    let path = crate::library_commands::catalog_database_path(app)?;
    let install = app.clone();
    let answer = tokio::task::spawn_blocking(move || -> Result<serde_json::Value, String> {
        let mut store =
            CatalogStore::open(&CatalogStoreConfig::local_default(path)).map_err(|e| e.to_string())?;
        let selected = store
            .board_marquee_selection(
                context.id,
                context.revision,
                request.bounds,
                &request.selection.token,
                request.mode,
            )
            .map_err(|e| e.to_string())?;
        store
            .with_board_revision(context.id, context.revision, || {
                let state = install.state::<ViewportState>();
                if state.scene_request_generation.load(Ordering::Acquire) != context.scope_generation {
                    return Err("document marquee scope changed".into());
                }
                let mut guard = state.host.blocking_lock();
                let host = guard.as_mut().ok_or("viewport unavailable")?;
                let answer = host.install_board_marquee(*request, selected)?;
                host.render_board_gesture()?;
                drop(guard);
                #[cfg(feature = "e2e")]
                crate::viewport_board_gesture::fail_after_commit(
                    &state,
                    crate::viewport_board_gesture::CommitFailureStage::MarqueePresentation,
                )?;
                Ok(answer)
            })
            .map_err(|e| e.to_string())?
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(Some(answer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewport_board_gesture::GestureAction;

    #[test]
    fn marquee_modes_cross_the_native_boundary_with_legacy_replace_default() -> Result<(), serde_json::Error>
    {
        for (wire, expected) in [
            ("replace", BoardMarqueeMode::Replace),
            ("add", BoardMarqueeMode::Add),
            ("toggle", BoardMarqueeMode::Toggle),
        ] {
            let action: GestureAction = serde_json::from_value(
                serde_json::json!({"type":"begin","x":20,"y":30,"pan":false,"selectionMode":wire}),
            )?;
            assert!(
                matches!(action, GestureAction::Begin {selection_mode, ..} if BoardMarqueeMode::from(selection_mode)==expected)
            );
        }
        let legacy: GestureAction =
            serde_json::from_value(serde_json::json!({"type":"begin","x":20,"y":30,"pan":false}))?;
        assert!(
            matches!(legacy, GestureAction::Begin {selection_mode, ..} if BoardMarqueeMode::from(selection_mode)==BoardMarqueeMode::Replace)
        );
        assert!(
            serde_json::from_value::<GestureAction>(
                serde_json::json!({"type":"begin","x":20,"y":30,"pan":false,"selectionMode":"invalid"})
            )
            .is_err()
        );
        Ok(())
    }
}
