use gpui::{
    Animation, AnimationExt, BoxShadow, Context, Div, IntoElement, ParentElement, Pixels, Rgba,
    Styled, Window, actions, div, ease_out_quint, point, px, white,
};
use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::ops::Range;
use std::time::{Duration, Instant};

use super::EditorView;

actions!(lightsaber, [Toggle]);

const TRAIL_FADE: Duration = Duration::from_millis(300);

#[derive(Default)]
pub(super) struct Caret {
    pub line: usize,
    pub x: Pixels,
    pub from_line: usize,
    pub from_x: Pixels,
    pub moves: usize,
    trail: VecDeque<TrailSegment>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TrailSegment {
    from: (usize, Pixels),
    to: (usize, Pixels),
    at: Instant,
}

#[derive(Clone, Copy)]
pub(super) struct Saber {
    pub now: Instant,
    pub trail: bool,
}

impl Caret {
    pub fn move_to(&mut self, line: usize, x: Pixels, saber: Option<Saber>) {
        if line == self.line && x == self.x {
            return;
        }
        if let Some(Saber { now, trail: true }) = saber {
            self.trail.push_back(TrailSegment {
                from: (self.line, self.x),
                to: (line, x),
                at: now,
            });
        }
        self.from_line = self.line;
        self.from_x = self.x;
        self.line = line;
        self.x = x;
        self.moves += 1;
    }

    pub fn prune_trail(&mut self, now: Instant) {
        while self
            .trail
            .front()
            .is_some_and(|s| now.saturating_duration_since(s.at) >= TRAIL_FADE)
        {
            self.trail.pop_front();
        }
    }

    pub fn clear_trail(&mut self) {
        self.trail.clear();
    }

