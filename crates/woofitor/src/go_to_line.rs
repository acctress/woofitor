use gpui::{
    App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Render, Styled, Subscription,
    WeakEntity, Window, actions, div,
};

use crate::editor::{EditorView, ViewState};
use crate::settings::Settings;
use crate::workspace::{ModalView, Workspace};

actions!(go_to_line, [Toggle, Confirm, Cancel]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Position {
    line: usize,
    col: Option<usize>,
}

fn parse_position(text: &str) -> Option<Position> {
    let text = text.trim();
    let (line, col) = match text.split_once(':') {
        Some((line, col)) => (line, Some(col)),
        None => (text, None),
    };
    let number = |s: &str| s.trim().parse::<usize>().ok().filter(|&n| n > 0);
    let line = number(line)?;
    let col = match col {
        Some(col) if !col.trim().is_empty() => Some(number(col)?),
        _ => None,
    };
    Some(Position { line, col })
}

pub struct GoToLine {
    editor: WeakEntity<EditorView>,
    query: Entity<EditorView>,
    original: ViewState,
    current: (usize, usize),
    line_count: usize,
    done: bool,
    _subscription: Subscription,
}

impl EventEmitter<DismissEvent> for GoToLine {}

impl GoToLine {
    fn new(editor: &Entity<EditorView>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(EditorView::single_line);
        let _subscription = cx.observe_in(&query, window, |this, _, window, cx| {
            this.preview(window, cx)
        });
        let view = editor.read(cx);
        Self {
            editor: editor.downgrade(),
            query,
            original: view.view_state(),
            current: view.cursor_position(),
            line_count: view.line_count(),
            done: false,
            _subscription,
        }
    }

    fn position(&self, cx: &App) -> Option<Position> {
        parse_position(&self.query.read(cx).text())
    }

    fn preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.done {
            return;
        }
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        match self.position(cx) {
            Some(position) => editor.update(cx, |editor, cx| {
                editor.go_to(
                    position.line - 1,
                    position.col.map_or(0, |c| c - 1),
                    window,
                    cx,
                )
            }),
            None => editor.update(cx, |editor, cx| {
                editor.restore_view_state(&self.original, window, cx)
            }),
        }
        cx.notify();
    }

    fn confirm(&mut self, _: &Confirm, _window: &mut Window, cx: &mut Context<Self>) {
        if self.done || self.position(cx).is_none() {
            return;
        }
        self.done = true;
        cx.emit(DismissEvent);
    }

    fn hint(&self, cx: &App) -> String {
        let (line, col) = self.current;
        let text = self.query.read(cx).text();
        if text.trim().is_empty() {
            return format!(
                "Current line {} of {}, column {}. Type a line between 1 and {}.",
                line + 1,
                self.line_count,
                col + 1,
                self.line_count
            );
        }
        match self.position(cx) {
            Some(Position { line, col: None }) if line > self.line_count => {
                format!("Go to the last line, {}", self.line_count)
            }
            Some(Position { line, col: None }) => format!("Go to line {line}"),
            Some(Position {
                line,
                col: Some(col),
            }) => format!("Go to line {}, column {col}", line.min(self.line_count)),
            None => "Type a line number, optionally followed by :column".into(),
        }
    }
}

impl ModalView for GoToLine {
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.done {
            self.done = true;
            if let Some(editor) = self.editor.upgrade() {
                editor.update(cx, |editor, cx| {
                    editor.restore_view_state(&self.original, window, cx)
                });
            }
        }
        cx.emit(DismissEvent);
    }
}

impl Focusable for GoToLine {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query.focus_handle(cx)
    }
}

impl Render for GoToLine {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = cx.global::<Settings>().clone();
        let theme = &settings.theme;
        let ui = &settings.ui;
        div()
            .key_context("GoToLine")
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(|this, _: &Cancel, window, cx| this.dismiss(window, cx)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(ui.go_to_line.width)
            .flex()
            .flex_col()
            .bg(theme.panel_bg)
            .border_1()
            .border_color(theme.border)
            .rounded(ui.radius)
            .shadow_lg()
            .overflow_hidden()
            .cursor_default()
            .text_size(ui.text_normal)
            .text_color(theme.text)
            .child(
                div()
                    .h(settings.font.line_height() + ui.space(3.))
                    .px(ui.space(2.5))
                    .py(ui.space(1.5))
                    .border_b_1()
                    .border_color(theme.border)
                    .bg(theme.editor_bg)
                    .child(self.query.clone()),
            )
            .child(
                div()
                    .px(ui.space(2.5))
                    .py(ui.space(1.5))
                    .text_size(ui.text_small)
                    .text_color(theme.text_muted)
                    .child(self.hint(cx)),
            )
    }
}

pub fn toggle(
    workspace: &mut Workspace,
    editor: Entity<EditorView>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    workspace.toggle_modal(window, cx, |window, cx| GoToLine::new(&editor, window, cx));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: usize, col: Option<usize>) -> Option<Position> {
        Some(Position { line, col })
    }

    #[test]
    fn parses_line_and_optional_column() {
        assert_eq!(parse_position("42"), at(42, None));
        assert_eq!(parse_position(" 42 "), at(42, None));
        assert_eq!(parse_position("42:7"), at(42, Some(7)));
        assert_eq!(parse_position("42 : 7"), at(42, Some(7)));
        assert_eq!(parse_position("42:"), at(42, None));
    }

    #[test]
    fn rejects_bad_positions() {
        for bad in ["", "0", "-3", "abc", "4x", ":7", "42:0", "42:x", "1:2:3"] {
            assert_eq!(parse_position(bad), None, "{bad:?}");
        }
    }
}
