use gpui::{
    Action, Animation, AnimationExt, AnyView, App, AppContext, Context, Div, ElementId,
    InteractiveElement, IntoElement, KeyBinding, KeyContext, ParentElement, Render, SharedString,
    Stateful, Styled, Window, div, ease_out_quint, px,
};
use std::time::Duration;

use crate::settings::Settings;

pub mod icons {
    pub const FILES: &str = "\u{f07b}";
    pub const GIT: &str = "\u{f417}";
    pub const CLOSE: &str = "\u{f00d}";
    pub const ARROW_UP: &str = "\u{f062}";
    pub const ARROW_DOWN: &str = "\u{f063}";
}

pub fn icon_button(
    id: impl Into<ElementId>,
    icon: &'static str,
    settings: &Settings,
) -> Stateful<Div> {
    let theme = &settings.theme;
    let (hover_bg, hover_text) = (theme.hover_bg, theme.text);
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(24.))
        .rounded(px(6.))
        .text_lg()
        .font_family(settings.font.family.clone())
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).text_color(hover_text))
        .child(icon)
}

pub struct Tooltip {
    label: SharedString,
    shortcut: Option<String>,
}

impl Tooltip {
    pub fn text(
        label: impl Into<SharedString>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        let label = label.into();
        move |_, cx| {
            cx.new(|_| Tooltip {
                label: label.clone(),
                shortcut: None,
            })
            .into()
        }
    }

    pub fn for_action(
        label: &'static str,
        action: &dyn Action,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        let action = action.boxed_clone();
        move |_, cx| {
            let shortcut = shortcut_text(action.as_ref(), cx);
            cx.new(|_| Tooltip {
                label: label.into(),
                shortcut,
            })
            .into()
        }
    }
}

fn shortcut_text(action: &dyn Action, cx: &App) -> Option<String> {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    join_shortcuts(keymap.bindings_for_action(action), cx)
}

pub fn shortcut_in_context(
    action: &dyn Action,
    contexts: &[KeyContext],
    cx: &App,
) -> Option<String> {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    let reachable = keymap.bindings_for_action(action).filter(|binding| {
        let (winners, _) = keymap.bindings_for_input(binding.keystrokes(), contexts);
        winners
            .first()
            .is_some_and(|winner| winner.action().partial_eq(action))
    });
    join_shortcuts(reachable, cx)
}

fn join_shortcuts<'a>(
    bindings: impl DoubleEndedIterator<Item = &'a KeyBinding>,
    cx: &App,
) -> Option<String> {
    let os = cx.platform_info().os;
    let mut shortcuts: Vec<String> = Vec::new();
    for binding in bindings.rev() {
        let keys = binding
            .keystrokes()
            .iter()
            .map(|keystroke| keystroke.display(os).to_string())
            .collect::<Vec<_>>()
            .join(" ");
        if !shortcuts.contains(&keys) {
            shortcuts.push(keys);
        }
    }
    (!shortcuts.is_empty()).then(|| shortcuts.join(", "))
}

impl Render for Tooltip {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = cx.global::<Settings>();
        let theme = &settings.theme;
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(4.))
            .bg(theme.panel_bg)
            .border_1()
            .border_color(theme.border)
            .rounded(px(4.))
            .shadow_md()
            .text_xs()
            .font_family(settings.font.family.clone())
            .text_color(theme.text)
            .child(self.label.clone())
            .children(
                self.shortcut
                    .clone()
                    .map(|keys| div().text_color(theme.text_muted).child(keys)),
            )
            .with_animation(
                "tooltip",
                Animation::new(Duration::from_millis(120)).with_easing(ease_out_quint()),
                |tooltip, t| tooltip.opacity(t),
            )
    }
}
