use gpui::prelude::FluentBuilder;
use gpui::{
    Anchor, Animation, AnyElement, Context, Div, Entity, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, Stateful, StatefulInteractiveElement, Styled, Subscription,
    Window, anchored, deferred, div, point, relative,
};

use crate::editor::{EditorView, ToggleLineEnding};
use crate::go_to_line;
use crate::jobs::{GlobalJobs, Job, JobState, Jobs, Progress};
use crate::settings::{Edge, Settings, Side, StatusItem};
use crate::ui::{Tooltip, animate, icon_button, icons};

struct EditorInfo {
    name: String,
    line_ending: String,
    position: String,
}

pub struct StatusBar {
    editor: Option<(Entity<EditorView>, Subscription)>,
    jobs: Entity<Jobs>,
    jobs_open: bool,
    jobs_trigger_hovered: bool,
    _jobs_changed: Subscription,
}

impl StatusBar {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let jobs = cx.global::<GlobalJobs>().0.clone();
        let jobs_changed = cx.observe(&jobs, |_, _, cx| cx.notify());
        Self {
            editor: None,
            jobs,
            jobs_open: false,
            jobs_trigger_hovered: false,
            _jobs_changed: jobs_changed,
        }
    }

    pub fn set_editor(&mut self, editor: Option<Entity<EditorView>>, cx: &mut Context<Self>) {
        self.editor = editor.map(|editor| {
            let changed = cx.observe(&editor, |_, _, cx| cx.notify());
            (editor, changed)
        });
        cx.notify();
    }

    fn render_jobs(&self, side: Side, settings: &Settings, cx: &mut Context<Self>) -> Div {
        let running = self.jobs.read(cx).running();
        let label = if running > 0 {
            format!("{} {running}", icons::ZAP)
        } else {
            icons::ZAP.to_string()
        };

        let trigger = status_button("jobs", label, settings)
            .tooltip(Tooltip::text("Jobs"))
            .on_hover(cx.listener(|this, hovered: &bool, _, _| {
                this.jobs_trigger_hovered = *hovered;
            }))
            .on_click(cx.listener(|this, _, _, cx| {
                this.jobs_open = !this.jobs_open;
                cx.notify();
            }));

        let mut container = div().relative().child(trigger);
        if self.jobs_open {
            let opens_down = settings.layout.status_bar == Edge::Top;
            let gap = settings.ui.space(1.);
            let anchor = match (opens_down, side) {
                (false, Side::Left) => Anchor::BottomLeft,
                (false, Side::Right) => Anchor::BottomRight,
                (true, Side::Left) => Anchor::TopLeft,
                (true, Side::Right) => Anchor::TopRight,
            };
            let slot = div()
                .absolute()
                .map(|slot| {
                    if opens_down {
                        slot.bottom_0()
                    } else {
                        slot.top_0()
                    }
                })
                .map(|slot| match side {
                    Side::Left => slot.left_0(),
                    Side::Right => slot.right_0(),
                });
            container = container.child(
                slot.child(deferred(
                    anchored()
                        .anchor(anchor)
                        .offset(point(Pixels::ZERO, if opens_down { gap } else { -gap }))
                        .snap_to_window_with_margin(settings.ui.space(2.))
                        .child(self.render_jobs_menu(settings, cx)),
                )),
            );
        }
        container
    }

    fn render_item(
        &self,
        item: StatusItem,
        side: Side,
        info: Option<&EditorInfo>,
        settings: &Settings,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let element = match item {
            StatusItem::Jobs => self.render_jobs(side, settings, cx).into_any_element(),
            StatusItem::FileName => div()
                .px(settings.ui.space(1.5))
                .child(info?.name.clone())
                .into_any_element(),
            StatusItem::LineEnding => {
                status_button("line-ending", info?.line_ending.clone(), settings)
                    .tooltip(Tooltip::for_action("Toggle Line Ending", &ToggleLineEnding))
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(ToggleLineEnding), cx)
                    })
                    .into_any_element()
            }
            StatusItem::Position => status_button("position", info?.position.clone(), settings)
                .tooltip(Tooltip::for_action("Go to Line", &go_to_line::Toggle))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(go_to_line::Toggle), cx))
                .into_any_element(),
        };
        Some(element)
    }

    fn render_group(
        &self,
        items: &[StatusItem],
        side: Side,
        info: Option<&EditorInfo>,
        settings: &Settings,
        cx: &mut Context<Self>,
    ) -> Div {
        let children: Vec<AnyElement> = items
            .iter()
            .filter_map(|&item| self.render_item(item, side, info, settings, cx))
            .collect();
        div()
            .flex()
            .items_center()
            .gap(settings.ui.space(1.))
            .children(children)
    }

    fn render_jobs_menu(&self, settings: &Settings, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = &settings.theme;
        let ui = &settings.ui;
        let jobs = self.jobs.read(cx).jobs();
        let empty = jobs
            .is_empty()
            .then(|| div().text_color(theme.text_muted).child("No jobs"));
        let rows: Vec<Div> = jobs
            .iter()
            .map(|job| job_row(job, &self.jobs, settings))
            .collect();

        div()
            .id("jobs-menu")
            .occlude()
            .w(ui.jobs_menu.width)
            .max_h(ui.jobs_menu.max_height)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(ui.space(1.5))
            .p(ui.space(2.))
            .bg(theme.panel_bg)
            .border_1()
            .border_color(theme.border)
            .rounded(ui.radius)
            .shadow_md()
            .text_size(ui.text_small)
            .font_family(settings.font.family.clone())
            .text_color(theme.text)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if !this.jobs_trigger_hovered {
                    this.jobs_open = false;
                    cx.notify();
                }
            }))
            .children(rows)
            .children(empty)
    }
}

