use gpui::prelude::FluentBuilder;
use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    div,
};

use super::Workspace;
use crate::icons::ICON_FONT;
use crate::settings::{Edge, Settings};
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
            let icon = settings.ui.tab_bar.icons.then(|| {
                let icon = settings.icons.for_path(document.path());
                div()
                    .font_family(ICON_FONT)
                    .text_color(
                        theme
                            .accent(icon.color.as_deref())
                            .unwrap_or(theme.text_muted),
                    )
                    .child(icon.glyph.clone())
            });
            let path = document
                .path()
                .map_or_else(|| document.name(), |p| p.display().to_string());

            let el = div()
                .id(("tab", id))
                .tooltip(Tooltip::text(path))
                .h_full()
                .flex()
                .items_center()
                .gap(settings.ui.space(1.5))
                .px(settings.ui.space(2.))
                .border_r_1()
                .border_color(theme.border)
                .children(icon)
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
            .h(settings.font.line_height() + settings.ui.tab_bar.padding)
            .flex_none()
            .w_full()
            .flex()
            .overflow_x_scroll()
            .bg(theme.panel_bg)
            .map(|bar| match settings.layout.tab_bar {
                Edge::Bottom => bar.border_t_1(),
                Edge::Top | Edge::Hidden => bar.border_b_1(),
            })
            .border_color(theme.border)
            .text_size(settings.ui.text_normal)
            .font_family(settings.font.family.clone())
            .children(tabs)
    }
}
