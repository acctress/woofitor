use gpui::prelude::FluentBuilder;
use gpui::{
    Action, Animation, App, AppContext, Context, Entity, Focusable, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, StatefulInteractiveElement, Styled,
    Subscription, WeakEntity, Window, actions, div, ease_out_quint,
};
use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;

use woofitor_core::search::{Matcher, SearchQuery};

use crate::editor::{EditorView, Enter};
use crate::settings::{Settings, Side};
use crate::ui::{Tooltip, animate, icon_button, icons};

actions!(
    find,
    [
        Find,
        FindReplace,
        FindNext,
        FindPrevious,
        CloseFind,
        ReplaceNext,
        ReplaceAll,
        ToggleCaseSensitive,
        ToggleWholeWord,
        ToggleRegex
    ]
);

#[derive(Clone, Copy, PartialEq)]
enum Queued {
    Nearest,
    Step(bool),
    Replace,
    ReplaceAll,
}

pub struct FindBar {
    editor: WeakEntity<EditorView>,
    query: Entity<EditorView>,
    replacement: Entity<EditorView>,
    open: bool,
    shown: bool,
    anim: usize,
    show_replace: bool,
    case_sensitive: bool,
    whole_word: bool,
    regex: bool,
    matches: Vec<Range<usize>>,
    matcher: Option<Arc<Matcher>>,
    invalid: bool,
    searched: Option<(SearchQuery, u64)>,
    search_id: usize,
    pending: bool,
    replacing: bool,
    origin: usize,
    queued: VecDeque<Queued>,
    _subscriptions: Vec<Subscription>,
}

