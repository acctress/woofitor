use gpui::{
    App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, HighlightStyle, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Pixels, Render, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled, StyledText,
    Subscription, UniformListScrollHandle, Window, actions, div, uniform_list,
};
use std::ops::Range;
use std::sync::Arc;

use woofitor_core::fuzzy::{FuzzyMatch, rank};

use crate::editor::EditorView;
use crate::settings::Settings;
use crate::workspace::ModalView;

type OnShown<D> = Box<dyn FnOnce(&mut D)>;

actions!(picker, [SelectNext, SelectPrevious, Confirm, Cancel]);

#[derive(Clone)]
pub struct PickerItem {
    pub label: SharedString,
    pub detail: Option<SharedString>,
}

pub trait PickerDelegate: 'static {
    fn rank(query: &str, items: &[PickerItem]) -> Vec<(usize, FuzzyMatch)> {
        rank(query, items.iter().map(|item| item.label.as_ref()))
    }

    fn empty_text(&self, _cx: &App) -> SharedString {
        "No matches".into()
    }

    fn confirm(&mut self, index: usize, window: &mut Window, cx: &mut App);

    fn preview(&mut self, _index: usize, _window: &mut Window, _cx: &mut App) {}

    fn cancel(&mut self, _window: &mut Window, _cx: &mut App) {}
}

pub struct Picker<D: PickerDelegate> {
    delegate: D,
    query: Entity<EditorView>,
    items: Arc<[PickerItem]>,
    shown: Arc<[PickerItem]>,
    on_shown: Option<OnShown<D>>,
    matches: Vec<(usize, FuzzyMatch)>,
    selected: usize,
    scroll: UniformListScrollHandle,
    searched: String,
    search_id: usize,
    searching: bool,
    confirm_queued: bool,
    done: bool,
    _subscription: Subscription,
}

impl<D: PickerDelegate> EventEmitter<DismissEvent> for Picker<D> {}

impl<D: PickerDelegate> Picker<D> {
    pub fn new(
        delegate: D,
        items: Vec<PickerItem>,
        selected: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(EditorView::single_line);
        let _subscription = cx.observe_in(&query, window, |this, _, window, cx| {
            this.search(window, cx)
        });
        let matches = (0..items.len())
            .map(|index| {
                let unranked = FuzzyMatch {
                    score: 0,
                    positions: Vec::new(),
                };
                (index, unranked)
            })
            .collect();

        let scroll = UniformListScrollHandle::new();
        scroll.scroll_to_item(selected, ScrollStrategy::Center);
        let items: Arc<[PickerItem]> = items.into();
        Self {
            delegate,
            query,
            shown: items.clone(),
            items,
            on_shown: None,
            matches,
            selected,
            scroll,
            searched: String::new(),
            search_id: 0,
            searching: false,
            confirm_queued: false,
            done: false,
            _subscription,
        }
    }

    pub fn set_items(
        &mut self,
        items: Vec<PickerItem>,
        on_shown: impl FnOnce(&mut D) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.items = items.into();
        self.on_shown = Some(Box::new(on_shown));
        let keep = self
            .matches
            .get(self.selected)
            .map(|&(index, _)| self.shown[index].label.clone());
        let text = self.query.read(cx).text();
        self.run_search(text, keep, window, cx);
    }

    fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.query.read(cx).text();
        if text == self.searched {
            return;
        }
        self.run_search(text, None, window, cx);
    }

    fn run_search(
        &mut self,
        text: String,
        keep: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.searched = text.clone();
        self.search_id += 1;
        self.searching = true;

        let id = self.search_id;
        let items = self.items.clone();
        let ranked = items.clone();
        let ranking = cx.background_spawn(async move { D::rank(&text, &ranked) });
        cx.spawn_in(window, async move |this, cx| {
            let matches = ranking.await;
            this.update_in(cx, |this, window, cx| {
                if this.search_id != id {
                    return;
                }
                this.searching = false;
                this.shown = items;
                this.matches = matches;
                if let Some(on_shown) = this.on_shown.take() {
                    on_shown(&mut this.delegate);
                }
                let row = keep
                    .and_then(|label| {
                        this.matches
                            .iter()
                            .position(|&(index, _)| this.shown[index].label == label)
                    })
                    .unwrap_or(0);
                this.select(row, window, cx);
                if std::mem::take(&mut this.confirm_queued) {
                    this.confirm(window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn select(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = row;
        self.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
        if let Some(&(index, _)) = self.matches.get(row) {
            self.delegate.preview(index, window, cx);
        }
        cx.notify();
    }

    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.matches.len();
        if len == 0 {
            return;
        }
        let row = if forward {
            (self.selected + 1) % len
        } else {
            (self.selected + len - 1) % len
        };
        self.select(row, window, cx);
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.done {
            return;
        }
        if self.searching {
            self.confirm_queued = true;
            return;
        }
        let Some(&(index, _)) = self.matches.get(self.selected) else {
            return;
        };
        self.done = true;
        self.delegate.confirm(index, window, cx);
        cx.emit(DismissEvent);
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let settings = cx.global::<Settings>().clone();
        let theme = &settings.theme;
        let highlight = HighlightStyle {
            color: Some(theme.cursor.into()),
            font_weight: Some(FontWeight::BOLD),
            ..Default::default()
        };

        range
            .filter_map(|row| {
                let (index, found) = self.matches.get(row)?;
                let item = &self.shown[*index];
                let highlights = found.positions.iter().map(|&start| {
                    let len = item.label[start..].chars().next().map_or(0, char::len_utf8);
                    (start..start + len, highlight)
                });
                let label = StyledText::new(item.label.clone()).with_highlights(highlights);

                let row_el = div()
                    .id(row)
                    .h(row_height(&settings))
                    .px(settings.ui.space(2.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(settings.ui.space(4.))
                    .rounded(settings.ui.radius_small)
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.hover_bg))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.selected = row;
                        this.confirm(window, cx);
                    }))
                    .child(div().min_w_0().overflow_hidden().child(label))
                    .children(item.detail.clone().map(|detail| {
                        div()
                            .flex_none()
                            .text_size(settings.ui.text_small)
                            .text_color(theme.text_muted)
                            .child(detail)
                    }));
                let row_el = if row == self.selected {
                    row_el.bg(theme.hover_bg)
                } else {
                    row_el
                };
                Some(row_el.into_any_element())
            })
            .collect()
    }
}

impl<D: PickerDelegate> ModalView for Picker<D> {
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.done {
            self.done = true;
            self.delegate.cancel(window, cx);
        }
        cx.emit(DismissEvent);
    }
}

impl<D: PickerDelegate> Focusable for Picker<D> {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query.focus_handle(cx)
    }
}

fn row_height(settings: &Settings) -> Pixels {
    settings.font.line_height() + settings.ui.space(2.)
}

impl<D: PickerDelegate> Render for Picker<D> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = cx.global::<Settings>().clone();
        let theme = &settings.theme;
        let ui = &settings.ui;
        let rows = self.matches.len().min(ui.picker.max_rows);
        let width =
            (window.viewport_size().width * ui.picker.window_fraction).min(ui.picker.max_width);

        let list = if self.matches.is_empty() {
            div()
                .h(row_height(&settings))
                .px(ui.space(2.))
                .flex()
                .items_center()
                .text_color(theme.text_muted)
                .child(self.delegate.empty_text(cx))
                .into_any_element()
        } else {
            uniform_list(
                "picker-items",
                self.matches.len(),
                cx.processor(|this, range: Range<usize>, _window, cx| this.render_rows(range, cx)),
            )
            .track_scroll(&self.scroll)
            .h(row_height(&settings) * rows as f32)
            .into_any_element()
        };

        div()
            .key_context("Picker")
            .on_action(cx.listener(|this, _: &SelectNext, window, cx| this.step(true, window, cx)))
            .on_action(
                cx.listener(|this, _: &SelectPrevious, window, cx| this.step(false, window, cx)),
            )
            .on_action(cx.listener(|this, _: &Confirm, window, cx| this.confirm(window, cx)))
            .on_action(cx.listener(|this, _: &Cancel, window, cx| this.dismiss(window, cx)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(width)
            .flex()
            .flex_col()
            .bg(theme.panel_bg)
            .border_1()
            .border_color(theme.border)
            .rounded(ui.radius)
            .shadow_lg()
            .overflow_hidden()
            .cursor_default()
            .text_size(ui.text_normal)
            .text_color(theme.text)
            .child(
                div()
                    .h(settings.font.line_height() + ui.space(3.))
                    .px(ui.space(2.5))
                    .py(ui.space(1.5))
                    .border_b_1()
                    .border_color(theme.border)
                    .bg(theme.editor_bg)
                    .child(self.query.clone()),
            )
            .child(div().p(ui.space(1.)).child(list))
    }
}
