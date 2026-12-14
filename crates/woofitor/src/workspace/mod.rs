use gpui::prelude::FluentBuilder;
use gpui::{
    Action, Animation, AnimationExt, AnyView, App, AppContext, BorrowAppContext, Context,
    DismissEvent, Div, Entity, EntityId, FocusHandle, Focusable, InteractiveElement, IntoElement,
    KeyContext, ManagedView, MouseButton, ParentElement, Render, Styled, Subscription, Window,
    actions, div, ease_out_quint, px,
};
use std::any::TypeId;
use std::rc::Rc;
use std::time::Duration;

use crate::editor::ToggleLineNumbers;
use crate::settings::{ConfigChange, ConfigWrite, Settings};
use crate::status_bar::StatusBar;
use crate::theme::Theme;
use crate::ui::shortcut_in_context;

mod tab_bar;
mod tabs;

use tabs::Tab;

actions!(workspace, [ToggleExplorer, ToggleGit]);

const PANEL_WIDTH: f32 = 240.;
const MODAL_FADE: Duration = Duration::from_millis(160);

#[derive(Clone, Copy, PartialEq)]
enum Panel {
    Explorer,
    Git,
}

type DismissFn = Rc<dyn Fn(&mut Window, &mut App)>;

pub trait ModalView: ManagedView {
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>);
}

struct Modal {
    view: AnyView,
    kind: TypeId,
    focus: FocusHandle,
    dismiss: DismissFn,
    restore: Option<FocusHandle>,
    open: bool,
    anim: usize,
    _subscription: Subscription,
}

struct Slot {
    panel: Panel,
    open: bool,
    from: f32,
    to: f32,
    anim: usize,
}

pub struct Workspace {
    focus_handle: FocusHandle,
    tabs: Vec<Tab>,
    active: usize,
    status_bar: Entity<StatusBar>,
    slots: Vec<Slot>,
    column_from: f32,
    column_anim: usize,
    anims: usize,
    modal: Option<Modal>,
}

