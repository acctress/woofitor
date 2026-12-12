use gpui::{
    Animation, AnimationExt, App, Bounds, Context, ElementInputHandler, EntityInputHandler,
    FocusHandle, Focusable, InteractiveElement, IntoElement, KeyBinding, ParentElement, Pixels,
    Point, Render, ScrollStrategy, Styled, TextRun, UTF16Selection, UniformListScrollHandle,
    Window, actions, canvas, div, ease_out_quint, font, px, rems, rgb, uniform_list,
};
use std::f32::consts::TAU;
use std::ops::Range;
use std::time::Duration;

use woofitor_core::history::History;
use woofitor_core::{Buffer, Edit};

actions!(
    editor,
    [
        Backspace, Delete, Enter, Left, Right, Up, Down, Home, End, Undo, Redo
    ]
);

pub struct EditorView {
    buffer: Buffer,
    focus_handle: FocusHandle,
    cursor: usize,
    history: History,
    goal_col: Option<usize>,
    caret: Caret,
    scroll: UniformListScrollHandle,
}

pub const FONT_FAMILY: &str = "FiraCode Nerd Font Mono";
const LINE_HEIGHT: Pixels = px(20.);

#[derive(Default)]
struct Caret {
    line: usize,
    x: Pixels,
    from_line: usize,
    from_x: Pixels,
    moves: usize,
}

impl EditorView {
    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn new(buffer: Buffer, cx: &mut Context<Self>) -> Self {
        Self {
            buffer,
            focus_handle: cx.focus_handle(),
            cursor: 0,
            history: History::default(),
            goal_col: None,
            caret: Caret::default(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        let edit = Edit {
            start: range.start,
            end: range.end,
            text: text.into(),
        };

        if self.history.apply(&mut self.buffer, edit).is_ok() {
            self.cursor = range.start + text.len();
            self.reveal_cursor();
            self.goal_col = None;
            cx.notify();
        }
    }

    fn move_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.cursor = offset;
        self.reveal_cursor();
        self.goal_col = None;
        self.history.break_group();
        cx.notify();
        window.notify_text_selection_changed(&self.focus_handle);
    }

    fn move_vertical(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (line, _) = self.buffer.line_col(self.cursor).unwrap_or((0, 0));
        let target = if down {
            line + 1
        } else {
            match line.checked_sub(1) {
                Some(l) => l,
                None => return,
            }
        };
        if target >= self.buffer.len_lines() {
            return;
        }

        let goal = self
            .goal_col
            .unwrap_or_else(|| self.buffer.char_col(self.cursor));
        self.move_to(self.buffer.offset_at(target, goal), window, cx);
        self.goal_col = Some(goal);
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.buffer.prev_boundary(self.cursor), window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.buffer.next_boundary(self.cursor), window, cx);
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        self.move_vertical(false, window, cx);
    }

    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        self.move_vertical(true, window, cx);
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        let (line, _) = self.buffer.line_col(self.cursor).unwrap_or((0, 0));
        self.move_to(self.buffer.offset_at(line, 0), window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        let (line, _) = self.buffer.line_col(self.cursor).unwrap_or((0, 0));
        self.move_to(self.buffer.offset_at(line, usize::MAX), window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        let range = self.cursor..self.buffer.next_boundary(self.cursor);
        if range.is_empty() {
            return;
        }

        self.replace(range, "", cx);
        window.notify_text_input_changed(&self.focus_handle);
    }

    fn enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        self.replace(self.cursor..self.cursor, "\n", cx);
        window.notify_text_input_changed(&self.focus_handle);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        let range = self.buffer.prev_boundary(self.cursor)..self.cursor;
        if range.is_empty() {
            return;
        }

        self.replace(range, "", cx);
        window.notify_text_input_changed(&self.focus_handle);
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(Some(range)) = self.history.undo(&mut self.buffer) {
            self.move_to(range.end, window, cx);
            window.notify_text_input_changed(&self.focus_handle);
        }
    }

    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(Some(range)) = self.history.redo(&mut self.buffer) {
            self.move_to(range.end, window, cx);
            window.notify_text_input_changed(&self.focus_handle);
        }
    }

    fn reveal_cursor(&self) {
        let (line, _) = self.buffer.line_col(self.cursor).unwrap_or((0, 0));
        self.scroll.scroll_to_item(line, ScrollStrategy::Nearest);
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.buffer.from_utf16(r.start)..self.buffer.from_utf16(r.end)
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.buffer.to_utf16(r.start)..self.buffer.to_utf16(r.end)
    }
}

