use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Bounds, Context, ElementId, InteractiveElement, IntoElement, MouseMoveEvent,
    ParentElement, Pixels, StatefulInteractiveElement, Styled, Task, Window, div, point, size,
};
use std::ops::Range;

use woofitor_core::{Buffer, Diagnostic, ProviderId};

use super::EditorView;
use super::actions::{DismissPopups, ShowHover};
use super::popup::{Popup, popup};
use crate::markdown::{self, Block};
use crate::plugins::GlobalPlugins;
use crate::queries::{Answer, HoverInfo, Query};
use crate::settings::Settings;

pub(super) enum Section {
    Diagnostic {
        message: String,
        source: Option<String>,
    },
    Markdown(Vec<Block>),
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Waiting {
        offset: usize,
        target: Range<usize>,
        _task: Task<()>,
    },
    Shown {
        offset: usize,
        range: Range<usize>,
        sections: Vec<Section>,
        generation: usize,
        _fetch: Option<Task<()>>,
    },
}

#[derive(Default)]
pub(super) struct Hover {
    state: State,
    generation: usize,
    last_hit: Option<usize>,
    pointer_x: Option<Pixels>,
    anchor_x: Option<Pixels>,
    in_popup: bool,
    hide: Option<Task<()>>,
}

impl Hover {
    pub fn is_shown(&self) -> bool {
        matches!(self.state, State::Shown { .. })
    }

    fn shown_range(&self) -> Option<&Range<usize>> {
        match &self.state {
            State::Shown { range, .. } => Some(range),
            _ => None,
        }
    }
}

