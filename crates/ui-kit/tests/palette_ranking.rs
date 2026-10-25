//! Palette ranking: accent- and case-insensitive subsequence matching, word starts first.

use ui_kit::PaletteEntry;
use ui_kit::palette::{fold, rank, rank_entries, score};

#[test]
fn folds_accents_and_case() {
    assert_eq!(fold("Préférences"), "preferences");
    assert_eq!(fold("Révéler dans le Finder"), "reveler dans le finder");
    assert_eq!(fold("Aide des raccourcis"), "aide des raccourcis");
}

#[test]
fn matches_subsequences_and_ranks_word_starts() {
    assert!(score("pref", "Préférences…").is_some());
    assert!(score("xyz", "Préférences…").is_none());
    let ranked = rank("bt", ["Débuter", "Basculer le thème", "Barre latérale"]);
    assert_eq!(ranked.first(), Some(&1), "word starts B+t beat an inner b-t");
}

#[test]
fn empty_query_keeps_everything_in_order() {
    assert_eq!(rank("", ["a", "b", "c"]), vec![0, 1, 2]);
}

#[test]
fn keywords_match_like_labels() {
    let entries = [
        PaletteEntry {
            label: "Basculer le thème clair / sombre".into(),
            keywords: "dark light apparence".into(),
            shortcut: "⇧⌘L".into(),
        },
        PaletteEntry {
            label: "Aide des raccourcis".into(),
            keywords: "help clavier".into(),
            shortcut: "?".into(),
        },
    ];
    assert_eq!(rank_entries("dark", &entries), vec![0]);
    assert_eq!(rank_entries("clavier", &entries), vec![1]);
    assert_eq!(rank_entries("bascthm", &entries), vec![0]);
}
