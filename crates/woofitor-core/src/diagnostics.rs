use std::ops::Range;

use crate::{Buffer, Edit};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Info,
    Hint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProviderId(pub u32);
impl ProviderId {
    pub const SYNTAX: Self = Self(0);
}

#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub range: Range<usize>,
    pub severity: Severity,
    pub message: String,
    pub source: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DiagnosticId(u64);

struct Entry {
    provider: ProviderId,
    id: DiagnosticId,
    diagnostic: Diagnostic,
}

#[derive(Default)]
pub struct Diagnostics {
    items: Vec<Entry>,
    next_id: u64,
}

#[derive(Clone, Copy)]
enum Bias {
    Start,
    End,
}

impl Diagnostics {
    pub fn set(&mut self, provider_id: ProviderId, mut items: Vec<Diagnostic>, buffer: &Buffer) {
        let snap = |offset: usize| {
            let offset = offset.min(buffer.len());
            if buffer.is_boundary(offset) {
                offset
            } else {
                buffer.prev_boundary(offset)
            }
        };
        for item in &mut items {
            let (a, b) = (snap(item.range.start), snap(item.range.end));
            item.range = a.min(b)..a.max(b);
        }
        let (mut previous, others): (Vec<Entry>, Vec<Entry>) = std::mem::take(&mut self.items)
            .into_iter()
            .partition(|entry| entry.provider == provider_id);
        self.items = others;

        let mut ids: Vec<Option<DiagnosticId>> = vec![None; items.len()];
        for matches in [same as fn(&Diagnostic, &Diagnostic) -> bool, similar] {
            for (item, id) in items.iter().zip(ids.iter_mut()) {
                if id.is_some() {
                    continue;
                }
                if let Some(found) = previous
                    .iter()
                    .position(|old| matches(&old.diagnostic, item))
                {
                    *id = Some(previous.swap_remove(found).id);
                }
            }
        }
        for (diagnostic, id) in items.into_iter().zip(ids) {
            let id = id.unwrap_or_else(|| {
                self.next_id += 1;
                DiagnosticId(self.next_id)
            });
            self.items.push(Entry {
                provider: provider_id,
                id,
                diagnostic,
            });
        }
        self.items.sort_by_key(|entry| entry.diagnostic.range.start);
    }

    pub fn clear(&mut self, provider_id: ProviderId) {
        self.items.retain(|entry| entry.provider != provider_id);
    }

    pub fn overlapping(
        &self,
        bytes: Range<usize>,
    ) -> impl Iterator<Item = (DiagnosticId, &Diagnostic)> {
        self.entries_overlapping(bytes)
            .map(|entry| (entry.id, &entry.diagnostic))
    }

    pub fn overlapping_by_provider(
        &self,
        bytes: Range<usize>,
    ) -> impl Iterator<Item = (ProviderId, &Diagnostic)> {
        self.entries_overlapping(bytes)
            .map(|entry| (entry.provider, &entry.diagnostic))
    }

    fn entries_overlapping(&self, bytes: Range<usize>) -> impl Iterator<Item = &Entry> {
        let end = self
            .items
            .partition_point(|entry| entry.diagnostic.range.start <= bytes.end);
        self.items[..end]
            .iter()
            .filter(move |entry| touches(&entry.diagnostic.range, &bytes))
    }

    pub fn iter(&self) -> impl Iterator<Item = &Diagnostic> {
        self.items.iter().map(|entry| &entry.diagnostic)
    }

    pub fn ids(&self) -> impl Iterator<Item = DiagnosticId> + '_ {
        self.items.iter().map(|entry| entry.id)
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn edit(&mut self, inverse: &Edit) {
        shift(
            self.items.iter_mut().map(|entry| &mut entry.diagnostic),
            inverse,
        );
    }
}

pub(crate) fn shift<'a>(items: impl IntoIterator<Item = &'a mut Diagnostic>, inverse: &Edit) {
    for item in items {
        item.range = shift_range(&item.range, inverse);
    }
}

pub(crate) fn shift_range(range: &Range<usize>, inverse: &Edit) -> Range<usize> {
    let old = inverse.start..inverse.start + inverse.text.len();
    let new_end = inverse.end;
    let shifted = if range.is_empty() {
        let at = map(range.start, &old, new_end, Bias::Start);
        at..at
    } else {
        map(range.start, &old, new_end, Bias::Start)..map(range.end, &old, new_end, Bias::End)
    };
    debug_assert!(shifted.start <= shifted.end);
    shifted
}

fn map(pos: usize, old: &Range<usize>, new_end: usize, bias: Bias) -> usize {
    match bias {
        Bias::Start if pos < old.start => pos,
        Bias::End if pos <= old.start => pos,
        _ if pos >= old.end => pos - old.end + new_end,
        Bias::Start => old.start,
        Bias::End => new_end,
    }
}

