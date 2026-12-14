#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FuzzyMatch {
    pub score: i32,
    pub positions: Vec<usize>,
}

const MATCH: i32 = 16;
const CONSECUTIVE: i32 = 4;
const GAP_START: i32 = 3;
const GAP_EXTEND: i32 = 1;
const EXACT_CASE: i32 = 1;
const BOUNDARY_START: i32 = 12;
const BOUNDARY_WORD: i32 = 10;
const BOUNDARY_CAMEL: i32 = 8;
const BOUNDARY_DIGIT: i32 = 4;
const FILENAME: i32 = 6;

#[derive(Clone, Copy)]
struct Cell {
    score: i32,
    run_bonus: i32,
    from: usize,
}

pub fn fuzzy_match(query: &str, candidate: &str) -> Option<FuzzyMatch> {
    fuzzy_match_with(query, candidate, |_| 0)
}

fn fuzzy_match_with(
    query: &str,
    candidate: &str,
    extra: impl Fn(usize) -> i32,
) -> Option<FuzzyMatch> {
    let query: Vec<char> = query.chars().filter(|c| !c.is_whitespace()).collect();
    if query.is_empty() {
        return Some(FuzzyMatch {
            score: 0,
            positions: Vec::new(),
        });
    }

    let chars: Vec<(usize, char)> = candidate.char_indices().collect();
    if chars.len() < query.len() || !is_subsequence(&query, &chars) {
        return None;
    }

    let bonus: Vec<i32> = (0..chars.len())
        .map(|j| {
            boundary_bonus(j.checked_sub(1).map(|p| chars[p].1), chars[j].1) + extra(chars[j].0)
        })
        .collect();

    let width = chars.len();
    let mut cells = vec![None::<Cell>; query.len() * width];

    for (i, &q) in query.iter().enumerate() {
        let mut gap: Option<(i32, usize)> = None;
        for (j, &(_, c)) in chars.iter().enumerate() {
            if i > 0 && j >= 2 {
                let opened =
                    cells[(i - 1) * width + j - 2].map(|cell| (cell.score - GAP_START, j - 2));
                let extended = gap.map(|(s, k)| (s - GAP_EXTEND, k));
                gap = best(extended, opened);
            }
            if !same_letter(q, c) {
                continue;
            }

            let case = if q == c { EXACT_CASE } else { 0 };
            let fresh = |score: i32, from: usize| Cell {
                score: score + MATCH + bonus[j] + case,
                run_bonus: bonus[j],
                from,
            };
            let candidates = if i == 0 {
                [Some(fresh(0, usize::MAX)), None]
            } else {
                let consecutive = j.checked_sub(1).and_then(|p| {
                    cells[(i - 1) * width + p].map(|prev| {
                        let run_bonus = bonus[j].max(prev.run_bonus).max(CONSECUTIVE);
                        Cell {
                            score: prev.score + MATCH + run_bonus + case,
                            run_bonus,
                            from: p,
                        }
                    })
                });
                [consecutive, gap.map(|(s, k)| fresh(s, k))]
            };
            cells[i * width + j] = candidates
                .into_iter()
                .flatten()
                .reduce(|a, b| if b.score > a.score { b } else { a });
        }
    }

    let last = query.len() - 1;
    let (total, mut j) = (0..width)
        .filter_map(|j| cells[last * width + j].map(|cell| (cell.score, j)))
        .max_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)))?;

    let mut positions = vec![0; query.len()];
    for i in (0..query.len()).rev() {
        positions[i] = chars[j].0;
        j = cells[i * width + j].map_or(usize::MAX, |cell| cell.from);
    }

    Some(FuzzyMatch {
        score: total,
        positions,
    })
}

pub fn rank<'a>(
    query: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Vec<(usize, FuzzyMatch)> {
    rank_by(query, candidates, fuzzy_match)
}

pub fn rank_paths<'a>(
    query: &str,
    paths: impl IntoIterator<Item = &'a str>,
) -> Vec<(usize, FuzzyMatch)> {
    rank_by(query, paths, |query, path| {
        let basename = path.rfind('/').map_or(0, |i| i + 1);
        fuzzy_match_with(query, path, |i| if i >= basename { FILENAME } else { 0 })
    })
}

fn rank_by<'a>(
    query: &str,
    candidates: impl IntoIterator<Item = &'a str>,
    matcher: impl Fn(&str, &str) -> Option<FuzzyMatch>,
) -> Vec<(usize, FuzzyMatch)> {
    let mut ranked: Vec<(usize, usize, FuzzyMatch)> = candidates
        .into_iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            matcher(query, candidate).map(|m| (index, candidate.len(), m))
        })
        .collect();
    if !query.trim().is_empty() {
        ranked.sort_by(|a, b| {
            b.2.score
                .cmp(&a.2.score)
                .then(a.1.cmp(&b.1))
                .then(a.0.cmp(&b.0))
        });
    }
    ranked.into_iter().map(|(index, _, m)| (index, m)).collect()
}

