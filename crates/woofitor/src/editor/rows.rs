use gpui::prelude::FluentBuilder;
use gpui::{
    Div, HighlightStyle, ParentElement, Pixels, Rgba, ShapedLine, Styled, StyledText, TextRun,
    Window, div, font, px,
};
use std::cmp::Reverse;
use std::ops::Range;
use std::time::{Duration, Instant};

use woofitor_core::Severity;

use super::EditorView;
use super::caret::{Saber, cursor_bar, saber_blade, saber_trail};
use super::highlight::SyntaxSpans;
use super::selection::{SelectionEdge, line_span, selection_rect};
use super::squiggle::{Squiggle, glows, waves};
use crate::settings::{FontSettings, Settings};

impl EditorView {
    pub(super) fn render_rows(
        &mut self,
        range: Range<usize>,
        settings: &Settings,
        saber: Option<Saber>,
        now: Instant,
        fade: Duration,
        window: &mut Window,
    ) -> Vec<Div> {
        let cursor_line = self.cursor_line();
        let sel = self.selection();
        if !sel.is_empty() && !self.had_selection {
            self.selection_anim += 1;
        }
        self.had_selection = !sel.is_empty();
        self.gutter_width = self.measure_gutter(settings, window);
        let visible = self.visible_bytes(&range);
        let frame = Frame {
            spans: self.syntax_spans(visible.clone(), &settings.theme),
            diagnostics: self
                .document
                .diagnostics()
                .overlapping(visible)
                .map(|(id, d)| {
                    (
                        d.range.clone(),
                        d.severity,
                        self.births.opacity(id, now, fade),
                    )
                })
                .collect(),
            selection: sel,
        };

        range
            .clone()
            .map(|i| {
                let cursor = (i == cursor_line).then_some(CursorRow {
                    visible: &range,
                    saber,
                });
                let row = self.render_row(i, cursor, &frame, settings, window);
                let numbered = self.gutter_width > px(0.);
                div()
                    .flex()
                    .w_full()
                    .when(numbered, |line| {
                        line.child(gutter(i, i == cursor_line, self.gutter_width, settings))
                    })
                    .child(row)
            })
            .collect()
    }

    fn visible_bytes(&self, range: &Range<usize>) -> Range<usize> {
        if range.is_empty() {
            return 0..0;
        }
        let buffer = self.buffer();
        let start = buffer.offset_at(range.start, 0);
        let end = buffer.line_range_at(buffer.offset_at(range.end - 1, 0)).end;
        start..end
    }

    fn measure_gutter(&self, settings: &Settings, window: &Window) -> Pixels {
        if self.single_line || !settings.editor.line_numbers {
            return px(0.);
        }
        let widest = self.buffer().len_lines().to_string();
        shape(&widest, &settings.font, settings.theme.text, window).width
            + settings.editor.gutter_padding
            + settings.editor.gutter_gap
    }

    fn render_row(
        &mut self,
        line: usize,
        cursor: Option<CursorRow>,
        frame: &Frame,
        settings: &Settings,
        window: &mut Window,
    ) -> Div {
        let theme = &settings.theme;
        let is_cursor_row = cursor.is_some();
        let text = self.buffer().line(line).unwrap_or_default();
        let line_start = self.buffer().offset_at(line, 0);
        let line_end = line_start + text.len();
        let sel = &frame.selection;
        let span = line_span(sel, line_start, line_end);
        let colors = frame.spans.for_line(line_start..line_end);
        let squiggled = squiggles(&frame.diagnostics, line_start, &text);
        let first = self.highlights.partition_point(|r| r.end <= line_start);
        let marks: Vec<(usize, usize, bool)> = self.highlights[first..]
            .iter()
            .take_while(|r| r.start < line_end)
            .map(|r| {
                (
                    r.start.max(line_start) - line_start,
                    r.end.min(line_end) - line_start,
                    r == sel,
                )
            })
            .filter(|(start, end, _)| start < end)
            .collect();

        let mut row = div()
            .h(settings.font.line_height())
            .flex_1()
            .min_w_0()
            .whitespace_nowrap()
            .relative();

        if !is_cursor_row && span.is_none() && marks.is_empty() && squiggled.is_empty() {
            return row.child(line_text(text, colors));
        }

        let shaped = shape(&text, &settings.font, theme.text, window);
        if is_cursor_row {
            let col = (self.cursor - line_start).min(text.len());
            self.caret
                .move_to(line, shaped.x_for_index(col), cursor.and_then(|c| c.saber));
        }

        for (start, end, active) in marks {
            let left = shaped.x_for_index(start);
            row = row.child(
                div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .left(left)
                    .w(shaped.x_for_index(end) - left)
                    .rounded(settings.editor.match_radius)
                    .bg(if active {
                        theme.find_match_active
                    } else {
                        theme.find_match
                    }),
            );
        }
        if let Some(span) = span {
            let left = shaped.x_for_index(span.start);
            let right = shaped.x_for_index(span.end)
                + if span.past_end {
                    settings.editor.selection_newline_width
                } else {
                    px(0.)
                };
            let edge = is_cursor_row
                .then(|| SelectionEdge::at_caret(&self.caret, self.cursor >= self.anchor));
            row = row.child(selection_rect(
                left,
                right,
                &span,
                edge,
                self.selection_anim,
                settings,
            ));
        }

        let line_height = settings.font.line_height();
        let squiggle_style = settings.editor.squiggle;
        let shapes: Vec<Squiggle> = squiggled
            .into_iter()
            .map(|(range, severity, opacity)| {
                let color = theme.severity(severity);
                Squiggle {
                    left: shaped.x_for_index(range.start),
                    right: shaped.x_for_index(range.end),
                    color: Rgba {
                        a: color.a * opacity,
                        ..color
                    },
                }
            })
            .collect();
        row = row.children(glows(&shapes, line_height, &squiggle_style));
        let wave = (!shapes.is_empty()).then(|| waves(shapes, squiggle_style));

        let trail = settings.animation.saber_trail;
        let glow = theme.cursor_glow.unwrap_or(theme.cursor);
        match cursor {
            None => row.child(line_text(text, colors)).children(wave),
            Some(CursorRow {
                visible,
                saber: Some(saber),
            }) => row
                .children(saber_trail(
                    &self.caret,
                    visible,
                    saber.now,
                    line_height,
                    glow,
                    trail,
                ))
                .child(line_text(text, colors))
                .children(wave)
                .child(saber_blade(&self.caret, settings, glow)),
            Some(CursorRow { saber: None, .. }) => row
                .child(line_text(text, colors))
                .children(wave)
                .child(cursor_bar(&self.caret, settings, theme.cursor)),
        }
    }
}

