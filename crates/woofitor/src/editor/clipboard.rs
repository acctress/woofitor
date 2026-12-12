use gpui::{ClipboardItem, Context, Window};
use std::ops::Range;

use super::EditorView;
use super::actions::{Copy, Cut, Paste};

const WHOLE_LINE: &str = "woofitor:whole-line";

impl EditorView {
    pub(super) fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        let sel = self.selection();
        let item = if sel.is_empty() {
            self.whole_line_item(self.buffer().line_range_at(self.cursor))
        } else {
            ClipboardItem::new_string(self.buffer().text(sel))
        };
        cx.write_to_clipboard(item);
    }

    pub(super) fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        let sel = self.selection();
        if !sel.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.buffer().text(sel.clone())));
            self.replace_as_one_step(sel, "", cx);
            window.notify_text_input_changed(&self.focus_handle);
            return;
        }

        let line = self.buffer().line_range_at(self.cursor);
        if line.is_empty() && self.buffer().is_empty() {
            return;
        }
        cx.write_to_clipboard(self.whole_line_item(line.clone()));

        let removed = if line.end == self.buffer().len() && line.start > 0 {
            self.buffer().prev_boundary(line.start)..line.end
        } else {
            line
        };
        let col = self.buffer().char_col(self.cursor);
        self.replace_as_one_step(removed.clone(), "", cx);

        let line_now = self.buffer().line_col(removed.start).map_or(0, |(l, _)| l);
        let target = self.buffer().offset_at(line_now, col);
        self.move_to(target, false, window, cx);
        window.notify_text_input_changed(&self.focus_handle);
    }

    pub(super) fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let read = cx.read_from_clipboard_async();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(item)) = read.await else {
                return;
            };
            let Some(text) = item.text() else {
                return;
            };
            let whole_line = item.metadata().is_some_and(|m| m == WHOLE_LINE);

            this.update_in(cx, |this, window, cx| {
                let text = this.document.line_ending().normalize(&text);
                let sel = this.selection();
                if whole_line && sel.is_empty() {
                    let cursor = this.cursor;
                    let line_start = this.buffer().line_range_at(cursor).start;
                    this.replace_as_one_step(line_start..line_start, &text, cx);
                    this.move_to(cursor + text.len(), false, window, cx);
                } else {
                    this.replace_as_one_step(sel, &text, cx);
                }
                window.notify_text_input_changed(&this.focus_handle);
            })
            .ok();
        })
        .detach();
    }

    fn whole_line_item(&self, line: Range<usize>) -> ClipboardItem {
        let mut text = self.buffer().text(line);
        if !text.ends_with('\n') {
            text.push_str(self.document.line_ending().as_str());
        }
        ClipboardItem::new_string_with_metadata(text, WHOLE_LINE.into())
    }
}
