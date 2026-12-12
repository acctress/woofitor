use gpui::{Context, Window};

use woofitor_core::LineEdit;

use super::EditorView;
use super::actions::{DuplicateLineDown, DuplicateLineUp, MoveLineDown, MoveLineUp};

impl EditorView {
    pub(super) fn duplicate_line_up(
        &mut self,
        _: &DuplicateLineUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.duplicate_lines(false, window, cx);
    }

    pub(super) fn duplicate_line_down(
        &mut self,
        _: &DuplicateLineDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.duplicate_lines(true, window, cx);
    }

    pub(super) fn move_line_up(
        &mut self,
        _: &MoveLineUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_lines(false, window, cx);
    }

    pub(super) fn move_line_down(
        &mut self,
        _: &MoveLineDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_lines(true, window, cx);
    }

    fn duplicate_lines(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let block = self.buffer().line_block(self.selection());
        let edit = self
            .buffer()
            .duplicate_lines(block, self.document.line_ending(), down);
        self.apply_line_edit(edit, window, cx);
    }

    fn move_lines(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let block = self.buffer().line_block(self.selection());
        if let Some(edit) = self
            .buffer()
            .move_lines(block, self.document.line_ending(), down)
        {
            self.apply_line_edit(edit, window, cx);
        }
    }

    fn apply_line_edit(
        &mut self,
        line_edit: LineEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (anchor, cursor) = (self.anchor, self.cursor);
        let edit = line_edit.edit;
        self.replace_as_one_step(edit.start..edit.end, &edit.text, cx);

        self.anchor = anchor.saturating_add_signed(line_edit.shift);
        self.move_to(
            cursor.saturating_add_signed(line_edit.shift),
            true,
            window,
            cx,
        );
        window.notify_text_input_changed(&self.focus_handle);
    }
}
