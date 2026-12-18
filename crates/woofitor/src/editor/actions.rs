use gpui::{Context, Div, InteractiveElement, Window, actions};

use std::ops::Range;

use super::EditorView;

actions!(
    editor,
    [
        Backspace,
        Delete,
        Enter,
        Left,
        Right,
        Up,
        Down,
        Home,
        End,
        Undo,
        Redo,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectHome,
        SelectEnd,
        SelectAll,
        Save,
        SaveAs,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        DeleteWordLeft,
        DeleteWordRight,
        Copy,
        Cut,
        Paste,
        DuplicateLineUp,
        DuplicateLineDown,
        MoveLineUp,
        MoveLineDown,
        ToggleLineNumbers,
        ToggleLineEnding,
        ShowHover,
        DismissPopups,
    ]
);

pub(super) fn register(root: Div, full: bool, cx: &mut Context<EditorView>) -> Div {
    let root = register_common(root, cx);
    if !full {
        return root;
    }
    root.on_action(cx.listener(EditorView::save))
        .on_action(cx.listener(EditorView::save_as))
        .on_action(cx.listener(EditorView::duplicate_line_up))
        .on_action(cx.listener(EditorView::duplicate_line_down))
        .on_action(cx.listener(EditorView::move_line_up))
        .on_action(cx.listener(EditorView::move_line_down))
        .on_action(cx.listener(EditorView::find))
        .on_action(cx.listener(EditorView::find_replace))
        .on_action(cx.listener(EditorView::find_next))
        .on_action(cx.listener(EditorView::find_previous))
        .on_action(cx.listener(EditorView::close_find))
        .on_action(cx.listener(EditorView::toggle_lightsaber))
        .on_action(cx.listener(EditorView::toggle_line_ending))
        .on_action(cx.listener(EditorView::show_hover_action))
        .on_action(cx.listener(EditorView::show_completions))
        .on_action(cx.listener(EditorView::completion_next))
        .on_action(cx.listener(EditorView::completion_previous))
        .on_action(cx.listener(EditorView::completion_page_down))
        .on_action(cx.listener(EditorView::completion_page_up))
        .on_action(cx.listener(EditorView::completion_accept))
        .on_action(cx.listener(EditorView::completion_dismiss))
        .on_action(cx.listener(EditorView::dismiss_popups))
}

fn register_common(root: Div, cx: &mut Context<EditorView>) -> Div {
    root.on_action(cx.listener(EditorView::backspace))
        .on_action(cx.listener(EditorView::delete))
        .on_action(cx.listener(EditorView::enter))
        .on_action(cx.listener(EditorView::left))
        .on_action(cx.listener(EditorView::right))
        .on_action(cx.listener(EditorView::up))
        .on_action(cx.listener(EditorView::down))
        .on_action(cx.listener(EditorView::home))
        .on_action(cx.listener(EditorView::end))
        .on_action(cx.listener(EditorView::undo))
        .on_action(cx.listener(EditorView::redo))
        .on_action(cx.listener(EditorView::select_left))
        .on_action(cx.listener(EditorView::select_right))
        .on_action(cx.listener(EditorView::select_up))
        .on_action(cx.listener(EditorView::select_down))
        .on_action(cx.listener(EditorView::select_home))
        .on_action(cx.listener(EditorView::select_end))
        .on_action(cx.listener(EditorView::select_all))
        .on_action(cx.listener(EditorView::word_left))
        .on_action(cx.listener(EditorView::word_right))
        .on_action(cx.listener(EditorView::select_word_left))
        .on_action(cx.listener(EditorView::select_word_right))
        .on_action(cx.listener(EditorView::delete_word_left))
        .on_action(cx.listener(EditorView::delete_word_right))
        .on_action(cx.listener(EditorView::copy))
        .on_action(cx.listener(EditorView::cut))
        .on_action(cx.listener(EditorView::paste))
}