impl Render for StatusBar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = cx.global::<Settings>().clone();
        let theme = &settings.theme;
        let ui = &settings.ui;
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

            EditorInfo {
                name,
                line_ending: document.line_ending().to_string(),
                position: format!("{}:{}", line + 1, col + 1),
            }
        });
        let items = &settings.layout.status_items;
        let left = self.render_group(&items.left, Side::Left, info.as_ref(), &settings, cx);
        let right = self.render_group(&items.right, Side::Right, info.as_ref(), &settings, cx);

        div()
            .h(ui.status_bar.height)
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(ui.space(1.))
            .px(ui.space(1.))
            .map(|bar| match settings.layout.status_bar {
                Edge::Top => bar.border_b_1(),
                Edge::Bottom | Edge::Hidden => bar.border_t_1(),
            })
            .border_color(theme.border)
            .bg(theme.panel_bg)
            .text_color(theme.text_muted)
            .text_size(ui.text_small)
            .font_family(settings.font.family.clone())
            .child(left)
            .child(right)
    }
}

fn job_row(job: &Job, jobs: &Entity<Jobs>, settings: &Settings) -> Div {
    let theme = &settings.theme;
    let ui = &settings.ui;
    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(ui.space(2.))
        .child(div().flex_1().min_w_0().truncate().child(job.title.clone()));

    match &job.state {
        JobState::Running(progress) => div()
            .flex()
            .flex_col()
            .gap(ui.space(1.))
            .child(header)
            .child(progress_bar(progress, job.id.as_u64(), settings)),
        JobState::Done => {
            div().child(header.child(div().text_color(theme.text_muted).child("done")))
        }
        JobState::Failed(reason) => {
            let id = job.id;
            let jobs = jobs.clone();
            div()
                .flex()
                .flex_col()
                .gap(ui.space(0.5))
                .child(
                    header.child(
                        icon_button(("job-dismiss", id.as_u64()), icons::CLOSE, settings)
                            .size(ui.icon_button_size_small)
                            .text_size(ui.text_small)
                            .on_click(move |_, _, cx| {
                                jobs.update(cx, |jobs, cx| jobs.dismiss(id, cx))
                            }),
                    ),
                )
                .child(
                    div()
                        .text_color(theme.text_muted)
                        .child(format!("failed: {reason}")),
                )
        }
    }
}

fn progress_bar(progress: &Progress, id: u64, settings: &Settings) -> Div {
    let theme = &settings.theme;
    let track = div()
        .relative()
        .h(settings.ui.jobs_menu.progress_height)
        .w_full()
        .rounded_full()
        .overflow_hidden()
        .bg(theme.border);
    let fill = div()
        .absolute()
        .top_0()
        .h_full()
        .rounded_full()
        .bg(theme.cursor);

    match progress {
        Progress::Fraction(fraction) => {
            track.child(fill.left_0().w(relative(fraction.clamp(0., 1.))))
        }
        Progress::Intermediate if settings.animation.progress.is_zero() => {
            track.child(fill.left_0().w_full().opacity(0.5))
        }
        Progress::Intermediate => track.child(animate(
            fill.w(relative(0.3)),
            ("job-progress", id),
            Animation::new(settings.animation.progress).repeat(),
            |fill, t| fill.left(relative(t * 1.3 - 0.3)),
        )),
    }
}

fn status_button(id: &'static str, label: String, settings: &Settings) -> Stateful<Div> {
    let theme = &settings.theme;
    let (hover_bg, hover_text) = (theme.hover_bg, theme.text);
    div()
        .id(id)
        .px(settings.ui.space(1.5))
        .py(settings.ui.space(0.5))
        .rounded(settings.ui.radius_small)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).text_color(hover_text))
        .child(label)
}
