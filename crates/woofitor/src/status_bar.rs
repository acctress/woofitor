use gpui::{
    Anchor, Animation, AnimationExt, Context, Div, Entity, InteractiveElement, IntoElement,
    ParentElement, Render, Stateful, StatefulInteractiveElement, Styled, Subscription, Window,
    anchored, deferred, div, point, px, relative,
};
use std::time::Duration;

use crate::editor::{EditorView, ToggleLineEnding};
use crate::go_to_line;
use crate::jobs::{GlobalJobs, Job, JobState, Jobs, Progress};
use crate::settings::Settings;
use crate::ui::{Tooltip, icon_button, icons};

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

    fn render_jobs(&self, settings: &Settings, cx: &mut Context<Self>) -> Div {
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
            container = container.child(
                div().absolute().top_0().left_0().child(deferred(
                    anchored()
                        .anchor(Anchor::BottomLeft)
                        .offset(point(px(0.), px(-4.)))
                        .snap_to_window_with_margin(px(8.))
                        .child(self.render_jobs_menu(settings, cx)),
                )),
            );
        }
        container
    }

    fn render_jobs_menu(&self, settings: &Settings, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = &settings.theme;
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
            .w(px(280.))
            .max_h(px(320.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(8.))
            .bg(theme.panel_bg)
            .border_1()
            .border_color(theme.border)
            .rounded(px(6.))
            .shadow_md()
            .text_xs()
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
            .gap(px(4.))
            .px(px(4.))
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.panel_bg)
            .text_color(theme.text_muted)
            .text_xs()
            .font_family(settings.font.family.clone())
            .child(self.render_jobs(&settings, cx))
            .children(info.map(|(name, ending, position)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(div().px(px(6.)).child(name))
                    .child(
                        status_button("line-ending", ending, &settings)
                            .tooltip(Tooltip::for_action("Toggle Line Ending", &ToggleLineEnding))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(ToggleLineEnding), cx)
                            }),
                    )
                    .child(
                        status_button("position", position, &settings)
                            .tooltip(Tooltip::for_action("Go to Line", &go_to_line::Toggle))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(go_to_line::Toggle), cx)
                            }),
                    )
            }))
    }
}

fn job_row(job: &Job, jobs: &Entity<Jobs>, settings: &Settings) -> Div {
    let theme = &settings.theme;
    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(div().flex_1().min_w_0().truncate().child(job.title.clone()));

    match &job.state {
        JobState::Running(progress) => div()
            .flex()
            .flex_col()
            .gap(px(4.))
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
                .gap(px(2.))
                .child(
                    header.child(
                        icon_button(("job-dismiss", id.as_u64()), icons::CLOSE, settings)
                            .size(px(16.))
                            .text_xs()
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
        .h(px(3.))
        .w_full()
        .rounded(px(2.))
        .overflow_hidden()
        .bg(theme.border);
    let fill = div()
        .absolute()
        .top_0()
        .h_full()
        .rounded(px(2.))
        .bg(theme.cursor);

    match progress {
        Progress::Fraction(fraction) => {
            track.child(fill.left_0().w(relative(fraction.clamp(0., 1.))))
        }
        Progress::Intermediate => track.child(fill.w(relative(0.3)).with_animation(
            ("job-progress", id),
            Animation::new(Duration::from_millis(1200)).repeat(),
            |fill, t| fill.left(relative(t * 1.3 - 0.3)),
        )),
    }
}

fn status_button(id: &'static str, label: String, settings: &Settings) -> Stateful<Div> {
    let theme = &settings.theme;
    let (hover_bg, hover_text) = (theme.hover_bg, theme.text);
    div()
        .id(id)
        .px(px(6.))
        .py(px(2.))
        .rounded(px(4.))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).text_color(hover_text))
        .child(label)
}
