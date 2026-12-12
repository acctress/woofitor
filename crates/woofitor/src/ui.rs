use gpui::{Div, ElementId, InteractiveElement, ParentElement, Stateful, Styled, div, px, rgb};

use crate::editor::FONT_FAMILY;

pub mod icons {
    pub const FILES: &str = "\u{f07b}";
    pub const GIT: &str = "\u{f417}";
}

pub fn icon_button(id: impl Into<ElementId>, icon: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(24.))
        .rounded(px(6.))
        .text_lg()
        .font_family(FONT_FAMILY)
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x2a2a2a)).text_color(rgb(0xefefef)))
        .child(icon)
}
