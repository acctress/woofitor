use gpui::{
    Context, Entity, IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled,
    Subscription, Window, div, px,
};

use crate::editor::EditorView;
use crate::settings::Settings;
use crate::ui::{Tooltip, icon_button, icons};
use crate::workspace::{ToggleExplorer, ToggleGit};

pub struct StatusBar {
    editor: Option<(Entity<EditorView>, Subscription)>,
}

impl StatusBar {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self { editor: None }
    }

    pub fn set_editor(&mut self, editor: Option<Entity<EditorView>>, cx: &mut Context<Self>) {
        self.editor = editor.map(|editor| {
            let changed = cx.observe(&editor, |_, _, cx| cx.notify());
            (editor, changed)
        });
        cx.notify();
    }
}

impl Render for StatusBar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = cx.global::<Settings>().clone();
        let theme = &settings.theme;
        let info = self.editor.as_ref().map(|(editor, _)| {
            let editor = editor.read(cx);
            let document = editor.document();
            let buffer = document.buffer();

            let (line, _) = buffer.line_col(editor.cursor()).unwrap_or((0, 0));
            let col = buffer.char_col(editor.cursor());

            let name = if document.is_dirty() {
                format!("{} ●", document.name())
            } else {
                document.name()
            };

            (
                name,
                document.line_ending().to_string(),
                format!("{}:{}", line + 1, col + 1),
            )
        });

        div()
            .h(px(32.))
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .pr(px(8.))
            .pl(px(4.))
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.panel_bg)
            .text_color(theme.text_muted)
            .text_xs()
            .font_family(settings.font.family.clone())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        icon_button("explorer", icons::FILES, &settings)
                            .tooltip(Tooltip::for_action("Toggle Explorer", &ToggleExplorer))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(ToggleExplorer), cx)
                            }),
                    )
                    .child(
                        icon_button("git", icons::GIT, &settings)
                            .tooltip(Tooltip::for_action("Toggle Git", &ToggleGit))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(ToggleGit), cx)
                            }),
                    ),
            )
            .child(
                div().flex().items_center().gap(px(12.)).children(
                    info.into_iter()
                        .flat_map(|(name, le, position)| [name, le, position]),
                ),
            )
    }
}
