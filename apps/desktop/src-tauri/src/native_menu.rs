use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, State};

pub const NATIVE_MENU_EVENT: &str = "native-menu://action";

const CUSTOM_ACTION_IDS: &[&str] = &[
    "openImage",
    "openFolder",
    "find",
    "preferences",
    "diagnostics",
    "reveal",
    "copyPath",
    "trash",
    "undoTrash",
    "fit",
    "fill",
    "actual",
    "inspector",
    "help",
    "enterFocus",
    "previousImage",
    "nextImage",
    "toggleFavorite",
    "rotateClockwise",
    "rotateCounterclockwise",
    "zoomIn",
    "zoomOut",
    "slideshow",
];

#[derive(Default)]
pub struct NativeMenuRegistry {
    items: Mutex<HashMap<String, MenuItem<tauri::Wry>>>,
}

#[derive(Deserialize)]
pub struct NativeMenuItemUpdate {
    id: String,
    enabled: bool,
    accelerator: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeMenuSnapshotItem {
    id: String,
    enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeMenuSnapshot {
    items: Vec<NativeMenuSnapshotItem>,
}

#[derive(Clone, Serialize)]
struct NativeMenuActionPayload {
    action: String,
}

fn is_custom_action(id: &str) -> bool {
    CUSTOM_ACTION_IDS.contains(&id)
}

fn lock_items(
    registry: &NativeMenuRegistry,
) -> Result<std::sync::MutexGuard<'_, HashMap<String, MenuItem<tauri::Wry>>>, String> {
    registry
        .items
        .lock()
        .map_err(|_| "native menu registry lock was poisoned".to_owned())
}

fn push_item(
    app: &AppHandle,
    items: &mut HashMap<String, MenuItem<tauri::Wry>>,
    id: &str,
    label: &str,
    accelerator: Option<&str>,
) -> Result<MenuItem<tauri::Wry>, String> {
    let item = MenuItem::with_id(app, id, label, true, accelerator).map_err(|error| error.to_string())?;
    items.insert(id.to_owned(), item.clone());
    Ok(item)
}

#[allow(
    clippy::too_many_lines,
    reason = "the native menu catalog is a single construction of platform submenus"
)]
fn build_menu(
    app: &AppHandle,
    items: &mut HashMap<String, MenuItem<tauri::Wry>>,
) -> Result<Menu<tauri::Wry>, String> {
    let open_image = push_item(app, items, "openImage", "Ouvrir une image", Some("CmdOrCtrl+O"))?;
    let open_folder = push_item(
        app,
        items,
        "openFolder",
        "Ajouter un dossier",
        Some("CmdOrCtrl+Shift+O"),
    )?;
    let find = push_item(app, items, "find", "Rechercher des images", Some("CmdOrCtrl+F"))?;
    let preferences = push_item(app, items, "preferences", "Préférences…", Some("CmdOrCtrl+,"))?;
    let diagnostics = push_item(
        app,
        items,
        "diagnostics",
        "Journal de diagnostic",
        Some("CmdOrCtrl+Alt+J"),
    )?;
    let reveal = push_item(
        app,
        items,
        "reveal",
        if cfg!(target_os = "macos") {
            "Révéler dans le Finder"
        } else {
            "Révéler dans l’explorateur de fichiers"
        },
        Some("CmdOrCtrl+Alt+R"),
    )?;
    let copy_path = push_item(
        app,
        items,
        "copyPath",
        "Copier le chemin",
        Some("CmdOrCtrl+Alt+C"),
    )?;
    let trash = push_item(
        app,
        items,
        "trash",
        "Mettre à la corbeille",
        Some(if cfg!(windows) {
            "Delete"
        } else {
            "CmdOrCtrl+Backspace"
        }),
    )?;
    let undo_trash = push_item(app, items, "undoTrash", "Annuler la corbeille", None)?;
    let fit = push_item(app, items, "fit", "Ajuster", Some("CmdOrCtrl+0"))?;
    let actual = push_item(app, items, "actual", "100 %", Some("CmdOrCtrl+1"))?;
    let inspector = push_item(app, items, "inspector", "Informations", Some("I"))?;
    let help = push_item(app, items, "help", "Aide des raccourcis", Some("?"))?;
    let enter_focus = push_item(app, items, "enterFocus", "Ouvrir en Photo", Some("Enter"))?;
    let previous = push_item(app, items, "previousImage", "Image précédente", Some("Left"))?;
    let next = push_item(app, items, "nextImage", "Image suivante", Some("Right"))?;
    let favorite = push_item(
        app,
        items,
        "toggleFavorite",
        "Ajouter ou retirer des favoris",
        Some("F"),
    )?;
    let rotate_right = push_item(app, items, "rotateClockwise", "Rotation à droite", Some("R"))?;
    let rotate_left = push_item(
        app,
        items,
        "rotateCounterclockwise",
        "Rotation à gauche",
        Some("Shift+R"),
    )?;
    let zoom_in = push_item(app, items, "zoomIn", "Agrandir", Some("Plus"))?;
    let zoom_out = push_item(app, items, "zoomOut", "Réduire", Some("Minus"))?;
    let slideshow = push_item(app, items, "slideshow", "Diaporama", Some("S"))?;
    let fill_view = push_item(app, items, "fill", "Remplir", Some("CmdOrCtrl+2"))?;

    let file_sep_a = PredefinedMenuItem::separator(app).map_err(|error| error.to_string())?;
    let file_sep_b = PredefinedMenuItem::separator(app).map_err(|error| error.to_string())?;
    let close_window = PredefinedMenuItem::close_window(app, None).map_err(|error| error.to_string())?;
    #[cfg(not(target_os = "macos"))]
    let file_sep_c = PredefinedMenuItem::separator(app).map_err(|error| error.to_string())?;

    #[cfg(target_os = "macos")]
    let file_items: &[&dyn tauri::menu::IsMenuItem<tauri::Wry>] = &[
        &open_image,
        &open_folder,
        &find,
        &file_sep_a,
        &reveal,
        &copy_path,
        &trash,
        &undo_trash,
        &file_sep_b,
        &close_window,
    ];
    #[cfg(not(target_os = "macos"))]
    let file_items: &[&dyn tauri::menu::IsMenuItem<tauri::Wry>] = &[
        &open_image,
        &open_folder,
        &find,
        &file_sep_a,
        &reveal,
        &copy_path,
        &trash,
        &undo_trash,
        &file_sep_b,
        &preferences,
        &file_sep_c,
        &close_window,
    ];
    let file = Submenu::with_id_and_items(app, "file", "Fichier", true, file_items)
        .map_err(|error| error.to_string())?;

    let undo = PredefinedMenuItem::undo(app, None).map_err(|error| error.to_string())?;
    let redo = PredefinedMenuItem::redo(app, None).map_err(|error| error.to_string())?;
    let edit_sep = PredefinedMenuItem::separator(app).map_err(|error| error.to_string())?;
    let cut = PredefinedMenuItem::cut(app, None).map_err(|error| error.to_string())?;
    let copy = PredefinedMenuItem::copy(app, None).map_err(|error| error.to_string())?;
    let paste = PredefinedMenuItem::paste(app, None).map_err(|error| error.to_string())?;
    let select_all = PredefinedMenuItem::select_all(app, None).map_err(|error| error.to_string())?;
    let edit = Submenu::with_id_and_items(
        app,
        "edit",
        "Édition",
        true,
        &[&undo, &redo, &edit_sep, &cut, &copy, &paste, &select_all],
    )
    .map_err(|error| error.to_string())?;

    let view_sep_a = PredefinedMenuItem::separator(app).map_err(|error| error.to_string())?;
    let view_sep_b = PredefinedMenuItem::separator(app).map_err(|error| error.to_string())?;
    let view = Submenu::with_id_and_items(
        app,
        "view",
        "Affichage",
        true,
        &[
            &fit,
            &fill_view,
            &actual,
            &view_sep_a,
            &inspector,
            &diagnostics,
            &view_sep_b,
            &help,
        ],
    )
    .map_err(|error| error.to_string())?;

    let image_sep_a = PredefinedMenuItem::separator(app).map_err(|error| error.to_string())?;
    let image_sep_b = PredefinedMenuItem::separator(app).map_err(|error| error.to_string())?;
    let image = Submenu::with_id_and_items(
        app,
        "image",
        "Image",
        true,
        &[
            &enter_focus,
            &previous,
            &next,
            &image_sep_a,
            &favorite,
            &rotate_right,
            &rotate_left,
            &image_sep_b,
            &zoom_in,
            &zoom_out,
            &slideshow,
        ],
    )
    .map_err(|error| error.to_string())?;

    let minimize = PredefinedMenuItem::minimize(app, None).map_err(|error| error.to_string())?;
    let maximize = PredefinedMenuItem::maximize(app, None).map_err(|error| error.to_string())?;
    let window = Submenu::with_id_and_items(app, "window", "Fenêtre", true, &[&minimize, &maximize])
        .map_err(|error| error.to_string())?;

    #[cfg(target_os = "macos")]
    {
        let about = PredefinedMenuItem::about(app, None, None).map_err(|error| error.to_string())?;
        let app_sep_a = PredefinedMenuItem::separator(app).map_err(|error| error.to_string())?;
        let app_sep_b = PredefinedMenuItem::separator(app).map_err(|error| error.to_string())?;
        let hide = PredefinedMenuItem::hide(app, None).map_err(|error| error.to_string())?;
        let hide_others = PredefinedMenuItem::hide_others(app, None).map_err(|error| error.to_string())?;
        let show_all = PredefinedMenuItem::show_all(app, None).map_err(|error| error.to_string())?;
        let quit = PredefinedMenuItem::quit(app, None).map_err(|error| error.to_string())?;
        let app_menu = Submenu::with_id_and_items(
            app,
            "app",
            "Infinite Viewer",
            true,
            &[
                &about,
                &app_sep_a,
                &preferences,
                &app_sep_b,
                &hide,
                &hide_others,
                &show_all,
                &quit,
            ],
        )
        .map_err(|error| error.to_string())?;
        Menu::with_items(app, &[&app_menu, &file, &edit, &view, &image, &window])
            .map_err(|error| error.to_string())
    }

    #[cfg(not(target_os = "macos"))]
    Menu::with_items(app, &[&file, &edit, &view, &image, &window]).map_err(|error| error.to_string())
}

