//! Command palette with accent-insensitive ranking.
//!
//! GPUI Component's `Command` provides the field, the list, keyboard navigation and the dialog. Ranking is
//! in-house, because `Command` only matches case-insensitive substrings, with no accent folding and no ranking
//! (phase 0 chrome spike).

use std::rc::Rc;

use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::component::{IndexPath, WindowExt, h_flex};
use gpui_kit::{
    App, AppContext as _, Entity, ParentElement as _, SharedString, Styled as _, Window, div, px,
};

use crate::text::{decorative_text, text};

/// One command offered by the palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteEntry {
    pub label: SharedString,
    /// Extra words the query may match, such as English synonyms.
    pub keywords: SharedString,
    /// Shortcut shown beside the label, already formatted for the platform.
    pub shortcut: SharedString,
}

/// Folds case and the Latin accents of the French UI, so "preference" finds "Préférences".
#[must_use]
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' => 'a',
            'ç' => 'c',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' | 'ō' | 'œ' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ÿ' => 'y',
            '’' => '\'',
            other => other,
        })
        .collect()
}

/// Subsequence match with a score: consecutive runs and word starts rank higher, gaps cost. `None` when `query`
/// is not a subsequence of `candidate` once both are folded.
#[must_use]
pub fn score(query: &str, candidate: &str) -> Option<i32> {
    let query: Vec<char> = fold(query).chars().filter(|c| !c.is_whitespace()).collect();
    if query.is_empty() {
        return Some(0);
    }
    let candidate: Vec<char> = fold(candidate).chars().collect();
    let mut score = 0_i32;
    let mut matched = 0;
    let mut last_match: Option<usize> = None;
    for (index, &character) in candidate.iter().enumerate() {
        if matched < query.len() && character == query[matched] {
            let word_start = index == 0 || !candidate[index - 1].is_alphanumeric();
            score += 10;
            if word_start {
                score += 8;
            }
            score += match last_match {
                Some(previous) if previous + 1 == index => 6,
                Some(previous) => -penalty(index - previous - 1, 5),
                None => -penalty(index, 8),
            };
            last_match = Some(index);
            matched += 1;
        }
    }
    (matched == query.len()).then_some(score)
}

/// `gap` capped at `cap`, as a score penalty.
fn penalty(gap: usize, cap: u8) -> i32 {
    i32::from(u8::try_from(gap).map_or(cap, |gap| gap.min(cap)))
}

/// Indices of `candidates` matching `query`, best first; ties keep the original order.
pub fn rank<'a>(query: &str, candidates: impl IntoIterator<Item = &'a str>) -> Vec<usize> {
    let mut hits: Vec<(usize, i32)> = candidates
        .into_iter()
        .enumerate()
        .filter_map(|(index, candidate)| score(query, candidate).map(|score| (index, score)))
        .collect();
    hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    hits.into_iter().map(|(index, _)| index).collect()
}

/// Indices of `entries` matching `query` on their label and keywords, best first.
#[must_use]
pub fn rank_entries(query: &str, entries: &[PaletteEntry]) -> Vec<usize> {
    let haystacks: Vec<String> = entries
        .iter()
        .map(|entry| format!("{} {}", entry.label, entry.keywords))
        .collect();
    rank(query, haystacks.iter().map(String::as_str))
}

/// Opens the palette over `entries`. `on_run` receives the index of the confirmed entry, after the palette closed.
pub fn open_command_palette(
    window: &mut Window,
    cx: &mut App,
    entries: Rc<[PaletteEntry]>,
    on_run: impl Fn(usize, &mut Window, &mut App) + 'static,
) {
    let state: Entity<CommandState> = cx.new(|cx| CommandState::new(window, cx));
    let on_run = Rc::new(on_run);
    let focus_state = state.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let query = state.read(cx).query(cx).to_string();
        let order = rank_entries(&query, &entries);
        let items = order.iter().map(|&index| {
            let entry = entries[index].clone();
            CommandItem::new().label(entry.label.clone()).child(move |_, _| {
                h_flex()
                    .w_full()
                    .justify_between()
                    .child(text(entry.label.clone()))
                    .child(
                        div()
                            .text_xs()
                            .opacity(0.7)
                            .child(decorative_text(entry.shortcut.clone())),
                    )
            })
        });
        let on_run = on_run.clone();
        dialog.w(px(520.0)).p_0().close_button(false).child(
            Command::new(&state)
                .filterable(false)
                .placeholder("Rechercher une commande…")
                .items(items)
                .on_confirm(move |index: IndexPath, window, cx| {
                    let Some(&entry) = order.get(index.row) else {
                        return;
                    };
                    window.close_dialog(cx);
                    on_run(entry, window, cx);
                })
                .on_cancel(WindowExt::close_dialog),
        )
    });
    focus_state.update(cx, |state, cx| state.focus(window, cx));
}
