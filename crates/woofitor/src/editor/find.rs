use gpui::{App, AppContext, Context, Entity, Window};

use super::EditorView;
use crate::find_bar::{CloseFind, Find, FindBar, FindNext, FindPrevious, FindReplace};

impl EditorView {
    pub(super) fn find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        self.open_find(false, window, cx);
    }

    pub(super) fn find_replace(
        &mut self,
        _: &FindReplace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_find(true, window, cx);
    }

    pub(super) fn find_next(&mut self, _: &FindNext, window: &mut Window, cx: &mut Context<Self>) {
        self.step_find(true, window, cx);
    }

    pub(super) fn find_previous(
        &mut self,
        _: &FindPrevious,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_find(false, window, cx);
    }

    pub(super) fn close_find(
        &mut self,
        _: &CloseFind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.open_find_bar(cx) {
            Some(bar) => window.defer(cx, move |window, cx| {
                bar.update(cx, |bar, cx| bar.close(window, cx));
            }),
            None => cx.propagate(),
        }
    }

    pub(super) fn open_find_bar(&self, cx: &App) -> Option<Entity<FindBar>> {
        self.find_bar.clone().filter(|bar| bar.read(cx).is_open())
    }

    pub(super) fn shown_find_bar(&self, cx: &App) -> Option<Entity<FindBar>> {
        self.find_bar.clone().filter(|bar| bar.read(cx).is_shown())
    }

    fn step_find(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.open_find_bar(cx) {
            Some(bar) => window.defer(cx, move |window, cx| {
                bar.update(cx, |bar, cx| bar.select_next(forward, window, cx));
            }),
            None => self.open_find(false, window, cx),
        }
    }

    fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        let sel = self.selection();
        let selected = (!sel.is_empty())
            .then(|| self.buffer().text(sel.clone()))
            .filter(|text| !text.contains(['\n', '\r']));

        let bar = match &self.find_bar {
            Some(bar) => bar.clone(),
            None => {
                let editor = cx.entity();
                let bar = cx.new(|cx| FindBar::new(&editor, window, cx));
                self.find_bar = Some(bar.clone());
                bar
            }
        };
        window.defer(cx, move |window, cx| {
            bar.update(cx, |bar, cx| {
                bar.show(selected, replace, sel.start, window, cx)
            });
        });
    }
}
