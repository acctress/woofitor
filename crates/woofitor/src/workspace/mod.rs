use gpui::prelude::FluentBuilder;
use gpui::{
    Action, Animation, AnyView, App, AppContext, BorrowAppContext, Context, DismissEvent, Div,
    Entity, EntityId, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyContext,
    ManagedView, MouseButton, ParentElement, Pixels, Render, Styled, Subscription, Window, actions,
    div, ease_out_quint, px,
};
use std::any::TypeId;
use std::rc::Rc;
use std::time::Duration;

use crate::editor::ToggleLineNumbers;
use crate::plugins::{GlobalPlugins, PluginEvent};
use crate::project::Project;
use crate::settings::{ConfigChange, ConfigWrite, Edge, Settings, Side};
use crate::status_bar::StatusBar;
use crate::ui::{animate, shortcut_in_context};

mod tab_bar;
mod tabs;

use tabs::Tab;

actions!(workspace, [ToggleExplorer, ToggleGit]);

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
    project: Option<Entity<Project>>,
    _plugins: Subscription,
}

impl Workspace {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let plugins = cx.global::<GlobalPlugins>().0.clone();
        let _plugins = cx.subscribe(&plugins, |this, plugins, event: &PluginEvent, cx| {
            this.plugin_event(plugins, event, cx)
        });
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
            project: None,
            _plugins,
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
        let fade = cx.global::<Settings>().animation.modal;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(fade).await;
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

        self.column_from = if was_open { 1. } else { 0. };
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
        let panel_motion = settings.animation.panel;
        let slots = self.slots.iter().enumerate().map(|(i, slot)| {
            let (from, to) = (slot.from, slot.to);
            animate(
                panel_view(slot.panel, &settings),
                ("panel", slot.anim),
                motion(panel_motion),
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

        let layout = &settings.layout;
        let (from, to) = (self.column_from, if self.column_open() { 1. } else { 0. });
        let panel_width = settings.ui.panel.width;
        let panel_side = layout.panels;

        let column = animate(
            div()
                .h_full()
                .flex_none()
                .overflow_hidden()
                .flex()
                .flex_col()
                .border_color(theme.border)
                .bg(theme.panel_bg)
                .children(slots),
            ("panel-column", self.column_anim),
            motion(panel_motion),
            move |el, t| {
                let width = panel_width * (from + (to - from) * t);
                let el = el.w(width);
                match panel_side {
                    _ if width < px(1.) => el,
                    Side::Left => el.border_r_1(),
                    Side::Right => el.border_l_1(),
                }
            },
        );

        let editor = match self.tabs.get(self.active) {
            Some(tab) => div().flex_1().min_h_0().child(tab.editor.clone()),
            None => empty_state(&settings, self.project.is_some(), cx),
        };

        let tab_bar = (!self.tabs.is_empty() && layout.tab_bar != Edge::Hidden)
            .then(|| self.render_tab_bar(&settings, cx));
        let editor_area = div().flex_1().min_w_0().h_full().flex().flex_col();
        let editor_area = match layout.tab_bar {
            Edge::Bottom => editor_area.child(editor).children(tab_bar),
            Edge::Top | Edge::Hidden => editor_area.children(tab_bar).child(editor),
        };

        let main = div().flex_1().min_h_0().flex();
        let main = match layout.panels {
            Side::Left => main.child(column).child(editor_area),
            Side::Right => main.child(editor_area).child(column),
        };

        let status_bar = self.status_bar.clone();
        let (above, below) = match layout.status_bar {
            Edge::Top => (Some(status_bar), None),
            Edge::Bottom => (None, Some(status_bar)),
            Edge::Hidden => (None, None),
        };

        div()
            .track_focus(&self.focus_handle)
            .key_context("Workspace")
            .size_full()
            .flex()
            .flex_col()
            .on_action(cx.listener(Self::new_file_action))
            .on_action(cx.listener(Self::open_action))
            .on_action(cx.listener(Self::open_folder_action))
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
            .when_some(self.project.clone(), |root, project| {
                root.on_action(cx.listener(
                    move |this, _: &crate::quick_open::Toggle, window, cx| {
                        crate::quick_open::toggle(this, project.clone(), window, cx)
                    },
                ))
            })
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
            .children(above)
            .child(main)
            .children(below)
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
        let settings = cx.global::<Settings>();
        let lift = settings.ui.space(3.);
        let fade = settings.animation.modal;
        let overlay = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .justify_center()
            .items_start()
            .pt(settings.ui.modal.top_offset);
        let overlay = if open {
            overlay.occlude().on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.dismiss_modal(window, cx)),
            )
        } else {
            overlay
        };

        Some(overlay.child(animate(
            div().child(modal.view.clone()),
            ("modal", modal.anim),
            motion(fade),
            move |el, t| {
                let shown = if open { t } else { 1. - t };
                el.opacity(shown).mt(-lift * (1. - shown))
            },
        )))
    }
}

fn motion(duration: Duration) -> Animation {
    Animation::new(duration).with_easing(ease_out_quint())
}

fn empty_state(settings: &Settings, has_project: bool, cx: &App) -> Div {
    let theme = &settings.theme;
    let ui = &settings.ui;
    let area = div().flex_1().bg(theme.editor_bg);
    if !ui.empty_state.visible {
        return area;
    }
    let mut workspace = KeyContext::default();
    workspace.add("Workspace");
    let contexts = [workspace];
    let hint = |label: &'static str, action: &dyn Action| {
        shortcut_in_context(action, &contexts, cx).map(|keys| {
            div()
                .flex()
                .justify_between()
                .gap(ui.space(8.))
                .child(div().text_color(theme.text_muted).child(label))
                .child(div().text_color(theme.text).child(keys))
        })
    };

    let hints = [
        has_project
            .then(|| hint("Go to File", &crate::quick_open::Toggle))
            .flatten(),
        hint("New File", &tabs::NewFile),
        hint("Open File", &tabs::Open),
        hint("Open Folder", &tabs::OpenFolder),
        hint("Command Palette", &crate::command_palette::Toggle),
    ];

    area.flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(ui.space(6.))
        .font_family(settings.font.family.clone())
        .text_size(settings.font.size)
        .child(
            div()
                .text_size(ui.empty_state.icon_size)
                .child(ui.empty_state.icon.clone()),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(ui.space(1.5))
                .children(hints.into_iter().flatten()),
        )
}

fn panel_view(panel: Panel, settings: &Settings) -> Div {
    let theme = &settings.theme;
    let ui = &settings.ui;
    let title = match panel {
        Panel::Explorer => "explorer",
        Panel::Git => "git",
    };
    let content = div()
        .p(ui.space(2.))
        .text_size(ui.text_large)
        .text_color(theme.text)
        .child(title);

    div()
        .flex_basis(Pixels::ZERO)
        .min_h_0()
        .overflow_hidden()
        .border_color(theme.border)
        .child(content.w(ui.panel.width).h_full())
}
