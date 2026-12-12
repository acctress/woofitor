use regex::{Regex, RegexBuilder};
use std::ops::Range;

use crate::word::is_word_char;

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SearchQuery {
    pub pattern: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

pub struct Matcher {
    regex: Regex,
    whole_word: bool,
    expand: bool,
}

impl SearchQuery {
    pub fn compile(&self) -> Result<Option<Matcher>, regex::Error> {
        if self.pattern.is_empty() {
            return Ok(None);
        }
        let pattern = if self.regex {
            self.pattern.clone()
        } else {
            regex::escape(&self.pattern)
        };
        let regex = RegexBuilder::new(&pattern)
            .case_insensitive(!self.case_sensitive)
            .multi_line(true)
            .build()?;

        Ok(Some(Matcher {
            regex,
            whole_word: self.whole_word,
            expand: self.regex,
        }))
    }
}

impl Matcher {
    pub fn find_all(&self, text: &str) -> Vec<Range<usize>> {
        self.regex
            .find_iter(text)
            .map(|m| m.range())
            .filter(|range| !range.is_empty())
            .filter(|range| !self.whole_word || is_whole_word(text, range))
            .collect()
    }

    pub fn replacement(&self, text: &str, range: &Range<usize>, replacement: &str) -> String {
        if !self.expand {
            return replacement.to_string();
        }
        let Some(captures) = self.regex.captures_at(text, range.start) else {
            return replacement.to_string();
        };
        let mut expanded = String::new();
        captures.expand(replacement, &mut expanded);
        expanded
    }

    pub fn replace_all(
        &self,
        text: &str,
        matches: &[Range<usize>],
        replacement: &str,
    ) -> Option<(Range<usize>, String)> {
        let span = matches.first()?.start..matches.last()?.end;
        let mut out = String::with_capacity(span.len());
        let mut copied = span.start;
        for range in matches {
            out.push_str(&text[copied..range.start]);
            out.push_str(&self.replacement(text, range, replacement));
            copied = range.end;
        }
        out.push_str(&text[copied..span.end]);
        Some((span, out))
    }
}

fn is_whole_word(text: &str, range: &Range<usize>) -> bool {
    let first = text[range.clone()].chars().next();
    let last = text[range.clone()].chars().next_back();
    let before = text[..range.start].chars().next_back();
    let after = text[range.end..].chars().next();

    let joins = |inside: Option<char>, outside: Option<char>| {
        inside.is_some_and(is_word_char) && outside.is_some_and(is_word_char)
    };
    !joins(first, before) && !joins(last, after)
}

#[cfg(test)]
mod tests {
    use super::SearchQuery;

    fn query(pattern: &str) -> SearchQuery {
        SearchQuery {
            pattern: pattern.into(),
            ..SearchQuery::default()
        }
    }

    fn find(query: &SearchQuery, text: &str) -> Vec<std::ops::Range<usize>> {
        query.compile().unwrap().unwrap().find_all(text)
    }

    #[test]
    fn empty_pattern_compiles_to_nothing() {
        assert!(query("").compile().unwrap().is_none());
    }

    #[test]
    fn plain_search_ignores_case_by_default_and_escapes_regex_syntax() {
        assert_eq!(find(&query("foo"), "Foo foo FOO"), vec![0..3, 4..7, 8..11]);
        assert_eq!(find(&query("a.b"), "a.b axb"), vec![0..3]);
    }

    #[test]
    fn case_sensitive_matches_exactly() {
        let q = SearchQuery {
            case_sensitive: true,
            ..query("foo")
        };
        assert_eq!(find(&q, "Foo foo FOO"), vec![4..7]);
    }

    #[test]
    fn case_folding_keeps_original_byte_offsets() {
        assert_eq!(find(&query("äb"), "ÄBC äbc"), vec![0..3, 5..8]);
    }

    #[test]
    fn whole_word_rejects_matches_inside_words() {
        let q = SearchQuery {
            whole_word: true,
            ..query("foo")
        };
        assert_eq!(find(&q, "foo foobar _foo (foo)"), vec![0..3, 17..20]);
    }

    #[test]
    fn whole_word_allows_punctuation_edges() {
        let q = SearchQuery {
            whole_word: true,
            ..query("->")
        };
        assert_eq!(find(&q, "a->b"), vec![1..3]);
    }

    #[test]
    fn regex_mode_matches_patterns_and_skips_empty_matches() {
        let q = SearchQuery {
            regex: true,
            ..query(r"\d+|x*")
        };
        assert_eq!(find(&q, "a12 b3"), vec![1..3, 5..6]);
    }

    #[test]
    fn invalid_regex_is_an_error() {
        let q = SearchQuery {
            regex: true,
            ..query("(")
        };
        assert!(q.compile().is_err());
    }

    #[test]
    fn regex_replacement_expands_captures_in_context() {
        let q = SearchQuery {
            regex: true,
            ..query(r"(\w+)=(\w+)")
        };
        let matcher = q.compile().unwrap().unwrap();
        let text = "a=1 b=2";
        let matches = matcher.find_all(text);
        assert_eq!(matcher.replacement(text, &matches[1], "$2=$1"), "2=b");
        assert_eq!(
            matcher.replace_all(text, &matches, "$2=$1"),
            Some((0..7, "1=a 2=b".into()))
        );
    }

    #[test]
    fn plain_replacement_is_literal() {
        let matcher = query("a").compile().unwrap().unwrap();
        let text = "a b a";
        let matches = matcher.find_all(text);
        assert_eq!(
            matcher.replace_all(text, &matches, "$1"),
            Some((0..5, "$1 b $1".into()))
        );
    }
}