fn same(old: &Diagnostic, new: &Diagnostic) -> bool {
    old.range == new.range && old.severity == new.severity && old.message == new.message
}

fn similar(old: &Diagnostic, new: &Diagnostic) -> bool {
    old.severity == new.severity
        && old.message == new.message
        && old.range.start <= new.range.end
        && new.range.start <= old.range.end
}

fn touches(range: &Range<usize>, bytes: &Range<usize>) -> bool {
    if range.is_empty() {
        bytes.start <= range.start && range.start <= bytes.end
    } else {
        range.start < bytes.end && range.end > bytes.start
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINTER: ProviderId = ProviderId(1);

    fn diagnostic(range: Range<usize>) -> Diagnostic {
        Diagnostic {
            range,
            severity: Severity::Error,
            message: "bad".into(),
            source: None,
        }
    }

    fn with(text: &str, ranges: &[Range<usize>]) -> (Buffer, Diagnostics) {
        let buffer = Buffer::new(text);
        let mut diagnostics = Diagnostics::default();
        diagnostics.set(
            LINTER,
            ranges.iter().cloned().map(diagnostic).collect(),
            &buffer,
        );
        (buffer, diagnostics)
    }

    fn apply(
        buffer: &mut Buffer,
        diagnostics: &mut Diagnostics,
        start: usize,
        end: usize,
        text: &str,
    ) {
        let inverse = buffer
            .apply(Edit {
                start,
                end,
                text: text.into(),
            })
            .unwrap();
        diagnostics.edit(&inverse);
    }

    fn ranges(diagnostics: &Diagnostics) -> Vec<Range<usize>> {
        diagnostics.iter().map(|d| d.range.clone()).collect()
    }

    #[test]
    fn typing_before_shifts_and_after_keeps() {
        let (mut buffer, mut diagnostics) = with("let x = 1;", &[4..5]);
        apply(&mut buffer, &mut diagnostics, 0, 0, "pub ");
        assert_eq!(ranges(&diagnostics), [8..9]);
        apply(&mut buffer, &mut diagnostics, 9, 9, "yz");
        assert_eq!(ranges(&diagnostics), [8..9]);
        assert_eq!(buffer.text(8..9), "x");
    }

    #[test]
    fn insertion_at_the_start_is_outside_the_range() {
        let (mut buffer, mut diagnostics) = with("abc", &[1..2]);
        apply(&mut buffer, &mut diagnostics, 1, 1, "XX");
        assert_eq!(ranges(&diagnostics), [3..4]);
        assert_eq!(buffer.text(3..4), "b");
    }

    #[test]
    fn typing_inside_grows_the_range() {
        let (mut buffer, mut diagnostics) = with("abcdef", &[1..4]);
        apply(&mut buffer, &mut diagnostics, 2, 2, "XY");
        assert_eq!(ranges(&diagnostics), [1..6]);
        assert_eq!(buffer.text(1..6), "bXYcd");
    }

    #[test]
    fn replacing_across_an_edge_covers_the_replacement() {
        let (mut buffer, mut diagnostics) = with("abcdefgh", &[2..6]);
        apply(&mut buffer, &mut diagnostics, 0, 3, "Z");
        assert_eq!(ranges(&diagnostics), [0..4]);
        apply(&mut buffer, &mut diagnostics, 3, 6, "");
        assert_eq!(ranges(&diagnostics), [0..3]);
    }

    #[test]
    fn deleting_the_whole_range_collapses_it() {
        let (mut buffer, mut diagnostics) = with("abcdef", &[2..4]);
        apply(&mut buffer, &mut diagnostics, 1, 5, "");
        assert_eq!(ranges(&diagnostics), [1..1]);
    }

    #[test]
    fn empty_range_moves_past_text_typed_at_it() {
        let (mut buffer, mut diagnostics) = with("let x = 1", &[9..9]);
        apply(&mut buffer, &mut diagnostics, 9, 9, ";");
        assert_eq!(ranges(&diagnostics), [10..10]);
    }

    #[test]
    fn undo_restores_the_range() {
        let (mut buffer, mut diagnostics) = with("abcdef", &[3..5]);
        let inverse = buffer
            .apply(Edit {
                start: 0,
                end: 0,
                text: "XYZ".into(),
            })
            .unwrap();
        diagnostics.edit(&inverse);
        assert_eq!(ranges(&diagnostics), [6..8]);
        let redo = buffer.apply(inverse).unwrap();
        diagnostics.edit(&redo);
        assert_eq!(ranges(&diagnostics), [3..5]);
    }

    #[test]
    fn set_clamps_snaps_orders_and_sorts() {
        let (_, diagnostics) = with("aé😀", &[9..2, 99..120, 2..4, 0..1]);
        assert_eq!(ranges(&diagnostics), [0..1, 1..7, 1..3, 7..7]);
    }

    #[test]
    fn overlapping_finds_ranges_that_start_on_earlier_lines() {
        let (_, diagnostics) = with("ab\ncd\nef", &[1..7, 4..5, 6..7]);
        let on_line = |bytes: Range<usize>| -> Vec<Range<usize>> {
            diagnostics
                .overlapping(bytes)
                .map(|(_, d)| d.range.clone())
                .collect()
        };
        assert_eq!(on_line(0..2), [1..7]);
        assert_eq!(on_line(3..5), [1..7, 4..5]);
        assert_eq!(on_line(6..8), [1..7, 6..7]);
    }

    #[test]
    fn overlapping_includes_empty_ranges_at_either_end() {
        let (_, diagnostics) = with("ab\ncd", &[0..0, 2..2, 3..3]);
        let on_line = |bytes: Range<usize>| -> Vec<Range<usize>> {
            diagnostics
                .overlapping(bytes)
                .map(|(_, d)| d.range.clone())
                .collect()
        };
        assert_eq!(on_line(0..2), [0..0, 2..2]);
        assert_eq!(on_line(3..5), [3..3]);
    }

    #[test]
    fn providers_keep_their_own_diagnostics() {
        let (buffer, mut diagnostics) = with("abcdef", &[4..5]);
        diagnostics.set(ProviderId::SYNTAX, vec![diagnostic(0..1)], &buffer);
        assert_eq!(ranges(&diagnostics), [0..1, 4..5]);

        diagnostics.set(LINTER, vec![diagnostic(2..3)], &buffer);
        assert_eq!(ranges(&diagnostics), [0..1, 2..3]);

        diagnostics.clear(ProviderId::SYNTAX);
        assert_eq!(ranges(&diagnostics), [2..3]);
        diagnostics.set(LINTER, Vec::new(), &buffer);
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn edits_move_every_provider() {
        let (mut buffer, mut diagnostics) = with("abcdef", &[4..5]);
        diagnostics.set(ProviderId::SYNTAX, vec![diagnostic(1..2)], &buffer);
        apply(&mut buffer, &mut diagnostics, 0, 0, "XY");
        assert_eq!(ranges(&diagnostics), [3..4, 6..7]);
    }

    #[test]
    fn shift_maps_loose_diagnostics_like_stored_ones() {
        let mut buffer = Buffer::new("abcdef");
        let mut loose = [diagnostic(1..2), diagnostic(4..4)];
        let inverse = buffer
            .apply(Edit {
                start: 0,
                end: 3,
                text: "Z".into(),
            })
            .unwrap();
        shift(loose.iter_mut(), &inverse);
        let shifted: Vec<Range<usize>> = loose.iter().map(|d| d.range.clone()).collect();
        assert_eq!(shifted, [0..1, 2..2]);
    }

    fn ids(diagnostics: &Diagnostics) -> Vec<DiagnosticId> {
        diagnostics.ids().collect()
    }

    #[test]
    fn republishing_the_same_diagnostics_keeps_their_ids() {
        let (buffer, mut diagnostics) = with("abcdef", &[1..2, 4..5]);
        let before = ids(&diagnostics);
        diagnostics.set(LINTER, vec![diagnostic(4..5), diagnostic(1..2)], &buffer);
        assert_eq!(ids(&diagnostics), before);
    }

    #[test]
    fn a_grown_diagnostic_keeps_its_id_and_a_new_one_gets_a_fresh_id() {
        let (buffer, mut diagnostics) = with("abcdef", &[1..2]);
        let [old] = ids(&diagnostics)[..] else {
            panic!()
        };
        diagnostics.set(LINTER, vec![diagnostic(1..4), diagnostic(5..6)], &buffer);
        let now = ids(&diagnostics);
        assert_eq!(now[0], old);
        assert_ne!(now[1], old);
    }

    #[test]
    fn exact_matches_win_over_overlapping_ones() {
        let (buffer, mut diagnostics) = with("abcdefgh", &[2..4, 3..6]);
        let before = ids(&diagnostics);
        diagnostics.set(LINTER, vec![diagnostic(2..5), diagnostic(3..6)], &buffer);
        assert_eq!(ids(&diagnostics), before);
    }

    #[test]
    fn a_changed_message_is_a_new_diagnostic() {
        let (buffer, mut diagnostics) = with("abcdef", &[1..2]);
        let before = ids(&diagnostics);
        let mut changed = diagnostic(1..2);
        changed.message = "worse".into();
        diagnostics.set(LINTER, vec![changed], &buffer);
        assert_ne!(ids(&diagnostics), before);
    }
}
