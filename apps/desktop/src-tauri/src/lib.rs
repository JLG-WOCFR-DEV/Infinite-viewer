mod app_paths;
#[path = "board-commands.rs"]
mod board_commands;
#[path = "board-note-commands.rs"]
mod board_note_commands;
#[path = "board-publication.rs"]
mod board_publication;
#[path = "board-session-producer.rs"]
mod board_session_producer;
#[path = "board-session-refresh.rs"]
mod board_session_refresh;
#[path = "board-session-status-observer.rs"]
mod board_session_status_observer;
#[path = "board-session-tracking.rs"]
mod board_session_tracking;
#[path = "board-write-registry.rs"]
mod board_write_registry;
mod catalog_migration;
mod exif_info;
mod file_manager;
#[cfg(target_os = "macos")]
mod macos_trash;
mod photo_edit;
#[path = "trash-history-commands.rs"]
mod trash_history_commands;
#[path = "viewport-session-automatic.rs"]
mod viewport_session_automatic;
#[path = "viewport-session-refresh.rs"]
mod viewport_session_refresh;
#[path = "viewport-session-status.rs"]
mod viewport_session_status;
#[cfg(feature = "e2e")]
use photo_edit::photo_e2e_export_copy;
use photo_edit::{photo_edit_preview, photo_edit_read, photo_edit_save, photo_export_copy};
mod file_type_host;
mod filmstrip_thumbnail;
mod folder_admission;
mod library_commands;
mod library_watcher;
#[cfg(target_os = "linux")]
mod linux_viewport_overlay;
#[cfg(target_os = "linux")]
mod linux_window;
#[cfg(all(feature = "e2e", target_os = "macos"))]
mod macos_e2e;
#[cfg(target_os = "macos")]
mod macos_viewport;
mod media_worker_host;
#[path = "native-close.rs"]
mod native_close;
#[path = "native-close-state.rs"]
mod native_close_state;
mod native_menu;
#[path = "native-work.rs"]
mod native_work;
mod preview_cache;
mod rename_commands;
mod rename_recovery;
mod source_intake;
mod source_query_commands;
mod source_query_rename_commands;
mod source_query_rename_mutation;
mod viewer_commands;
#[path = "viewport-board.rs"]
mod viewport_board;
#[path = "viewport-board-fit.rs"]
mod viewport_board_fit;
#[path = "viewport-board-gesture.rs"]
mod viewport_board_gesture;
#[path = "viewport-board-marquee.rs"]
mod viewport_board_marquee;
#[path = "viewport-board-runtime.rs"]
mod viewport_board_runtime;
#[path = "viewport-board-scale.rs"]
mod viewport_board_scale;
#[path = "viewport-board-selection.rs"]
mod viewport_board_selection;
mod viewport_catalog;
mod viewport_host;
#[path = "viewport-note-plan.rs"]
mod viewport_note_plan;
#[path = "viewport-note-text.rs"]
mod viewport_note_text;
mod viewport_resources;
#[cfg(feature = "e2e")]
#[path = "viewport-scene-e2e.rs"]
mod viewport_scene_e2e;
#[path = "viewport-session-action.rs"]
mod viewport_session_action;
#[path = "viewport-session-checkpoint.rs"]
mod viewport_session_checkpoint;
mod volume_locality;
#[cfg(windows)]
mod windows_power_resume;
#[cfg(windows)]
mod windows_viewport_overlay;

use std::future::Future;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

use app_paths::app_data_directory;
use atlas_app::{
    PreviewIngestResult, ViewportAccessibilitySnapshot, ViewportBenchmarkSnapshot,
    ViewportCompareLinkPayload, ViewportDisplayedPreviewSnapshot, ViewportFocusFitPolicyPayload,
    ViewportFocusInspectPayload, ViewportGridDensityPayload, ViewportGridLayoutItem,
    ViewportGridNavigatePayload, ViewportGridNavigateResult, ViewportGridSnapshot, ViewportInputBatch,
    ViewportInputResult, ViewportKeepViewPayload, ViewportPageWindow, ViewportPickPayload,
    ViewportPickResult, ViewportReplayResult, ViewportRevealPayload, ViewportScenePayload,
    ViewportSyncPayload, ViewportSyncResult, ViewportVisibilitySnapshot,
};
use atlas_media_protocol::{BufferLease, ColorSpace, ImageBufferDescriptor, PixelFormat};
#[cfg(feature = "e2e")]
use file_manager::photo_e2e_clipboard;
use file_manager::{
    photo_copy_file, photo_copy_image, photo_copy_name, photo_copy_path, photo_inspect_info,
    photo_move_to_trash, photo_open_default, photo_open_with, photo_reveal_in_file_manager,
    photo_toggle_fullscreen, photo_undo_trash,
};
use file_type_host::FileTypeHostState;
use library_commands::{
    LIBRARY_DROP_HOVER_EVENT, LibraryScanState, library_add_to_collection, library_browse_collection_page,
    library_browse_filtered_page, library_browse_locations, library_browse_page, library_cancel_scan,
    library_cancel_source_scan, library_choose_folder, library_create_collection, library_delete_collection,
    library_list_browse_folders, library_list_collections, library_list_recent_libraries,
    library_open_last_library, library_open_library, library_open_sample_library, library_read_asset_note,
    library_read_source_scan_settings, library_remove_from_collection, library_rotate_asset,
    library_rotate_assets, library_scan_folder, library_scan_source, library_search_assets,
    library_set_asset_note, library_set_canvas_position, library_set_canvas_positions, library_set_crop,
    library_set_geometry, library_set_source_scan_depth, library_source_scan_snapshot,
    library_update_classification, library_update_classifications, library_wait_scan_idle,
};
#[cfg(feature = "e2e")]
use library_commands::{
    library_e2e_arm_canvas_persist_fail, library_e2e_arm_scan_pause, library_e2e_arm_source_availability,
    library_e2e_folder_preparation_snapshot, library_e2e_grant_folder, library_e2e_grant_suspended_folders,
    library_e2e_release_scan_pause, library_e2e_release_source_availability,
    library_e2e_source_availability_snapshot,
};
#[cfg(feature = "e2e")]
use library_watcher::LibraryWatchRescanPayload;
use library_watcher::LibraryWatchState;
#[cfg(target_os = "linux")]
use linux_viewport_overlay::LinuxViewportInputSender as OverlayInputSender;
use media_worker_host::{
    MediaWorkerState, PreviewDestination, media_worker_cancel, media_worker_poll_events,
    media_worker_release_lease, media_worker_restart, media_worker_status, media_worker_submit_preview,
};
#[cfg(feature = "e2e")]
use media_worker_host::{media_worker_e2e_job_outcome, media_worker_e2e_reject_stale_preview};
use preview_cache::{
    PreviewCacheBudgetState, find_preview_path, load_preview, persist_preview,
    schedule_preview_cache_maintenance, should_persist_preview_lod,
};
use rename_commands::{
    RenameCommandState, rename_execute, rename_operation_report, rename_operation_status,
    rename_operations_list, rename_preview, rename_resume_execute, rename_resume_prepare,
    rename_undo_preview,
};
#[cfg(feature = "e2e")]
use rename_commands::{rename_e2e_arm_interrupt_after_prepare, rename_e2e_run_startup_recovery};
use rename_recovery::recover_startup_renames;
#[cfg(any(target_os = "macos", test))]
#[path = "trash-journal-host.rs"]
mod trash_journal_host;
use serde::Deserialize;
#[cfg(feature = "e2e")]
use source_query_commands::library_e2e_grant_folders;
use source_query_commands::{
    library_browse_source_query, library_choose_catalog_sources, library_choose_folders,
    library_create_source_query, library_discard_folder_grant, library_list_chosen_sources,
    library_prepare_source_folders, library_read_source_query, library_read_source_query_items,
    library_reconcile_source_query_selection, library_remove_chosen_source, library_search_source_query,
    library_set_source_query_members,
};
use source_query_rename_commands::{
    rename_source_query_operation_report, rename_source_query_operation_status,
    rename_source_query_operations_list,
};
use source_query_rename_mutation::{
    SourceQueryRenameCommandState, rename_source_query_execute, rename_source_query_preview,
    rename_source_query_resume_execute, rename_source_query_resume_prepare, rename_source_query_undo_preview,
};
use tauri::{AppHandle, DragDropEvent, Emitter, Manager, State, WebviewWindow, WindowEvent};
#[cfg(any(windows, target_os = "linux"))]
use tokio::sync::mpsc::{Receiver, channel};
#[cfg(all(feature = "e2e", target_os = "macos"))]
use tokio::sync::oneshot;
use tokio::sync::{Mutex, Notify};
use tokio::time::{Instant as TokioInstant, MissedTickBehavior};
use viewer_commands::{
    DropIntent, ViewerSessionState, classify_drop, last_dropped_image, open_image_path,
    open_image_path_at_revision, viewer_choose_image, viewer_consume_pending, viewer_navigate, viewer_retire,
    viewer_set_wrap, viewer_snapshot,
};
#[cfg(feature = "e2e")]
use viewer_commands::{viewer_e2e_open_path, viewer_e2e_republish};
#[cfg(any(windows, target_os = "linux"))]
use viewport_engine::ViewportInputEvent;
use viewport_host::ViewportHost;
#[cfg(feature = "e2e")]
use viewport_host::{ViewportE2eSurfaceFault, ViewportE2eSurfaceSnapshot};
#[cfg(windows)]
use windows_viewport_overlay::WindowsViewportInputSender as OverlayInputSender;

#[cfg(feature = "e2e")]
const VIEWPORT_RESUME_EVENT: &str = "viewport://resume";

#[cfg(feature = "e2e")]
fn emit_viewport_resume(app: &AppHandle) {
    let _ = app.emit(VIEWPORT_RESUME_EVENT, ());
}

