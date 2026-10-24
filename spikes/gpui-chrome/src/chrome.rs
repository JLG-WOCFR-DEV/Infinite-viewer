//! The mini chrome: sources tree, toolbar, 100k-row virtualized table, inspector form, status bar.
//!
//! Element IDs double as stable test identifiers (the `data-testid` equivalent): see
//! `tests/chrome.rs` and REPORT.md §2.

use std::collections::{HashMap, HashSet};

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::select::{SearchableVec, Select, SelectState};
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::table::{Column, DataTable, TableDelegate, TableEvent, TableState};
use gpui_kit::component::tree::{Tree, TreeItem, TreeState};
use gpui_kit::component::{ActiveTheme, IconName, IndexPath, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::{
    Action, App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    ParentElement, Render, Role, SharedString, StatefulInteractiveElement, Styled, Subscription,
    TestSupportExt as _, Window, div, px,
};

use crate::actions::*;
use crate::{data, palette, theme};

// ---------------------------------------------------------------------------------------------
// Table delegate

pub struct LibraryTable {
    /// Row indexes into the fake library, after search filtering and trashing.
    pub visible: Vec<usize>,
    pub renames: HashMap<usize, String>,
    pub favorites: HashSet<usize>,
    pub trashed: HashSet<usize>,
    pub query: String,
    /// Context-menu actions are dispatched to the chrome, which is not an ancestor of the
    /// table's popup menu layer.
    chrome_focus: FocusHandle,
}

impl LibraryTable {
    fn new(chrome_focus: FocusHandle) -> Self {
        Self {
            visible: (0..data::ROW_COUNT).collect(),
            renames: HashMap::new(),
            favorites: HashSet::new(),
            trashed: HashSet::new(),
            query: String::new(),
            chrome_focus,
        }
    }

    pub fn name(&self, index: usize) -> String {
        self.renames
            .get(&index)
            .cloned()
            .unwrap_or_else(|| data::row(index).name)
    }

    pub fn refilter(&mut self) {
        let query = self.query.to_lowercase();
        self.visible = (0..data::ROW_COUNT)
            .filter(|ix| !self.trashed.contains(ix))
            .filter(|&ix| query.is_empty() || self.name(ix).to_lowercase().contains(&query))
            .collect();
    }
}

impl TableDelegate for LibraryTable {
    fn columns_count(&self, _: &App) -> usize {
        data::COLUMNS.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.visible.len()
    }

    fn column(&self, ix: usize, _: &App) -> Column {
        let width = [240., 70., 120., 80., 100.][ix];
        Column::new(format!("col-{ix}"), data::COLUMNS[ix]).width(px(width))
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let index = self.visible[row_ix];
        let row = data::row(index);
        let text = if col_ix == 0 {
            let star = if self.favorites.contains(&index) {
                "★ "
            } else {
                ""
            };
            format!("{star}{}", self.name(index))
        } else {
            data::cell(&row, col_ix)
        };
        div()
            .when(col_ix > 0, |this| this.text_color(cx.theme().muted_foreground))
            .child(text)
    }

    /// Workaround for a gpui-component gap: rows get `Role::Row` but no name, so VoiceOver
    /// would read nothing. Give each row an accessible label summarising its cells.
    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let index = self.visible[row_ix];
        let row = data::row(index);
        let label = format!(
            "{}, {}, {}, {}, {}",
            self.name(index),
            data::cell(&row, 1),
            data::cell(&row, 2),
            data::cell(&row, 3),
            data::cell(&row, 4)
        );
        div().id(("row", row_ix)).aria_label(label)
    }

    fn cell_text(&self, row_ix: usize, col_ix: usize, _: &App) -> String {
        let index = self.visible[row_ix];
        if col_ix == 0 {
            self.name(index)
        } else {
            data::cell(&data::row(index), col_ix)
        }
    }

    fn context_menu(
        &mut self,
        _row_ix: usize,
        menu: PopupMenu,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        menu.action_context(self.chrome_focus.clone())
            .menu("Renommer…", Box::new(RenameSelection))
            .menu("Ajouter ou retirer des favoris", Box::new(ToggleFavorite))
            .separator()
            .menu("Mettre à la corbeille", Box::new(TrashSelection))
    }
}

use gpui_kit::prelude::FluentBuilder as _;

// ---------------------------------------------------------------------------------------------
// Chrome

