mod actions;
mod caret;
mod clipboard;
mod completion;
mod file;
mod find;
mod highlight;
mod hover;
mod input;
mod lines;
mod mouse;
mod popup;
mod rows;
mod selection;
mod squiggle;
mod syntax;

use gpui::{
    App, ContentMask, Context, ElementInputHandler, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyContext, MouseButton, ParentElement, Pixels, Point, Render,
    ScrollStrategy, StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, bounds,
    canvas, div, fill, point, px, size, uniform_list,
};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use woofitor_core::{Buffer, Diagnostic, Document, Edit, ProviderId};

use crate::documents::{DocumentEvent, DocumentId};
use crate::find_bar::FindBar;
use crate::languages::Grammar;
use crate::settings::Settings;
use caret::{Caret, Saber};

pub use actions::{Enter, ToggleLineEnding, ToggleLineNumbers};

pub struct ViewState {
    anchor: usize,
    cursor: usize,
    scroll: Point<Pixels>,
}

pub struct EditorView {
    id: DocumentId,
    document: Document,
    focus_handle: FocusHandle,
    cursor: usize,
    anchor: usize,
    had_selection: bool,
    selection_anim: usize,
    goal_col: Option<usize>,
    caret: Caret,
    lightsaber: bool,
    gutter_width: Pixels,
    scroll: UniformListScrollHandle,
    drag: mouse::Drag,
    single_line: bool,
    highlights: Vec<Range<usize>>,
    find_bar: Option<Entity<FindBar>>,
    grammar: Option<Arc<Grammar>>,
    code_parser: Option<tree_sitter::Parser>,
    births: squiggle::Births,
    hover: hover::Hover,
    completion: Option<completion::Completion>,
}

impl gpui::EventEmitter<DocumentEvent> for EditorView {}

impl gpui::EventEmitter<crate::documents::PathChanged> for EditorView {}

impl EditorView {
    pub fn new(document: Document, cx: &mut Context<Self>) -> Self {
        Self {
            id: DocumentId::next(),
            document,
            focus_handle: cx.focus_handle(),
            cursor: 0,
            anchor: 0,
            had_selection: false,
            selection_anim: 0,
            goal_col: None,
            caret: Caret::default(),
            lightsaber: false,
            gutter_width: px(0.),
            scroll: UniformListScrollHandle::new(),
            drag: mouse::Drag::default(),
            single_line: false,
            highlights: Vec::new(),
            find_bar: None,
            grammar: None,
            code_parser: None,
            births: squiggle::Births::default(),
            hover: hover::Hover::default(),
            completion: None,
        }
    }

    pub fn single_line(cx: &mut Context<Self>) -> Self {
        Self {
            single_line: true,
            ..Self::new(Document::new(), cx)
        }
    }