fn gutter(line: usize, current: bool, width: Pixels, settings: &Settings) -> Div {
    let theme = &settings.theme;
    div()
        .flex_none()
        .w(width)
        .h(settings.font.line_height())
        .pl(settings.editor.gutter_padding)
        .text_color(if current {
            theme.text
        } else {
            theme.text_muted
        })
        .child((line + 1).to_string())
}

fn squiggles(
    diagnostics: &[(Range<usize>, Severity, f32)],
    line_start: usize,
    text: &str,
) -> Vec<(Range<usize>, Severity, f32)> {
    let line_end = line_start + text.len();
    let mut found: Vec<(Range<usize>, Severity, f32)> = diagnostics
        .iter()
        .filter(|(range, _, _)| {
            if range.is_empty() {
                line_start <= range.start && range.start <= line_end
            } else {
                range.start < line_end && range.end > line_start
            }
        })
        .filter_map(|(range, severity, opacity)| {
            let start = range.start.max(line_start) - line_start;
            let end = range.end.min(line_end) - line_start;
            let local = if start < end {
                start..end
            } else if let Some(c) = text[start..].chars().next() {
                start..start + c.len_utf8()
            } else {
                let c = text[..start].chars().next_back()?;
                start - c.len_utf8()..start
            };
            Some((local, *severity, *opacity))
        })
        .collect();
    found.sort_by_key(|(_, severity, _)| Reverse(*severity));
    found
}

fn line_text(text: String, colors: Vec<(Range<usize>, Rgba)>) -> StyledText {
    StyledText::new(text).with_highlights(colors.into_iter().map(|(range, color)| {
        (
            range,
            HighlightStyle {
                color: Some(color.into()),
                ..Default::default()
            },
        )
    }))
}

struct Frame {
    selection: Range<usize>,
    spans: SyntaxSpans,
    diagnostics: Vec<(Range<usize>, Severity, f32)>,
}

#[derive(Clone, Copy)]
struct CursorRow<'a> {
    visible: &'a Range<usize>,
    saber: Option<Saber>,
}

pub(super) fn shape(
    text: &str,
    font_settings: &FontSettings,
    color: Rgba,
    window: &Window,
) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: font(font_settings.family.clone()),
        color: color.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };

    window
        .text_system()
        .shape_line(text.to_string().into(), font_settings.size, &[run], None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squiggles_clip_widen_and_put_errors_last() {
        let diagnostics = [
            (2..12, Severity::Warning, 1.),
            (4..4, Severity::Info, 1.),
            (10..10, Severity::Hint, 0.5),
            (4..6, Severity::Error, 1.),
            (20..25, Severity::Error, 1.),
        ];
        assert_eq!(
            squiggles(&diagnostics, 0, "let é"),
            [
                (4..6, Severity::Info, 1.),
                (2..6, Severity::Warning, 1.),
                (4..6, Severity::Error, 1.),
            ]
        );
        assert_eq!(
            squiggles(&diagnostics, 7, "abc"),
            [(2..3, Severity::Hint, 0.5), (0..3, Severity::Warning, 1.)]
        );
        assert!(squiggles(&[(3..3, Severity::Error, 1.)], 3, "").is_empty());
    }
}
