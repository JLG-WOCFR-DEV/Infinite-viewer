mod app_paths;
mod catalog_migration;
mod exif_info;
mod file_manager;
mod file_type_host;
mod library_commands;
mod library_watcher;
#[cfg(target_os = "linux")]
mod linux_viewport_overlay;
#[cfg(target_os = "linux")]
mod linux_window;
#[cfg(all(feature = "e2e", target_os = "macos"))]
mod macos_e2e;
mod media_worker_host;
mod preview_cache;
mod rename_commands;
mod rename_recovery;
mod viewer_commands;
mod viewport_catalog;
mod viewport_host;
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
    ViewportDisplayedPreviewSnapshot, ViewportFocusFitPolicyPayload, ViewportFocusInspectPayload,
    ViewportGridDensityPayload, ViewportGridLayoutItem, ViewportGridNavigatePayload,
    ViewportGridNavigateResult, ViewportGridSnapshot, ViewportInputBatch, ViewportInputResult,
    ViewportKeepViewPayload, ViewportPageWindow, ViewportPickPayload, ViewportPickResult,
    ViewportReplayResult, ViewportRevealPayload, ViewportScenePayload, ViewportSyncPayload,
    ViewportSyncResult, ViewportVisibilitySnapshot,
};
use atlas_media_protocol::{BufferLease, ColorSpace, ImageBufferDescriptor, PixelFormat};
use file_manager::{
    photo_copy_path, photo_inspect_info, photo_move_to_trash, photo_open_default, photo_open_with,
    photo_reveal_in_file_manager, photo_toggle_fullscreen, photo_undo_trash,
};
use file_type_host::FileTypeHostState;
use library_commands::{
    LIBRARY_DROP_HOVER_EVENT, LIBRARY_FOLDER_GRANTED_EVENT, LIBRARY_FOLDER_REJECTED_EVENT, LibraryScanState,
    grant_dropped_folder, library_add_to_collection, library_browse_collection_page,
    library_browse_filtered_page, library_browse_locations, library_browse_page, library_cancel_scan,
    library_choose_folder, library_create_collection, library_delete_collection, library_list_browse_folders,
    library_list_collections, library_list_recent_libraries, library_open_last_library, library_open_library,
    library_open_sample_library, library_read_asset_note, library_remove_from_collection,
    library_rotate_asset, library_rotate_assets, library_scan_folder, library_search_assets,
    library_set_asset_note, library_set_canvas_position, library_set_canvas_positions, library_set_crop,
    library_set_geometry, library_update_classification, library_update_classifications,
    library_wait_scan_idle,
};
#[cfg(feature = "e2e")]
use library_commands::{
    library_e2e_arm_canvas_persist_fail, library_e2e_arm_scan_pause, library_e2e_grant_folder,
    library_e2e_release_scan_pause,
};
#[cfg(feature = "e2e")]
use library_watcher::LibraryWatchRescanPayload;
use library_watcher::LibraryWatchState;
#[cfg(target_os = "linux")]
use linux_viewport_overlay::LinuxViewportInputSender as OverlayInputSender;
use media_worker_host::{
    MediaWorkerState, media_worker_cancel, media_worker_poll_events, media_worker_release_lease,
    media_worker_restart, media_worker_status, media_worker_submit_preview,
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
use serde::Deserialize;
use tauri::{AppHandle, DragDropEvent, Emitter, Manager, State, WebviewWindow, WindowEvent};
#[cfg(any(windows, target_os = "linux"))]
use tokio::sync::mpsc::{Receiver, channel};
#[cfg(all(feature = "e2e", target_os = "macos"))]
use tokio::sync::oneshot;
use tokio::sync::{Mutex, Notify};
use tokio::time::{Instant as TokioInstant, MissedTickBehavior};
#[cfg(feature = "e2e")]
use viewer_commands::viewer_e2e_open_path;
use viewer_commands::{
    DropIntent, ViewerSessionState, classify_drop, enqueue_startup_paths, handle_run_event,
    last_dropped_image, open_image_path, viewer_choose_image, viewer_consume_pending, viewer_navigate,
    viewer_set_wrap, viewer_snapshot,
};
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
            viewport_sync,
            viewport_reset_camera,
            viewport_replay_input,
            viewport_apply_input,
            viewport_benchmark_snapshot,
            viewport_set_scene,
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
            viewport_set_keep_view,
            viewport_set_focus_fit_policy,
            preview_cache_set_budget,
            library_scan_folder,
            library_choose_folder,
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
            photo_copy_path,
            photo_move_to_trash,
            photo_undo_trash,
            photo_inspect_info,
            photo_open_default,
            photo_open_with,
            viewer_choose_image,
            viewer_snapshot,
            viewer_navigate,
            viewer_set_wrap,
            viewer_consume_pending,
            rename_preview,
            rename_undo_preview,
            rename_execute,
            rename_operations_list,
            rename_operation_status,
            rename_operation_report,
            rename_resume_prepare,
            rename_resume_execute,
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
async fn viewport_e2e_surface_snapshot(
    state: State<'_, ViewportState>,
) -> Result<ViewportE2eSurfaceSnapshot, String> {
    let host_guard = state.host.lock().await;
    host_guard.as_ref().map_or_else(
        || Err("viewport host must be initialized before reading its E2E surface snapshot".to_owned()),
        ViewportHost::e2e_surface_snapshot,
    )
}

#[cfg(feature = "e2e")]
#[tauri::command]
async fn viewport_e2e_sync_and_surface_snapshot(
    state: State<'_, ViewportState>,
    payload: ViewportSyncPayload,
) -> Result<ViewportE2eSurfaceSnapshot, String> {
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

struct ViewportState {
    scene_request_generation: AtomicU64,
    host: Arc<Mutex<Option<ViewportHost>>>,
    initialization: PersistentInitialization<ViewportHost>,
    animation_loop_started: AtomicBool,
    animation_notify: Arc<Notify>,
    presentation_loop_started: AtomicBool,
    presentation_notify: Arc<Notify>,
    #[cfg(any(windows, target_os = "linux"))]
    overlay_input_sender: OverlayInputSender,
    #[cfg(any(windows, target_os = "linux"))]
    overlay_input_receiver: Mutex<Option<Receiver<ViewportInputEvent>>>,
    #[cfg(any(windows, target_os = "linux"))]
    overlay_input_loop_started: AtomicBool,
}

const VIEWPORT_INITIALIZATION_TIMEOUT: Duration = Duration::from_secs(5);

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
            scene_request_generation: AtomicU64::new(0),
            host: Arc::new(Mutex::new(None)),
            initialization: PersistentInitialization::default(),
            animation_loop_started: AtomicBool::new(false),
            animation_notify: Arc::new(Notify::new()),
            presentation_loop_started: AtomicBool::new(false),
            presentation_notify: Arc::new(Notify::new()),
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
                let elapsed = now
                    .saturating_duration_since(last_tick)
                    .min(Duration::from_millis(50));
                last_tick = now;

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
            let viewport_ready = {
                let Some(state) = app.try_state::<ViewportState>() else {
                    continue;
                };
                state.host.lock().await.is_some()
            };
            if !viewport_ready {
                continue;
            }
            let events = std::mem::take(&mut pending);
            for event in events {
                let Some((
                    asset_id,
                    location_key,
                    lod,
                    geometry_revision,
                    image,
                    lease,
                    display_width,
                    display_height,
                )) = media.dispatched_preview_from_event(&event)
                else {
                    continue;
                };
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
            .wait(VIEWPORT_INITIALIZATION_TIMEOUT, move || async move {
                ViewportHost::new(
                    initial_window,
                    &initial_payload,
                    0,
                    #[cfg(any(windows, target_os = "linux"))]
                    overlay_input_sender,
                )
                .await
            })
            .await
            .map_err(|error| {
                eprintln!("viewport initialization failed: {error}");
                error
            })?;
        *host_guard = Some(host);
    }
    ensure_viewport_animation_loop(state.inner());
    ensure_viewport_presentation_loop(state.inner());
    #[cfg(any(windows, target_os = "linux"))]
    ensure_overlay_viewport_input_loop(state.inner()).await?;

    let host = host_guard
        .as_mut()
        .ok_or_else(|| "viewport host was not initialized".to_owned())?;
    let result = host.sync(&payload);
    notify_pending_viewport_presentation(state.inner(), host);
    notify_viewport_animation(state.inner(), host);
    drop(host_guard);
    result
}

#[tauri::command]
async fn viewport_apply_input(
    state: State<'_, ViewportState>,
    batch: ViewportInputBatch,
) -> Result<ViewportInputResult, String> {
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
    let generation = state
        .scene_request_generation
        .fetch_add(1, Ordering::AcqRel)
        .wrapping_add(1);
    let load_context = {
        let mut host_guard = state.host.lock().await;
        let host = host_guard
            .as_mut()
            .ok_or_else(|| "viewport host is not initialized".to_owned())?;
        let context = match &payload.catalog_context {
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
        Some(viewport_catalog::load(&app, context).await?)
    } else {
        None
    };
    let mut host_guard = state.host.lock().await;
    if state.scene_request_generation.load(Ordering::Acquire) != generation {
        return Err("viewport scene was superseded by a newer request".to_owned());
    }
    let host = host_guard
        .as_mut()
        .ok_or_else(|| "viewport host must be initialized before setting the scene".to_owned())?;
    if let Some((context, catalog)) = layout_catalog {
        host.set_layout_catalog(context, catalog);
    }
    let result = host.set_scene(payload);
    notify_pending_viewport_presentation(state.inner(), host);
    notify_viewport_animation(state.inner(), host);
    drop(host_guard);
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
    let mut host_guard = state.host.lock().await;
    host_guard.as_mut().map_or_else(
        || Err("viewport host must be initialized before setting grid density".to_owned()),
        |host| host.set_grid_density(payload.target_height),
    )
}

#[tauri::command]
async fn viewport_navigate_grid(
    state: State<'_, ViewportState>,
    payload: ViewportGridNavigatePayload,
) -> Result<Option<ViewportGridNavigateResult>, String> {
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
async fn viewport_set_keep_view(
    state: State<'_, ViewportState>,
    payload: ViewportKeepViewPayload,
) -> Result<ViewportSyncResult, String> {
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
async fn viewport_set_focus_fit_policy(
    state: State<'_, ViewportState>,
    payload: ViewportFocusFitPolicyPayload,
) -> Result<ViewportSyncResult, String> {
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
    ingest_dispatched_preview(&app, payload).await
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
        match host_guard.as_mut() {
            Some(host) => {
                let result = host.queue_preview(
                    location_key.as_u128(),
                    lod,
                    image.width,
                    image.height,
                    bytes.clone(),
                );
                if let (Some(width), Some(height)) = (display_width, display_height) {
                    host.note_source_pixels(location_key.as_u128(), width, height);
                }
                notify_pending_viewport_presentation(viewport_state.inner(), host);
                result
            }
            None => Err("viewport host must be initialized before preview ingestion".to_owned()),
        }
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
    state: State<'_, ViewportState>,
    media_state: State<'_, MediaWorkerState>,
    asset_id: uuid::Uuid,
    location_key: uuid::Uuid,
    geometry_revision: u64,
    lod: u16,
    relative_path: Option<String>,
) -> Result<Option<ViewportSyncResult>, String> {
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
    let preview = tokio::task::spawn_blocking(move || load_preview(&app, asset_id, location_key, &path))
        .await
        .map_err(|error| format!("cached preview task failed: {error}"))??;
    let mut host_guard = state.host.lock().await;
    match host_guard.as_mut() {
        Some(host) => {
            let result = host.queue_preview(
                location_key.as_u128(),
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
}

#[tauri::command]
async fn viewport_reset_camera(state: State<'_, ViewportState>) -> Result<ViewportSyncResult, String> {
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
    match classify_drop(paths) {
        DropIntent::Images => {
            if let Some(path) = last_dropped_image(paths)
                && let Err(error) = open_image_path(app, &path)
            {
                let _ = app.emit(LIBRARY_FOLDER_REJECTED_EVENT, error);
            }
        }
        DropIntent::Mixed => {
            if let Some(path) = last_dropped_image(paths) {
                let _ = open_image_path(app, &path);
            }
            let _ = app.emit(LIBRARY_FOLDER_REJECTED_EVENT, "mixedDropPartial");
        }
        DropIntent::Rejected => {
            let _ = app.emit(LIBRARY_FOLDER_REJECTED_EVENT, "folderRequired");
        }
        DropIntent::Folder => {
            let state = app.state::<LibraryScanState>();
            match grant_dropped_folder(&state, paths) {
                Ok(grant_id) => {
                    let _ = app.emit(LIBRARY_FOLDER_GRANTED_EVENT, grant_id);
                }
                Err(code) => {
                    let _ = app.emit(LIBRARY_FOLDER_REJECTED_EVENT, code);
                }
            }
        }
    }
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

/// Starts the desktop application and installs its native commands and plugins.
///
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
    let builder = builder
        .setup(|app| {
            let app_data_directory = app_data_directory(app.handle()).map_err(std::io::Error::other)?;
            let database_path = catalog_migration::prepare_catalog_database(&app_data_directory)
                .map_err(std::io::Error::other)?;
            let recovery = recover_startup_renames(&database_path)
                .map_err(|error| std::io::Error::other(error.to_string()))?;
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
            let viewer_state = app.state::<ViewerSessionState>();
            enqueue_startup_paths(&viewer_state).map_err(std::io::Error::other)?;
            if let Some(path) = viewer_state.take_pending_path().map_err(std::io::Error::other)? {
                let _ = open_image_path(app.handle(), &path);
            }
            ensure_media_dispatch_loop(app.handle());
            install_library_drop_target(app.handle());
            install_viewport_presentation_events(app.handle());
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
        .manage(LibraryWatchState::default())
        .manage(RenameCommandState::default());
    #[cfg(feature = "e2e")]
    let builder = builder.invoke_handler(desktop_invoke_handler![
        app_e2e_request_exit,
        app_e2e_process_id,
        viewport_e2e_arm_surface_fault,
        viewport_e2e_destroy_device,
        viewport_e2e_mark_device_lost,
        viewport_e2e_emit_resume,
        viewport_e2e_occlusion_visible,
        viewport_e2e_present,
        viewport_e2e_reset_benchmark,
        viewport_e2e_surface_snapshot,
        viewport_e2e_sync_and_surface_snapshot,
        viewport_e2e_window_state,
        library_e2e_arm_canvas_persist_fail,
        library_e2e_arm_scan_pause,
        library_e2e_drop_paths,
        library_e2e_grant_folder,
        library_e2e_inject_watch_overflow,
        library_e2e_release_scan_pause,
        library_e2e_set_drop_hover,
        library_e2e_watch_snapshot,
        preview_cache_e2e_snapshot,
        media_worker_e2e_job_outcome,
        media_worker_e2e_reject_stale_preview,
        viewer_e2e_open_path,
        rename_e2e_arm_interrupt_after_prepare,
        rename_e2e_run_startup_recovery,
    ]);
    #[cfg(not(feature = "e2e"))]
    let builder = builder.invoke_handler(desktop_invoke_handler![]);

    builder.build(tauri::generate_context!())?.run(|app, event| {
        handle_run_event(app, &event);
    });
    Ok(())
}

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
