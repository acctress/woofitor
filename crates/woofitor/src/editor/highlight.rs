use gpui::Rgba;
use std::ops::Range;
use tree_sitter::{Node, QueryCursor, StreamingIterator};

use woofitor_core::Syntax;

use super::EditorView;
use crate::theme::Theme;

#[derive(Default)]
pub(super) struct SyntaxSpans {
    spans: Vec<(Range<usize>, Rgba)>,
}

impl SyntaxSpans {
    pub(super) fn for_line(&self, line: Range<usize>) -> Vec<(Range<usize>, Rgba)> {
        let first = self.spans.partition_point(|(r, _)| r.end <= line.start);
        self.spans[first..]
            .iter()
            .take_while(|(r, _)| r.start < line.end)
            .map(|(r, color)| {
                let start = r.start.max(line.start) - line.start;
                let end = r.end.min(line.end) - line.start;
                (start..end, *color)
            })
            .filter(|(r, _)| r.start < r.end)
            .collect()
    }
}

impl EditorView {
    pub(super) fn syntax_spans(&self, bytes: Range<usize>, theme: &Theme) -> SyntaxSpans {
        let tree = self.document.syntax().and_then(Syntax::tree);
        let (Some(grammar), Some(tree)) = (&self.grammar, tree) else {
            return SyntaxSpans::default();
        };

        let query = &grammar.highlights;
        let colors: Vec<Option<Rgba>> = query
            .capture_names()
            .iter()
            .map(|name| theme.syntax_color(name))
            .collect();

        let buffer = self.buffer();
        let mut cursor = QueryCursor::new();
        cursor.set_byte_range(bytes);
        let mut captures = cursor.captures(query, tree.root_node(), |node: Node| {
            buffer.chunks_in(node.byte_range())
        });

        let mut found = Vec::new();
        while let Some((m, i)) = captures.next() {
            let capture = m.captures()[*i];
            if let Some(color) = colors[capture.index as usize] {
                found.push((capture.node.byte_range(), m.pattern_index, color));
            }
        }

        SyntaxSpans {
            spans: flatten(found),
        }
    }
}

fn flatten(mut captures: Vec<(Range<usize>, usize, Rgba)>) -> Vec<(Range<usize>, Rgba)> {
    captures.sort_by(|a, b| {
        a.0.start
            .cmp(&b.0.start)
            .then(b.0.end.cmp(&a.0.end))
            .then(a.1.cmp(&b.1))
    });
    captures.dedup_by(|next, kept| next.0 == kept.0);

    let mut spans = Vec::new();
    let mut stack: Vec<(usize, Rgba)> = Vec::new();
    let mut pos = 0;
    for (range, _, color) in captures {
        close_until(&mut stack, &mut spans, &mut pos, range.start);
        if let Some(&(_, outer)) = stack.last() {
            emit(&mut spans, pos..range.start, outer);
        }
        pos = pos.max(range.start);
        let end = stack
            .last()
            .map_or(range.end, |&(outer_end, _)| range.end.min(outer_end));
        stack.push((end, color));
    }
    close_until(&mut stack, &mut spans, &mut pos, usize::MAX);
    spans
}

fn close_until(
    stack: &mut Vec<(usize, Rgba)>,
    spans: &mut Vec<(Range<usize>, Rgba)>,
    pos: &mut usize,
    limit: usize,
) {
    while let Some(&(end, color)) = stack.last() {
        if end > limit {
            break;
        }
        emit(spans, *pos..end, color);
        *pos = (*pos).max(end);
        stack.pop();
    }
}

fn emit(spans: &mut Vec<(Range<usize>, Rgba)>, range: Range<usize>, color: Rgba) {
    if range.start >= range.end {
        return;
    }
    match spans.last_mut() {
        Some((last, last_color)) if last.end == range.start && *last_color == color => {
            last.end = range.end;
        }
        _ => spans.push((range, color)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::rgb;

    fn red() -> Rgba {
        rgb(0xff0000)
    }
    fn green() -> Rgba {
        rgb(0x00ff00)
    }
    fn blue() -> Rgba {
        rgb(0x0000ff)
    }

    #[test]
    fn nested_span_overrides_outer_and_outer_resumes() {
        let spans = flatten(vec![(0..10, 0, red()), (3..5, 1, green())]);
        assert_eq!(spans, vec![(0..3, red()), (3..5, green()), (5..10, red())]);
    }

    #[test]
    fn identical_ranges_keep_earliest_pattern() {
        let spans = flatten(vec![(2..6, 4, green()), (2..6, 1, red())]);
        assert_eq!(spans, vec![(2..6, red())]);
    }

    #[test]
    fn adjacent_spans_with_same_color_merge() {
        let spans = flatten(vec![(0..2, 0, red()), (2..4, 0, red()), (4..6, 0, blue())]);
        assert_eq!(spans, vec![(0..4, red()), (4..6, blue())]);
    }

    #[test]
    fn deeply_nested_and_disjoint_spans() {
        let spans = flatten(vec![
            (0..12, 0, red()),
            (2..8, 1, green()),
            (4..6, 2, blue()),
            (14..16, 3, blue()),
        ]);
        assert_eq!(
            spans,
            vec![
                (0..2, red()),
                (2..4, green()),
                (4..6, blue()),
                (6..8, green()),
                (8..12, red()),
                (14..16, blue()),
            ]
        );
    }

    #[test]
    fn for_line_clips_to_line() {
        let spans = SyntaxSpans {
            spans: vec![(0..4, red()), (6..14, green()), (20..22, blue())],
        };
        assert_eq!(
            spans.for_line(5..12),
            vec![(1..7, green())]
        );
        assert_eq!(spans.for_line(14..20), vec![]);
    }
}