macro_rules! desktop_invoke_handler {
    ($($extra:path),* $(,)?) => {
        tauri::generate_handler![
            native_close::app_close_read,
            native_close::app_close_decide,
            native_close::app_close_retry,
            viewport_sync,
            viewport_reset_camera,
            viewport_replay_input,
            viewport_apply_input,
            viewport_benchmark_snapshot,
            viewport_set_scene,
            viewport_board::viewport_board_snapshot,
            viewport_board::viewport_board_text_status,
            viewport_board::viewport_board_save,
            viewport_session_checkpoint::viewport_board_checkpoint_retry,
            viewport_session_checkpoint::viewport_board_checkpoint_status,
            viewport_session_action::viewport_board_session_action,
            viewport_session_status::viewport_board_session_status,
            viewport_session_refresh::viewport_board_session_refresh,
            board_publication::viewport_board_camera_publication,
            viewport_board::viewport_board_leave,
            viewport_board_fit::viewport_board_fit,
            viewport_board_fit::viewport_board_reveal_overview,
            viewport_board_selection::viewport_board_select,
            viewport_board_gesture::viewport_board_gesture_context,
            viewport_board_gesture::viewport_board_gesture,
            viewport_board_scale::viewport_board_scale_selected,
            board_commands::library_board_apply,
            board_commands::library_board_documents,
            board_commands::library_board_read,
            board_note_commands::library_board_note_read,
            board_note_commands::viewport_board_note_placement,
            viewport_pick,
            viewport_reveal_item,
            viewport_visibility_snapshot,
            viewport_displayed_preview,
            viewport_accessibility_snapshot,
            viewport_page_window,
            viewport_ingest_preview,
            viewport_load_cached_preview,
            viewport_set_grid_density,
            viewport_navigate_grid,
            viewport_grid_snapshot,
            viewport_set_focus_inspect,
            viewport_set_pixel_grid,
            viewport_read_color,
            photo_playback_start,
            photo_playback_action,
            viewport_set_keep_view,
            viewport_set_compare_link,
            viewport_set_focus_fit_policy,
            preview_cache_set_budget,
            library_scan_folder,
            library_scan_source,
            library_source_scan_snapshot,
            library_cancel_source_scan,
            library_choose_folder,
            library_choose_folders,
            library_consume_source_intake,
            library_capture_source_intent,
            library_prepare_source_folders,
            library_discard_folder_grant,
            library_list_recent_libraries,
            library_list_browse_folders,
            library_list_collections,
            library_create_collection,
            library_delete_collection,
            library_add_to_collection,
            library_remove_from_collection,
            library_open_library,
            library_open_last_library,
            library_open_sample_library,
            library_read_source_scan_settings,
            library_set_source_scan_depth,
            library_list_chosen_sources,
            library_remove_chosen_source,
            library_choose_catalog_sources,
            library_create_source_query,
            library_read_source_query,
            library_set_source_query_members,
            library_browse_source_query,
            library_search_source_query, library_reconcile_source_query_selection,
            library_read_source_query_items,
            library_cancel_scan,
            library_wait_scan_idle,
            library_browse_page,
            library_browse_filtered_page,
            library_browse_collection_page,
            library_browse_locations,
            library_search_assets,
            library_update_classification,
            library_update_classifications,
            library_set_asset_note,
            library_read_asset_note,
            library_rotate_asset,
            library_rotate_assets,
            library_set_crop,
            library_set_geometry,
            library_set_canvas_position,
            library_set_canvas_positions,
            media_worker_status,
            media_worker_poll_events,
            media_worker_submit_preview,
            media_worker_cancel,
            media_worker_release_lease,
            media_worker_restart,
            photo_toggle_fullscreen,
            photo_reveal_in_file_manager,
            photo_copy_file,
            photo_copy_image,
            photo_edit_read,
            photo_edit_preview,
            photo_edit_save,
            photo_export_copy,
            photo_copy_name,
            photo_copy_path,
            photo_move_to_trash,
            trash_history_commands::photo_read_trash_history,
            trash_history_commands::photo_apply_trash_history_action,
            photo_undo_trash,
            photo_inspect_info,
            photo_open_default,
            photo_open_with,
            viewer_choose_image,
            viewer_snapshot,
            viewer_retire,
            viewer_navigate,
            viewer_set_wrap,
            viewer_consume_pending,
            rename_preview,
            rename_undo_preview,
            rename_execute,
            rename_operations_list,
            rename_source_query_operations_list,
            rename_source_query_operation_status,
            rename_source_query_operation_report,
            rename_source_query_preview,
            rename_source_query_undo_preview,
            rename_source_query_execute,
            rename_source_query_resume_prepare,
            rename_source_query_resume_execute,
            rename_operation_status,
            rename_operation_report,
            rename_resume_prepare,
            rename_resume_execute,
            native_menu::native_menu_sync,
            native_menu::native_menu_snapshot,
            $($extra,)*
        ]
    };
}

#[cfg(feature = "e2e")]
#[tauri::command]
fn app_e2e_process_id() -> u32 {
    std::process::id()
}

#[cfg(feature = "e2e")]
#[tauri::command]
fn app_e2e_request_exit(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(25)).await;
        app.exit(0);
    });
}

#[cfg(feature = "e2e")]
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the E2E snapshot exposes independent AppKit predicates for actionable failure diagnostics"
)]
struct ViewportE2eWindowState {
    application_active: bool,
    application_hidden: bool,
    activation_policy: isize,
    window_visible: bool,
    window_key: bool,
    window_main: bool,
    window_on_active_space: bool,
    window_can_become_key: bool,
    window_can_become_main: bool,
    occlusion_visible: bool,
    occlusion_state: usize,
    window_level: isize,
    window_number: isize,
    alpha_value: f64,
    frame_x: f64,
    frame_y: f64,
    frame_width: f64,
    frame_height: f64,
}

#[cfg(feature = "e2e")]
#[tauri::command]
async fn viewport_e2e_window_state(window: WebviewWindow) -> Result<ViewportE2eWindowState, String> {
    #[cfg(target_os = "macos")]
    {
        let dispatch_window = window.clone();
        let (sender, receiver) = oneshot::channel();
        window
            .run_on_main_thread(move || {
                let _send_result = sender.send(macos_e2e::window_state(&dispatch_window));
            })
            .map_err(|error| format!("failed to schedule macOS E2E window-state check: {error}"))?;
        receiver
            .await
            .map_err(|error| format!("macOS E2E window-state check did not return: {error}"))?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        Ok(ViewportE2eWindowState {
            application_active: true,
            application_hidden: false,
            activation_policy: 0,
            window_visible: true,
            window_key: true,
            window_main: true,
            window_on_active_space: true,
            window_can_become_key: true,
            window_can_become_main: true,
            occlusion_visible: true,
            occlusion_state: 2,
            window_level: 0,
            window_number: 0,
            alpha_value: 1.0,
            frame_x: 0.0,
            frame_y: 0.0,
            frame_width: 1.0,
            frame_height: 1.0,
        })
    }
}

#[cfg(feature = "e2e")]
#[tauri::command]
async fn viewport_e2e_gallery_trace(
    state: State<'_, ViewportState>,
    action: String,
) -> Result<serde_json::Value, String> {
    state
        .host
        .lock()
        .await
        .as_mut()
        .ok_or("viewport host not initialized")?
        .e2e_gallery_trace(&action)
}

#[cfg(feature = "e2e")]
#[tauri::command]
async fn viewport_e2e_surface_snapshot(
    window: WebviewWindow,
    state: State<'_, ViewportState>,
) -> Result<ViewportE2eSurfaceSnapshot, String> {
    #[cfg(target_os = "macos")]
    let geometry = macos_viewport::measure(&window).await?;
    #[cfg(not(target_os = "macos"))]
    drop(window);
    let host_guard = state.host.lock().await;
    let snapshot = host_guard.as_ref().map_or_else(
        || Err("viewport host must be initialized before reading its E2E surface snapshot".to_owned()),
        ViewportHost::e2e_surface_snapshot,
    )?;
    drop(host_guard);
    #[cfg(target_os = "macos")]
    let snapshot = geometry.with_actual_extent(snapshot);
    Ok(snapshot)
}

#[cfg(feature = "e2e")]
#[tauri::command]
async fn viewport_e2e_sync_and_surface_snapshot(
    window: WebviewWindow,
    state: State<'_, ViewportState>,
    payload: ViewportSyncPayload,
) -> Result<ViewportE2eSurfaceSnapshot, String> {
    #[cfg(target_os = "macos")]
    let geometry = macos_viewport::measure(&window).await?;
    #[cfg(target_os = "macos")]
    let payload = geometry.align(payload);
    #[cfg(not(target_os = "macos"))]
    drop(window);
    let (previous_frame_index, immediate_snapshot) = {
        let mut host_guard = state.host.lock().await;
        let host = host_guard
            .as_mut()
            .ok_or_else(|| "viewport host must be initialized before an atomic E2E sync".to_owned())?;
        let previous_frame_index = host.e2e_surface_snapshot()?.frame_index;
        host.sync(&payload)?;
        let snapshot = host.e2e_surface_snapshot()?;
        let immediate_snapshot = (snapshot.frame_index > previous_frame_index).then_some(snapshot);
        drop(host_guard);
        (previous_frame_index, immediate_snapshot)
    };
    if let Some(snapshot) = immediate_snapshot {
        #[cfg(target_os = "macos")]
        let snapshot = geometry.with_actual_extent(snapshot);
        return Ok(snapshot);
    }

    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(10)).await;
        let snapshot = {
            let mut host_guard = state.host.lock().await;
            let host = host_guard
                .as_mut()
                .ok_or_else(|| "viewport host disappeared while waiting for E2E presentation".to_owned())?;
            if host.presentation_pending() {
                host.retry_pending_presentation()?;
            }
            let snapshot = host.e2e_surface_snapshot()?;
            drop(host_guard);
            snapshot
        };
        if snapshot.frame_index > previous_frame_index {
            #[cfg(target_os = "macos")]
            let snapshot = geometry.with_actual_extent(snapshot);
            return Ok(snapshot);
        }
    }

    Err("viewport E2E sync did not present a new frame within 200 ms".to_owned())
}

#[cfg(feature = "e2e")]
#[tauri::command]
async fn viewport_e2e_arm_surface_fault(
    state: State<'_, ViewportState>,
    fault: ViewportE2eSurfaceFault,
) -> Result<(), String> {
    let mut host_guard = state.host.lock().await;
    host_guard.as_mut().map_or_else(
        || Err("viewport host must be initialized before arming an E2E surface fault".to_owned()),
        |host| {
            host.e2e_arm_surface_fault(fault);
            Ok(())
        },
    )
}

#[cfg(feature = "e2e")]
#[tauri::command]
async fn viewport_e2e_destroy_device(state: State<'_, ViewportState>) -> Result<(), String> {
    let host_guard = state.host.lock().await;
    host_guard.as_ref().map_or_else(
        || Err("viewport host must be initialized before destroying its E2E device".to_owned()),
        ViewportHost::e2e_destroy_device,
    )
}

#[cfg(feature = "e2e")]
#[tauri::command]
async fn viewport_e2e_mark_device_lost(state: State<'_, ViewportState>) -> Result<(), String> {
    let host_guard = state.host.lock().await;
    host_guard.as_ref().map_or_else(
        || Err("viewport host must be initialized before marking its E2E device lost".to_owned()),
        |host| {
            host.e2e_mark_device_lost();
            Ok(())
        },
    )
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects AppHandle by value for the feature-gated native E2E command"
)]
fn viewport_e2e_emit_resume(app: AppHandle) {
    emit_viewport_resume(&app);
}

#[cfg(feature = "e2e")]
#[tauri::command]
async fn viewport_e2e_present(
    window: WebviewWindow,
    state: State<'_, ViewportState>,
) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    let presented = {
        let dispatch_window = window.clone();
        let (sender, receiver) = oneshot::channel();
        window
            .run_on_main_thread(move || {
                let _send_result = sender.send(macos_e2e::present_window(&dispatch_window));
            })
            .map_err(|error| format!("failed to schedule macOS E2E presentation: {error}"))?;
        receiver
            .await
            .map_err(|error| format!("macOS E2E presentation did not return: {error}"))??
    };
    #[cfg(not(target_os = "macos"))]
    let presented = {
        let _ = window;
        true
    };
    ensure_viewport_presentation_loop(state.inner());
    state.presentation_notify.notify_one();
    Ok(presented)
}