fn best(a: Option<(i32, usize)>, b: Option<(i32, usize)>) -> Option<(i32, usize)> {
    match (a, b) {
        (Some(a), Some(b)) => Some(if b.0 > a.0 { b } else { a }),
        (a, b) => a.or(b),
    }
}

fn is_subsequence(query: &[char], chars: &[(usize, char)]) -> bool {
    let mut rest = chars.iter();
    query
        .iter()
        .all(|&q| rest.by_ref().any(|&(_, c)| same_letter(q, c)))
}

fn same_letter(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

fn boundary_bonus(prev: Option<char>, c: char) -> i32 {
    let Some(prev) = prev else {
        return BOUNDARY_START;
    };
    if !c.is_alphanumeric() {
        0
    } else if !prev.is_alphanumeric() {
        BOUNDARY_WORD
    } else if prev.is_lowercase() && c.is_uppercase() {
        BOUNDARY_CAMEL
    } else if !prev.is_numeric() && c.is_numeric() {
        BOUNDARY_DIGIT
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn positions(query: &str, candidate: &str) -> Vec<usize> {
        fuzzy_match(query, candidate).unwrap().positions
    }

    fn score(query: &str, candidate: &str) -> i32 {
        fuzzy_match(query, candidate).unwrap().score
    }

    #[test]
    fn empty_query_matches_everything() {
        assert_eq!(score("", "anything"), 0);
        assert!(positions("  ", "anything").is_empty());
    }

    #[test]
    fn rejects_non_subsequences() {
        assert_eq!(fuzzy_match("xyz", "Move Line Up"), None);
        assert_eq!(fuzzy_match("upm", "Move Line Up"), None);
        assert_eq!(fuzzy_match("long query", "short"), None);
    }

    #[test]
    fn ignores_case() {
        assert_eq!(positions("SAVE", "Editor: Save"), vec![8, 9, 10, 11]);
    }

    #[test]
    fn prefers_word_starts() {
        assert_eq!(positions("mlu", "Editor: Move Line Up"), vec![8, 13, 18]);
        assert_eq!(positions("mlu", "simple Move Line Up"), vec![7, 12, 17]);
    }

    #[test]
    fn prefers_camel_case_humps() {
        assert_eq!(positions("mlu", "editor::MoveLineUp"), vec![8, 12, 16]);
    }

    #[test]
    fn prefers_consecutive_runs() {
        assert_eq!(positions("line", "Lone Iine: Line"), vec![11, 12, 13, 14]);
        assert!(score("save", "Save As") > score("save", "Select All Visible Entries"));
    }

    #[test]
    fn ranks_closer_matches_higher() {
        assert!(score("mlu", "Move Line Up") > score("mlu", "smallux"));
        assert!(score("save", "Save As") > score("save", "Select All Visible Entries"));
    }

    #[test]
    fn rank_orders_by_score_then_length_then_input_order() {
        let candidates = ["Find Previous", "Format", "Find", "File: Find", "Find"];
        let order: Vec<usize> = rank("find", candidates)
            .into_iter()
            .map(|(i, _)| i)
            .collect();
        assert_eq!(order, vec![2, 4, 0, 3]);
    }

    #[test]
    fn rank_with_empty_query_keeps_input_order() {
        let order: Vec<usize> = rank("", ["ccc", "a", "bb"])
            .into_iter()
            .map(|(i, _)| i)
            .collect();
        assert_eq!(order, vec![0, 1, 2]);
    }

    #[test]
    fn exact_case_breaks_ties() {
        assert!(score("Save", "Save") > score("save", "Save"));
    }

    #[test]
    fn positions_are_byte_offsets() {
        assert_eq!(positions("éa", "xéya"), vec![1, 4]);
    }

    #[test]
    fn spaces_in_query_are_ignored() {
        assert_eq!(
            positions("move up", "Move Line Up"),
            positions("moveup", "Move Line Up")
        );
    }
    fn path_order(query: &str, paths: &[&str]) -> Vec<usize> {
        rank_paths(query, paths.iter().copied())
            .into_iter()
            .map(|(i, _)| i)
            .collect()
    }

    #[test]
    fn rank_paths_prefers_matches_in_the_file_name() {
        assert_eq!(
            path_order("main", &["src/main_window/view.rs", "src/main.rs"]),
            vec![1, 0]
        );
        assert_eq!(
            path_order("mod", &["src/model/lib.rs", "src/editor/mod.rs"]),
            vec![1, 0]
        );
    }

    #[test]
    fn rank_paths_matches_across_directories() {
        let found = rank_paths("edmod", ["src/editor/mod.rs"]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1.positions, vec![4, 5, 11, 12, 13]);
    }

    #[test]
    fn rank_paths_with_empty_query_keeps_input_order() {
        assert_eq!(
            path_order("", &["b/c.rs", "a.rs", "z/y/x.rs"]),
            vec![0, 1, 2]
        );
    }
}