pub struct Chrome {
    focus: FocusHandle,
    pub tree: Entity<TreeState>,
    pub table: Entity<TableState<LibraryTable>>,
    pub search: Entity<InputState>,
    pub name: Entity<InputState>,
    pub note: Entity<InputState>,
    pub rating: Entity<SliderState>,
    pub exposure: Entity<SliderState>,
    pub profile: Entity<SelectState<SearchableVec<&'static str>>>,
    pub show_grid: bool,
    pub show_sidebar: bool,
    pub show_inspector: bool,
    pub selected_source: Option<SharedString>,
    /// Last executed command, shown in the status bar and asserted by tests.
    pub last_command: SharedString,
    _subscriptions: Vec<Subscription>,
}

fn tree_items(sources: Vec<data::Source>) -> Vec<TreeItem> {
    sources
        .into_iter()
        .map(|s| {
            TreeItem::new(s.id, s.label)
                .expanded(true)
                .children(tree_items(s.children))
        })
        .collect()
}

impl Chrome {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let tree = cx.new(|cx| TreeState::new(cx).items(tree_items(data::sources())));
        let table = cx.new(|cx| {
            TableState::new(LibraryTable::new(focus.clone()), window, cx)
                .row_selectable(true)
                .col_movable(false)
        });
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Rechercher (nom de fichier)…")
                .clean_on_escape()
        });
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Nom"));
        let note = cx.new(|cx| InputState::new(window, cx).placeholder("Note (accents, 日本語…)"));
        let rating = cx.new(|_| SliderState::new().min(0.).max(5.).step(1.).default_value(3.));
        let exposure = cx.new(|_| SliderState::new().min(-3.).max(3.).step(0.1).default_value(0.));
        let profile = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(vec!["sRGB", "Display P3", "Rec. 2020 (HDR)", "Adobe RGB"]),
                Some(IndexPath::new(1)),
                window,
                cx,
            )
        });

        let subscriptions = vec![
            cx.subscribe_in(&table, window, |this, _, event: &TableEvent, window, cx| {
                if let TableEvent::SelectRow(_) = event {
                    this.sync_inspector(window, cx);
                }
            }),
            cx.subscribe_in(&search, window, |this, search, event: &InputEvent, _, cx| {
                if let InputEvent::Change = event {
                    let query = search.read(cx).value().to_string();
                    this.table.update(cx, |table, cx| {
                        let delegate = table.delegate_mut();
                        delegate.query = query;
                        delegate.refilter();
                        table.refresh(cx);
                    });
                    cx.notify();
                }
            }),
            cx.subscribe_in(&name, window, |this, name, event: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let value = name.read(cx).value().to_string();
                    this.rename_target(value, cx);
                }
            }),
            cx.observe(&tree, |this, tree, cx| {
                let selected = tree.read(cx).selected_item().map(|item| item.id.clone());
                if selected != this.selected_source {
                    this.selected_source = selected;
                    cx.notify();
                }
            }),
        ];

        Self {
            focus,
            tree,
            table,
            search,
            name,
            note,
            rating,
            exposure,
            profile,
            show_grid: false,
            show_sidebar: true,
            show_inspector: true,
            selected_source: None,
            last_command: "".into(),
            _subscriptions: subscriptions,
        }
    }

    /// Library index the selection-scoped commands act on.
    pub fn target(&self, cx: &App) -> Option<usize> {
        let table = self.table.read(cx);
        let row = table.right_clicked_row().or(table.selected_row())?;
        table.delegate().visible.get(row).copied()
    }

    pub fn selected_name(&self, cx: &App) -> Option<String> {
        self.target(cx).map(|ix| self.table.read(cx).delegate().name(ix))
    }

    /// Which known control holds GPUI focus (probe/debug aid).
    pub fn describe_focus(&self, window: &Window, cx: &App) -> String {
        let Some(focused) = window.focused(cx) else {
            return "none".into();
        };
        let known = [
            ("chrome", self.focus.clone()),
            ("toolbar-search", self.search.focus_handle(cx)),
            ("inspector-name", self.name.focus_handle(cx)),
            ("inspector-note", self.note.focus_handle(cx)),
            ("library-table", self.table.focus_handle(cx)),
            ("inspector-profile", self.profile.focus_handle(cx)),
        ];
        known
            .iter()
            .find(|(_, handle)| *handle == focused)
            .map(|(name, _)| name.to_string())
            .unwrap_or_else(|| {
                let within = known.iter().find(|(_, h)| h.contains_focused(window, cx));
                format!("other({:?}) within {:?}", focused, within.map(|k| k.0))
            })
    }

    fn sync_inspector(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.selected_name(cx).unwrap_or_default();
        self.name
            .update(cx, |input, cx| input.set_value(name, window, cx));
        cx.notify();
    }

    fn rename_target(&mut self, value: String, cx: &mut Context<Self>) {
        let value = value.trim().to_string();
        let Some(index) = self.target(cx) else { return };
        if value.is_empty() {
            return;
        }
        self.table.update(cx, |table, cx| {
            table.delegate_mut().renames.insert(index, value);
            table.refresh(cx);
        });
        self.last_command = "Renommer".into();
        cx.notify();
    }

    fn select_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            table.set_selected_row(row, cx);
            table.scroll_to_row(row, cx);
        });
        self.sync_inspector(window, cx);
    }

    /// Runs an action as if dispatched to the chrome. Used by the palette, whose dialog is
    /// outside the chrome's dispatch path.
    pub fn run_action(&mut self, action: &dyn Action, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        window.dispatch_action(action.boxed_clone(), cx);
    }

    fn note_command(&mut self, label: &str, cx: &mut Context<Self>) {
        self.last_command = label.to_string().into();
        cx.notify();
    }

    // -- action handlers ------------------------------------------------------------------------

    fn on_open_palette(&mut self, _: &OpenPalette, window: &mut Window, cx: &mut Context<Self>) {
        let chrome = cx.entity();
        palette::open(window, cx, move |action, window, cx| {
            chrome.update(cx, |chrome, cx| chrome.run_action(action.as_ref(), window, cx));
        });
        self.note_command("Palette de commandes", cx);
    }

    fn on_rename(&mut self, _: &RenameSelection, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.selected_name(cx) else {
            return;
        };
        let draft = cx.new(|cx| InputState::new(window, cx).default_value(current));
        let chrome = cx.entity();
        let focus_draft = draft.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            let draft = draft.clone();
            let chrome = chrome.clone();
            dialog
                .title("Renommer l’image")
                .child(Input::new(&draft).id("rename-input"))
                .footer(
                    DialogFooter::new()
                        .child(DialogClose::new().trigger(|button| button.label("Annuler")))
                        .child(DialogAction::new().child(Button::new("rename-ok").label("Renommer"))),
                )
                .on_ok(move |_, _, cx| {
                    let value = draft.read(cx).value().to_string();
                    if value.trim().is_empty() {
                        return false;
                    }
                    chrome.update(cx, |chrome, cx| chrome.rename_target(value, cx));
                    true
                })
        });
        focus_draft.update(cx, |input, cx| input.focus(window, cx));
        self.note_command("Renommer…", cx);
    }

    fn on_trash(&mut self, _: &TrashSelection, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.target(cx) else { return };
        let name = self.table.read(cx).delegate().name(index);
        let chrome = cx.entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let chrome = chrome.clone();
            dialog
                .title("Mettre à la corbeille ?")
                .child(format!("« {name} » sera déplacée dans la corbeille."))
                .footer(
                    DialogFooter::new()
                        .child(DialogClose::new().trigger(|button| button.label("Annuler")))
                        .child(
                            DialogAction::new().child(Button::new("trash-ok").label("Mettre à la corbeille")),
                        ),
                )
                .on_ok(move |_, _, cx| {
                    chrome.update(cx, |chrome, cx| {
                        chrome.table.update(cx, |table, cx| {
                            let delegate = table.delegate_mut();
                            delegate.trashed.insert(index);
                            delegate.refilter();
                            table.set_right_clicked_row(None, cx);
                            table.refresh(cx);
                        });
                        chrome.note_command("Mettre à la corbeille", cx);
                    });
                    true
                })
        });
    }

    fn on_toggle_favorite(&mut self, _: &ToggleFavorite, _: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.target(cx) else { return };
        self.table.update(cx, |table, cx| {
            let favorites = &mut table.delegate_mut().favorites;
            if !favorites.remove(&index) {
                favorites.insert(index);
            }
            table.set_right_clicked_row(None, cx);
            table.refresh(cx);
        });
        self.note_command("Favori", cx);
    }

    fn on_toggle_theme(&mut self, _: &ToggleTheme, _: &mut Window, cx: &mut Context<Self>) {
        theme::toggle(cx);
        self.note_command("Thème", cx);
    }

    fn on_toggle_sidebar(&mut self, _: &ToggleSidebar, _: &mut Window, cx: &mut Context<Self>) {
        self.show_sidebar = !self.show_sidebar;
        self.note_command("Barre latérale", cx);
    }

    fn on_toggle_inspector(&mut self, _: &ToggleInspector, _: &mut Window, cx: &mut Context<Self>) {
        self.show_inspector = !self.show_inspector;
        self.note_command("Inspecteur", cx);
    }

    fn on_focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.focus(window, cx));
        self.note_command("Rechercher", cx);
    }

    fn on_first(&mut self, _: &FirstImage, window: &mut Window, cx: &mut Context<Self>) {
        self.select_row(0, window, cx);
        self.note_command("Première image", cx);
    }

    fn on_last(&mut self, _: &LastImage, window: &mut Window, cx: &mut Context<Self>) {
        let last = self.table.read(cx).delegate().visible.len().saturating_sub(1);
        self.select_row(last, window, cx);
        self.note_command("Dernière image", cx);
    }

    fn on_preferences(&mut self, _: &OpenPreferences, window: &mut Window, cx: &mut Context<Self>) {
        self.show_inspector = true;
        self.name.update(cx, |input, cx| input.focus(window, cx));
        self.note_command("Préférences", cx);
    }

    fn on_help(&mut self, _: &ShowShortcutHelp, window: &mut Window, cx: &mut Context<Self>) {
        window.open_dialog(cx, |dialog, _, _| {
            dialog
                .title("Raccourcis clavier")
                .child(
                    v_flex()
                        .gap_1()
                        .children(palette::commands().into_iter().map(|c| {
                            h_flex()
                                .justify_between()
                                .gap_4()
                                .child(c.label)
                                .child(div().opacity(0.6).child(c.shortcut))
                        })),
                )
        });
        self.note_command("Aide des raccourcis", cx);
    }

    fn on_about(&mut self, _: &About, window: &mut Window, cx: &mut Context<Self>) {
        window.open_dialog(cx, |dialog, _, _| {
            dialog
                .title("Infinite Viewer — spike GPUI")
                .child("gpui-kit 0.8.0 · gpui-pre 0.3.9 (zed@93d7456)")
        });
        self.note_command("À propos", cx);
    }

    // -- render ----------------------------------------------------------------------------------

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let is_dark = cx.theme().is_dark();
        h_flex()
            .id("toolbar")
            .role(Role::Toolbar)
            .aria_label("Barre d’outils")
            .h(px(40.))
            .px_2()
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().title_bar)
            .child(
                Button::new("toolbar-sidebar")
                    .ghost()
                    .small()
                    .icon(IconName::PanelLeft)
                    .accessibility_label("Afficher ou masquer la barre latérale")
                    .tooltip("Barre latérale (⌘B)")
                    .toggled(self.show_sidebar)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.on_toggle_sidebar(&ToggleSidebar, window, cx)),
                    ),
            )
            .child(
                div().w(px(280.)).child(
                    Input::new(&self.search)
                        .id("toolbar-search")
                        .aria_label("Rechercher des images")
                        .small()
                        .cleanable(true),
                ),
            )
            .child(div().flex_1())
            .child(
                Button::new("toolbar-palette")
                    .ghost()
                    .small()
                    .icon(IconName::SquareTerminal)
                    .accessibility_label("Palette de commandes")
                    .tooltip("Palette de commandes (⌘K)")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.on_open_palette(&OpenPalette, window, cx)),
                    ),
            )
            .child(
                Button::new("toolbar-theme")
                    .ghost()
                    .small()
                    .icon(if is_dark { IconName::Sun } else { IconName::Moon })
                    .accessibility_label("Basculer le thème clair / sombre")
                    .tooltip("Thème (⇧⌘L)")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.on_toggle_theme(&ToggleTheme, window, cx)),
                    ),
            )
            .child(
                Button::new("toolbar-inspector")
                    .ghost()
                    .small()
                    .icon(IconName::PanelRight)
                    .accessibility_label("Afficher ou masquer l’inspecteur")
                    .tooltip("Inspecteur (⌘I)")
                    .toggled(self.show_inspector)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.on_toggle_inspector(&ToggleInspector, window, cx)
                    })),
            )
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("sources")
            .role(Role::Navigation)
            .aria_label("Sources")
            .w(px(220.))
            .h_full()
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .bg(cx.theme().sidebar)
            .child(
                div()
                    .px_3()
                    .py_2()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("SOURCES"),
            )
            .child(
                div().id("source-tree").flex_1().child(
                    Tree::new(&self.tree, |ix, entry, selected, _, _| {
                        ListItem::new(("source", ix))
                            .selected(selected)
                            .pl(px(8. + 12. * entry.depth() as f32))
                            .child(entry.item().label.clone())
                    })
                    .size_full(),
                ),
            )
            .test_support()
    }

    fn render_inspector(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.selected_name(cx);
        let field = |label: &'static str, control: gpui_kit::AnyElement| {
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(label),
                )
                .child(control)
        };
        let rating = self.rating.read(cx).value().start();
        let exposure = self.exposure.read(cx).value().start();
        let favorite = self
            .target(cx)
            .is_some_and(|ix| self.table.read(cx).delegate().favorites.contains(&ix));
        v_flex()
            .id("inspector")
            .role(Role::Complementary)
            .aria_label("Inspecteur")
            .w(px(280.))
            .h_full()
            .p_3()
            .gap_3()
            .border_l_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                div()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(gpui_kit::text!(
                        id = "inspector-title",
                        selected.unwrap_or_else(|| "Aucune sélection".into())
                    )),
            )
            .child(field(
                "Nom",
                Input::new(&self.name).id("inspector-name").aria_label("Nom").small().into_any_element(),
            ))
            .child(field(
                "Note",
                Input::new(&self.note).id("inspector-note").aria_label("Note").small().into_any_element(),
            ))
            .child(
                Switch::new("inspector-favorite")
                    .label("Favori")
                    .checked(favorite)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.on_toggle_favorite(&ToggleFavorite, window, cx)
                    })),
            )
            .child(
                Switch::new("inspector-grid")
                    .label("Grille de pixels")
                    .checked(self.show_grid)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.show_grid = *checked;
                        cx.notify();
                    })),
            )
            .child(field(
                "Note (étoiles)",
                h_flex()
                    .gap_2()
                    .child(
                        Slider::new(&self.rating)
                            .accessibility_label("Note en étoiles")
                            .flex_1(),
                    )
                    .child(div().w(px(28.)).child(format!("{rating:.0}")))
                    .into_any_element(),
            ))
            .child(field(
                "Exposition",
                h_flex()
                    .gap_2()
                    .child(Slider::new(&self.exposure).accessibility_label("Exposition").flex_1())
                    .child(div().w(px(28.)).child(format!("{exposure:+.1}")))
                    .into_any_element(),
            ))
            .child(field(
                "Profil colorimétrique",
                Select::new(&self.profile)
                    .id("inspector-profile")
                    .accessibility_label("Profil colorimétrique")
                    .small().into_any_element(),
            ))
            // Plain containers are only queryable by tests once registered (`data-testid`).
            .test_support()
    }

    fn render_status(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.table.read(cx).delegate().visible.len();
        h_flex()
            .id("status-bar")
            .role(Role::Status)
            .h(px(24.))
            .px_3()
            .gap_4()
            .text_xs()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().status_bar)
            .text_color(cx.theme().muted_foreground)
            // `text!` gives the string an accessibility node (AXStaticText); a bare String child
            // is drawn but invisible to VoiceOver.
            .child(div().id("status-count").child(gpui_kit::text!(id = "status-count-text", format!("{count} images"))))
            .child(
                div()
                    .id("status-source")
                    .child(self.selected_source.clone().unwrap_or_else(|| "library/all".into())),
            )
            .child(div().flex_1())
            .child(div().id("status-command").child(gpui_kit::text!(id = "status-command-text", self.last_command.clone())))
            .child(div().child(theme::current_name(cx)))
    }
}

impl Focusable for Chrome {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Chrome {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("chrome")
            .key_context("Chrome")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::on_open_palette))
            .on_action(cx.listener(Self::on_rename))
            .on_action(cx.listener(Self::on_trash))
            .on_action(cx.listener(Self::on_toggle_favorite))
            .on_action(cx.listener(Self::on_toggle_theme))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_toggle_inspector))
            .on_action(cx.listener(Self::on_focus_search))
            .on_action(cx.listener(Self::on_first))
            .on_action(cx.listener(Self::on_last))
            .on_action(cx.listener(Self::on_preferences))
            .on_action(cx.listener(Self::on_help))
            .on_action(cx.listener(Self::on_about))
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .child(self.render_toolbar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .when(self.show_sidebar, |this| this.child(self.render_sidebar(cx)))
                    .child(
                        div()
                            .id("library")
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            .child(DataTable::new(&self.table)),
                    )
                    .when(self.show_inspector, |this| this.child(self.render_inspector(cx))),
            )
            .child(self.render_status(cx))
    }
}
