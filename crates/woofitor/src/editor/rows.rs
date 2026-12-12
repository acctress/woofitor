use gpui::prelude::FluentBuilder;
use gpui::{Div, ParentElement, Pixels, Rgba, ShapedLine, Styled, TextRun, Window, div, font, px};
use std::ops::Range;

use super::EditorView;
use super::caret::{Saber, cursor_bar, saber_blade, saber_trail};
use super::selection::{SelectionEdge, line_span, selection_rect};
use crate::settings::{FontSettings, Settings};

impl EditorView {
    pub(super) fn render_rows(
        &mut self,
        range: Range<usize>,
        settings: &Settings,
        saber: Option<Saber>,
        window: &mut Window,
    ) -> Vec<Div> {
        let cursor_line = self.cursor_line();
        let sel = self.selection();
        if !sel.is_empty() && !self.had_selection {
            self.selection_anim += 1;
        }
        self.had_selection = !sel.is_empty();
        self.gutter_width = self.measure_gutter(settings, window);

        range
            .clone()
            .map(|i| {
                let cursor = (i == cursor_line).then_some(CursorRow {
                    visible: &range,
                    saber,
                });
                let row = self.render_row(i, cursor, &sel, settings, window);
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

    fn measure_gutter(&self, settings: &Settings, window: &Window) -> Pixels {
        if self.single_line || !settings.editor.line_numbers {
            return px(0.);
        }
        let widest = self.buffer().len_lines().to_string();
        shape(&widest, &settings.font, settings.theme.text, window).width + GUTTER_PADDING * 2.
    }

    fn render_row(
        &mut self,
        line: usize,
        cursor: Option<CursorRow>,
        sel: &Range<usize>,
        settings: &Settings,
        window: &mut Window,
    ) -> Div {
        let theme = &settings.theme;
        let is_cursor_row = cursor.is_some();
        let text = self.buffer().line(line).unwrap_or_default();
        let line_start = self.buffer().offset_at(line, 0);
        let line_end = line_start + text.len();
        let span = line_span(sel, line_start, line_end);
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

        let row = div()
            .h(settings.font.line_height())
            .flex_1()
            .min_w_0()
            .whitespace_nowrap()
            .relative();

        if !is_cursor_row && span.is_none() && marks.is_empty() {
            return row.child(text);
        }

        let shaped = shape(&text, &settings.font, theme.text, window);
        if is_cursor_row {
            let col = (self.cursor - line_start).min(text.len());
            self.caret
                .move_to(line, shaped.x_for_index(col), cursor.and_then(|c| c.saber));
        }

        let mut row = if is_cursor_row && !self.single_line {
            row.bg(theme.cursor_line_bg)
        } else {
            row
        };
        for (start, end, active) in marks {
            let left = shaped.x_for_index(start);
            row = row.child(
                div()
                    .absolute()
                    .top_0()
                    .h_full()
                    .left(left)
                    .w(shaped.x_for_index(end) - left)
                    .rounded(px(3.))
                    .bg(if active {
                        theme.find_match_active
                    } else {
                        theme.find_match
                    }),
            );
        }
        if let Some(span) = span {
            let left = shaped.x_for_index(span.start);
            let right = shaped.x_for_index(span.end) + if span.past_end { px(6.) } else { px(0.) };
            let edge = is_cursor_row
                .then(|| SelectionEdge::at_caret(&self.caret, self.cursor >= self.anchor));
            row = row.child(selection_rect(
                left,
                right,
                &span,
                edge,
                self.selection_anim,
                theme.selection,
            ));
        }

        let line_height = settings.font.line_height();
        let glow = theme.cursor_glow.unwrap_or(theme.cursor);
        match cursor {
            None => row.child(text),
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
                ))
                .child(text)
                .child(saber_blade(&self.caret, line_height, glow)),
            Some(CursorRow { saber: None, .. }) => {
                row.child(text)
                    .child(cursor_bar(&self.caret, line_height, theme.cursor))
            }
        }
    }
}

const GUTTER_PADDING: Pixels = px(8.);

fn gutter(line: usize, current: bool, width: Pixels, settings: &Settings) -> Div {
    let theme = &settings.theme;
    div()
        .flex_none()
        .w(width)
        .h(settings.font.line_height())
        .flex()
        .justify_end()
        .pr(GUTTER_PADDING)
        .text_color(if current {
            theme.text
        } else {
            theme.text_muted
        })
        .child((line + 1).to_string())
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
        .shape_line(text.to_string().into(), font_settings.size(), &[run], None)
}