impl EditorView {
    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        let sel = self.selection();
        let target = if sel.is_empty() {
            self.buffer().prev_boundary(self.cursor)
        } else {
            sel.start
        };
        self.move_to(target, false, window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        let sel = self.selection();
        let target = if sel.is_empty() {
            self.buffer().next_boundary(self.cursor)
        } else {
            sel.end
        };
        self.move_to(target, false, window, cx);
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        self.move_vertical(false, false, window, cx);
    }

    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        self.move_vertical(true, false, window, cx);
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(
            self.buffer().offset_at(self.cursor_line(), 0),
            false,
            window,
            cx,
        );
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        let end = self.buffer().offset_at(self.cursor_line(), usize::MAX);
        self.move_to(end, false, window, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.buffer().prev_boundary(self.cursor), true, window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.buffer().next_boundary(self.cursor), true, window, cx);
    }

    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        self.move_vertical(false, true, window, cx);
    }

    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        self.move_vertical(true, true, window, cx);
    }

    fn select_home(&mut self, _: &SelectHome, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(
            self.buffer().offset_at(self.cursor_line(), 0),
            true,
            window,
            cx,
        );
    }

    fn select_end(&mut self, _: &SelectEnd, window: &mut Window, cx: &mut Context<Self>) {
        let end = self.buffer().offset_at(self.cursor_line(), usize::MAX);
        self.move_to(end, true, window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.anchor = 0;
        self.move_to(self.buffer().len(), true, window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        let range = self.cursor..self.buffer().next_boundary(self.cursor);
        self.delete_selection_or(range, window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        let range = self.buffer().prev_boundary(self.cursor)..self.cursor;
        self.delete_selection_or(range, window, cx);
    }

    fn delete_word_left(
        &mut self,
        _: &DeleteWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.buffer().prev_word_start(self.cursor)..self.cursor;
        self.delete_selection_or(range, window, cx);
    }

    fn delete_word_right(
        &mut self,
        _: &DeleteWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.cursor..self.buffer().next_word_end(self.cursor);
        self.delete_selection_or(range, window, cx);
    }

    fn delete_selection_or(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sel = self.selection();
        if !sel.is_empty() {
            self.replace(sel, "", cx);
            window.notify_text_selection_changed(&self.focus_handle);
            return;
        }
        if range.is_empty() {
            return;
        }

        self.replace(range, "", cx);
        window.notify_text_input_changed(&self.focus_handle);
    }

    fn word_left(&mut self, _: &WordLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(
            self.buffer().prev_word_start(self.cursor),
            false,
            window,
            cx,
        );
    }

    fn word_right(&mut self, _: &WordRight, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.buffer().next_word_end(self.cursor), false, window, cx);
    }

    fn select_word_left(
        &mut self,
        _: &SelectWordLeft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_to(self.buffer().prev_word_start(self.cursor), true, window, cx);
    }

    fn select_word_right(
        &mut self,
        _: &SelectWordRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_to(self.buffer().next_word_end(self.cursor), true, window, cx);
    }

    fn enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        if self.single_line {
            cx.propagate();
            return;
        }
        self.replace(self.selection(), self.document.line_ending().as_str(), cx);
        window.notify_text_input_changed(&self.focus_handle);
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(Some(range)) = self.document.undo() {
            self.text_changed(cx);
            self.move_to(range.end, false, window, cx);
            window.notify_text_input_changed(&self.focus_handle);
        }
    }

    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(Some(range)) = self.document.redo() {
            self.text_changed(cx);
            self.move_to(range.end, false, window, cx);
            window.notify_text_input_changed(&self.focus_handle);
        }
    }

    fn toggle_line_ending(
        &mut self,
        _: &ToggleLineEnding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ending = self.document.line_ending().toggled();
        let text = self.buffer().to_string();
        let converted = ending.normalize(&text);
        let position = |offset: usize| {
            let line = self.buffer().line_col(offset).map_or(0, |(line, _)| line);
            (line, self.buffer().char_col(offset))
        };
        let (cursor, anchor) = (position(self.cursor), position(self.anchor));

        if converted != text {
            self.replace_as_one_step(0..text.len(), &converted, cx);
        }
        self.document.set_line_ending(ending);
        self.anchor = self.buffer().offset_at(anchor.0, anchor.1);
        self.move_to(
            self.buffer().offset_at(cursor.0, cursor.1),
            true,
            window,
            cx,
        );
        window.notify_text_input_changed(&self.focus_handle);
        cx.notify();
    }
}
