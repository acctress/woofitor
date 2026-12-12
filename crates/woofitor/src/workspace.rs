use gpui::{
    Animation, AnimationExt, App, AppContext, Context, Div, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, Styled, Window, actions, div,
    ease_out_quint, px, rgb,
};
use std::time::Duration;

use woofitor_core::Buffer;

use crate::editor::EditorView;
use crate::status_bar::StatusBar;

actions!(workspace, [ToggleExplorer, ToggleGit]);

const PANEL_WIDTH: f32 = 240.;

#[derive(Clone, Copy, PartialEq)]
enum Panel {
    Explorer,
    Git,
}

struct Slot {
    panel: Panel,
    open: bool,
    from: f32,
    to: f32,
    anim: usize,
}

pub struct Workspace {
    editor: Entity<EditorView>,
    status_bar: Entity<StatusBar>,
    slots: Vec<Slot>,
    column_from: f32,
    column_anim: usize,
    anims: usize,
}

impl Workspace {
    pub fn new(buffer: Buffer, cx: &mut Context<Self>) -> Self {
        let editor = cx.new(|cx| EditorView::new(buffer, cx));
        let status_bar = cx.new(|cx| StatusBar::new(editor.clone(), cx));
        Self {
            editor,
            status_bar,
            slots: Vec::new(),
            column_from: 0.,
            column_anim: 0,
            anims: 0,
        }
    }

    fn column_open(&self) -> bool {
        self.slots.iter().any(|s| s.open)
    }

    fn toggle_panel(&mut self, panel: Panel, cx: &mut Context<Self>) {
        self.slots.retain(|s| s.open);
        let was_open = self.column_open();
        self.anims += 1;

        if let Some(i) = self.slots.iter().position(|s| s.panel == panel) {
            let last = self.slots.len() == 1;
            let slot = &mut self.slots[i];
            slot.open = false;
            slot.from = 1.;
            slot.to = if last { 1. } else { 0. };
            slot.anim = self.anims;
        } else {
            self.slots.push(Slot {
                panel,
                open: true,
                from: if was_open { 0. } else { 1. },
                to: 1.,
                anim: self.anims,
            });
        }

        self.column_from = if was_open { PANEL_WIDTH } else { 0. };
        self.column_anim = self.anims;
        cx.notify();
    }
}

impl Focusable for Workspace {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl Render for Workspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let slots = self.slots.iter().enumerate().map(|(i, slot)| {
            let (from, to) = (slot.from, slot.to);
            panel_view(slot.panel).with_animation(
                ("panel", slot.anim),
                animation(),
                move |el, t| {
                    let grow = from + (to - from) * t;
                    let el = el.flex_grow(grow);
                    if i > 0 && grow > 0.01 {
                        el.border_t_1()
                    } else {
                        el
                    }
                },
            )
        });

        let (from, to) = (
            self.column_from,
            if self.column_open() { PANEL_WIDTH } else { 0. },
        );
        let column = div()
            .h_full()
            .flex_none()
            .overflow_hidden()
            .flex()
            .flex_col()
            .border_color(rgb(0x212121))
            .bg(rgb(0x181818))
            .children(slots)
            .with_animation(
                ("panel-column", self.column_anim),
                animation(),
                move |el, t| {
                    let width = from + (to - from) * t;
                    let el = el.w(px(width));
                    if width >= 1. { el.border_r_1() } else { el }
                },
            );

        div()
            .size_full()
            .flex()
            .flex_col()
            .on_action(
                cx.listener(|this, _: &ToggleExplorer, _, cx| {
                    this.toggle_panel(Panel::Explorer, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ToggleGit, _, cx| this.toggle_panel(Panel::Git, cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(column)
                    .child(div().flex_1().min_w_0().h_full().child(self.editor.clone())),
            )
            .child(self.status_bar.clone())
    }
}

fn animation() -> Animation {
    Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint())
}

fn panel_view(panel: Panel) -> Div {
    let content = match panel {
        Panel::Explorer => div()
            .p(px(8.))
            .text_lg()
            .text_color(rgb(0xefefef))
            .child("explorer"),
        Panel::Git => div()
            .p(px(8.))
            .text_lg()
            .text_color(rgb(0xefefef))
            .child("git"),
    };

    div()
        .flex_basis(px(0.))
        .min_h_0()
        .overflow_hidden()
        .border_color(rgb(0x212121))
        .child(content.w(px(PANEL_WIDTH)).h_full())
}