#[cfg(feature = "e2e")]
#[tauri::command]
async fn viewport_e2e_occlusion_visible(
    window: WebviewWindow,
    state: State<'_, ViewportState>,
) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    let visible = {
        let dispatch_window = window.clone();
        let (sender, receiver) = oneshot::channel();
        window
            .run_on_main_thread(move || {
                let _send_result = sender.send(macos_e2e::window_is_visible(&dispatch_window));
            })
            .map_err(|error| format!("failed to schedule macOS E2E occlusion check: {error}"))?;
        receiver
            .await
            .map_err(|error| format!("macOS E2E occlusion check did not return: {error}"))??
    };
    #[cfg(not(target_os = "macos"))]
    let visible = {
        let _ = window;
        true
    };
    if visible {
        ensure_viewport_presentation_loop(state.inner());
        state.presentation_notify.notify_one();
    }
    Ok(visible)
}

#[path = "board-departure.rs"]
mod board_departure;
#[cfg(feature = "e2e")]
#[path = "board-write-e2e.rs"]
mod board_write_e2e;
#[path = "native-admission.rs"]
mod native_admission;

pub(crate) struct ViewportState {
    board_writes: Arc<board_write_registry::BoardWriteRegistry>,
    session_actions: Arc<board_write_registry::session::action::Actions>,
    board_publications: board_publication::BoardPublicationState,
    scene_request_generation: AtomicU64,
    scene_requested_board: Mutex<Option<(uuid::Uuid, u64)>>,
    playback_request_generation: AtomicU64,
    host: Arc<Mutex<Option<ViewportHost>>>,
    initialization: PersistentInitialization<ViewportHost>,
    animation_loop_started: AtomicBool,
    animation_notify: Arc<Notify>,
    presentation_loop_started: AtomicBool,
    presentation_notify: Arc<Notify>,
    board_loop_started: AtomicBool,
    board_notify: Arc<Notify>,
    session_loop_started: AtomicBool,
    session_notify: Arc<Notify>,
    session_status_loop_started: AtomicBool,
    session_status_notify: Arc<Notify>,
    board_selection_actions: Mutex<()>,
    board_pending_gesture: Mutex<Option<viewport_board_gesture::PendingGesture>>,
    #[cfg(feature = "e2e")]
    board_e2e_commit_failure: Mutex<Option<viewport_board_gesture::CommitFailureStage>>,
    #[cfg(feature = "e2e")]
    scene_e2e_pause: viewport_scene_e2e::ScenePause,
    #[cfg(any(windows, target_os = "linux"))]
    overlay_input_sender: OverlayInputSender,
    #[cfg(any(windows, target_os = "linux"))]
    overlay_input_receiver: Mutex<Option<Receiver<ViewportInputEvent>>>,
    #[cfg(any(windows, target_os = "linux"))]
    overlay_input_loop_started: AtomicBool,
}

const VIEWPORT_INITIALIZATION_TIMEOUT: Duration = Duration::from_secs(5);

fn coalesces_board_scene(
    requested: Option<(uuid::Uuid, u64)>,
    next: Option<(uuid::Uuid, u64)>,
    resident: Option<viewport_board_runtime::BoardContext>,
    generation: u64,
) -> bool {
    let Some(next) = next else { return false };
    if requested == Some(next) {
        return true;
    }
    requested.is_some_and(|previous| previous.0 == next.0 && previous.1 < next.1)
        && resident.is_some_and(|current| {
            current.id == next.0 && current.revision == next.1 && current.scope_generation == generation
        })
}

impl ViewportState {
    async fn publish_scene_request(
        &self,
        board: Option<(uuid::Uuid, u64)>,
        phase: &native_admission::DeparturePhase,
        departure: &native_admission::Departure,
    ) -> Result<u64, String> {
        if !native_admission::WritePermit::Departure(phase.clone()).belongs_to(&self.board_writes.admission) {
            return Err("foreign departure owner".into());
        }
        let mut requested = self.scene_requested_board.lock().await;
        let current_generation = self.scene_request_generation.load(Ordering::Acquire);
        let resident = if board.is_some() && *requested != board {
            let guard = self.host.lock().await;
            let context = guard.as_ref().and_then(ViewportHost::board_gesture_context);
            drop(guard);
            context
        } else {
            None
        };
        // A canonical mutation already advanced the resident revision. Its chrome
        // acknowledgement keeps the scope of a fit/gesture started after that commit.
        departure.current()?;
        let generation = if coalesces_board_scene(*requested, board, resident, current_generation) {
            *requested = board;
            current_generation
        } else {
            *requested = board;
            self.scene_request_generation
                .fetch_add(1, Ordering::AcqRel)
                .wrapping_add(1)
        };
        // The target and generation must be published under the same semantic lock.
        drop(requested);
        Ok(generation)
    }
}

struct PersistentInitialization<T> {
    task: Mutex<Option<tauri::async_runtime::JoinHandle<Result<T, String>>>>,
}

impl<T> Default for PersistentInitialization<T> {
    fn default() -> Self {
        Self {
            task: Mutex::new(None),
        }
    }
}

impl<T: Send + 'static> PersistentInitialization<T> {
    async fn wait_owned<F, Fut>(
        &self,
        timeout: Duration,
        activity: native_admission::Activity,
        start: F,
    ) -> Result<T, String>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, String>> + Send + 'static,
    {
        self.wait(timeout, || {
            let work = start();
            async move {
                let _activity = activity;
                work.await
            }
        })
        .await
    }

    async fn wait<F, Fut>(&self, timeout: Duration, start: F) -> Result<T, String>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, String>> + Send + 'static,
    {
        let mut task_slot = self.task.lock().await;
        let task = task_slot.get_or_insert_with(|| tauri::async_runtime::spawn(start()));
        let Ok(completed) = tokio::time::timeout(timeout, task).await else {
            return Err(format!(
                "viewport initialization exceeded {} ms; initialization continues in background",
                timeout.as_millis()
            ));
        };
        task_slot.take();
        drop(task_slot);
        completed.map_err(|error| format!("viewport initialization task failed: {error}"))?
    }
}

impl Default for ViewportState {
    fn default() -> Self {
        #[cfg(any(windows, target_os = "linux"))]
        let (overlay_input_sender, overlay_input_receiver) = channel(1_024);
        Self {
            board_writes: Arc::default(),
            session_actions: Arc::default(),
            board_publications: board_publication::BoardPublicationState::default(),
            scene_request_generation: AtomicU64::new(0),
            scene_requested_board: Mutex::new(None),
            playback_request_generation: AtomicU64::new(0),
            host: Arc::new(Mutex::new(None)),
            initialization: PersistentInitialization::default(),
            animation_loop_started: AtomicBool::new(false),
            animation_notify: Arc::new(Notify::new()),
            presentation_loop_started: AtomicBool::new(false),
            presentation_notify: Arc::new(Notify::new()),
            board_loop_started: AtomicBool::new(false),
            board_notify: Arc::new(Notify::new()),
            session_loop_started: AtomicBool::new(false),
            session_notify: Arc::new(Notify::new()),
            session_status_loop_started: AtomicBool::new(false),
            session_status_notify: Arc::new(Notify::new()),
            board_selection_actions: Mutex::new(()),
            board_pending_gesture: Mutex::new(None),
            #[cfg(feature = "e2e")]
            board_e2e_commit_failure: Mutex::new(None),
            #[cfg(feature = "e2e")]
            scene_e2e_pause: viewport_scene_e2e::ScenePause::default(),
            #[cfg(any(windows, target_os = "linux"))]
            overlay_input_sender,
            #[cfg(any(windows, target_os = "linux"))]
            overlay_input_receiver: Mutex::new(Some(overlay_input_receiver)),
            #[cfg(any(windows, target_os = "linux"))]
            overlay_input_loop_started: AtomicBool::new(false),
        }
    }
}

#[cfg(any(windows, target_os = "linux"))]
async fn ensure_overlay_viewport_input_loop(state: &ViewportState) -> Result<(), String> {
    if state.overlay_input_loop_started.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    let Some(mut receiver) = state.overlay_input_receiver.lock().await.take() else {
        state.overlay_input_loop_started.store(false, Ordering::Release);
        return Err("viewport overlay input receiver was already consumed".to_owned());
    };
    let admission = Arc::clone(&state.board_writes.admission);
    let host = Arc::clone(&state.host);
    let animation_notify = Arc::clone(&state.animation_notify);
    tauri::async_runtime::spawn(async move {
        while let Some(first) = receiver.recv().await {
            let mut events = Vec::with_capacity(64);
            events.push(first);
            while events.len() < 256 {
                let Ok(event) = receiver.try_recv() else {
                    break;
                };
                events.push(event);
            }
            let Ok(_activity) = admission.activity() else {
                continue;
            };
            let result = {
                let mut host_guard = host.lock().await;
                host_guard.as_mut().map_or_else(
                    || Err("viewport host is unavailable for native overlay input".to_owned()),
                    |viewport| viewport.apply_input(ViewportInputBatch { events }),
                )
            };
            match result {
                Ok(input) if input.animating => animation_notify.notify_one(),
                Ok(_) => {}
                Err(error) => eprintln!("viewport overlay input failed: {error}"),
            }
        }
    });
    Ok(())
}

fn ensure_viewport_animation_loop(state: &ViewportState) {
    if state.animation_loop_started.swap(true, Ordering::AcqRel) {
        return;
    }

    let admission = Arc::clone(&state.board_writes.admission);
    let host = Arc::clone(&state.host);
    let notify = Arc::clone(&state.animation_notify);
    tauri::async_runtime::spawn(async move {
        const FRAME_INTERVAL: Duration = Duration::from_micros(8_333);
        loop {
            notify.notified().await;
            let mut last_tick = Instant::now();
            let mut ticker = tokio::time::interval_at(TokioInstant::now() + FRAME_INTERVAL, FRAME_INTERVAL);
            ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);

            loop {
                ticker.tick().await;
                let now = Instant::now();
                let elapsed = now.saturating_duration_since(last_tick);
                last_tick = now;

                let Ok(_activity) = admission.activity() else {
                    break;
                };
                let should_continue = {
                    let mut host_guard = host.lock().await;
                    match host_guard.as_mut() {
                        Some(viewport) if viewport.is_animating() => match viewport.tick_animation(elapsed) {
                            Ok(animating) => animating,
                            Err(error) => {
                                eprintln!("viewport animation frame failed: {error}");
                                false
                            }
                        },
                        _ => false,
                    }
                };

                if !should_continue {
                    break;
                }
            }
        }
    });
}

fn ensure_viewport_presentation_loop(state: &ViewportState) {
    if state.presentation_loop_started.swap(true, Ordering::AcqRel) {
        return;
    }

    let host = Arc::clone(&state.host);
    let notify = Arc::clone(&state.presentation_notify);
    tauri::async_runtime::spawn(async move {
        const RETRY_INTERVAL: Duration = Duration::from_millis(50);
        const MAX_RETRIES: usize = 20;
        loop {
            notify.notified().await;
            for _ in 0..MAX_RETRIES {
                tokio::time::sleep(RETRY_INTERVAL).await;
                let should_retry = {
                    let mut host_guard = host.lock().await;
                    match host_guard.as_mut() {
                        Some(viewport) if viewport.presentation_pending() => {
                            match viewport.retry_pending_presentation() {
                                Ok(pending) => pending,
                                Err(error) => {
                                    eprintln!("viewport presentation retry failed: {error}");
                                    false
                                }
                            }
                        }
                        _ => false,
                    }
                };
                if !should_retry {
                    break;
                }
            }
        }
    });
}