pub fn install(app: &AppHandle, registry: &NativeMenuRegistry) -> Result<(), String> {
    let mut items = HashMap::new();
    let menu = build_menu(app, &mut items)?;
    app.set_menu(menu).map_err(|error| error.to_string())?;
    *lock_items(registry)? = items;
    Ok(())
}

pub fn listen(app: &AppHandle) {
    app.on_menu_event(|app, event| {
        let action = event.id().as_ref().to_owned();
        if !is_custom_action(&action) {
            return;
        }
        let _ = app.emit(NATIVE_MENU_EVENT, NativeMenuActionPayload { action });
    });
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects State by value into command handlers"
)]
pub fn native_menu_sync(
    state: State<'_, NativeMenuRegistry>,
    items: Vec<NativeMenuItemUpdate>,
) -> Result<(), String> {
    let registry = lock_items(&state)?;
    for update in items {
        let Some(item) = registry.get(&update.id) else {
            continue;
        };
        item.set_enabled(update.enabled)
            .map_err(|error| error.to_string())?;
        item.set_accelerator(update.accelerator.as_deref())
            .map_err(|error| error.to_string())?;
    }
    drop(registry);
    Ok(())
}

#[tauri::command]
#[allow(
    clippy::needless_pass_by_value,
    reason = "Tauri injects State by value into command handlers"
)]
pub fn native_menu_snapshot(state: State<'_, NativeMenuRegistry>) -> Result<NativeMenuSnapshot, String> {
    let registry = lock_items(&state)?;
    let mut items = registry
        .iter()
        .map(|(id, item)| {
            item.is_enabled().map(|enabled| NativeMenuSnapshotItem {
                id: id.clone(),
                enabled,
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;
    drop(registry);
    items.sort_by(|left, right| left.id.cmp(&right.id));
    Ok(NativeMenuSnapshot { items })
}

#[cfg(test)]
mod tests {
    use super::{CUSTOM_ACTION_IDS, is_custom_action};

    #[test]
    fn custom_actions_cover_file_view_and_image_commands() {
        assert!(is_custom_action("openImage"));
        assert!(is_custom_action("preferences"));
        assert!(is_custom_action("undoTrash"));
        assert!(is_custom_action("zoomIn"));
        assert!(is_custom_action("fill"));
        assert!(!is_custom_action("copy"));
        assert!(!is_custom_action("quit"));
        assert_eq!(CUSTOM_ACTION_IDS.len(), 23);
    }
}
