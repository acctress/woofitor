use gpui::{
    BoxShadow, ContentMask, Div, IntoElement, Path, PathBuilder, Pixels, Rgba, Styled, Window,
    bounds, canvas, div, point, px, size,
};

use std::collections::HashMap;
use std::time::{Duration, Instant};

use woofitor_core::DiagnosticId;

use crate::settings::SquiggleSettings;

#[derive(Default)]
pub(super) struct Births(HashMap<DiagnosticId, Instant>);

impl Births {
    pub fn sync(&mut self, ids: impl Iterator<Item = DiagnosticId>, now: Instant) {
        let mut current = HashMap::with_capacity(self.0.len());
        for id in ids {
            current.insert(id, self.0.get(&id).copied().unwrap_or(now));
        }
        self.0 = current;
    }

    pub fn opacity(&self, id: DiagnosticId, now: Instant, fade: Duration) -> f32 {
        let Some(born) = self.0.get(&id) else {
            return 1.;
        };
        if fade.is_zero() {
            return 1.;
        }
        let t = (now.saturating_duration_since(*born).as_secs_f32() / fade.as_secs_f32()).min(1.);
        1. - (1. - t) * (1. - t)
    }

    pub fn fading(&self, now: Instant, fade: Duration) -> bool {
        !fade.is_zero()
            && self
                .0
                .values()
                .any(|born| now.saturating_duration_since(*born) < fade)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Squiggle {
    pub left: Pixels,
    pub right: Pixels,
    pub color: Rgba,
}

fn center(row_height: Pixels, style: &SquiggleSettings) -> Pixels {
    row_height - style.amplitude - style.thickness / 2.
}

pub(super) fn glows(
    squiggles: &[Squiggle],
    row_height: Pixels,
    style: &SquiggleSettings,
) -> Vec<Div> {
    if !style.glow {
        return Vec::new();
    }
    let top = center(row_height, style) - style.amplitude;
    squiggles
        .iter()
        .map(|squiggle| {
            div()
                .absolute()
                .top(top)
                .left(squiggle.left)
                .w(squiggle.right - squiggle.left)
                .h(style.amplitude * 2.)
                .rounded_full()
                .shadow(vec![BoxShadow {
                    color: Rgba {
                        a: squiggle.color.a * style.glow_opacity,
                        ..squiggle.color
                    }
                    .into(),
                    offset: point(px(0.), px(0.)),
                    blur_radius: style.glow_radius,
                    spread_radius: px(0.),
                    inset: false,
                }])
        })
        .collect()
}

pub(super) fn waves(squiggles: Vec<Squiggle>, style: SquiggleSettings) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |row, _, window, _| {
            let mid = row.top() + center(row.size.height, &style);
            let reach = style.amplitude + style.thickness;
            for squiggle in &squiggles {
                let clip = bounds(
                    point(row.left() + squiggle.left, mid - reach),
                    size(squiggle.right - squiggle.left, reach * 2.),
                );
                let Some(path) = wave(row.left(), clip.left(), clip.right(), mid, &style) else {
                    continue;
                };
                paint_clipped(window, clip, path, squiggle.color);
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

fn paint_clipped(window: &mut Window, clip: gpui::Bounds<Pixels>, path: Path, color: Rgba) {
    window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
        window.paint_path(path, color)
    });
}

fn wave(
    origin: Pixels,
    left: Pixels,
    right: Pixels,
    mid: Pixels,
    style: &SquiggleSettings,
) -> Option<Path> {
    if right <= left {
        return None;
    }
    let half = style.wavelength / 2.;
    let phase = ((left - origin) / half).floor();
    let mut x = origin + half * phase;
    let mut up = phase.rem_euclid(2.) == 0.;
    let mut builder = PathBuilder::stroke(style.thickness);
    builder.move_to(point(x, mid));
    while x < right {
        let bend = if up {
            -style.amplitude
        } else {
            style.amplitude
        } * 2.;
        builder.curve_to(point(x + half, mid), point(x + half / 2., mid + bend));
        x += half;
        up = !up;
    }
    builder.build().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style() -> SquiggleSettings {
        SquiggleSettings {
            thickness: px(1.),
            amplitude: px(1.5),
            wavelength: px(6.),
            glow: true,
            glow_radius: px(6.),
            glow_opacity: 0.5,
        }
    }

    #[test]
    fn wave_sits_inside_the_row() {
        let style = style();
        let mid = center(px(20.), &style);
        assert!(mid - style.amplitude - style.thickness / 2. >= px(0.));
        assert_eq!(mid + style.amplitude + style.thickness / 2., px(20.));
    }

    #[test]
    fn empty_span_has_no_wave() {
        assert!(wave(px(0.), px(5.), px(5.), px(10.), &style()).is_none());
        assert!(wave(px(0.), px(5.), px(9.), px(10.), &style()).is_some());
    }

    #[test]
    fn glow_follows_the_setting() {
        let squiggle = Squiggle {
            left: px(2.),
            right: px(10.),
            color: gpui::rgb(0xff0000),
        };
        assert_eq!(glows(&[squiggle], px(20.), &style()).len(), 1);
        let off = SquiggleSettings {
            glow: false,
            ..style()
        };
        assert!(glows(&[squiggle], px(20.), &off).is_empty());
    }
}

#[cfg(test)]
mod births_tests {
    use super::*;
    use woofitor_core::{Buffer, Diagnostic, Diagnostics, ProviderId, Severity};

    fn two_ids() -> Vec<DiagnosticId> {
        let buffer = Buffer::new("abcdef");
        let mut diagnostics = Diagnostics::default();
        let error = |range| Diagnostic {
            range,
            severity: Severity::Error,
            message: "bad".into(),
            source: None,
        };
        diagnostics.set(ProviderId(1), vec![error(0..1), error(3..4)], &buffer);
        diagnostics.ids().collect()
    }

    #[test]
    fn new_diagnostics_fade_in_and_old_ones_stay_put() {
        let ids = two_ids();
        let fade = Duration::from_millis(200);
        let start = Instant::now();
        let mut births = Births::default();
        births.sync(ids[..1].iter().copied(), start);
        assert_eq!(births.opacity(ids[0], start, fade), 0.);
        assert!(births.fading(start, fade));

        let later = start + fade;
        births.sync(ids.iter().copied(), later);
        assert_eq!(births.opacity(ids[0], later, fade), 1.);
        assert_eq!(births.opacity(ids[1], later, fade), 0.);
        let half = births.opacity(ids[1], later + fade / 2, fade);
        assert!(half > 0.5 && half < 1., "{half}");
        assert!(!births.fading(later + fade, fade));
    }

    #[test]
    fn gone_diagnostics_are_forgotten_and_zero_fade_is_instant() {
        let ids = two_ids();
        let now = Instant::now();
        let mut births = Births::default();
        births.sync(ids.iter().copied(), now);
        births.sync(std::iter::empty(), now);
        assert!(births.0.is_empty());
        births.sync(ids.iter().copied(), now);
        assert_eq!(births.opacity(ids[0], now, Duration::ZERO), 1.);
        assert!(!births.fading(now, Duration::ZERO));
    }
}