fn notify_pending_viewport_presentation(state: &ViewportState, host: &ViewportHost) {
    if host.presentation_pending() {
        state.presentation_notify.notify_one();
    }
}

fn notify_viewport_animation(state: &ViewportState, host: &ViewportHost) {
    if host.is_animating() {
        state.animation_notify.notify_one();
    }
}

fn ensure_media_dispatch_loop(app: &AppHandle) {
    let media = app.state::<MediaWorkerState>();
    if !media.claim_dispatch_loop() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_micros(8_333));
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut pending = Vec::new();
        loop {
            ticker.tick().await;
            let Some(media) = app.try_state::<MediaWorkerState>() else {
                continue;
            };
            match media.drain_worker_into_diagnostics(256) {
                Ok(events) => pending.extend(events),
                Err(error) => {
                    eprintln!("media dispatch drain failed: {error}");
                    continue;
                }
            }
            if pending.len() > 2_048 {
                let overflow = pending.len().saturating_sub(2_048);
                pending.drain(..overflow);
            }
            if pending.is_empty() {
                continue;
            }
            let events = std::mem::take(&mut pending);
            // Native-image replies have already been routed by drain_worker_into_diagnostics.
            // Only optional thumbnail/viewport delivery is suspended during shutdown.
            let Ok(_activity) = native_work::admission(&app).activity() else {
                for event in events {
                    if let Some((_, _, _, _, _, lease, _, _, _)) = media.dispatched_preview_from_event(&event)
                    {
                        let _ = media.release_lease(lease.lease_id);
                    }
                }
                continue;
            };
            let mut viewport_events = Vec::new();
            for event in events {
                match media.preview_destination(&event) {
                    Some(PreviewDestination::Thumbnail) => {
                        let Some((
                            asset_id,
                            location_key,
                            lod,
                            geometry_revision,
                            image,
                            lease,
                            _display_width,
                            _display_height,
                            destination,
                        )) = media.dispatched_preview_from_event(&event)
                        else {
                            continue;
                        };
                        if destination != PreviewDestination::Thumbnail {
                            viewport_events.push(event);
                            continue;
                        }
                        if let Err(error) = persist_thumbnail_preview(
                            &app,
                            asset_id,
                            location_key,
                            geometry_revision,
                            lod,
                            image,
                            lease,
                        )
                        .await
                        {
                            eprintln!("thumbnail preview persist failed: {error}");
                        }
                    }
                    Some(PreviewDestination::Viewport) => viewport_events.push(event),
                    Some(PreviewDestination::NativeImage) | None => {}
                }
            }
            if viewport_events.is_empty() {
                continue;
            }
            let viewport_ready = {
                let Some(state) = app.try_state::<ViewportState>() else {
                    pending.extend(viewport_events);
                    continue;
                };
                state.host.lock().await.is_some()
            };
            if !viewport_ready {
                pending.extend(viewport_events);
                continue;
            }
            for event in viewport_events {
                let Some((
                    asset_id,
                    location_key,
                    lod,
                    geometry_revision,
                    image,
                    lease,
                    display_width,
                    display_height,
                    destination,
                )) = media.dispatched_preview_from_event(&event)
                else {
                    continue;
                };
                if destination != PreviewDestination::Viewport {
                    continue;
                }
                if let Err(error) = ingest_dispatched_preview(
                    &app,
                    ViewportIngestPreviewPayload {
                        asset_id,
                        location_key,
                        geometry_revision,
                        lod,
                        image,
                        lease,
                        display_width: Some(display_width),
                        display_height: Some(display_height),
                    },
                )
                .await
                {
                    eprintln!("native preview ingest failed: {error}");
                }
            }
        }
    });
}

#[tauri::command]
async fn viewport_sync(
    window: WebviewWindow,
    state: State<'_, ViewportState>,
    payload: ViewportSyncPayload,
) -> Result<ViewportSyncResult, String> {
    let app = window.app_handle().clone();
    let activity = state.board_writes.admission.activity()?;
    let initialization = activity.clone();
    activity
        .run(async move {
            viewport_sync_owned(
                window,
                app.state::<ViewportState>().inner(),
                payload,
                initialization,
            )
            .await
        })
        .await
}

async fn viewport_sync_owned(
    window: WebviewWindow,
    state: &ViewportState,
    payload: ViewportSyncPayload,
    initialization: native_admission::Activity,
) -> Result<ViewportSyncResult, String> {
    #[cfg(target_os = "macos")]
    let payload = macos_viewport::sync_payload(&window, payload).await?;
    let mut host_guard = state.host.lock().await;
    if let Some(lost_host) = host_guard.as_mut().filter(|host| host.is_device_lost()) {
        lost_host.recover_device().await?;
    }
    if host_guard.is_none() {
        let initial_window = window.clone();
        let initial_payload = payload.clone();
        #[cfg(any(windows, target_os = "linux"))]
        let overlay_input_sender = state.overlay_input_sender.clone();
        let host = state
            .initialization
            .wait_owned(
                VIEWPORT_INITIALIZATION_TIMEOUT,
                initialization,
                move || async move {
                    ViewportHost::new(
                        initial_window,
                        &initial_payload,
                        0,
                        #[cfg(any(windows, target_os = "linux"))]
                        overlay_input_sender,
                    )
                    .await
                },
            )
            .await
            .map_err(|error| {
                eprintln!("viewport initialization failed: {error}");
                error
            })?;
        *host_guard = Some(host);
    }
    ensure_viewport_animation_loop(state);
    ensure_viewport_presentation_loop(state);
    #[cfg(any(windows, target_os = "linux"))]
    ensure_overlay_viewport_input_loop(state).await?;

    let host = host_guard
        .as_mut()
        .ok_or_else(|| "viewport host was not initialized".to_owned())?;
    viewport_session_automatic::configure(window.app_handle(), host, state);
    viewport_session_status::configure(window.app_handle(), host, state);
    let result = host.sync(&payload);
    notify_pending_viewport_presentation(state, host);
    notify_viewport_animation(state, host);
    drop(host_guard);
    result
}

#[tauri::command]
async fn viewport_apply_input(
    state: State<'_, ViewportState>,
    batch: ViewportInputBatch,
) -> Result<ViewportInputResult, String> {
    let _activity = state.board_writes.admission.activity()?;
    let mut host_guard = state.host.lock().await;
    let result = match host_guard.as_mut() {
        Some(host) => host.apply_input(batch)?,
        None => return Err("viewport host must be initialized before live input".to_owned()),
    };
    let animating = result.animating;
    drop(host_guard);
    if animating {
        state.animation_notify.notify_one();
    }
    Ok(result)
}

#[tauri::command]
async fn viewport_set_scene(
    app: tauri::AppHandle,
    state: State<'_, ViewportState>,
    payload: ViewportScenePayload,
) -> Result<ViewportSyncResult, String> {
    let requested_board = validated_scene_target(&payload)?;
    let departure = state.board_writes.admission.depart()?;
    tokio::spawn(async move {
        let state = app.state::<ViewportState>();
        let result =
            viewport_set_scene_owned(&app, state.inner(), payload, departure.clone(), requested_board).await;
        if result.is_err() {
            let generation = state.scene_request_generation.load(Ordering::Acquire);
            viewport_board::recover_failed_open(state.inner(), generation, &departure).await;
        }
        drop(departure);
        board_departure::wake(state.inner());
        result
    })
    .await
    .map_err(|_| "native scene producer failed".to_owned())?
}
fn validated_scene_target(payload: &ViewportScenePayload) -> Result<Option<(uuid::Uuid, u64)>, String> {
    let content_context = payload.content_context()?;
    if matches!(content_context, Some(atlas_app::ViewportContentContext::Board(_)))
        && !payload.assets.is_empty()
    {
        return Err("document scene geometry is owned by the native spatial runtime".into());
    }
    match content_context {
        Some(atlas_app::ViewportContentContext::Board(context)) => Ok(Some((
            uuid::Uuid::parse_str(&context.board_id).map_err(|e| e.to_string())?,
            context.revision,
        ))),
        _ => Ok(None),
    }
}
async fn viewport_set_scene_owned(
    app: &tauri::AppHandle,
    state: &ViewportState,
    payload: ViewportScenePayload,
    departure: native_admission::Departure,
    requested_board: Option<(uuid::Uuid, u64)>,
) -> Result<ViewportSyncResult, String> {
    let content_context = payload.content_context()?;
    let (generation, phase) = board_departure::prepare(app, state, &departure, requested_board, None).await?;
    if let Some(atlas_app::ViewportContentContext::Board(context)) = &content_context {
        return viewport_board::open(
            app.clone(),
            state,
            context.clone(),
            generation,
            departure.clone(),
            phase,
        )
        .await;
    }
    drop(phase);
    #[cfg(feature = "e2e")]
    let _scene_pause_completion = state.scene_e2e_pause.wait_after_bookmark().await;
    let load_context = {
        let mut host_guard = state.host.lock().await;
        departure.current()?;
        if state.scene_request_generation.load(Ordering::Acquire) != generation {
            return Err("viewport scene was superseded by a newer request".to_owned());
        }
        let host = host_guard
            .as_mut()
            .ok_or_else(|| "viewport host is not initialized".to_owned())?;
        let context = match &content_context {
            None => {
                host.clear_layout_catalog();
                None
            }
            Some(context) if host.catalog_matches(context) => None,
            Some(context) => {
                host.invalidate_layout_catalog();
                Some(context.clone())
            }
        };
        drop(host_guard);
        context
    };
    let layout_catalog = if let Some(context) = load_context {
        Some(viewport_catalog::load(app, context).await?)
    } else {
        None
    };
    if let Some(atlas_app::ViewportContentContext::SourceQuery(query)) = content_context {
        let install_app = app.clone();
        return viewport_catalog::with_current_query(app, query, move || {
            let state = install_app.state::<ViewportState>();
            let mut host_guard = state.host.blocking_lock();
            departure.current()?;
            install_viewport_scene(
                state.inner(),
                &mut host_guard,
                generation,
                payload,
                layout_catalog,
            )
        })
        .await?;
    }
    let mut host_guard = state.host.lock().await;
    departure.current()?;
    install_viewport_scene(state, &mut host_guard, generation, payload, layout_catalog)
}

fn install_viewport_scene(
    state: &ViewportState,
    host: &mut Option<ViewportHost>,
    generation: u64,
    payload: ViewportScenePayload,
    layout_catalog: Option<(
        atlas_app::ViewportContentContext,
        Vec<viewport_catalog::CatalogLayoutAsset>,
    )>,
) -> Result<ViewportSyncResult, String> {
    if state.scene_request_generation.load(Ordering::Acquire) != generation {
        return Err("viewport scene was superseded by a newer request".to_owned());
    }
    let host = host
        .as_mut()
        .ok_or_else(|| "viewport host must be initialized before setting the scene".to_owned())?;
    if let Some((context, catalog)) = layout_catalog {
        viewport_catalog::validate_query_resources(&context, &catalog, &payload)?;
        host.set_layout_catalog(context, catalog);
    }
    let result = host.set_scene(payload);
    notify_pending_viewport_presentation(state, host);
    notify_viewport_animation(state, host);
    result
}

