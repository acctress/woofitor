use gpui::{
    Context, Entity, IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled,
    Subscription, Window, div, px, rgb,
};

use crate::editor::{EditorView, FONT_FAMILY};
use crate::ui::{icon_button, icons};
use crate::workspace::{ToggleExplorer, ToggleGit};

pub struct StatusBar {
    editor: Entity<EditorView>,
    _editor_changed: Subscription,
}

impl StatusBar {
    pub fn new(editor: Entity<EditorView>, cx: &mut Context<Self>) -> Self {
        let _editor_changed = cx.observe(&editor, |_, _, cx| cx.notify());
        Self {
            editor,
            _editor_changed,
        }
    }
}

impl Render for StatusBar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let editor = self.editor.read(cx);
        let buffer = editor.buffer();
        let (line, _) = buffer.line_col(editor.cursor()).unwrap_or((0, 0));
        let col = buffer.char_col(editor.cursor());

        div()
            .h(px(32.))
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .pr(px(8.))
            .pl(px(4.))
            .border_t_1()
            .border_color(rgb(0x212121))
            .bg(rgb(0x181818))
            .text_color(rgb(0x7f7f7f))
            .text_xs()
            .font_family(FONT_FAMILY)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        icon_button("explorer", icons::FILES).on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(ToggleExplorer), cx)
                        }),
                    )
                    .child(
                        icon_button("git", icons::GIT).on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(ToggleGit), cx)
                        }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(format!("{}:{}", line + 1, col + 1)),
            )
    }
}
