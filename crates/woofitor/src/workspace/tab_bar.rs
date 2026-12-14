use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div, px,
};

use super::Workspace;
use crate::settings::Settings;
use crate::ui::Tooltip;

impl Workspace {
    pub(super) fn render_tab_bar(
        &self,
        settings: &Settings,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = &settings.theme;
        let tabs = self.tabs.iter().enumerate().map(|(index, tab)| {
            let document = tab.editor.read(cx).document();
            let label = if document.is_dirty() {
                format!("*{}", document.name())
            } else {
                document.name()
            };
            let id = tab.editor.entity_id();
            let path = document
                .path()
                .map_or_else(|| document.name(), |p| p.display().to_string());

            let el = div()
                .id(("tab", id))
                .tooltip(Tooltip::text(path))
                .h_full()
                .flex()
                .items_center()
                .px(px(8.))
                .border_r_1()
                .border_color(theme.border)
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| this.activate(index, window, cx)));

            if index == self.active {
                el.text_color(theme.text)
            } else {
                let text = theme.text;
                el.text_color(theme.text_muted)
                    .hover(move |s| s.text_color(text))
            }
        });

        div()
            .id("tab-bar")
            .h(settings.font.line_height() + px(6.))
            .flex_none()
            .w_full()
            .flex()
            .overflow_x_scroll()
            .bg(theme.panel_bg)
            .border_b_1()
            .border_color(theme.border)
            .text_sm()
            .font_family(settings.font.family.clone())
            .children(tabs)
    }
}