impl EditorView {
    pub(super) fn hover_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings = cx.global::<Settings>().editor.hover;
        if !settings.enabled || self.single_line || self.drag.active {
            return;
        }
        if event.pressed_button.is_some() {
            self.dismiss_hover(cx);
            return;
        }
        let hit = self.hit_offset(event.position, window, cx);
        self.hover.last_hit = hit;
        self.hover.pointer_x = hit.map(|_| event.position.x);
        if let Some(range) = self.hover.shown_range() {
            if hit.is_some_and(|offset| range.contains(&offset)) {
                self.hover.hide = None;
            } else {
                self.schedule_hide(window, cx);
            }
            return;
        }
        match (hit, &self.hover.state) {
            (None, _) => self.hover.state = State::Idle,
            (Some(offset), State::Waiting { target, .. }) if target.contains(&offset) => {}
            (Some(offset), _) => self.wait_for_hover(offset, window, cx),
        }
    }

    fn wait_for_hover(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        let delay = cx.global::<Settings>().editor.hover.delay;
        let task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update(cx, |this, cx| {
                let probe = offset..this.buffer().next_boundary(offset);
                this.show_hover(offset, probe, cx);
            })
            .ok();
        });
        self.hover.anchor_x = self.hover.pointer_x;
        self.hover.state = State::Waiting {
            offset,
            target: self.hover_target(offset),
            _task: task,
        };
    }

    pub(super) fn schedule_hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.hover.hide.is_some() || self.hover.in_popup || !self.hover.is_shown() {
            return;
        }
        let delay = cx.global::<Settings>().editor.hover.hide_delay;
        self.hover.hide = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update_in(cx, |this, window, cx| {
                let old = this.hover.shown_range().cloned();
                this.dismiss_hover(cx);
                let next = this.hover.last_hit;
                if let Some(offset) = next.filter(|at| old.is_none_or(|old| !old.contains(at))) {
                    this.wait_for_hover(offset, window, cx);
                }
            })
            .ok();
        }));
    }

    fn diagnostics_under(&self, probe: Range<usize>) -> Vec<(Range<usize>, &Diagnostic)> {
        let buffer = self.buffer();
        self.document
            .diagnostics()
            .overlapping_by_provider(probe.clone())
            .filter(|(provider, _)| *provider != ProviderId::SYNTAX)
            .map(|(_, diagnostic)| (painted(&diagnostic.range, buffer), diagnostic))
            .filter(|(painted, _)| painted.start < probe.end && painted.end > probe.start)
            .collect()
    }

    fn hover_target(&self, offset: usize) -> Range<usize> {
        let buffer = self.buffer();
        let probe = offset..buffer.next_boundary(offset);
        let diagnostics = self
            .diagnostics_under(probe.clone())
            .into_iter()
            .fold(None, |range, (painted, _)| Some(union(range, painted)));
        diagnostics
            .or_else(|| Some(buffer.word_at(offset)).filter(|word| word.contains(&offset)))
            .unwrap_or(probe)
    }

    pub(super) fn show_hover(
        &mut self,
        offset: usize,
        probe: Range<usize>,
        cx: &mut Context<Self>,
    ) {
        if self.completion_visible() {
            self.hover.state = State::Idle;
            return;
        }
        let mut range: Option<Range<usize>> = None;
        let mut sections = Vec::new();
        for (painted, diagnostic) in self.diagnostics_under(probe) {
            range = Some(union(range, painted));
            sections.push(Section::Diagnostic {
                message: diagnostic.message.clone(),
                source: diagnostic.source.clone(),
            });
        }
        let fetch = self.fetch_hover(offset, cx);
        match (range, fetch) {
            (Some(range), fetch) => {
                self.hover.generation += 1;
                self.hover.hide = None;
                self.hover.state = State::Shown {
                    offset,
                    range,
                    sections,
                    generation: self.hover.generation,
                    _fetch: fetch,
                };
            }
            (None, Some(fetch)) => {
                self.hover.state = State::Waiting {
                    offset,
                    target: self.hover_target(offset),
                    _task: fetch,
                };
            }
            (None, None) => self.hover.state = State::Idle,
        }
        cx.notify();
    }

    fn fetch_hover(&mut self, offset: usize, cx: &mut Context<Self>) -> Option<Task<()>> {
        let plugins = cx.global::<GlobalPlugins>().0.clone();
        let revision = self.document.revision();
        let document = self.id;
        let providers: Vec<ProviderId> = self.document.providers().collect();
        let answers: Vec<_> = plugins.update(cx, |plugins, cx| {
            plugins.ask_each(
                providers,
                |capabilities| capabilities.hover,
                || Query::Hover {
                    document,
                    revision,
                    offset,
                },
                cx,
            )
        });
        let answers: Vec<_> = answers.into_iter().map(|(_, answer)| answer).collect();
        if answers.is_empty() {
            return None;
        }
        Some(cx.spawn(async move |this, cx| {
            let answers = futures::future::join_all(answers).await;
            let infos: Vec<HoverInfo> = answers
                .into_iter()
                .filter_map(|answer| match answer {
                    Ok(Answer::Hover(info)) => info,
                    _ => None,
                })
                .collect();
            this.update(cx, |this, cx| {
                this.hover_answered(offset, revision, infos, cx)
            })
            .ok();
        }))
    }

    fn hover_answered(
        &mut self,
        at: usize,
        revision: u64,
        infos: Vec<HoverInfo>,
        cx: &mut Context<Self>,
    ) {
        if self.document.revision() != revision {
            return;
        }
        let word = self.buffer().word_at(at);
        let found = infos.iter().fold(None, |range, info| {
            Some(union(
                range,
                info.range.clone().unwrap_or_else(|| word.clone()),
            ))
        });
        let markdown: Vec<Section> = infos
            .iter()
            .map(|info| Section::Markdown(self.markdown(&info.markdown, cx)))
            .collect();
        match &mut self.hover.state {
            State::Shown {
                offset,
                range,
                sections,
                _fetch,
                ..
            } if *offset == at => {
                if let Some(found) = found {
                    *range = union(Some(range.clone()), found);
                }
                sections.extend(markdown);
                *_fetch = None;
            }
            State::Waiting { offset, .. } if *offset == at => {
                let sections = markdown;
                let Some(range) = found.filter(|_| !sections.is_empty()) else {
                    self.hover.state = State::Idle;
                    return;
                };
                self.hover.generation += 1;
                self.hover.hide = None;
                self.hover.state = State::Shown {
                    offset: at,
                    range,
                    sections,
                    generation: self.hover.generation,
                    _fetch: None,
                };
            }
            _ => return,
        }
        cx.notify();
    }

    pub(super) fn dismiss_hover(&mut self, cx: &mut Context<Self>) {
        let shown = self.hover.is_shown();
        self.hover.state = State::Idle;
        self.hover.hide = None;
        self.hover.in_popup = false;
        if shown {
            cx.notify();
        }
    }

    pub(super) fn show_hover_action(
        &mut self,
        _: &ShowHover,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_hover_at_cursor(cx);
    }

    pub(super) fn dismiss_popups(
        &mut self,
        _: &DismissPopups,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_hover(cx);
        self.dismiss_completion(cx);
    }

    pub(super) fn hover_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hover.last_hit = None;
        self.hover.pointer_x = None;
        match self.hover.state {
            State::Waiting { .. } => self.hover.state = State::Idle,
            State::Shown { .. } => self.schedule_hide(window, cx),
            State::Idle => {}
        }
    }

    pub(super) fn show_hover_at_cursor(&mut self, cx: &mut Context<Self>) {
        let buffer = self.buffer();
        let probe = buffer.prev_boundary(self.cursor)..buffer.next_boundary(self.cursor);
        self.hover.anchor_x = None;
        self.show_hover(self.cursor, probe, cx);
    }

    pub(super) fn hover_popup(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let State::Shown {
            range,
            sections,
            generation,
            ..
        } = &self.hover.state
        else {
            return None;
        };
        let settings = cx.global::<Settings>().clone();
        let target = self.bounds_for_bytes(range.clone(), window, cx)?;
        let target = match self.hover.anchor_x {
            Some(x) => Bounds::from_corners(point(x, target.top()), point(x, target.bottom())),
            None => target,
        };
        let ui = &settings.ui;
        let body = div()
            .id("hover-body")
            .flex()
            .flex_col()
            .text_size(ui.text_normal)
            .on_hover(cx.listener(|this, hovered: &bool, window, cx| {
                this.hover.in_popup = *hovered;
                if *hovered {
                    this.hover.hide = None;
                } else {
                    this.schedule_hide(window, cx);
                }
            }))
            .children(
                sections
                    .iter()
                    .enumerate()
                    .map(|(index, section)| render_section(index, section, &settings)),
            );
        let hover = settings.editor.hover;
        Some(popup(
            Popup {
                id: ElementId::NamedInteger("hover".into(), *generation as u64),
                target,
                min_width: hover.min_width,
                max: size(
                    hover
                        .max_width
                        .min(window.viewport_size().width - settings.ui.space(4.)),
                    hover
                        .max_height
                        .min(window.viewport_size().height * hover.height_fraction),
                ),
            },
            &settings,
            body,
        ))
    }
}

