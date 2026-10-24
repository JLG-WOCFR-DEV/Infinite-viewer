//! Built in-house: gpui-component's `Command` only does a case-insensitive substring match
//! (`CommandItem::matches`), with no accent folding and no ranking. The palette disables that
//! filter (`filterable(false)`) and ranks with this instead.

/// Folds case and the Latin accents the French UI uses, so "preference" finds "Préférences".
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' => 'a',
            'ç' => 'c',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' | 'ō' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ÿ' => 'y',
            '’' => '\'',
            other => other,
        })
        .collect()
}

/// Subsequence match with a score: consecutive runs and word starts rank higher, gaps cost.
/// Returns `None` when `query` is not a subsequence of `candidate`.
pub fn score(query: &str, candidate: &str) -> Option<i32> {
    let query: Vec<char> = fold(query).chars().filter(|c| !c.is_whitespace()).collect();
    if query.is_empty() {
        return Some(0);
    }
    let candidate: Vec<char> = fold(candidate).chars().collect();
    let mut score = 0;
    let mut qi = 0;
    let mut last_match: Option<usize> = None;
    for (ci, &c) in candidate.iter().enumerate() {
        if qi < query.len() && c == query[qi] {
            let word_start = ci == 0 || !candidate[ci - 1].is_alphanumeric();
            score += 10;
            if word_start {
                score += 8;
            }
            match last_match {
                Some(prev) if prev + 1 == ci => score += 6,
                Some(prev) => score -= (ci - prev - 1).min(5) as i32,
                None => score -= ci.min(8) as i32,
            }
            last_match = Some(ci);
            qi += 1;
        }
    }
    (qi == query.len()).then_some(score)
}

/// Indexes of `candidates` matching `query`, best first; ties keep the original order.
pub fn rank<'a>(query: &str, candidates: impl IntoIterator<Item = &'a str>) -> Vec<usize> {
    let mut hits: Vec<(usize, i32)> = candidates
        .into_iter()
        .enumerate()
        .filter_map(|(ix, c)| score(query, c).map(|s| (ix, s)))
        .collect();
    hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    hits.into_iter().map(|(ix, _)| ix).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_accents_and_case() {
        assert_eq!(fold("Préférences"), "preferences");
        assert_eq!(fold("Révéler dans le Finder"), "reveler dans le finder");
    }

    #[test]
    fn matches_subsequences_and_ranks_word_starts() {
        assert!(score("pref", "Préférences…").is_some());
        assert!(score("xyz", "Préférences…").is_none());
        let ranked = rank("bt", ["Débuter", "Basculer le thème", "Barre latérale"]);
        assert_eq!(ranked[0], 1, "word starts B+t beat inner b-t");
    }

    #[test]
    fn empty_query_keeps_everything_in_order() {
        assert_eq!(rank("", ["a", "b", "c"]), vec![0, 1, 2]);
    }
}