impl EntityInputHandler for EditorView {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        adjusted_range.replace(self.range_to_utf16(&range));
        Some(self.buffer.text(range))
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let c = self.buffer.to_utf16(self.cursor);
        Some(UTF16Selection {
            range: c..c,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .unwrap_or(self.cursor..self.cursor);
        self.replace(range, text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace_text_in_range(range_utf16, new_text, window, cx);
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        None
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.buffer.to_utf16(self.buffer.len()))
    }
}

impl Focusable for EditorView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for EditorView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let focus = self.focus_handle.clone();

        div()
            .track_focus(&self.focus_handle)
            .key_context("Editor")
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::enter))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .relative()
            .size_full()
            .bg(rgb(0x151515))
            .text_sm()
            .text_color(rgb(0xefefef))
            .font_family(FONT_FAMILY)
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(
                uniform_list(
                    "lines",
                    self.buffer.len_lines(),
                    cx.processor(|this, range: Range<usize>, window, _cx| {
                        let (cursor_line, cursor_col) =
                            this.buffer.line_col(this.cursor).unwrap_or((0, 0));

                        range
                            .map(|i| {
                                let text = this.buffer.line(i).unwrap_or_default();
                                let row = div().h(LINE_HEIGHT).w_full().whitespace_nowrap();

                                if i == cursor_line {
                                    let run = TextRun {
                                        len: text.len(),
                                        font: font(FONT_FAMILY),
                                        color: rgb(0xefefef).into(),
                                        background_color: None,
                                        underline: None,
                                        strikethrough: None,
                                    };
                                    let font_size = rems(0.875).to_pixels(window.rem_size());
                                    let x = window
                                        .text_system()
                                        .shape_line(text.clone().into(), font_size, &[run], None)
                                        .x_for_index(cursor_col.min(text.len()));
                                    if i != this.caret.line || x != this.caret.x {
                                        this.caret = Caret {
                                            line: i,
                                            x,
                                            from_line: this.caret.line,
                                            from_x: this.caret.x,
                                            moves: this.caret.moves + 1,
                                        };
                                    }
                                    row.relative()
                                        .bg(rgb(0x202020))
                                        .child(text)
                                        .child(cursor_bar(&this.caret))
                                } else {
                                    row.child(text)
                                }
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .size_full(),
            )
    }
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some("Editor")),
        KeyBinding::new("delete", Delete, Some("Editor")),
        KeyBinding::new("enter", Enter, Some("Editor")),
        KeyBinding::new("left", Left, Some("Editor")),
        KeyBinding::new("right", Right, Some("Editor")),
        KeyBinding::new("up", Up, Some("Editor")),
        KeyBinding::new("down", Down, Some("Editor")),
        KeyBinding::new("home", Home, Some("Editor")),
        KeyBinding::new("end", End, Some("Editor")),
        KeyBinding::new("ctrl-z", Undo, Some("Editor")),
        KeyBinding::new("ctrl-y", Redo, Some("Editor")),
        KeyBinding::new("ctrl-shift-z", Redo, Some("Editor")),
    ]);
}

fn cursor_bar(caret: &Caret) -> impl IntoElement {
    let (from_x, to_x) = (caret.from_x, caret.x);
    let from_dy = LINE_HEIGHT * (caret.from_line as f32 - caret.line as f32);

    div()
        .absolute()
        .top_0()
        .left(to_x)
        .w(px(2.))
        .h_full()
        .child(div().size_full().bg(rgb(0xefefef)).with_animation(
            ("cursor-blink", caret.moves),
            Animation::new(Duration::from_millis(1060)).repeat(),
            |bar, t| bar.opacity(((t * TAU).cos() * 1.5 + 0.5).clamp(0., 1.)),
        ))
        .with_animation(
            ("cursor-move", caret.moves),
            Animation::new(Duration::from_millis(90)).with_easing(ease_out_quint()),
            move |bar, t| {
                bar.left(from_x + (to_x - from_x) * t)
                    .top(from_dy * (1. - t))
            },
        )
}