#[tauri::command]
async fn viewport_pick(
    state: State<'_, ViewportState>,
    payload: ViewportPickPayload,
) -> Result<ViewportPickResult, String> {
    let host_guard = state.host.lock().await;
    host_guard
        .as_ref()
        .map_or(Ok(ViewportPickResult { item_id: None }), |host| {
            Ok(host.pick(payload))
        })
}

#[tauri::command]
async fn viewport_reveal_item(
    state: State<'_, ViewportState>,
    payload: ViewportRevealPayload,
) -> Result<ViewportSyncResult, String> {
    let _activity = state.board_writes.admission.activity()?;
    let mut host_guard = state.host.lock().await;
    match host_guard.as_mut() {
        Some(host) => host.reveal_item(&payload.item_id),
        None => Err("viewport host must be initialized before revealing an asset".to_owned()),
    }
}

#[tauri::command]
async fn viewport_set_grid_density(
    state: State<'_, ViewportState>,
    payload: ViewportGridDensityPayload,
) -> Result<ViewportSyncResult, String> {
    let _activity = state.board_writes.admission.activity()?;
    let mut host_guard = state.host.lock().await;
    let host = host_guard
        .as_mut()
        .ok_or("viewport host must be initialized before setting grid density")?;
    let result = host.set_grid_density(payload.target_height);
    notify_viewport_animation(state.inner(), host);
    notify_pending_viewport_presentation(state.inner(), host);
    drop(host_guard);
    result
}

#[tauri::command]
async fn viewport_navigate_grid(
    state: State<'_, ViewportState>,
    payload: ViewportGridNavigatePayload,
) -> Result<Option<ViewportGridNavigateResult>, String> {
    let _activity = state.board_writes.admission.activity()?;
    let mut host_guard = state.host.lock().await;
    let host = host_guard
        .as_mut()
        .ok_or_else(|| "viewport host must be initialized before grid navigation".to_owned())?;
    let result = host
        .navigate_grid(payload.current_item_id.as_deref(), payload.direction)
        .map(|(item_id, navigation)| ViewportGridNavigateResult {
            item_id,
            index: navigation.index,
            total: host.grid_identity_count(),
        });
    drop(host_guard);
    Ok(result)
}

#[tauri::command]
async fn viewport_grid_snapshot(state: State<'_, ViewportState>) -> Result<ViewportGridSnapshot, String> {
    let host_guard = state.host.lock().await;
    let host = host_guard
        .as_ref()
        .ok_or_else(|| "viewport host must be initialized before reading the grid snapshot".to_owned())?;
    let items = host.grid_layout_identities().unwrap_or_default();
    let snapshot = ViewportGridSnapshot {
        target_height: host.grid_target_height(),
        total: items.len(),
        items: items
            .into_iter()
            .map(|(location_key, asset_id, layout_index)| ViewportGridLayoutItem {
                location_key,
                asset_id,
                layout_index,
            })
            .collect(),
    };
    drop(host_guard);
    Ok(snapshot)
}

#[tauri::command]
async fn viewport_set_focus_inspect(
    state: State<'_, ViewportState>,
    payload: ViewportFocusInspectPayload,
) -> Result<ViewportSyncResult, String> {
    let _activity = state.board_writes.admission.activity()?;
    let mut host_guard = state.host.lock().await;
    let host = host_guard
        .as_mut()
        .ok_or_else(|| "viewport host must be initialized before focus inspect".to_owned())?;
    let anchor = payload
        .anchor
        .filter(|anchor| anchor.iter().all(|value| value.is_finite() && *value >= 0.0));
    let result = host.set_focus_inspect(payload.mode, anchor)?;
    notify_viewport_animation(state.inner(), host);
    drop(host_guard);
    Ok(result)
}

#[tauri::command]
async fn photo_playback_start(
    app: AppHandle,
    payload: file_manager::PhotoSelectionPayload,
) -> Result<Option<viewport_host::PlaybackSnapshot>, String> {
    native_work::run(app, move |app| async move {
        let state = app.state::<ViewportState>();
        let media = app.state::<MediaWorkerState>();
        let request_generation = state
            .playback_request_generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        let decoded = media
            .request_native_media(
                payload.asset_id,
                payload.location_key,
                atlas_media_protocol::MediaJobKind::DecodeAnimation { max_edge: 1024 },
            )
            .await?;
        let media_worker_host::NativeDecodedMedia::Animation {
            asset_id,
            animation,
            lease,
        } = decoded
        else {
            return Ok(None);
        };
        let expected_len = u64::from(animation.stride_bytes)
            * u64::from(animation.height)
            * animation.frame_durations_us.len() as u64;
        let bytes = media.read_verified_lease(&lease, asset_id, expected_len);
        let _release = media.release_lease(lease.lease_id);
        let bytes = bytes?;
        if state.playback_request_generation.load(Ordering::Acquire) != request_generation {
            return Ok(None);
        }
        let mut guard = state.host.lock().await;
        let host = guard.as_mut().ok_or("viewport is unavailable")?;
        let Some(item_id) = host
            .resource_item_id(payload.asset_id, payload.location_key)
            .map(str::to_owned)
        else {
            return Ok(None);
        };
        let result = host.install_animation(&item_id, animation, bytes.bytes)?;
        notify_viewport_animation(state.inner(), host);
        drop(guard);
        Ok(result)
    })
    .await
}

#[tauri::command]
async fn photo_playback_action(
    state: State<'_, ViewportState>,
    action: String,
    value: Option<f64>,
) -> Result<Option<viewport_host::PlaybackSnapshot>, String> {
    let _activity = state.board_writes.admission.activity()?;
    if action == "stop" {
        state.playback_request_generation.fetch_add(1, Ordering::AcqRel);
    }
    let mut guard = state.host.lock().await;
    let host = guard.as_mut().ok_or("viewport is unavailable")?;
    let result = host.playback_action(&action, value)?;
    notify_viewport_animation(state.inner(), host);
    drop(guard);
    Ok(result)
}

#[tauri::command]
async fn viewport_set_pixel_grid(
    state: State<'_, ViewportState>,
    enabled: bool,
) -> Result<ViewportSyncResult, String> {
    let mut host_guard = state.host.lock().await;
    let host = host_guard
        .as_mut()
        .ok_or("viewport must be initialized before pixel inspection")?;
    let result = host.set_pixel_grid(enabled)?;
    drop(host_guard);
    state.presentation_notify.notify_one();
    Ok(result)
}

#[tauri::command]
async fn viewport_read_color(
    state: State<'_, ViewportState>,
    payload: ViewportPickPayload,
) -> Result<atlas_app::ViewportColorReadout, String> {
    let mut host_guard = state.host.lock().await;
    let host = host_guard
        .as_mut()
        .ok_or("viewport must be initialized before color inspection")?;
    let result = host.read_color(payload);
    drop(host_guard);
    result
}

#[tauri::command]
async fn viewport_set_keep_view(
    state: State<'_, ViewportState>,
    payload: ViewportKeepViewPayload,
) -> Result<ViewportSyncResult, String> {
    let _activity = state.board_writes.admission.activity()?;
    let mut host_guard = state.host.lock().await;
    let host = host_guard
        .as_mut()
        .ok_or_else(|| "viewport host must be initialized before keep view".to_owned())?;
    let result = host.set_keep_view(payload.keep_view)?;
    notify_viewport_animation(state.inner(), host);
    drop(host_guard);
    Ok(result)
}

#[tauri::command]
async fn viewport_set_compare_link(
    state: State<'_, ViewportState>,
    payload: ViewportCompareLinkPayload,
) -> Result<ViewportSyncResult, String> {
    let _activity = state.board_writes.admission.activity()?;
    let mut host_guard = state.host.lock().await;
    let host = host_guard
        .as_mut()
        .ok_or_else(|| "viewport host must be initialized before compare link".to_owned())?;
    let result = host.set_compare_linked(payload.linked)?;
    notify_viewport_animation(state.inner(), host);
    drop(host_guard);
    Ok(result)
}

#[tauri::command]
async fn viewport_set_focus_fit_policy(
    state: State<'_, ViewportState>,
    payload: ViewportFocusFitPolicyPayload,
) -> Result<ViewportSyncResult, String> {
    let _activity = state.board_writes.admission.activity()?;
    if !payload.margin_css.is_finite() || payload.margin_css < 0.0 || payload.margin_css > 512.0 {
        return Err("focus fit margin must be a finite CSS size between 0 and 512".to_owned());
    }
    let mut host_guard = state.host.lock().await;
    let host = host_guard
        .as_mut()
        .ok_or_else(|| "viewport host must be initialized before focus fit policy".to_owned())?;
    let result = host.set_focus_fit_policy(viewport_engine::FocusFitPolicy {
        margin_px: payload.margin_css,
        upscale_small: payload.upscale_small,
    })?;
    notify_viewport_animation(state.inner(), host);
    drop(host_guard);
    Ok(result)
}

/// E2E-only probe: last persistence outcome and catalogue cache entry count.
#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(clippy::needless_pass_by_value, reason = "Tauri injects AppHandle by value")]
fn preview_cache_e2e_snapshot(app: AppHandle) -> Result<preview_cache::PreviewCacheE2eSnapshot, String> {
    preview_cache::preview_cache_e2e_snapshot(&app)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PreviewCacheBudgetPayload {
    budget_bytes: u64,
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects AppHandle by value and deserializes the budget payload"
)]
fn preview_cache_set_budget(app: AppHandle, payload: PreviewCacheBudgetPayload) -> Result<u64, String> {
    let _activity = native_work::admission(&app).activity()?;
    app.state::<PreviewCacheBudgetState>()
        .set(&app, payload.budget_bytes)
}

#[tauri::command]
async fn viewport_visibility_snapshot(
    state: State<'_, ViewportState>,
) -> Result<ViewportVisibilitySnapshot, String> {
    let mut host_guard = state.host.lock().await;
    Ok(host_guard.as_mut().map_or_else(
        || ViewportVisibilitySnapshot {
            visible_item_ids: Vec::new(),
            overscan_item_ids: Vec::new(),
            scene_revision: 0,
            viewport_css_width: 0.0,
            viewport_css_height: 0.0,
            dpi_scale: 1.0,
        },
        ViewportHost::visibility_snapshot,
    ))
}

#[tauri::command]
async fn viewport_displayed_preview(
    state: State<'_, ViewportState>,
) -> Result<ViewportDisplayedPreviewSnapshot, String> {
    let host_guard = state.host.lock().await;
    Ok(host_guard.as_ref().map_or_else(
        || ViewportDisplayedPreviewSnapshot {
            item_id: None,
            asset_id: None,
            label: None,
            source_width: None,
            source_height: None,
            resident_width: None,
            resident_height: None,
            resident_lod: None,
            storage: "none".to_owned(),
            upload_lod: None,
            upload_percent: None,
            pending_uploads: 0,
            deferred_uploads: 0,
            screen_css_width: None,
            screen_css_height: None,
            dpi_scale: 1.0,
            zoom_percent: None,
            preview_limited: false,
        },
        ViewportHost::displayed_preview_snapshot,
    ))
}

