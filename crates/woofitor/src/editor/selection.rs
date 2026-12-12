use gpui::{
    Animation, AnimationExt, IntoElement, ParentElement, Pixels, Rgba, Styled, div, ease_out_quint,
    px,
};
use std::ops::Range;
use std::time::Duration;

use super::caret::{Caret, caret_slide};

#[derive(Debug, PartialEq)]
pub(super) struct LineSpan {
    pub start: usize,
    pub end: usize,
    pub past_end: bool,
    pub first: bool,
}

pub(super) fn line_span(
    sel: &Range<usize>,
    line_start: usize,
    line_end: usize,
) -> Option<LineSpan> {
    if sel.is_empty() {
        return None;
    }

    let start = sel.start.max(line_start);
    let end = sel.end.min(line_end);
    let past_end = sel.start <= line_end && sel.end > line_end;
    (start < end || past_end).then(|| LineSpan {
        start: start - line_start,
        end: end - line_start,
        past_end,
        first: sel.start >= line_start,
    })
}

pub(super) struct SelectionEdge {
    pub at_right: bool,
    pub from_x: Pixels,
    pub to_x: Pixels,
    pub moves: usize,
}

impl SelectionEdge {
    pub fn at_caret(caret: &Caret, at_right: bool) -> Self {
        Self {
            at_right,
            from_x: caret.from_x,
            to_x: caret.x,
            moves: caret.moves,
        }
    }
}

pub(super) fn selection_rect(
    left: Pixels,
    right: Pixels,
    span: &LineSpan,
    edge: Option<SelectionEdge>,
    fade_anim: usize,
    color: Rgba,
) -> impl IntoElement {
    let rect = div()
        .absolute()
        .top_0()
        .h_full()
        .left(left)
        .w(right - left)
        .bg(color);
    let rect = if span.first {
        rect.rounded_t(px(4.))
    } else {
        rect
    };
    let rect = if span.past_end {
        rect
    } else {
        rect.rounded_b(px(4.))
    };

    let rect = match edge {
        None => rect.into_any_element(),
        Some(edge) => rect
            .with_animation(
                ("selection-edge", edge.moves),
                caret_slide(),
                move |el, t| {
                    let x = edge.from_x + (edge.to_x - edge.from_x) * t;
                    let non_negative = |w: Pixels| if w < Pixels::ZERO { Pixels::ZERO } else { w };
                    if edge.at_right {
                        el.w(non_negative(x - left))
                    } else {
                        el.left(x).w(non_negative(right - x))
                    }
                },
            )
            .into_any_element(),
    };

    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(rect)
        .with_animation(
            ("selection-fade", fade_anim),
            Animation::new(Duration::from_millis(120)).with_easing(ease_out_quint()),
            |el, t| el.opacity(t),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(start: usize, end: usize, past_end: bool, first: bool) -> Option<LineSpan> {
        Some(LineSpan {
            start,
            end,
            past_end,
            first,
        })
    }

    #[test]
    fn empty_selection_has_no_span() {
        assert_eq!(line_span(&(4..4), 0, 10), None);
    }

    #[test]
    fn selection_inside_one_line() {
        assert_eq!(line_span(&(2..5), 0, 10), span(2, 5, false, true));
    }

    #[test]
    fn selection_across_lines() {
        assert_eq!(line_span(&(3..15), 0, 10), span(3, 10, true, true));
        assert_eq!(line_span(&(3..15), 11, 20), span(0, 4, false, false));
    }

    #[test]
    fn empty_line_inside_selection_is_selected() {
        assert_eq!(line_span(&(5..15), 11, 11), span(0, 0, true, false));
    }

    #[test]
    fn lines_outside_selection_have_no_span() {
        assert_eq!(line_span(&(11..15), 0, 10), None);
        assert_eq!(line_span(&(0..5), 11, 20), None);
    }
}
