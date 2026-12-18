use gpui::{
    Anchor, AnyElement, Bounds, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    Size, StatefulInteractiveElement, Styled, anchored, deferred, div, point,
};

use crate::settings::Settings;

pub(super) struct Popup {
    pub id: ElementId,
    pub target: Bounds<Pixels>,
    pub min_width: Pixels,
    pub max: Size<Pixels>,
}

pub(super) fn panel(id: ElementId, settings: &Settings) -> gpui::Stateful<gpui::Div> {
    let theme = &settings.theme;
    let ui = &settings.ui;
    div()
        .id(id)
        .occlude()
        .bg(theme.panel_bg)
        .border_1()
        .border_color(theme.border)
        .rounded(ui.radius)
        .shadow_lg()
        .overflow_hidden()
        .text_color(theme.text)
}

pub(super) fn popup(popup: Popup, settings: &Settings, body: impl IntoElement) -> AnyElement {
    let body = panel(popup.id, settings)
        .min_w(popup.min_width.min(popup.max.width))
        .max_w(popup.max.width)
        .max_h(popup.max.height)
        .overflow_y_scroll()
        .child(body);
    deferred(
        anchored()
            .attach(popup.target, Anchor::BottomLeft)
            .anchor(Anchor::TopLeft)
            .offset(point(Pixels::ZERO, settings.ui.space(0.5)))
            .snap_to_window_with_margin(settings.ui.space(2.))
            .child(body),
    )
    .with_priority(1)
    .into_any_element()
}