impl FindBar {
    pub fn new(editor: &Entity<EditorView>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(EditorView::single_line);
        let replacement = cx.new(EditorView::single_line);
        let _subscriptions = vec![
            cx.observe_in(&query, window, |this, _, window, cx| {
                this.refresh(window, cx)
            }),
            cx.observe_in(editor, window, |this, _, window, cx| {
                this.refresh(window, cx);
                cx.notify();
            }),
        ];

        Self {
            editor: editor.downgrade(),
            query,
            replacement,
            open: false,
            shown: false,
            anim: 0,
            show_replace: false,
            case_sensitive: false,
            whole_word: false,
            regex: false,
            matches: Vec::new(),
            matcher: None,
            invalid: false,
            searched: None,
            search_id: 0,
            pending: false,
            replacing: false,
            origin: 0,
            queued: VecDeque::new(),
            _subscriptions,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn is_shown(&self) -> bool {
        self.shown
    }

    pub fn show(
        &mut self,
        selected: Option<String>,
        replace: bool,
        origin: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.open {
            self.anim += 1;
        }
        self.open = true;
        self.shown = true;
        self.show_replace = replace;
        self.origin = origin;
        self.searched = None;
        self.queued.clear();
        self.queued.push_back(Queued::Nearest);

        self.query.update(cx, |query, cx| match &selected {
            Some(text) => query.set_text(text, window, cx),
            None => query.select_range(0..query.text().len(), window, cx),
        });
        window.focus(&self.query.focus_handle(cx), cx);
        self.refresh(window, cx);
        self.notify_editor(cx);
        cx.notify();
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        self.open = false;
        self.anim += 1;
        self.searched = None;
        self.queued.clear();
        self.pending = false;
        self.search_id += 1;
        self.matches.clear();
        self.publish(cx);
        if let Some(editor) = self.editor.upgrade() {
            window.focus(&editor.focus_handle(cx), cx);
        }

        let anim = self.anim;
        let fade = cx.global::<Settings>().animation.find_bar;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(fade).await;
            this.update(cx, |this, cx| {
                if this.anim == anim {
                    this.shown = false;
                    this.notify_editor(cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub fn select_next(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.run(Queued::Step(forward), window, cx);
    }

    fn search_query(&self, cx: &App) -> SearchQuery {
        SearchQuery {
            pattern: self.query.read(cx).text(),
            case_sensitive: self.case_sensitive,
            whole_word: self.whole_word,
            regex: self.regex,
        }
    }

    fn snapshot(&self, cx: &App) -> Option<(woofitor_core::Buffer, u64)> {
        let editor = self.editor.upgrade()?;
        let document = editor.read(cx).document();
        Some((document.buffer().clone(), document.version()))
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        let Some((buffer, version)) = self.snapshot(cx) else {
            return;
        };

        let key = (self.search_query(cx), version);
        if self.searched.as_ref() == Some(&key) {
            return;
        }

        let query_changed = self
            .searched
            .as_ref()
            .is_none_or(|(query, _)| *query != key.0);

        if query_changed && !self.queued.contains(&Queued::Nearest) {
            self.queued.push_back(Queued::Nearest);
        }

        let query = key.0.clone();
        self.searched = Some(key);
        self.search_id += 1;
        self.pending = true;
        let id = self.search_id;
        let search = cx.background_spawn(async move {
            match query.compile() {
                Ok(Some(matcher)) => {
                    let matches = matcher.find_all(&buffer.to_string());
                    Ok((matches, Some(Arc::new(matcher))))
                }
                Ok(None) => Ok((Vec::new(), None)),
                Err(_) => Err(()),
            }
        });

        cx.spawn_in(window, async move |this, cx| {
            let result = search.await;
            this.update_in(cx, |this, window, cx| {
                if this.search_id != id {
                    return;
                }
                this.pending = false;
                this.invalid = result.is_err();
                (this.matches, this.matcher) = result.unwrap_or_default();
                this.publish(cx);
                this.drain(window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn publish(&self, cx: &mut Context<Self>) {
        let matches = self.matches.clone();
        if let Some(editor) = self.editor.upgrade() {
            editor.update(cx, |editor, cx| editor.set_highlights(matches, cx));
        }
    }

    fn notify_editor(&self, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.upgrade() {
            editor.update(cx, |_, cx| cx.notify());
        }
    }

    fn run(&mut self, queued: Queued, window: &mut Window, cx: &mut Context<Self>) {
        self.queued.push_back(queued);
        self.drain(window, cx);
    }

    fn drain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh(window, cx);
        while !self.pending && !self.replacing {
            let Some(queued) = self.queued.pop_front() else {
                return;
            };
            match queued {
                Queued::Nearest => {
                    let next = self.matches.partition_point(|r| r.start < self.origin);
                    self.select(next, window, cx);
                }
                Queued::Step(forward) => self.step(forward, window, cx),
                Queued::Replace => self.replace_current(window, cx),
                Queued::ReplaceAll => self.replace_all(window, cx),
            }
        }
    }

    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sel) = self.editor_selection(cx) else {
            return;
        };
        let index = if forward {
            self.matches.partition_point(|r| r.start < sel.end)
        } else {
            match self.matches.partition_point(|r| r.end <= sel.start) {
                0 => self.matches.len().wrapping_sub(1),
                i => i - 1,
            }
        };
        self.select(index, window, cx);
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(range) = self
            .matches
            .get(index)
            .or_else(|| self.matches.first())
            .cloned()
        else {
            return;
        };
        if let Some(editor) = self.editor.upgrade() {
            editor.update(cx, |editor, cx| editor.select_range(range, window, cx));
        }
    }

    fn current_match(&self, cx: &App) -> Option<usize> {
        let sel = self.editor_selection(cx)?;
        let index = self
            .matches
            .binary_search_by_key(&sel.start, |r| r.start)
            .ok()?;
        (self.matches[index] == sel).then_some(index)
    }

    fn editor_selection(&self, cx: &App) -> Option<Range<usize>> {
        Some(self.editor.upgrade()?.read(cx).selected_range())
    }

    fn replace_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(index), Some(matcher), Some((buffer, version))) = (
            self.current_match(cx),
            self.matcher.clone(),
            self.snapshot(cx),
        ) else {
            self.step(true, window, cx);
            return;
        };

        let range = self.matches[index].clone();
        let replacement = self.replacement.read(cx).text();
        let target = range.clone();
        let expand = cx.background_spawn(async move {
            matcher.replacement(&buffer.to_string(), &target, &replacement)
        });
        self.finish_replace(
            version,
            Queued::Replace,
            Some(Queued::Step(true)),
            async move { Some((range, expand.await)) },
            window,
            cx,
        );
    }

    fn replace_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(matcher), Some((buffer, version))) = (self.matcher.clone(), self.snapshot(cx))
        else {
            return;
        };
        if self.matches.is_empty() {
            return;
        }

        let matches = self.matches.clone();
        let replacement = self.replacement.read(cx).text();
        let build = cx.background_spawn(async move {
            matcher.replace_all(&buffer.to_string(), &matches, &replacement)
        });
        self.finish_replace(version, Queued::ReplaceAll, None, build, window, cx);
    }

    fn finish_replace(
        &mut self,
        version: u64,
        retry: Queued,
        then: Option<Queued>,
        edit: impl Future<Output = Option<(Range<usize>, String)>> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replacing = true;
        cx.spawn_in(window, async move |this, cx| {
            let edit = edit.await;
            this.update_in(cx, |this, window, cx| {
                this.replacing = false;
                let Some(editor) = this.editor.upgrade() else {
                    return;
                };
                if editor.read(cx).document().version() != version {
                    this.queued.push_front(retry);
                } else if let Some((range, text)) = edit {
                    editor.update(cx, |editor, cx| editor.replace_range(range, &text, cx));
                    if let Some(then) = then {
                        this.queued.push_front(then);
                    }
                }
                this.drain(window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn on_enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        if self.replacement.focus_handle(cx).is_focused(window) {
            self.run(Queued::Replace, window, cx);
        } else {
            self.run(Queued::Step(true), window, cx);
        }
    }

    fn on_find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        self.show_replace = false;
        window.focus(&self.query.focus_handle(cx), cx);
        self.query.update(cx, |query, cx| {
            query.select_range(0..query.text().len(), window, cx)
        });
        cx.notify();
    }

    fn on_find_replace(&mut self, _: &FindReplace, window: &mut Window, cx: &mut Context<Self>) {
        self.show_replace = true;
        window.focus(&self.replacement.focus_handle(cx), cx);
        cx.notify();
    }

    fn toggle_case(
        &mut self,
        _: &ToggleCaseSensitive,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.case_sensitive = !self.case_sensitive;
        self.refresh(window, cx);
        cx.notify();
    }

    fn toggle_whole_word(
        &mut self,
        _: &ToggleWholeWord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.whole_word = !self.whole_word;
        self.refresh(window, cx);
        cx.notify();
    }

    fn toggle_regex(&mut self, _: &ToggleRegex, window: &mut Window, cx: &mut Context<Self>) {
        self.regex = !self.regex;
        self.refresh(window, cx);
        cx.notify();
    }

    fn count_label(&self, cx: &App) -> String {
        if self.invalid {
            return "Invalid pattern".into();
        }
        match (self.matches.len(), self.current_match(cx)) {
            (_, Some(index)) => format!("{} of {}", index + 1, self.matches.len()),
            (0, None) if self.query.read(cx).text().is_empty() => String::new(),
            (0, None) => "No results".into(),
            (1, None) => "1 result".into(),
            (n, None) => format!("{n} results"),
        }
    }
}

impl Render for FindBar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = cx.global::<Settings>().clone();
        let theme = &settings.theme;
        let ui = &settings.ui;
        let input = |editor: &Entity<EditorView>| {
            div()
                .flex_1()
                .min_w_0()
                .h(settings.font.line_height() + ui.space(2.))
                .px(ui.space(1.5))
                .py(ui.space(1.))
                .bg(theme.editor_bg)
                .border_1()
                .border_color(theme.border)
                .rounded(ui.radius_small)
                .overflow_hidden()
                .child(editor.clone())
        };
        let toggle = |id: &'static str,
                      label: &'static str,
                      on: bool,
                      tip: &'static str,
                      action: &dyn Action| {
            let button = icon_button(id, label, &settings)
                .text_size(ui.text_small)
                .tooltip(Tooltip::for_action(tip, action));
            if on {
                button.bg(theme.hover_bg).text_color(theme.text)
            } else {
                button
            }
        };
        let text_button =
            |id: &'static str, label: &'static str, tip: &'static str, action: &dyn Action| {
                icon_button(id, label, &settings)
                    .w_auto()
                    .px(ui.space(1.5))
                    .text_size(ui.text_small)
                    .tooltip(Tooltip::for_action(tip, action))
            };

        let find_row =
            div()
                .flex()
                .items_center()
                .gap(ui.space(1.))
                .child(input(&self.query))
                .child(
                    div()
                        .min_w(ui.find_bar.count_width)
                        .text_size(ui.text_small)
                        .text_color(theme.text_muted)
                        .child(self.count_label(cx)),
                )
                .child(
                    toggle(
                        "find-case",
                        "Aa",
                        self.case_sensitive,
                        "Match Case",
                        &ToggleCaseSensitive,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_case(&ToggleCaseSensitive, window, cx)
                    })),
                )
                .child(
                    toggle(
                        "find-word",
                        "ab",
                        self.whole_word,
                        "Match Whole Word",
                        &ToggleWholeWord,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_whole_word(&ToggleWholeWord, window, cx)
                    })),
                )
                .child(
                    toggle(
                        "find-regex",
                        ".*",
                        self.regex,
                        "Use Regular Expression",
                        &ToggleRegex,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_regex(&ToggleRegex, window, cx)
                    })),
                )
                .child(
                    icon_button("find-prev", icons::ARROW_UP, &settings)
                        .text_size(ui.text_small)
                        .tooltip(Tooltip::for_action("Previous Match", &FindPrevious))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.run(Queued::Step(false), window, cx)
                        })),
                )
                .child(
                    icon_button("find-next", icons::ARROW_DOWN, &settings)
                        .text_size(ui.text_small)
                        .tooltip(Tooltip::for_action("Next Match", &FindNext))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.run(Queued::Step(true), window, cx)
                        })),
                )
                .child(
                    icon_button("find-close", icons::CLOSE, &settings)
                        .text_size(ui.text_small)
                        .tooltip(Tooltip::for_action("Close", &CloseFind))
                        .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                );

        let replace_row = self.show_replace.then(|| {
            div()
                .flex()
                .items_center()
                .gap(ui.space(1.))
                .child(input(&self.replacement))
                .child(
                    text_button("replace-one", "Replace", "Replace", &ReplaceNext).on_click(
                        cx.listener(|this, _, window, cx| this.run(Queued::Replace, window, cx)),
                    ),
                )
                .child(
                    text_button("replace-all", "All", "Replace All", &ReplaceAll).on_click(
                        cx.listener(|this, _, window, cx| this.run(Queued::ReplaceAll, window, cx)),
                    ),
                )
        });

        let open = self.open;
        let (rest, lift) = (ui.space(2.), ui.space(3.));
        let bar = div()
            .key_context("FindBar")
            .on_action(cx.listener(Self::on_enter))
            .on_action(cx.listener(Self::on_find))
            .on_action(cx.listener(Self::on_find_replace))
            .on_action(cx.listener(Self::toggle_case))
            .on_action(cx.listener(Self::toggle_whole_word))
            .on_action(cx.listener(Self::toggle_regex))
            .on_action(cx.listener(|this, _: &FindNext, window, cx| {
                this.run(Queued::Step(true), window, cx)
            }))
            .on_action(cx.listener(|this, _: &FindPrevious, window, cx| {
                this.run(Queued::Step(false), window, cx)
            }))
            .on_action(cx.listener(|this, _: &ReplaceNext, window, cx| {
                this.run(Queued::Replace, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ReplaceAll, window, cx| {
                this.run(Queued::ReplaceAll, window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseFind, window, cx| this.close(window, cx)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .absolute()
            .map(|bar| match settings.layout.find_bar {
                Side::Left => bar.left(ui.space(4.)),
                Side::Right => bar.right(ui.space(4.)),
            })
            .w(ui.find_bar.width)
            .p(ui.space(1.5))
            .flex()
            .flex_col()
            .gap(ui.space(1.))
            .bg(theme.panel_bg)
            .border_1()
            .border_color(theme.border)
            .rounded(ui.radius)
            .shadow_md()
            .cursor_default()
            .text_color(theme.text)
            .child(find_row)
            .children(replace_row);
        animate(
            bar,
            ("find-bar", self.anim),
            Animation::new(settings.animation.find_bar).with_easing(ease_out_quint()),
            move |bar, t| {
                let shown = if open { t } else { 1. - t };
                bar.opacity(shown).top(rest - lift * (1. - shown))
            },
        )
    }
}