#[tauri::command]
async fn viewport_accessibility_snapshot(
    state: State<'_, ViewportState>,
) -> Result<ViewportAccessibilitySnapshot, String> {
    let mut host_guard = state.host.lock().await;
    Ok(host_guard.as_mut().map_or_else(
        || ViewportAccessibilitySnapshot {
            nodes: Vec::new(),
            scene_revision: 0,
            total_assets: 0,
        },
        ViewportHost::accessibility_snapshot,
    ))
}

#[tauri::command]
async fn viewport_page_window(
    state: State<'_, ViewportState>,
    page_size: usize,
    max_pages: usize,
) -> Result<ViewportPageWindow, String> {
    let host_guard = state.host.lock().await;
    Ok(host_guard.as_ref().map_or(
        ViewportPageWindow {
            offset: 0,
            limit: 0,
            total: 0,
            scene_revision: 0,
            virtualized: false,
        },
        |host| host.page_window(page_size.clamp(1, 2_000), max_pages.clamp(1, 8)),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ViewportIngestPreviewPayload {
    asset_id: uuid::Uuid,
    location_key: uuid::Uuid,
    geometry_revision: u64,
    lod: u16,
    image: ImageBufferDescriptor,
    lease: BufferLease,
    #[serde(default)]
    display_width: Option<u32>,
    #[serde(default)]
    display_height: Option<u32>,
}

#[tauri::command]
async fn viewport_ingest_preview(
    app: AppHandle,
    payload: ViewportIngestPreviewPayload,
) -> Result<PreviewIngestResult, String> {
    native_work::run(app, move |app| async move {
        ingest_dispatched_preview(&app, payload).await
    })
    .await
}

/// Search thumbnails use the same lease check and cache write as viewport previews.
/// They do not queue pixels, record dimensions, or present a Photo item.
async fn persist_thumbnail_preview(
    app: &AppHandle,
    asset_id: uuid::Uuid,
    location_key: uuid::Uuid,
    geometry_revision: u64,
    lod: u16,
    image: ImageBufferDescriptor,
    lease: BufferLease,
) -> Result<(), String> {
    let media_state = app.state::<MediaWorkerState>();
    let release_with_error = |message: String| {
        let _release_result = media_state.release_lease(lease.lease_id);
        Err(message)
    };
    if image.pixel_format != PixelFormat::Rgba8Unorm || image.color_space != ColorSpace::Srgb {
        return release_with_error("thumbnail preview only accepts sRGB RGBA8".to_owned());
    }
    let Some(expected_stride) = image.width.checked_mul(4) else {
        return release_with_error("thumbnail preview stride overflow".to_owned());
    };
    if image.stride_bytes != expected_stride {
        return release_with_error(format!(
            "unsupported thumbnail preview stride: expected {expected_stride}, got {}",
            image.stride_bytes
        ));
    }
    let Some(expected_byte_len) = u64::from(image.stride_bytes).checked_mul(u64::from(image.height)) else {
        return release_with_error("thumbnail preview byte length overflow".to_owned());
    };
    let verified = match media_state.read_verified_lease(&lease, asset_id, expected_byte_len) {
        Ok(verified) => verified,
        Err(error) => return release_with_error(error),
    };
    if verified.source.location_key != location_key {
        return release_with_error("media lease capability does not match the requested location".to_owned());
    }
    let bytes = verified.bytes;
    let actual_content_hash = format!("blake3:{}", blake3::hash(&bytes).to_hex());
    if actual_content_hash != image.content_hash {
        return release_with_error(
            "thumbnail preview descriptor hash does not match the lease payload".to_owned(),
        );
    }
    let (cache_path, _cache_warning) = if should_persist_preview_lod(lod) {
        let cache_app = app.clone();
        let cache_descriptor = image.clone();
        let cache_source_path = media_state.source_path(asset_id, location_key).ok();
        let cache_result = tokio::task::spawn_blocking(move || {
            persist_preview(
                &cache_app,
                asset_id,
                geometry_revision,
                lod,
                &verified.source,
                cache_source_path.as_deref(),
                &cache_descriptor,
                &bytes,
            )
        })
        .await;
        match cache_result {
            Ok(Ok(persisted)) => (persisted.map(|entry| entry.relative_path), None),
            Ok(Err(error)) => (None, Some(error)),
            Err(error) => (
                None,
                Some(format!("thumbnail preview cache task failed: {error}")),
            ),
        }
    } else {
        (None, None)
    };
    let release_result = media_state.release_lease(lease.lease_id);
    match release_result {
        Ok(()) => {
            if let Some(cache_path) = &cache_path {
                let _ = app.emit(
                    "viewport://preview-cached",
                    preview_cache::PreviewCacheNotification {
                        asset_id,
                        location_key,
                        geometry_revision,
                        cache_path,
                    },
                );
            }
            Ok(())
        }
        Err(error) => Err(format!(
            "thumbnail preview cached but lease release failed: {error}"
        )),
    }
}

async fn ingest_dispatched_preview(
    app: &AppHandle,
    payload: ViewportIngestPreviewPayload,
) -> Result<PreviewIngestResult, String> {
    let viewport_state = app.state::<ViewportState>();
    let media_state = app.state::<MediaWorkerState>();
    let ViewportIngestPreviewPayload {
        asset_id,
        location_key,
        geometry_revision,
        lod,
        image,
        lease,
        display_width,
        display_height,
    } = payload;
    let release_with_error = |message: String| {
        let _release_result = media_state.release_lease(lease.lease_id);
        Err(message)
    };
    if image.pixel_format != PixelFormat::Rgba8Unorm || image.color_space != ColorSpace::Srgb {
        return release_with_error("viewport only accepts sRGB RGBA8 previews".to_owned());
    }
    let Some(expected_stride) = image.width.checked_mul(4) else {
        return release_with_error("preview stride overflow".to_owned());
    };
    if image.stride_bytes != expected_stride {
        return release_with_error(format!(
            "unsupported preview stride: expected {expected_stride}, got {}",
            image.stride_bytes
        ));
    }
    let Some(expected_byte_len) = u64::from(image.stride_bytes).checked_mul(u64::from(image.height)) else {
        return release_with_error("preview byte length overflow".to_owned());
    };
    let verified = match media_state.read_verified_lease(&lease, asset_id, expected_byte_len) {
        Ok(verified) => verified,
        Err(error) => return release_with_error(error),
    };
    if verified.source.location_key != location_key {
        return release_with_error("media lease capability does not match the requested location".to_owned());
    }
    let bytes = verified.bytes;
    let actual_content_hash = format!("blake3:{}", blake3::hash(&bytes).to_hex());
    if actual_content_hash != image.content_hash {
        return release_with_error("preview descriptor hash does not match the lease payload".to_owned());
    }

    let render_result = {
        let mut host_guard = viewport_state.host.lock().await;
        host_guard.as_mut().map_or_else(
            || Err("viewport host must be initialized before preview ingestion".to_owned()),
            |host| {
                let result = host.queue_resource_preview(
                    asset_id,
                    location_key,
                    lod,
                    image.width,
                    image.height,
                    bytes.clone(),
                );
                if let (Some(width), Some(height)) = (display_width, display_height) {
                    host.note_resource_source_pixels(asset_id, location_key, width, height);
                }
                notify_pending_viewport_presentation(viewport_state.inner(), host);
                result
            },
        )
    };
    let viewport = match render_result {
        Ok(Some(viewport)) => viewport,
        Ok(None) => return release_with_error("preview target is no longer resident".to_owned()),
        Err(error) => return release_with_error(error),
    };

    let (cache_path, cache_warning) = if should_persist_preview_lod(lod) {
        let cache_app = app.clone();
        let cache_descriptor = image.clone();
        let cache_source_path = media_state.source_path(asset_id, location_key).ok();
        let cache_result = tokio::task::spawn_blocking(move || {
            persist_preview(
                &cache_app,
                asset_id,
                geometry_revision,
                lod,
                &verified.source,
                cache_source_path.as_deref(),
                &cache_descriptor,
                &bytes,
            )
        })
        .await;
        match cache_result {
            Ok(Ok(Some(persisted))) => (Some(persisted.relative_path), None),
            Ok(Ok(None)) => (
                None,
                Some("preview cache skipped: source volume is not local".to_owned()),
            ),
            Ok(Err(error)) => (None, Some(error)),
            Err(error) => (None, Some(format!("preview cache task failed: {error}"))),
        }
    } else {
        (None, None)
    };

    let release_result = media_state.release_lease(lease.lease_id);
    match release_result {
        Ok(()) => {
            let viewer = app.state::<ViewerSessionState>();
            if let (Some(width), Some(height)) = (display_width, display_height)
                && let Ok(Some(page)) = viewer.record_item_dimensions(location_key, width, height)
            {
                let _ = app.emit(viewer_commands::VIEWER_SNAPSHOT_EVENT, &page);
            }
            if let Ok(Some(page)) = viewer.present_item(location_key) {
                let _ = app.emit(viewer_commands::VIEWER_SNAPSHOT_EVENT, &page);
            }
            if let Some(cache_path) = &cache_path {
                let _ = app.emit(
                    "viewport://preview-cached",
                    preview_cache::PreviewCacheNotification {
                        asset_id,
                        location_key,
                        geometry_revision,
                        cache_path,
                    },
                );
            }
            Ok(PreviewIngestResult {
                viewport,
                cache_path,
                cache_warning,
            })
        }
        Err(error) => Err(format!("preview rendered but lease release failed: {error}")),
    }
}

#[tauri::command]
async fn viewport_load_cached_preview(
    app: AppHandle,
    asset_id: uuid::Uuid,
    location_key: uuid::Uuid,
    geometry_revision: u64,
    lod: u16,
    relative_path: Option<String>,
) -> Result<Option<ViewportSyncResult>, String> {
    native_work::run(app, move |app| async move {
        let state = app.state::<ViewportState>();
        let media_state = app.state::<MediaWorkerState>();
        let lookup_app = app.clone();
        let path = tokio::task::spawn_blocking(move || -> Result<Option<std::path::PathBuf>, String> {
            relative_path.map_or_else(
                || find_preview_path(&lookup_app, asset_id, location_key, geometry_revision, lod),
                |path| Ok(Some(std::path::PathBuf::from(path))),
            )
        })
        .await
        .map_err(|error| format!("cached preview lookup task failed: {error}"))??;
        let Some(path) = path else {
            return Ok(None);
        };
        let resolver = media_state.source_resolver()?;
        tokio::task::spawn_blocking(move || resolver.validate_location(asset_id, location_key))
            .await
            .map_err(|error| format!("media source validation task failed: {error}"))??;
        let cache_app = app.clone();
        let preview =
            tokio::task::spawn_blocking(move || load_preview(&cache_app, asset_id, location_key, &path))
                .await
                .map_err(|error| format!("cached preview task failed: {error}"))??;
        let mut host_guard = state.host.lock().await;
        match host_guard.as_mut() {
            Some(host) => {
                let result = host.queue_resource_preview(
                    asset_id,
                    location_key,
                    lod,
                    preview.width,
                    preview.height,
                    preview.pixels,
                );
                notify_pending_viewport_presentation(state.inner(), host);
                result
            }
            None => Err("viewport host must be initialized before loading cached previews".to_owned()),
        }
    })
    .await
}

#[tauri::command]
async fn viewport_reset_camera(state: State<'_, ViewportState>) -> Result<ViewportSyncResult, String> {
    let _activity = state.board_writes.admission.activity()?;
    let mut host_guard = state.host.lock().await;
    let host = host_guard
        .as_mut()
        .ok_or_else(|| "viewport host must be initialized before camera reset".to_owned())?;
    let result = host.reset_camera()?;
    notify_viewport_animation(state.inner(), host);
    drop(host_guard);
    Ok(result)
}

#[tauri::command]
async fn viewport_replay_input(
    state: State<'_, ViewportState>,
    batch: ViewportInputBatch,
) -> Result<ViewportReplayResult, String> {
    let _activity = state.board_writes.admission.activity()?;
    let mut host_guard = state.host.lock().await;
    host_guard.as_mut().map_or_else(
        || Err("viewport host must be initialized before replay".to_owned()),
        |host| Ok(host.replay_input(batch)),
    )
}

#[tauri::command]
async fn viewport_benchmark_snapshot(
    state: State<'_, ViewportState>,
) -> Result<ViewportBenchmarkSnapshot, String> {
    let host_guard = state.host.lock().await;
    host_guard.as_ref().map_or(
        Ok(ViewportBenchmarkSnapshot {
            frame_index: 0,
            instance_count: 0,
            frame_cpu_ms: 0.0,
            frame_sample_count: 0,
            frame_cpu_p50_ms: 0.0,
            frame_cpu_p95_ms: 0.0,
            frame_cpu_p99_ms: 0.0,
            frame_cpu_max_ms: 0.0,
            upload_bytes: 0,
        }),
        |host| Ok(host.benchmark_snapshot()),
    )
}

#[cfg(feature = "e2e")]
#[tauri::command]
async fn viewport_e2e_reset_benchmark(state: State<'_, ViewportState>) -> Result<(), String> {
    let mut host_guard = state.host.lock().await;
    host_guard.as_mut().map_or_else(
        || Err("viewport host must be initialized before resetting benchmark stats".to_owned()),
        |host| {
            host.reset_benchmark_stats();
            Ok(())
        },
    )
}

fn install_library_drop_target(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let handle = app.clone();
    window.on_window_event(move |event| {
        let WindowEvent::DragDrop(drag) = event else {
            return;
        };
        match drag {
            DragDropEvent::Enter { .. } | DragDropEvent::Over { .. } => {
                let _ = handle.emit(LIBRARY_DROP_HOVER_EVENT, true);
            }
            DragDropEvent::Leave => {
                let _ = handle.emit(LIBRARY_DROP_HOVER_EVENT, false);
            }
            DragDropEvent::Drop { paths, .. } => {
                let _ = handle.emit(LIBRARY_DROP_HOVER_EVENT, false);
                emit_library_drop_result(&handle, paths);
            }
            _ => {}
        }
    });
}

fn install_viewport_presentation_events(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let notify = Arc::clone(&app.state::<ViewportState>().presentation_notify);
    window.on_window_event(move |event| {
        if matches!(
            event,
            WindowEvent::Focused(true) | WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }
        ) {
            notify.notify_one();
        }
    });
}

fn emit_library_drop_result(app: &AppHandle, paths: &[PathBuf]) {
    dispatch_open_paths(app, paths, false);
}

fn queue_source_notice(app: &AppHandle, notice: Option<source_intake::SourceIntakeNotice>) {
    if let Ok(Some(previous)) = app.state::<source_intake::SourceIntakeState>().replace(notice) {
        let _ = app.state::<LibraryScanState>().discard_folder_grant(previous);
    }
    let _ = app.emit(source_intake::SOURCE_INTAKE_AVAILABLE_EVENT, ());
}

fn dispatch_open_paths(app: &AppHandle, paths: &[PathBuf], startup: bool) {
    use source_intake::{SourceFolderIntake, SourceIntakeNotice};
    let Ok(_activity) = native_work::admission(app).activity() else {
        return;
    };
    let reject = |code: &str| {
        queue_source_notice(
            app,
            Some(SourceIntakeNotice::Rejected {
                code: code.to_owned(),
            }),
        );
    };
    match classify_drop(paths) {
        DropIntent::Images => {
            queue_source_notice(app, None);
            if let Some(path) = last_dropped_image(paths) {
                let result = if startup {
                    let state = app.state::<ViewerSessionState>();
                    state.enqueue_open_path(path).and_then(|()| {
                        let (path, revision) = state.take_pending_path()?.ok_or("missing startup image")?;
                        open_image_path_at_revision(app, &path, revision)
                    })
                } else {
                    open_image_path(app, &path)
                };
                if result.is_err() {
                    reject("imageOpenFailed");
                }
            }
        }
        DropIntent::Mixed => {
            queue_source_notice(app, None);
            if let Some(path) = last_dropped_image(paths) {
                let _ = open_image_path(app, &path);
            }
            reject("mixedDropPartial");
        }
        DropIntent::Rejected => {
            reject("folderRequired");
        }
        DropIntent::Folder => {
            let state = app.state::<LibraryScanState>();
            match state.grant_folder_batch(paths) {
                Ok(batch_grant_id) => {
                    if let Ok(viewer_open_revision) = app.state::<ViewerSessionState>().begin_open() {
                        queue_source_notice(
                            app,
                            Some(SourceIntakeNotice::Folders {
                                intake: SourceFolderIntake {
                                    batch_grant_id,
                                    viewer_open_revision,
                                },
                            }),
                        );
                    } else {
                        let _ = state.discard_folder_grant(batch_grant_id);
                        reject("folderBatchRejected");
                    }
                }
                Err(_) => reject("folderBatchRejected"),
            }
        }
    }
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects State by value for this command"
)]
fn library_consume_source_intake(
    state: State<'_, source_intake::SourceIntakeState>,
) -> Result<Option<source_intake::SourceIntakeNotice>, String> {
    state.take()
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects State by value for this command"
)]
fn library_capture_source_intent(state: State<'_, ViewerSessionState>) -> Result<u64, String> {
    state.begin_open()
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "feature-gated native E2E command deserializes owned fixture paths"
)]
fn library_e2e_drop_paths(app: AppHandle, paths: Vec<PathBuf>) {
    emit_library_drop_result(&app, &paths);
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects AppHandle by value for the feature-gated native E2E command"
)]
fn library_e2e_set_drop_hover(app: AppHandle, hovering: bool) {
    let _ = app.emit(LIBRARY_DROP_HOVER_EVENT, hovering);
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects managed State by value for the feature-gated native E2E command"
)]
fn library_e2e_inject_watch_overflow(
    state: State<'_, LibraryWatchState>,
    root_id: uuid::Uuid,
) -> Result<(), String> {
    state.e2e_inject_overflow(root_id)
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects managed State by value for the feature-gated native E2E command"
)]
fn library_e2e_watch_snapshot(
    state: State<'_, LibraryWatchState>,
) -> Result<Option<LibraryWatchRescanPayload>, String> {
    state.e2e_last_rescan()
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects managed State by value for E2E"
)]
fn library_e2e_source_watch_snapshot(
    state: State<'_, LibraryWatchState>,
    root_id: uuid::Uuid,
) -> Result<Option<LibraryWatchRescanPayload>, String> {
    state.e2e_last_rescan_for_source(root_id)
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects managed State by value for E2E"
)]
fn library_e2e_watched_sources(
    state: State<'_, LibraryWatchState>,
) -> Result<Vec<(uuid::Uuid, uuid::Uuid)>, String> {
    state.e2e_watched_sources()
}