fn render_section(index: usize, section: &Section, settings: &Settings) -> AnyElement {
    let theme = &settings.theme;
    let ui = &settings.ui;
    let frame = div().flex().flex_col().when(index > 0, |frame| {
        frame.border_t_1().border_color(theme.border)
    });
    match section {
        Section::Diagnostic {
            message, source, ..
        } => frame
            .px(ui.space(4.))
            .py(ui.space(3.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_baseline()
                    .gap_x(ui.space(2.))
                    .child(message.clone())
                    .children(source.clone().map(|source| {
                        div()
                            .text_size(ui.text_small)
                            .text_color(theme.text_muted)
                            .child(source)
                    })),
            )
            .into_any_element(),
        Section::Markdown(blocks) => frame
            .py(ui.space(3.))
            .children(markdown::render(blocks, settings))
            .into_any_element(),
    }
}

fn painted(range: &Range<usize>, buffer: &Buffer) -> Range<usize> {
    if !range.is_empty() {
        return range.clone();
    }
    let next = buffer.next_boundary(range.start);
    let at_line_end =
        next == range.start || buffer.text(range.start..next).starts_with(['\n', '\r']);
    if at_line_end {
        buffer.prev_boundary(range.start)..range.start
    } else {
        range.start..next
    }
}

fn union(range: Option<Range<usize>>, other: Range<usize>) -> Range<usize> {
    match range {
        Some(range) => range.start.min(other.start)..range.end.max(other.end),
        None => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_ranges_cover_the_character_their_squiggle_is_drawn_under() {
        let buffer = Buffer::new("let x = 1\nfoo");
        assert_eq!(painted(&(4..4), &buffer), 4..5);
        assert_eq!(painted(&(9..9), &buffer), 8..9);
        assert_eq!(painted(&(13..13), &buffer), 12..13);
        assert_eq!(painted(&(0..3), &buffer), 0..3);
    }
}