impl Workspace {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            tabs: Vec::new(),
            active: 0,
            status_bar: cx.new(StatusBar::new),
            slots: Vec::new(),
            column_from: 0.,
            column_anim: 0,
            anims: 0,
            modal: None,
        }
    }

    pub fn toggle_modal<V: ModalView>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
    ) {
        if let Some(modal) = self.modal.as_ref().filter(|m| m.open) {
            let same = modal.kind == TypeId::of::<V>();
            let dismiss = modal.dismiss.clone();
            let id = modal.view.entity_id();
            dismiss(window, cx);
            self.close_modal(id, window, cx);
            if same {
                return;
            }
        }

        let restore = window.focused(cx);
        let view = cx.new(|cx| build(window, cx));
        let _subscription =
            cx.subscribe_in(&view, window, |this, view, _: &DismissEvent, window, cx| {
                this.close_modal(view.entity_id(), window, cx)
            });
        let weak = view.downgrade();
        let dismiss: DismissFn = Rc::new(move |window, cx| {
            weak.update(cx, |view, cx| view.dismiss(window, cx)).ok();
        });

        let focus = view.focus_handle(cx);
        window.focus(&focus, cx);
        self.anims += 1;
        self.modal = Some(Modal {
            view: view.into(),
            kind: TypeId::of::<V>(),
            focus,
            dismiss,
            restore,
            open: true,
            anim: self.anims,
            _subscription,
        });
        cx.notify();
    }

    pub fn has_modal<V: 'static>(&self) -> bool {
        self.modal
            .as_ref()
            .is_some_and(|m| m.open && m.kind == TypeId::of::<V>())
    }

    pub fn dismiss_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(modal) = self.modal.as_ref().filter(|m| m.open) else {
            return;
        };
        let (dismiss, id) = (modal.dismiss.clone(), modal.view.entity_id());
        dismiss(window, cx);
        self.close_modal(id, window, cx);
    }

    fn close_modal(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let fallback = self.focus_handle(cx);
        let Some(modal) = self
            .modal
            .as_mut()
            .filter(|m| m.open && m.view.entity_id() == id)
        else {
            return;
        };
        modal.open = false;
        self.anims += 1;
        modal.anim = self.anims;

        if modal.focus.contains_focused(window, cx) {
            window.focus(modal.restore.as_ref().unwrap_or(&fallback), cx);
        }

        let anim = modal.anim;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MODAL_FADE).await;
            this.update(cx, |this, cx| {
                if this
                    .modal
                    .as_ref()
                    .is_some_and(|m| !m.open && m.anim == anim)
                {
                    this.modal = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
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
        match self.tabs.get(self.active) {
            Some(tab) => tab.editor.focus_handle(cx),
            None => self.focus_handle.clone(),
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = cx.global::<Settings>().clone();
        let theme = settings.theme.clone();
        let slots = self.slots.iter().enumerate().map(|(i, slot)| {
            let (from, to) = (slot.from, slot.to);
            panel_view(slot.panel, &theme).with_animation(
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
            .border_color(theme.border)
            .bg(theme.panel_bg)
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

        let editor = match self.tabs.get(self.active) {
            Some(tab) => div().flex_1().min_h_0().child(tab.editor.clone()),
            None => empty_state(&settings, cx),
        };

        let editor_area = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .when(!self.tabs.is_empty(), |area| {
                area.child(self.render_tab_bar(&settings, cx))
            })
            .child(editor);

        div()
            .track_focus(&self.focus_handle)
            .key_context("Workspace")
            .size_full()
            .flex()
            .flex_col()
            .on_action(cx.listener(Self::new_file_action))
            .on_action(cx.listener(Self::open_action))
            .on_action(cx.listener(Self::close_tab_action))
            .on_action(cx.listener(Self::toggle_line_numbers))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::prev_tab))
            .on_action(
                cx.listener(|this, _: &ToggleExplorer, _, cx| {
                    this.toggle_panel(Panel::Explorer, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ToggleGit, _, cx| this.toggle_panel(Panel::Git, cx)))
            .on_action(
                cx.listener(|this, _: &crate::command_palette::Toggle, window, cx| {
                    crate::command_palette::toggle(this, window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &crate::theme_selector::Toggle, window, cx| {
                    crate::theme_selector::toggle(this, window, cx)
                }),
            )
            .when_some(
                self.tabs.get(self.active).map(|tab| tab.editor.clone()),
                |root, editor| {
                    root.on_action(cx.listener(
                        move |this, _: &crate::go_to_line::Toggle, window, cx| {
                            crate::go_to_line::toggle(this, editor.clone(), window, cx)
                        },
                    ))
                },
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(column)
                    .child(editor_area),
            )
            .child(self.status_bar.clone())
            .children(self.render_modal(cx))
    }
}

impl Workspace {
    fn toggle_line_numbers(
        &mut self,
        _: &ToggleLineNumbers,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on = cx.update_global::<Settings, _>(|settings, _| {
            settings.editor.line_numbers = !settings.editor.line_numbers;
            settings.editor.line_numbers
        });
        cx.refresh_windows();

        let write = ConfigWrite::new(ConfigChange::LineNumbers(on));
        cx.background_spawn(async move {
            if let Err(err) = write.save() {
                eprintln!("woofitor: couldn't save line numbers setting: {err}");
            }
        })
        .detach();
    }

    fn render_modal(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let modal = self.modal.as_ref()?;
        let open = modal.open;
        let overlay = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(64.));
        let overlay = if open {
            overlay.occlude().on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.dismiss_modal(window, cx)),
            )
        } else {
            overlay
        };

        Some(
            overlay.child(div().child(modal.view.clone()).with_animation(
                ("modal", modal.anim),
                Animation::new(MODAL_FADE).with_easing(ease_out_quint()),
                move |el, t| {
                    let shown = if open { t } else { 1. - t };
                    el.opacity(shown).mt(px(-12.) * (1. - shown))
                },
            )),
        )
    }
}

fn animation() -> Animation {
    Animation::new(Duration::from_millis(180)).with_easing(ease_out_quint())
}

fn empty_state(settings: &Settings, cx: &App) -> Div {
    let theme = &settings.theme;
    let mut workspace = KeyContext::default();
    workspace.add("Workspace");
    let contexts = [workspace];
    let hint = |label: &'static str, action: &dyn Action| {
        shortcut_in_context(action, &contexts, cx).map(|keys| {
            div()
                .flex()
                .justify_between()
                .gap(px(32.))
                .child(div().text_color(theme.text_muted).child(label))
                .child(div().text_color(theme.text).child(keys))
        })
    };

    let hints = [
        hint("New File", &tabs::NewFile),
        hint("Open File", &tabs::Open),
        hint("Command Palette", &crate::command_palette::Toggle),
    ];

    div()
        .flex_1()
        .bg(theme.editor_bg)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(24.))
        .font_family(settings.font.family.clone())
        .text_size(settings.font.size())
        .child(div().text_size(px(64.)).child("🐶"))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .children(hints.into_iter().flatten()),
        )
}

fn panel_view(panel: Panel, theme: &Theme) -> Div {
    let content = match panel {
        Panel::Explorer => div()
            .p(px(8.))
            .text_lg()
            .text_color(theme.text)
            .child("explorer"),
        Panel::Git => div()
            .p(px(8.))
            .text_lg()
            .text_color(theme.text)
            .child("git"),
    };

    div()
        .flex_basis(px(0.))
        .min_h_0()
        .overflow_hidden()
        .border_color(theme.border)
        .child(content.w(px(PANEL_WIDTH)).h_full())
}