#[cfg(feature = "e2e")]
#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects managed State by value for E2E"
)]
fn library_e2e_stop_source_watch(
    state: State<'_, LibraryWatchState>,
    root_id: uuid::Uuid,
) -> Result<bool, String> {
    state.stop_root(root_id)
}

fn desktop_context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}

/// Starts the desktop application and installs its native commands and plugins.
///
#[cfg(feature = "e2e")]
fn install_e2e_commands(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    builder.invoke_handler(desktop_invoke_handler![
        app_e2e_request_exit,
        app_e2e_process_id,
        board_write_e2e::viewport_e2e_arm_board_write_pause,
        board_write_e2e::viewport_e2e_board_write_pause_state,
        board_write_e2e::viewport_e2e_release_board_write_pause,
        viewport_e2e_arm_surface_fault,
        viewport_board_gesture::viewport_e2e_arm_board_commit_failure,
        viewport_board_gesture::viewport_e2e_board_resize_points,
        viewport_scene_e2e::viewport_e2e_arm_scene_pause,
        viewport_scene_e2e::viewport_e2e_scene_pause_reached,
        viewport_scene_e2e::viewport_e2e_release_scene_pause,
        viewport_scene_e2e::viewport_e2e_scene_pause_completed,
        viewport_e2e_destroy_device,
        viewport_e2e_mark_device_lost,
        viewport_e2e_emit_resume,
        viewport_e2e_occlusion_visible,
        photo_e2e_clipboard,
        photo_e2e_export_copy,
        viewport_e2e_present,
        viewport_session_action::e2e::viewport_e2e_reject_session_after_remove,
        viewport_e2e_reset_benchmark,
        viewport_e2e_surface_snapshot,
        viewport_e2e_gallery_trace,
        viewport_e2e_sync_and_surface_snapshot,
        viewport_e2e_window_state,
        library_e2e_arm_canvas_persist_fail,
        library_e2e_arm_scan_pause,
        library_e2e_drop_paths,
        library_e2e_grant_folder,
        library_e2e_grant_folders,
        library_e2e_grant_suspended_folders,
        library_e2e_folder_preparation_snapshot,
        library_e2e_arm_source_availability,
        library_e2e_release_source_availability,
        library_e2e_source_availability_snapshot,
        library_e2e_inject_watch_overflow,
        library_e2e_release_scan_pause,
        library_e2e_set_drop_hover,
        library_e2e_watch_snapshot,
        library_e2e_source_watch_snapshot,
        file_manager::photo_e2e_restore_owned_trash_fixture,
        file_manager::photo_e2e_trash_undo_available,
        file_manager::photo_e2e_arm_trash_interrupt,
        file_manager::photo_e2e_trash_interrupt_reached,
        file_manager::photo_e2e_trash_recovery_probe,
        library_e2e_watched_sources,
        library_e2e_stop_source_watch,
        preview_cache_e2e_snapshot,
        media_worker_e2e_job_outcome,
        media_worker_e2e_reject_stale_preview,
        viewer_e2e_open_path,
        viewer_e2e_republish,
        rename_e2e_arm_interrupt_after_prepare,
        rename_e2e_run_startup_recovery,
    ])
}

