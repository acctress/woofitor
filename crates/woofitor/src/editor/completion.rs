use gpui::prelude::FluentBuilder;
use gpui::{
    Anchor, AnyElement, Context, ElementId, FontWeight, HighlightStyle, InteractiveElement,
    IntoElement, ParentElement, Pixels, ScrollStrategy, SharedString, StatefulInteractiveElement,
    Styled, StyledText, Task, UniformListScrollHandle, Window, actions, anchored, deferred, div,
    point, uniform_list,
};
use std::cmp::Reverse;
use std::ops::Range;

use woofitor_core::fuzzy::fuzzy_match;
use woofitor_core::{Document, Edit, ProviderId};

use super::EditorView;
use super::popup::panel;
use crate::markdown::{self, Block};
use crate::plugins::GlobalPlugins;
use crate::queries::{Answer, CompletionItem, CompletionList, Query};
use crate::settings::Settings;

actions!(
    completion,
    [
        Show,
        SelectNext,
        SelectPrevious,
        SelectPageDown,
        SelectPageUp,
        Accept,
        Dismiss
    ]
);

struct Entry {
    provider: ProviderId,
    list: usize,
    index: usize,
    positions: Vec<usize>,
}

pub(super) struct Completion {
    start: usize,
    lists: Vec<(ProviderId, CompletionList)>,
    entries: Vec<Entry>,
    selected: usize,
    scroll: UniformListScrollHandle,
    request: Option<Task<()>>,
    docs: Vec<Block>,
    resolving: Option<Task<()>>,
    generation: usize,
}

impl Completion {
    fn item(&self, entry: &Entry) -> &CompletionItem {
        &self.lists[entry.list].1.items[entry.index]
    }

    fn incomplete(&self) -> bool {
        self.lists.iter().any(|(_, list)| list.incomplete)
    }

    pub fn is_visible(&self) -> bool {
        !self.entries.is_empty()
    }
}