    pub fn has_trail(&self) -> bool {
        !self.trail.is_empty()
    }
}

impl EditorView {
    pub(super) fn toggle_lightsaber(&mut self, _: &Toggle, _: &mut Window, cx: &mut Context<Self>) {
        self.lightsaber = !self.lightsaber;
        self.caret.clear_trail();
        cx.notify();
    }
}

pub(super) fn caret_slide() -> Animation {
    Animation::new(Duration::from_millis(90)).with_easing(ease_out_quint())
}

pub(super) fn cursor_bar(caret: &Caret, line_height: Pixels, color: Rgba) -> impl IntoElement {
    slide(
        caret,
        line_height,
        div().w(px(2.)).h_full(),
        div().size_full().bg(color).with_animation(
            ("cursor-blink", caret.moves),
            Animation::new(Duration::from_millis(1060)).repeat(),
            |bar, t| bar.opacity(((t * TAU).cos() * 1.5 + 0.5).clamp(0., 1.)),
        ),
    )
}

pub(super) fn saber_blade(caret: &Caret, line_height: Pixels, glow: Rgba) -> impl IntoElement {
    slide(
        caret,
        line_height,
        div().w(px(3.)).h_full().ml(px(-0.5)),
        div().size_full().rounded_full().bg(white()).shadow(vec![
            glow_shadow(glow, 1., 4., 1.),
            glow_shadow(glow, 0.5, 12., 2.),
        ]),
    )
}

fn slide(
    caret: &Caret,
    line_height: Pixels,
    frame: Div,
    body: impl IntoElement,
) -> impl IntoElement {
    let (from_x, to_x) = (caret.from_x, caret.x);
    let from_dy = line_height * (caret.from_line as f32 - caret.line as f32);

    frame
        .absolute()
        .top_0()
        .left(to_x)
        .child(body)
        .with_animation(
            ("cursor-move", caret.moves),
            caret_slide(),
            move |bar, t| {
                bar.left(from_x + (to_x - from_x) * t)
                    .top(from_dy * (1. - t))
            },
        )
}

fn glow_shadow(glow: Rgba, alpha: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color: Rgba {
            a: glow.a * alpha,
            ..glow
        }
        .into(),
        offset: point(px(0.), px(0.)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    }
}

pub(super) fn saber_trail(
    caret: &Caret,
    visible: &Range<usize>,
    now: Instant,
    line_height: Pixels,
    glow: Rgba,
) -> Vec<Div> {
    caret
        .trail
        .iter()
        .flat_map(|segment| {
            let age = now.saturating_duration_since(segment.at).as_secs_f32();
            let fade = 1. - ease_out_quint()((age / TRAIL_FADE.as_secs_f32()).min(1.));
            swept_bands(segment, visible).map(move |(line, left, right)| {
                let dy = line_height * (line as f32 - caret.line as f32);
                div()
                    .absolute()
                    .top(dy)
                    .left(left)
                    .w(right - left + px(3.))
                    .h(line_height)
                    .rounded(px(2.))
                    .bg(Rgba {
                        a: glow.a * 0.45 * fade,
                        ..glow
                    })
                    .shadow(vec![glow_shadow(glow, 0.6 * fade, 8., 0.)])
            })
        })
        .collect()
}

fn swept_bands(
    segment: &TrailSegment,
    visible: &Range<usize>,
) -> impl Iterator<Item = (usize, Pixels, Pixels)> {
    let ((from_line, from_x), (to_line, to_x)) = (segment.from, segment.to);
    let first = from_line.min(to_line).max(visible.start);
    let end = (from_line.max(to_line) + 1).min(visible.end);
    let span = to_line as f32 - from_line as f32;
    let x_at = move |t: f32| from_x + (to_x - from_x) * t.clamp(0., 1.);

    (first..end).map(move |line| {
        let (a, b) = if span == 0. {
            (from_x, to_x)
        } else {
            let offset = line as f32 - from_line as f32;
            (x_at((offset - 0.5) / span), x_at((offset + 0.5) / span))
        };
        (line, a.min(b), a.max(b))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saber(now: Instant) -> Option<Saber> {
        Some(Saber { now, trail: true })
    }

    #[test]
    fn moving_with_saber_records_a_segment() {
        let now = Instant::now();
        let mut caret = Caret::default();
        caret.move_to(2, px(40.), saber(now));
        assert_eq!(
            caret.trail.back(),
            Some(&TrailSegment {
                from: (0, px(0.)),
                to: (2, px(40.)),
                at: now,
            })
        );
    }

    #[test]
    fn staying_put_or_plain_caret_records_nothing() {
        let now = Instant::now();
        let mut caret = Caret::default();
        caret.move_to(0, px(0.), saber(now));
        caret.move_to(1, px(8.), None);
        caret.move_to(2, px(8.), Some(Saber { now, trail: false }));
        assert!(!caret.has_trail());
        assert_eq!(caret.moves, 2);
    }

    #[test]
    fn prune_drops_only_faded_segments() {
        let start = Instant::now();
        let mut caret = Caret::default();
        caret.move_to(1, px(0.), saber(start));
        caret.move_to(2, px(0.), saber(start + TRAIL_FADE / 2));
        caret.prune_trail(start + TRAIL_FADE);
        assert_eq!(caret.trail.len(), 1);
        caret.prune_trail(start + TRAIL_FADE * 2);
        assert!(!caret.has_trail());
    }

    #[test]
    fn same_line_sweep_is_one_band() {
        let segment = TrailSegment {
            from: (3, px(50.)),
            to: (3, px(10.)),
            at: Instant::now(),
        };
        let bands: Vec<_> = swept_bands(&segment, &(0..10)).collect();
        assert_eq!(bands, vec![(3, px(10.), px(50.))]);
    }

    #[test]
    fn diagonal_sweep_covers_each_line_once_and_clips_to_view() {
        let segment = TrailSegment {
            from: (0, px(0.)),
            to: (4, px(80.)),
            at: Instant::now(),
        };
        let bands: Vec<_> = swept_bands(&segment, &(0..10)).collect();
        assert_eq!(
            bands,
            vec![
                (0, px(0.), px(10.)),
                (1, px(10.), px(30.)),
                (2, px(30.), px(50.)),
                (3, px(50.), px(70.)),
                (4, px(70.), px(80.)),
            ]
        );
        let clipped: Vec<_> = swept_bands(&segment, &(2..4)).map(|b| b.0).collect();
        assert_eq!(clipped, vec![2, 3]);
        assert_eq!(swept_bands(&segment, &(6..9)).count(), 0);
    }
}