/// # Errors
///
/// Returns [`tauri::Error`] when application setup or the native event loop cannot start.
pub fn run() -> Result<(), tauri::Error> {
    #[cfg(target_os = "linux")]
    linux_window::prepare_display_env();
    let builder = tauri::Builder::default().plugin(tauri_plugin_dialog::init());
    #[cfg(feature = "e2e")]
    let builder = builder
        .plugin(tauri_plugin_wdio::init())
        .plugin(tauri_plugin_wdio_webdriver::init());
    let builder = filmstrip_thumbnail::install(builder).setup(|app| {
            let app_data_directory = app_data_directory(app.handle()).map_err(std::io::Error::other)?;
            let catalog = catalog_migration::prepare_catalog_database(&app_data_directory)
                .map_err(std::io::Error::other)?;
            catalog.retain_until_process_exit().map_err(std::io::Error::other)?;
            let database_path = catalog.database_path().to_owned();
            app.manage(catalog);
            let recovery = recover_startup_renames(&database_path)
                .map_err(|error| std::io::Error::other(error.to_string()))?;
            #[cfg(target_os = "macos")]
            {
                let pending = trash_journal_host::recover_startup(&database_path)
                    .map_err(std::io::Error::other)?;
                if pending != 0 {
                    eprintln!("trash recovery: {pending} operations still require recovery");
                }
            }
            if recovery != atlas_rename_runtime::RenameStartupRecoveryReport::default() {
                eprintln!(
                    "rename startup recovery: recovered={}, cancelled={}, rolled_back={}, attention_required={}",
                    recovery.recovered,
                    recovery.cancelled,
                    recovery.rolled_back,
                    recovery.attention_required
                );
            }
            app.manage(recovery);
            app.manage(PreviewCacheBudgetState::load(app.handle()));
            schedule_preview_cache_maintenance(app.handle().clone());
            app.manage(MediaWorkerState::start(app.handle()));
            app.manage(FileTypeHostState::start(app.handle()));
            let startup_paths = std::env::args_os().skip(1).map(PathBuf::from)
                .filter(|path| path.is_file() || path.is_dir()).collect::<Vec<_>>();
            if !startup_paths.is_empty() { dispatch_open_paths(app.handle(), &startup_paths, true); }
            ensure_media_dispatch_loop(app.handle());
            install_library_drop_target(app.handle());
            install_viewport_presentation_events(app.handle());
            let native_menu = native_menu::NativeMenuRegistry::default();
            native_menu::install(app.handle(), &native_menu).map_err(std::io::Error::other)?;
            native_menu::listen(app.handle());
            app.manage(native_menu);
            #[cfg(target_os = "linux")]
            linux_window::install(app.handle());
            #[cfg(windows)]
            app.manage(
                windows_power_resume::WindowsPowerResumeRegistration::register(app.handle().clone())
                    .map_err(std::io::Error::other)?,
            );
            Ok(())
        })
        .manage(ViewportState::default())
        .manage(ViewerSessionState::default())
        .manage(LibraryScanState::default())
        .manage(source_intake::SourceIntakeState::default())
        .manage(LibraryWatchState::default())
        .manage(native_work::NativeWorkState::default())
        .manage(native_close_state::NativeCloseState::default())
        .manage(RenameCommandState::default())
        .manage(SourceQueryRenameCommandState::default());
    #[cfg(feature = "e2e")]
    let builder = install_e2e_commands(builder);
    #[cfg(not(feature = "e2e"))]
    let builder = builder.invoke_handler(desktop_invoke_handler![]);

    builder.build(desktop_context())?.run(|app, event| {
        native_close::handle_event(app, &event);
        #[cfg(any(target_os = "macos", target_os = "ios", target_os = "android"))]
        if let tauri::RunEvent::Opened { urls } = &event {
            let paths = urls
                .iter()
                .filter_map(|url| url.to_file_path().ok())
                .collect::<Vec<_>>();
            if !paths.is_empty() {
                emit_library_drop_result(app, &paths);
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
        let _ = (app, event);
    });
    Ok(())
}

#[cfg(test)]
#[path = "production-capability-tests.rs"]
mod production_capability_tests;

#[cfg(test)]
mod viewport_initialization_tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::time::Duration;

    use tokio::sync::Notify;

    use super::PersistentInitialization;

    #[tokio::test]
    async fn timed_out_initialization_keeps_shutdown_waiting_for_its_native_producer() -> Result<(), String> {
        use std::{future::Future, task::Poll};
        let initialization = PersistentInitialization::default();
        let admission = Arc::new(crate::native_admission::NativeAdmission::default());
        let (release, wait) = tokio::sync::oneshot::channel();
        let result = initialization
            .wait_owned(Duration::ZERO, admission.activity()?, move || async move {
                wait.await.map_err(|_| "missing initialization release")?;
                Ok(7_u8)
            })
            .await;
        assert!(result.is_err());
        let departure = admission.shutdown()?;
        let mut drain = std::pin::pin!(departure.drain(Duration::from_secs(1)));
        let pending = std::future::poll_fn(|cx| Poll::Ready(drain.as_mut().poll(cx).is_pending())).await;
        release
            .send(())
            .map_err(|()| "initialization producer disappeared")?;
        drop(drain.await?);
        assert!(
            pending,
            "timeout must not let shutdown overtake a native constructor"
        );
        assert_eq!(
            initialization
                .wait(Duration::from_secs(1), || async {
                    Err("unexpected second constructor".into())
                })
                .await?,
            7
        );
        Ok(())
    }

    #[tokio::test]
    async fn timeout_keeps_the_same_initialization_work_alive() -> Result<(), String> {
        let initialization = PersistentInitialization::default();
        let starts = Arc::new(AtomicUsize::new(0));
        let release = Arc::new(Notify::new());

        let first_starts = Arc::clone(&starts);
        let first_release = Arc::clone(&release);
        let first = initialization
            .wait(Duration::ZERO, || {
                first_starts.fetch_add(1, Ordering::SeqCst);
                async move {
                    first_release.notified().await;
                    Ok(7_u8)
                }
            })
            .await;
        assert!(first.is_err());

        release.notify_one();
        let second_starts = Arc::clone(&starts);
        let second_release = Arc::clone(&release);
        let value = initialization
            .wait(Duration::from_secs(1), || {
                second_starts.fetch_add(1, Ordering::SeqCst);
                async move {
                    second_release.notified().await;
                    Ok(7_u8)
                }
            })
            .await?;

        assert_eq!(value, 7);
        assert_eq!(starts.load(Ordering::SeqCst), 1);
        Ok(())
    }
}

#[cfg(test)]
mod viewport_scene_request_tests {
    use super::{Ordering, ViewportState, coalesces_board_scene, viewport_board_runtime::BoardContext};
    #[test]
    fn malformed_scene_target_is_rejected_before_accepting_a_departure() -> Result<(), serde_json::Error> {
        let payload: super::ViewportScenePayload = serde_json::from_value(serde_json::json!({
            "boardContext": {"boardId": "not-a-document", "revision": 1},
            "totalAssets": 0, "windowOffset": 0, "windowLimit": 0, "assets": []
        }))?;
        assert!(super::validated_scene_target(&payload).is_err());
        Ok(())
    }
    #[tokio::test]
    async fn accepted_write_keeps_its_scope_until_scene_departure_drains()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::board_write_registry::{BoardWriteRequest, WriteOrigin};
        use std::{future::Future, task::Poll};
        let state = ViewportState::default();
        let board = uuid::Uuid::new_v4();
        let first = publish(&state, Some((board, 0))).await?;
        let write = state.board_writes.admit(
            BoardWriteRequest {
                board_id: board,
                expected_revision: 0,
                operation_id: uuid::Uuid::new_v4(),
                command: catalog_store::BoardCommand::Rename {
                    name: "Accepted edit".into(),
                },
            },
            WriteOrigin::Gesture,
        )?;
        let intent = state.board_writes.admission.depart()?;
        let mut departure = std::pin::pin!(intent.drain(std::time::Duration::from_secs(1)));
        let pending = std::future::poll_fn(|cx| Poll::Ready(departure.as_mut().poll(cx).is_pending())).await;
        assert!(
            pending,
            "departure invalidated an accepted producer before its acknowledgement"
        );
        assert_eq!(state.scene_request_generation.load(Ordering::Acquire), first);
        write.finish()?;
        let phase = departure.await?;
        assert!(state.publish_scene_request(None, &phase, &intent).await? > first);
        Ok(())
    }
    async fn publish(state: &ViewportState, board: Option<(uuid::Uuid, u64)>) -> Result<u64, String> {
        let intent = state.board_writes.admission.depart()?;
        let phase = intent.drain(std::time::Duration::from_secs(1)).await?;
        state.publish_scene_request(board, &phase, &intent).await
    }
    #[tokio::test]
    async fn a_superseded_departure_cannot_publish_a_new_scene_scope() -> Result<(), String> {
        let state = ViewportState::default();
        let old = state.board_writes.admission.depart()?;
        let phase = old.drain(std::time::Duration::from_secs(1)).await?;
        let latest = state.board_writes.admission.depart()?;
        assert!(state.publish_scene_request(None, &phase, &old).await.is_err());
        assert_eq!(state.scene_request_generation.load(Ordering::Acquire), 0);
        drop(phase);
        let phase = latest.drain(std::time::Duration::from_secs(1)).await?;
        assert_eq!(state.publish_scene_request(None, &phase, &latest).await?, 1);
        Ok(())
    }
    #[test]
    fn committed_revision_acknowledgement_keeps_only_the_current_resident_scope() {
        let id = uuid::Uuid::new_v4();
        let previous = Some((id, 7));
        let next = Some((id, 8));
        let resident = BoardContext {
            id,
            revision: 8,
            scope_generation: 3,
        };
        assert!(coalesces_board_scene(previous, next, Some(resident), 3));
        assert!(!coalesces_board_scene(previous, next, Some(resident), 4));
        assert!(!coalesces_board_scene(None, next, Some(resident), 3));
        assert!(!coalesces_board_scene(previous, None, Some(resident), 3));
        assert!(!coalesces_board_scene(previous, Some((id, 9)), Some(resident), 3));
        assert!(!coalesces_board_scene(
            previous,
            Some((uuid::Uuid::new_v4(), 8)),
            Some(resident),
            3
        ));
        assert!(!coalesces_board_scene(next, previous, Some(resident), 3));
    }
    #[tokio::test]
    async fn same_board_coalesces_but_an_intervening_departure_requires_a_new_intent() -> Result<(), String> {
        let state = ViewportState::default();
        let board = (uuid::Uuid::new_v4(), 7);
        let first = publish(&state, Some(board)).await?;
        assert_eq!(first, publish(&state, Some(board)).await?);
        let outgoing = publish(&state, None).await?;
        let newer = publish(&state, Some(board)).await?;
        assert!(newer > outgoing && outgoing > first);
        assert_eq!(state.scene_request_generation.load(Ordering::Acquire), newer);
        assert_eq!(newer, publish(&state, Some(board)).await?);
        assert!(publish(&state, Some((board.0, board.1 + 1))).await? > newer);
        Ok(())
    }
}