pub(super) fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl EditorView {
    fn word_start(&self, at: usize) -> usize {
        let buffer = self.buffer();
        let (_, col) = buffer.point(at);
        let line_start = at - col;
        let before = buffer.text(line_start..at);
        let word = before
            .char_indices()
            .rev()
            .take_while(|(_, c)| is_word_char(*c))
            .last()
            .map_or(before.len(), |(index, _)| index);
        line_start + word
    }

    pub(super) fn completion_visible(&self) -> bool {
        self.completion.as_ref().is_some_and(Completion::is_visible)
    }

    pub(super) fn typed(&mut self, text: &str, cx: &mut Context<Self>) {
        let settings = cx.global::<Settings>().editor.completion;
        if !settings.enabled || self.single_line {
            return;
        }
        let Some(last) = text.chars().last() else {
            return;
        };
        let triggers = self.completion_triggers(cx);
        if triggers.contains(&last) {
            self.request_completion(self.cursor, Some(last), cx);
        } else if self.completion.is_some() {
            if self.completion.as_ref().is_some_and(Completion::incomplete) {
                let start = self.completion.as_ref().map_or(self.cursor, |c| c.start);
                self.request_completion(start, None, cx);
            }
        } else if is_word_char(last) && text.chars().all(is_word_char) {
            let start = self.word_start(self.cursor);
            self.request_completion(start, None, cx);
        }
    }

    fn completion_triggers(&self, cx: &mut Context<Self>) -> Vec<char> {
        let plugins = cx.global::<GlobalPlugins>().0.read(cx);
        self.document
            .providers()
            .filter_map(|provider| plugins.capabilities(provider)?.completion.clone())
            .flatten()
            .collect()
    }

    pub(super) fn show_completions(&mut self, _: &Show, _: &mut Window, cx: &mut Context<Self>) {
        let start = self.word_start(self.cursor);
        self.request_completion(start, None, cx);
    }

    fn request_completion(&mut self, start: usize, trigger: Option<char>, cx: &mut Context<Self>) {
        let plugins = cx.global::<GlobalPlugins>().0.clone();
        let document = self.id;
        let revision = self.document.revision();
        let offset = self.cursor;
        let providers: Vec<ProviderId> = self.document.providers().collect();
        let answers = plugins.update(cx, |plugins, cx| {
            plugins.ask_each(
                providers,
                |capabilities| capabilities.completion.is_some(),
                || Query::Completion {
                    document,
                    revision,
                    offset,
                    trigger,
                },
                cx,
            )
        });
        if answers.is_empty() {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            let (providers, receivers): (Vec<ProviderId>, Vec<_>) = answers.into_iter().unzip();
            let answers = futures::future::join_all(receivers).await;
            let lists: Vec<(ProviderId, CompletionList)> = providers
                .into_iter()
                .zip(answers)
                .filter_map(|(provider, answer)| match answer {
                    Ok(Answer::Completion(list)) => Some((provider, list)),
                    _ => None,
                })
                .collect();
            this.update(cx, |this, cx| this.completions_arrived(start, lists, cx))
                .ok();
        });
        match &mut self.completion {
            Some(completion) if completion.start == start => completion.request = Some(task),
            _ => {
                self.completion = Some(Completion {
                    start,
                    lists: Vec::new(),
                    entries: Vec::new(),
                    selected: 0,
                    scroll: UniformListScrollHandle::new(),
                    request: Some(task),
                    docs: Vec::new(),
                    resolving: None,
                    generation: 0,
                })
            }
        }
    }

    fn completions_arrived(
        &mut self,
        start: usize,
        lists: Vec<(ProviderId, CompletionList)>,
        cx: &mut Context<Self>,
    ) {
        let Some(completion) = self.completion.as_mut().filter(|c| c.start == start) else {
            return;
        };
        completion.request = None;
        completion.lists = lists;
        completion.generation += 1;
        self.refilter_completion(cx);
    }

    pub(super) fn refilter_completion(&mut self, cx: &mut Context<Self>) {
        let Some(completion) = self.completion.as_ref() else {
            return;
        };
        let start = completion.start;
        let cursor = self.cursor;
        let buffer = self.buffer();
        let valid = cursor >= start
            && cursor <= buffer.len()
            && buffer.point(start).0 == buffer.point(cursor).0
            && buffer.text(start..cursor).chars().all(is_word_char);
        if !valid {
            self.dismiss_completion(cx);
            return;
        }
        let query = buffer.text(start..cursor);
        let Some(completion) = self.completion.as_mut() else {
            return;
        };
        let previous = completion
            .entries
            .get(completion.selected)
            .map(|entry| (entry.list, entry.index));
        completion.entries = rank(&completion.lists, &query);
        completion.selected = previous
            .and_then(|previous| {
                completion
                    .entries
                    .iter()
                    .position(|entry| (entry.list, entry.index) == previous)
            })
            .filter(|_| !query.is_empty())
            .unwrap_or(0);
        completion
            .scroll
            .scroll_to_item(completion.selected, ScrollStrategy::Nearest);
        self.resolve_selected(cx);
        cx.notify();
    }

    pub(super) fn dismiss_completion(&mut self, cx: &mut Context<Self>) {
        if self.completion.take().is_some() {
            cx.notify();
        }
    }

    fn step_completion(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(completion) = self.completion.as_mut().filter(|c| c.is_visible()) else {
            return;
        };
        let len = completion.entries.len() as isize;
        let next = completion.selected as isize + by;
        completion.selected = if by.abs() == 1 {
            next.rem_euclid(len)
        } else {
            next.clamp(0, len - 1)
        } as usize;
        completion
            .scroll
            .scroll_to_item(completion.selected, ScrollStrategy::Nearest);
        self.resolve_selected(cx);
        cx.notify();
    }

    fn page(&self, cx: &Context<Self>) -> isize {
        cx.global::<Settings>().editor.completion.max_rows as isize
    }

    pub(super) fn completion_next(
        &mut self,
        _: &SelectNext,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_completion(1, cx);
    }

    pub(super) fn completion_previous(
        &mut self,
        _: &SelectPrevious,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_completion(-1, cx);
    }

    pub(super) fn completion_page_down(
        &mut self,
        _: &SelectPageDown,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = self.page(cx);
        self.step_completion(page, cx);
    }

    pub(super) fn completion_page_up(
        &mut self,
        _: &SelectPageUp,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = self.page(cx);
        self.step_completion(-page, cx);
    }

    pub(super) fn completion_dismiss(
        &mut self,
        _: &Dismiss,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_completion(cx);
    }

    pub(super) fn completion_accept(
        &mut self,
        _: &Accept,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.accept_completion(window, cx);
    }

    fn accept_completion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(completion) = self.completion.take() else {
            return;
        };
        let Some(entry) = completion.entries.get(completion.selected) else {
            cx.notify();
            return;
        };
        let item = completion.item(entry);
        let revision = completion.lists[entry.list].1.revision;
        match accept_edits(
            item,
            revision,
            completion.start,
            self.cursor,
            &self.document,
        ) {
            Some((edits, cursor)) => self.apply_group(edits, cursor, window, cx),
            None => cx.notify(),
        }
    }

    fn resolve_selected(&mut self, cx: &mut Context<Self>) {
        let document = self.id;
        let Some(completion) = self.completion.as_mut() else {
            return;
        };
        completion.resolving = None;
        let Some(entry) = completion.entries.get(completion.selected) else {
            completion.docs = Vec::new();
            return;
        };
        let documentation = completion.item(entry).documentation.clone();
        let list = completion.lists[entry.list].1.id;
        let (provider, index) = (entry.provider, entry.index);
        let docs = documentation
            .map(|source| self.markdown(&source, cx))
            .unwrap_or_default();
        let Some(completion) = self.completion.as_mut() else {
            return;
        };
        completion.docs = docs;
        let plugins = cx.global::<GlobalPlugins>().0.clone();
        let resolvable = plugins
            .read(cx)
            .capabilities(provider)
            .is_some_and(|capabilities| capabilities.resolve);
        if !resolvable {
            return;
        }
        let answer = plugins.update(cx, |plugins, cx| {
            plugins.ask(
                provider,
                Query::Resolve {
                    document,
                    list,
                    index,
                },
                cx,
            )
        });
        let Some(answer) = answer else {
            return;
        };
        let Some(completion) = self.completion.as_mut() else {
            return;
        };
        let generation = completion.generation;
        let selected = completion.selected;
        completion.resolving = Some(cx.spawn(async move |this, cx| {
            let Ok(Answer::Resolved(resolved)) = answer.await else {
                return;
            };
            this.update(cx, |this, cx| {
                let Some(completion) = this
                    .completion
                    .as_mut()
                    .filter(|c| c.generation == generation && c.selected == selected)
                else {
                    return;
                };
                let Some(entry) = completion.entries.get(selected) else {
                    return;
                };
                let item = &mut completion.lists[entry.list].1.items[entry.index];
                if resolved.detail.is_some() {
                    item.detail = resolved.detail;
                }
                if resolved.documentation.is_some() {
                    item.documentation = resolved.documentation;
                }
                let documentation = item.documentation.clone();
                completion.resolving = None;
                let docs = documentation
                    .map(|source| this.markdown(&source, cx))
                    .unwrap_or_default();
                if let Some(completion) = this.completion.as_mut() {
                    completion.docs = docs;
                }
                cx.notify();
            })
            .ok();
        }));
    }

    pub(super) fn completion_popup(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let completion = self.completion.as_ref().filter(|c| c.is_visible())?;
        if !self.focus_handle.is_focused(window) {
            return None;
        }
        let settings = cx.global::<Settings>().clone();
        let target = self.bounds_for_offset(completion.start, window, cx)?;
        let ui = &settings.ui;
        let row_height = settings.font.line_height() + ui.space(1.);
        let sizing = settings.editor.completion;
        let viewport = window.viewport_size();
        let fits = ((viewport.height * sizing.window_fraction) / row_height).floor() as usize;
        let rows = completion
            .entries
            .len()
            .min(sizing.max_rows)
            .min(fits.max(1));
        let width = sizing.width.min(viewport.width * sizing.window_fraction);
        let docs_width = sizing
            .docs_width
            .min(viewport.width * sizing.window_fraction);

        let list = panel(
            ElementId::NamedInteger("completion".into(), completion.generation as u64),
            &settings,
        )
        .w(width)
        .p(ui.space(1.))
        .child(
            uniform_list(
                "completion-items",
                completion.entries.len(),
                cx.processor(move |this, range: Range<usize>, _, cx| {
                    this.completion_rows(range, row_height, cx)
                }),
            )
            .track_scroll(&completion.scroll)
            .h(row_height * rows as f32),
        );

        let docs = (!completion.docs.is_empty()).then(|| {
            panel("completion-docs".into(), &settings)
                .w(docs_width)
                .max_h(row_height * rows as f32 + ui.space(2.))
                .overflow_y_scroll()
                .py(ui.space(3.))
                .flex()
                .flex_col()
                .text_size(ui.text_normal)
                .children(markdown::render(&completion.docs, &settings))
        });
        let docs_fit_right = target.left() + width + docs_width + ui.space(4.) <= viewport.width;

        let row = div()
            .flex()
            .items_start()
            .gap(ui.space(1.))
            .when(!docs_fit_right, |row| row.flex_row_reverse())
            .child(list)
            .children(docs);
        let anchor_corner = if docs_fit_right {
            Anchor::TopLeft
        } else {
            Anchor::TopRight
        };
        let attach_corner = if docs_fit_right {
            Anchor::BottomLeft
        } else {
            Anchor::BottomRight
        };
        let target = if docs_fit_right {
            target
        } else {
            gpui::Bounds::from_corners(
                point(target.left() + width, target.top()),
                point(target.left() + width, target.bottom()),
            )
        };
        Some(
            deferred(
                anchored()
                    .attach(target, attach_corner)
                    .anchor(anchor_corner)
                    .offset(point(Pixels::ZERO, ui.space(1.)))
                    .snap_to_window_with_margin(ui.space(2.))
                    .child(row),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }

    fn completion_rows(
        &mut self,
        range: Range<usize>,
        row_height: Pixels,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let settings = cx.global::<Settings>().clone();
        let theme = &settings.theme;
        let ui = &settings.ui;
        let Some(completion) = self.completion.as_ref() else {
            return Vec::new();
        };
        let highlight = HighlightStyle {
            color: Some(theme.accent(Some("blue")).unwrap_or(theme.cursor).into()),
            font_weight: Some(FontWeight::BOLD),
            ..Default::default()
        };
        range
            .filter_map(|row| {
                let entry = completion.entries.get(row)?;
                let item = completion.item(entry);
                let label = SharedString::from(item.label.clone());
                let highlights = entry.positions.iter().filter_map(|&start| {
                    let len = item.label.get(start..)?.chars().next()?.len_utf8();
                    Some((start..start + len, highlight))
                });
                let icon = item.kind.map(|kind| {
                    div()
                        .size(ui.text_normal + ui.space(1.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(theme
                            .accent(Some(kind.accent()))
                            .unwrap_or(theme.text_muted))
                        .text_color(theme.editor_bg)
                        .text_size(ui.text_small)
                        .font_weight(FontWeight::BOLD)
                        .child(kind.letter())
                });
                let icon = div()
                    .flex_none()
                    .w(ui.text_normal + ui.space(1.))
                    .children(icon);
                Some(
                    div()
                        .id(row)
                        .h(row_height)
                        .px(ui.space(1.5))
                        .flex()
                        .items_center()
                        .gap(ui.space(1.5))
                        .rounded(ui.radius_small)
                        .cursor_pointer()
                        .when(row == completion.selected, |row| row.bg(theme.selection))
                        .when(row != completion.selected, |row| {
                            row.hover(|row| row.bg(theme.hover_bg))
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(completion) = this.completion.as_mut() {
                                completion.selected = row;
                            }
                            this.accept_completion(window, cx);
                        }))
                        .child(icon)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .child(StyledText::new(label).with_highlights(highlights)),
                        )
                        .children(item.detail.clone().map(|detail| {
                            div()
                                .flex_shrink(1.)
                                .max_w(ui.space(40.))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .text_size(ui.text_small)
                                .text_color(theme.text_muted)
                                .child(detail)
                        }))
                        .into_any_element(),
                )
            })
            .collect()
    }
}

fn rank(lists: &[(ProviderId, CompletionList)], query: &str) -> Vec<Entry> {
    let mut ranked: Vec<(i32, &str, Entry)> = lists
        .iter()
        .enumerate()
        .flat_map(|(list, (provider, items))| {
            items
                .items
                .iter()
                .enumerate()
                .filter_map(move |(index, item)| {
                    let (score, positions) = if query.is_empty() {
                        (0, Vec::new())
                    } else {
                        let found = fuzzy_match(query, &item.filter)?;
                        let positions = if item.filter == item.label {
                            found.positions
                        } else {
                            fuzzy_match(query, &item.label)
                                .map(|label| label.positions)
                                .unwrap_or_default()
                        };
                        (found.score, positions)
                    };
                    Some((
                        score,
                        item.sort.as_str(),
                        Entry {
                            provider: *provider,
                            list,
                            index,
                            positions,
                        },
                    ))
                })
        })
        .collect();
    ranked.sort_by(|a, b| (Reverse(a.0), a.1).cmp(&(Reverse(b.0), b.1)));
    ranked.into_iter().map(|(_, _, entry)| entry).collect()
}

pub(super) fn accept_edits(
    item: &CompletionItem,
    revision: u64,
    start: usize,
    cursor: usize,
    document: &Document,
) -> Option<(Vec<Edit>, usize)> {
    let main = match &item.edit {
        Some(edit) => {
            let range = document.map_range(revision, edit.start..edit.end)?;
            Edit {
                start: range.start.min(cursor),
                end: range.end.max(cursor),
                text: edit.text.clone(),
            }
        }
        None => Edit {
            start,
            end: cursor,
            text: item.insert.clone(),
        },
    };
    let mut edits = vec![main.clone()];
    for extra in &item.extra {
        let range = document.map_range(revision, extra.start..extra.end)?;
        edits.push(Edit {
            start: range.start,
            end: range.end,
            text: extra.text.clone(),
        });
    }
    edits.sort_by_key(|edit| (edit.start, edit.end));
    if edits.windows(2).any(|pair| pair[0].end > pair[1].start) {
        return None;
    }
    let shift: isize = edits
        .iter()
        .filter(|edit| edit.end <= main.start && *edit != &main)
        .map(|edit| edit.text.len() as isize - (edit.end - edit.start) as isize)
        .sum();
    let cursor = (main.start + main.text.len()).checked_add_signed(shift)?;
    edits.reverse();
    Some((edits, cursor))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(edit: Option<Edit>, extra: Vec<Edit>) -> CompletionItem {
        CompletionItem {
            label: "foo".into(),
            detail: None,
            kind: None,
            filter: "foo".into(),
            sort: "foo".into(),
            edit,
            insert: "foo".into(),
            extra,
            documentation: None,
        }
    }

    fn edit(start: usize, end: usize, text: &str) -> Edit {
        Edit {
            start,
            end,
            text: text.into(),
        }
    }

    fn document(text: &str) -> Document {
        let mut document = Document::new();
        document.apply(edit(0, 0, text)).unwrap();
        document.track(ProviderId(1));
        document
    }

    #[test]
    fn typing_after_the_request_is_replaced_too() {
        let mut doc = document("let x = f");
        let asked = doc.revision();
        doc.apply(edit(9, 9, "o")).unwrap();
        let (edits, cursor) =
            accept_edits(&item(Some(edit(8, 9, "foo()")), vec![]), asked, 8, 10, &doc).unwrap();
        assert_eq!(edits, [edit(8, 10, "foo()")]);
        assert_eq!(cursor, 13);
    }

    #[test]
    fn imports_above_shift_the_cursor() {
        let doc = document("let x = fo");
        let asked = doc.revision();
        let (edits, cursor) = accept_edits(
            &item(Some(edit(8, 10, "foo")), vec![edit(0, 0, "use a;\n")]),
            asked,
            8,
            10,
            &doc,
        )
        .unwrap();
        assert_eq!(edits, [edit(8, 10, "foo"), edit(0, 0, "use a;\n")]);
        assert_eq!(cursor, 18);
    }

    #[test]
    fn without_an_edit_the_typed_word_is_replaced() {
        let doc = document("fo");
        let (edits, cursor) =
            accept_edits(&item(None, vec![]), doc.revision(), 0, 2, &doc).unwrap();
        assert_eq!(edits, [edit(0, 2, "foo")]);
        assert_eq!(cursor, 3);
    }

    #[test]
    fn overlapping_extras_are_refused() {
        let doc = document("let x = fo");
        let overlapping = item(Some(edit(8, 10, "foo")), vec![edit(9, 10, "x")]);
        assert!(accept_edits(&overlapping, doc.revision(), 8, 10, &doc).is_none());
    }

    #[test]
    fn ranking_prefers_score_then_sort_text() {
        let list = |labels: &[(&str, &str)]| CompletionList {
            id: 1,
            revision: 0,
            incomplete: false,
            items: labels
                .iter()
                .map(|(label, sort)| CompletionItem {
                    label: (*label).into(),
                    filter: (*label).into(),
                    sort: (*sort).into(),
                    ..item(None, vec![])
                })
                .collect(),
        };
        let lists = vec![(
            ProviderId(1),
            list(&[("bar", "2"), ("baz", "1"), ("qux", "0")]),
        )];
        let labels = |query: &str| -> Vec<String> {
            rank(&lists, query)
                .iter()
                .map(|entry| lists[0].1.items[entry.index].label.clone())
                .collect()
        };
        assert_eq!(labels(""), ["qux", "baz", "bar"]);
        assert_eq!(labels("ba"), ["baz", "bar"]);
    }
}
