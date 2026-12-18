use std::ops::Range;

use gpui::{
    App, Bounds, Context, DispatchPhase, Entity, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Window, point,
};
use std::time::Duration;

use super::EditorView;
use super::rows::shape;
use crate::settings::Settings;

const AUTOSCROLL_TICK: Duration = Duration::from_millis(16);

#[derive(Clone, Copy)]
enum Unit {
    Word,
    Line,
}

#[derive(Default)]
pub(super) struct Drag {
    pub(super) active: bool,
    point: Point<Pixels>,
    autoscrolling: bool,
    origin: Option<(Unit, Range<usize>)>,
}

impl EditorView {
    pub(super) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        self.dismiss_completion(cx);
        let offset = self.offset_for_point(event.position, window, cx);
        let unit = match event.click_count {
            2 => Some(Unit::Word),
            n if n >= 3 => Some(Unit::Line),
            _ => None,
        };
        let origin = unit.map(|unit| (unit, self.unit_at(unit, offset)));
        match &origin {
            Some((_, range)) => {
                self.anchor = range.start;
                self.move_to(range.end, true, window, cx);
            }
            None => self.move_to(offset, event.modifiers.shift, window, cx),
        }
        self.drag = Drag {
            active: true,
            point: event.position,
            autoscrolling: false,
            origin,
        };
    }
    pub(super) fn listen_for_drag(entity: &Entity<Self>, window: &mut Window) {
        let editor = entity.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble {
                editor.update(cx, |this, cx| this.drag_move(event, window, cx));
            }
        });

        let editor = entity.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                editor.update(cx, |this, _| this.drag.active = false);
            }
        });
    }

    fn drag_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.drag.active {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag.active = false;
            return;
        }

        self.drag.point = event.position;
        self.select_to_drag_point(window, cx);
        if self.outside_vertically(event.position) && !self.drag.autoscrolling {
            self.start_autoscroll(window, cx);
        }
    }

    fn select_to_drag_point(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let offset = self.offset_for_point(self.drag.point, window, cx);
        let target = match self.drag.origin.clone() {
            None => offset,
            Some((unit, origin)) => {
                let range = self.unit_at(unit, offset);
                if range.start < origin.start {
                    self.anchor = origin.end;
                    range.start
                } else {
                    self.anchor = origin.start;
                    range.end.max(origin.end)
                }
            }
        };
        if target != self.cursor {
            self.move_to(target, true, window, cx);
        }
    }
    fn start_autoscroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drag.autoscrolling = true;
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(AUTOSCROLL_TICK).await;
                let keep_going = this.update_in(cx, |this, window, cx| {
                    if !this.drag.active || !this.outside_vertically(this.drag.point) {
                        this.drag.autoscrolling = false;
                        return false;
                    }
                    this.select_to_drag_point(window, cx);
                    true
                });
                if !matches!(keep_going, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn unit_at(&self, unit: Unit, offset: usize) -> Range<usize> {
        match unit {
            Unit::Word => self.buffer().word_at(offset),
            Unit::Line => self.buffer().line_range_at(offset),
        }
    }

    fn outside_vertically(&self, point: Point<Pixels>) -> bool {
        let bounds = self.scroll.0.borrow().base_handle.bounds();
        point.y < bounds.top() || point.y >= bounds.bottom()
    }

    fn offset_for_point(&self, point: Point<Pixels>, window: &Window, cx: &Context<Self>) -> usize {
        let settings = cx.global::<Settings>();
        let (bounds, scroll) = {
            let state = self.scroll.0.borrow();
            (state.base_handle.bounds(), state.base_handle.offset())
        };
        let content = point - bounds.origin - scroll;

        let line = (content.y / settings.font.line_height()).floor();
        let buffer = self.buffer();
        if line < 0. {
            return 0;
        }
        let line = line as usize;
        if line >= buffer.len_lines() {
            return buffer.len();
        }

        let text = buffer.line(line).unwrap_or_default();
        let shaped = shape(&text, &settings.font, settings.theme.text, window);
        buffer.offset_at(line, 0) + shaped.closest_index_for_x(content.x - self.gutter_width)
    }

    pub(super) fn bounds_for_offset(
        &self,
        offset: usize,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.bounds_for_bytes(offset..offset, window, cx)
    }

    pub(super) fn bounds_for_bytes(
        &self,
        range: Range<usize>,
        window: &Window,
        cx: &App,
    ) -> Option<Bounds<Pixels>> {
        let settings = cx.global::<Settings>();
        let line_height = settings.font.line_height();
        let (bounds, scroll) = {
            let state = self.scroll.0.borrow();
            (state.base_handle.bounds(), state.base_handle.offset())
        };
        let buffer = self.buffer();
        let start = range.start.min(buffer.len());
        let (line, col) = buffer.point(start);
        let top = bounds.top() + scroll.y + line_height * line as f32;
        if top + line_height <= bounds.top() || top >= bounds.bottom() {
            return None;
        }
        let text = buffer.line(line).unwrap_or_default();
        let line_start = start - col;
        let first = col.min(text.len());
        let last = range
            .end
            .saturating_sub(line_start)
            .clamp(first, text.len());
        let shaped = shape(&text, &settings.font, settings.theme.text, window);
        let left = bounds.left() + scroll.x + self.gutter_width;
        Some(Bounds::from_corners(
            point(left + shaped.x_for_index(first), top),
            point(left + shaped.x_for_index(last), top + line_height),
        ))
    }

    pub(super) fn hit_offset(&self, at: Point<Pixels>, window: &Window, cx: &App) -> Option<usize> {
        let settings = cx.global::<Settings>();
        let (bounds, scroll) = {
            let state = self.scroll.0.borrow();
            (state.base_handle.bounds(), state.base_handle.offset())
        };
        if !bounds.contains(&at) {
            return None;
        }
        let content = at - bounds.origin - scroll;
        let line = (content.y / settings.font.line_height()).floor();
        let x = content.x - self.gutter_width;
        if line < 0. || x < Pixels::ZERO {
            return None;
        }
        let line = line as usize;
        let buffer = self.buffer();
        let text = buffer.line(line)?;
        let shaped = shape(&text, &settings.font, settings.theme.text, window);
        shaped
            .index_for_x(x)
            .map(|index| buffer.offset_at(line, 0) + index)
    }
}