    pub fn text(&self) -> String {
        self.buffer().to_string()
    }

    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_as_one_step(0..self.buffer().len(), text, cx);
        self.select_range(0..self.buffer().len(), window, cx);
    }

    pub fn selected_range(&self) -> Range<usize> {
        self.selection()
    }

    pub fn select_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.buffer().is_boundary(range.start) || !self.buffer().is_boundary(range.end) {
            return;
        }
        self.anchor = range.start;
        self.move_to(range.end, true, window, cx);
    }

    pub fn replace_range(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        self.replace_as_one_step(range, text, cx);
    }

    pub fn set_highlights(&mut self, highlights: Vec<Range<usize>>, cx: &mut Context<Self>) {
        self.highlights = highlights;
        cx.notify();
    }

    pub fn line_count(&self) -> usize {
        self.buffer().len_lines()
    }

    pub fn cursor_position(&self) -> (usize, usize) {
        let line = self.cursor_line();
        (line, self.buffer().char_col(self.cursor))
    }

    pub fn go_to(&mut self, line: usize, col: usize, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.buffer().offset_at(line, col);
        self.move_to(offset, false, window, cx);
        self.scroll
            .scroll_to_item(self.cursor_line(), ScrollStrategy::Center);
    }

    pub fn view_state(&self) -> ViewState {
        ViewState {
            anchor: self.anchor,
            cursor: self.cursor,
            scroll: self.scroll.0.borrow().base_handle.offset(),
        }
    }

    pub fn restore_view_state(
        &mut self,
        state: &ViewState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.buffer().is_boundary(state.anchor) || !self.buffer().is_boundary(state.cursor) {
            return;
        }
        self.anchor = state.anchor;
        self.cursor = state.cursor;
        self.goal_col = None;
        self.scroll.0.borrow().base_handle.set_offset(state.scroll);
        cx.notify();
        window.notify_text_selection_changed(&self.focus_handle);
    }

    pub fn document(&self) -> &Document {
        &self.document
    }

    pub fn id(&self) -> DocumentId {
        self.id
    }

    pub fn opened_event(&self, language: Option<gpui::SharedString>) -> DocumentEvent {
        DocumentEvent::Opened {
            id: self.id,
            path: self.document.path().map(Into::into),
            language,
            text: self.document.buffer().clone(),
            revision: self.document.revision(),
        }
    }

    pub fn track(&mut self, provider: ProviderId) {
        self.document.track(provider);
    }

    pub fn untrack(&mut self, provider: ProviderId, cx: &mut Context<Self>) {
        self.document.untrack(provider);
        cx.notify();
    }

    pub fn set_diagnostics(
        &mut self,
        provider: ProviderId,
        revision: Option<u64>,
        items: Vec<Diagnostic>,
        cx: &mut Context<Self>,
    ) {
        let revision = revision.unwrap_or(self.document.revision());
        if self.document.set_diagnostics(provider, revision, items) {
            cx.notify();
        }
    }

    fn text_changed(&mut self, cx: &mut Context<Self>) {
        self.reparse(cx);
        for (revision, inverse, text) in self.document.take_changes() {
            cx.emit(DocumentEvent::Changed {
                id: self.id,
                revision,
                inverse,
                text,
            });
        }
    }

    fn buffer(&self) -> &Buffer {
        self.document.buffer()
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }

    fn cursor_line(&self) -> usize {
        self.buffer()
            .line_col(self.cursor)
            .map_or(0, |(line, _)| line)
    }

    fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        let joined;
        let text = if self.single_line && text.contains(['\n', '\r']) {
            joined = text.replace("\r\n", " ").replace(['\n', '\r'], " ");
            joined.as_str()
        } else {
            text
        };
        let edit = Edit {
            start: range.start,
            end: range.end,
            text: text.into(),
        };

        if self.document.apply(edit).is_ok() {
            self.dismiss_hover(cx);
            self.cursor = range.start + text.len();
            self.anchor = self.cursor;
            self.reveal_cursor();
            self.goal_col = None;
            self.text_changed(cx);
            self.refilter_completion(cx);
            cx.notify();
        }
    }

    fn apply_group(
        &mut self,
        edits: Vec<Edit>,
        cursor: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.document.apply_group(edits).is_err() {
            return;
        }
        self.dismiss_hover(cx);
        self.cursor = cursor.min(self.buffer().len());
        self.anchor = self.cursor;
        self.reveal_cursor();
        self.goal_col = None;
        self.text_changed(cx);
        cx.notify();
        window.notify_text_selection_changed(&self.focus_handle);
    }

    fn replace_as_one_step(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        self.document.break_group();
        self.replace(range, text, cx);
        self.document.break_group();
    }

    fn move_to(
        &mut self,
        offset: usize,
        select: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let moved = offset != self.cursor;
        if moved {
            self.dismiss_hover(cx);
        }
        self.cursor = offset;
        if !select {
            self.anchor = offset;
        }
        if moved {
            self.refilter_completion(cx);
        }

        self.reveal_cursor();
        self.goal_col = None;
        self.document.break_group();
        cx.notify();
        window.notify_text_selection_changed(&self.focus_handle);
    }

    fn move_vertical(
        &mut self,
        down: bool,
        select: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = self.cursor_line();
        let target = if down {
            line + 1
        } else {
            match line.checked_sub(1) {
                Some(l) => l,
                None => return,
            }
        };
        if target >= self.buffer().len_lines() {
            return;
        }

        let goal = self
            .goal_col
            .unwrap_or_else(|| self.buffer().char_col(self.cursor));
        self.move_to(self.buffer().offset_at(target, goal), select, window, cx);
        self.goal_col = Some(goal);
    }

    fn current_line_layer(&self, settings: &Settings) -> Option<impl IntoElement + use<>> {
        if self.single_line || !settings.editor.highlight_current_line {
            return None;
        }
        let line = self.cursor_line() as f32;
        let line_height = settings.font.line_height();
        let color = settings.theme.cursor_line_bg;
        let scroll = self.scroll.clone();
        let layer = canvas(
            |_, _, _| {},
            move |area, _, window, _| {
                let offset = scroll.0.borrow().base_handle.offset();
                let top = area.top() + offset.y + line_height * line;
                let band = bounds(point(area.left(), top), size(area.size.width, line_height));
                window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                    window.paint_quad(fill(band, color))
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        Some(layer)
    }

    fn reveal_cursor(&self) {
        self.scroll
            .scroll_to_item(self.cursor_line(), ScrollStrategy::Nearest);
    }
}

impl Focusable for EditorView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for EditorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = cx.global::<Settings>().clone();
        let entity = cx.entity();
        let focus = self.focus_handle.clone();
        let popup_open = self.hover.is_shown();
        let mut context = KeyContext::default();
        context.add("Editor");
        context.set(
            "mode",
            if self.single_line {
                "single_line"
            } else {
                "full"
            },
        );
        if popup_open {
            context.add("popup");
        }
        if self.completion_visible() {
            context.add("completion");
        }

        let root = div()
            .track_focus(&self.focus_handle)
            .key_context(context)
            .relative()
            .size_full()
            .cursor_text()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| this.dismiss_hover(cx)),
            )
            .on_mouse_move(cx.listener(Self::hover_move))
            .on_scroll(cx.listener(|this, _, _, cx| this.dismiss_hover(cx)))
            .bg(settings.theme.editor_bg)
            .text_size(settings.font.size)
            .text_color(settings.theme.text)
            .font_family(settings.font.family.clone());

        actions::register(root, !self.single_line, cx)
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        Self::listen_for_drag(&entity, window);
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(
                div()
                    .id("hover-area")
                    .absolute()
                    .size_full()
                    .on_hover(cx.listener(|this, hovered: &bool, window, cx| {
                        if !*hovered {
                            this.hover_left(window, cx);
                        }
                    })),
            )
            .children(self.current_line_layer(&settings))
            .child(
                uniform_list(
                    "lines",
                    self.buffer().len_lines(),
                    cx.processor(|this, range: Range<usize>, window, cx| {
                        let settings = cx.global::<Settings>().clone();
                        let now = cx.background_executor().now();
                        let trail = settings.animation.saber_trail;
                        let saber = this.lightsaber.then(|| Saber {
                            now,
                            trail: !cx.reduce_motion() && !trail.is_zero(),
                        });
                        this.caret.prune_trail(now, trail);
                        let fade = if cx.reduce_motion() {
                            Duration::ZERO
                        } else {
                            settings.animation.squiggle_fade
                        };
                        this.births.sync(this.document.diagnostics().ids(), now);
                        let rows = this.render_rows(range, &settings, saber, now, fade, window);
                        if this.caret.has_trail() || this.births.fading(now, fade) {
                            cx.on_next_frame(window, |_, _, cx| cx.notify());
                        }
                        rows
                    }),
                )
                .track_scroll(&self.scroll)
                .size_full(),
            )
            .children(self.shown_find_bar(cx))
            .children(self.hover_popup(window, cx))
            .children(self.completion_popup(window, cx))
    }
}
