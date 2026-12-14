//! A waveform of the recording to look into before playing: you above, the computer's sound
//! below, a ruler of time on top and a strip under it of what's there (the transcript's lines, or
//! the calls). Scroll on it to zoom in and out around the pointer, drag it (or scroll sideways) to
//! move along, click to play from exactly that moment. While it plays, it follows the playhead.
//!
//! Zoomed out, each column is the loudest 20 ms packet in it (the levels the recording keeps, read
//! without decoding); zoomed in to a few seconds, it's the sound itself, decoded.

use std::time::{Duration, Instant};

use egui::{Align2, Color32, FontId, Rect, RichText, Sense, Stroke, Vec2, pos2, vec2};
use recallcraft_model::{Stream, time};
use recallcraft_store::ring::{RingReader, SILENT_DB};

use super::style;

/// The closest it zooms in: half a second across.
pub const MIN_SPAN_MS: u64 = 500;
/// Spans this short or shorter show the sound itself rather than its levels.
const FINE_SPAN_MS: u64 = 15_000;
/// The rate the sound is decoded at for the waveform.
const FINE_RATE: u32 = 16_000;
const RULER: f32 = 16.0;
const LANE: f32 = 54.0;
const STRIP: f32 = 10.0;
/// Pixels a column.
const COLUMN: f32 = 2.0;

/// How the ruler names a moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Labels {
    /// Time since the start (a call): `12:30`.
    Since(u64),
    /// The time of day: `14:32:10`.
    Clock,
}

/// Something along the recording, drawn in the strip under the waveform (a line said, a call).
pub struct Span {
    pub from_ms: u64,
    pub to_ms: u64,
    pub color: Color32,
    pub label: String,
}

/// What's looked at, and what was read for it.
pub struct Wave {
    from_ms: u64,
    /// 0 until it's first shown: then it fits what there is.
    span_ms: u64,
    /// Keeps the playhead in view while it plays.
    pub follow: bool,
    /// The end of what there is, when last shown (a live recording grows).
    last_end: u64,
    data: Data,
}

#[derive(Default)]
struct Data {
    key: (u64, u64, usize),
    mic: Vec<(f32, f32)>,
    sys: Vec<(f32, f32)>,
    fine: bool,
    at: Option<Instant>,
}

impl Default for Wave {
    fn default() -> Wave {
        Wave { from_ms: 0, span_ms: 0, follow: true, last_end: 0, data: Data::default() }
    }
}

impl Wave {
    /// Look at `[from, from + span)` (it stops following the playhead until Play).
    pub fn focus(&mut self, from_ms: u64, span_ms: u64) {
        self.from_ms = from_ms;
        self.span_ms = span_ms.max(MIN_SPAN_MS);
        self.follow = false;
    }

    /// Look at the same length of time, with `at_ms` in its middle.
    pub fn center_on(&mut self, at_ms: u64) {
        let span = self.span_ms.max(MIN_SPAN_MS);
        self.focus(at_ms.saturating_sub(span / 2), span);
    }

    /// What's in view: (from, to) in ms; None before it's first shown.
    pub fn visible(&self) -> Option<(u64, u64)> {
        (self.span_ms > 0).then_some((self.from_ms, self.from_ms + self.span_ms))
    }

    pub fn is_set(&self) -> bool {
        self.span_ms > 0
    }
}

/// The view kept inside `[a, b)` and no shorter than [`MIN_SPAN_MS`].
pub fn clamp_view(from_ms: u64, span_ms: u64, a: u64, b: u64) -> (u64, u64) {
    let whole = b.saturating_sub(a).max(MIN_SPAN_MS);
    let span = span_ms.clamp(MIN_SPAN_MS, whole);
    let latest = b.saturating_sub(span).max(a);
    (from_ms.clamp(a, latest), span)
}

/// Zoomed by `factor` (under 1 is closer) around `anchor_ms`, which stays where it is on screen.
pub fn zoom(from_ms: u64, span_ms: u64, anchor_ms: u64, factor: f64) -> (u64, u64) {
    if !factor.is_finite() || factor <= 0.0 || span_ms == 0 {
        return (from_ms, span_ms);
    }
    let anchor = anchor_ms.clamp(from_ms, from_ms + span_ms);
    let new_span = ((span_ms as f64 * factor).round() as u64).max(MIN_SPAN_MS);
    let before = (anchor - from_ms) as f64 / span_ms as f64;
    let from = anchor.saturating_sub((before * new_span as f64).round() as u64);
    (from, new_span)
}

/// The ruler's step: the first that leaves `min_px` between ticks.
pub fn tick_step(span_ms: u64, width_px: f32, min_px: f32) -> u64 {
    const STEPS: [u64; 18] = [
        100, 200, 500, 1_000, 2_000, 5_000, 10_000, 15_000, 30_000, 60_000, 120_000, 300_000, 600_000, 900_000, 1_800_000, 3_600_000, 7_200_000,
        21_600_000,
    ];
    let per_px = span_ms.max(1) as f32 / width_px.max(1.0);
    STEPS.iter().copied().find(|s| *s as f32 / per_px >= min_px).unwrap_or(21_600_000)
}

/// The view moved on so the playhead at `at_ms` stays in it (a page at a time).
pub fn follow(from_ms: u64, span_ms: u64, at_ms: u64) -> u64 {
    let lead = span_ms / 12;
    if at_ms < from_ms || at_ms > from_ms + span_ms - lead { at_ms.saturating_sub(lead) } else { from_ms }
}

fn level_height(db: f32) -> f32 {
    if db <= SILENT_DB + 1.0 {
        return 0.0;
    }
    ((db + 65.0) / 55.0).clamp(0.03, 1.0)
}

/// A sample's height on the same scale as the levels (a peak is about 6 dB over the loudness).
fn sample_height(s: f32) -> f32 {
    let a = s.abs() * 0.5;
    if !a.is_finite() || a < 1e-5 {
        return 0.0;
    }
    level_height(20.0 * a.log10()).copysign(s)
}

/// Each column's lowest and highest point, from a stream's decoded sound.
fn columns_from_samples(samples: &[f32], cols: usize) -> Vec<(f32, f32)> {
    let mut out = vec![(0.0, 0.0); cols];
    if samples.is_empty() || cols == 0 {
        return out;
    }
    for (c, o) in out.iter_mut().enumerate() {
        let a = c * samples.len() / cols;
        let b = ((c + 1) * samples.len() / cols).max(a + 1).min(samples.len());
        let Some(part) = samples.get(a..b) else { continue };
        let (lo, hi) = part.iter().fold((0f32, 0f32), |(lo, hi), s| (lo.min(*s), hi.max(*s)));
        *o = (sample_height(lo), sample_height(hi));
    }
    out
}

/// Each column's loudness, from the levels kept with the recording.
fn columns_from_levels(reader: &mut RingReader, stream: Stream, from_ms: u64, span_ms: u64, cols: usize) -> Vec<(f32, f32)> {
    let (from_us, span_us) = (from_ms * 1000, span_ms * 1000);
    let step = (span_us / cols.max(1) as u64).max(recallcraft_store::ring::FRAME_US);
    let levels = reader.levels(stream, from_us, from_us + span_us, step);
    (0..cols)
        .map(|c| {
            let at = c as u64 * span_us / cols.max(1) as u64;
            let h = levels.get((at / step) as usize).copied().map_or(0.0, level_height);
            (-h, h)
        })
        .collect()
}

fn read(d: &mut Data, reader: &mut RingReader, from_ms: u64, span_ms: u64, cols: usize) {
    d.fine = span_ms <= FINE_SPAN_MS;
    if d.fine {
        let n = (span_ms * u64::from(FINE_RATE) / 1000) as usize;
        d.mic = columns_from_samples(&reader.read(Stream::Mic, from_ms * 1000, n, FINE_RATE), cols);
        d.sys = columns_from_samples(&reader.read(Stream::System, from_ms * 1000, n, FINE_RATE), cols);
    } else {
        d.mic = columns_from_levels(reader, Stream::Mic, from_ms, span_ms, cols);
        d.sys = columns_from_levels(reader, Stream::System, from_ms, span_ms, cols);
    }
    d.key = (from_ms, span_ms, cols);
    d.at = Some(Instant::now());
}

fn label(t: u64, labels: Labels, step: u64) -> String {
    let base = match labels {
        Labels::Since(start) => time::clock(t.saturating_sub(start)),
        Labels::Clock => time::local_time_s(t),
    };
    if step < 1000 { format!("{base}.{}", (t % 1000) / 100) } else { base }
}

/// What the waveform shows: the stretch there is (`bounds`, ms), whether it's still growing, the
/// playhead, the strip's spans, and the names of the two lanes.
pub struct Shown<'a> {
    pub bounds: (u64, u64),
    pub live: bool,
    pub at: Option<u64>,
    pub playing: bool,
    pub spans: &'a [Span],
    pub labels: Labels,
    pub you: &'a str,
    pub them: &'a str,
}

/// Draws the waveform with its zoom controls; the moment clicked, to play from there.
pub fn show(ui: &mut egui::Ui, w: &mut Wave, reader: &mut RingReader, s: &Shown) -> Option<u64> {
    let dark = ui.visuals().dark_mode;
    let (a, b) = (s.bounds.0, s.bounds.1.max(s.bounds.0 + 1));
    if w.span_ms == 0 {
        w.from_ms = a;
        w.span_ms = b - a;
        w.last_end = b;
    }
    // A live recording grows: a view at its end stays at its end.
    if s.live && !(w.follow && s.playing) && w.from_ms + w.span_ms + 1500 >= w.last_end {
        w.from_ms = b.saturating_sub(w.span_ms);
    }
    w.last_end = b;
    if w.follow
        && s.playing
        && let Some(t) = s.at
    {
        w.from_ms = follow(w.from_ms, w.span_ms, t);
    }
    (w.from_ms, w.span_ms) = clamp_view(w.from_ms, w.span_ms, a, b);

    let mut clicked = None;
    // The controls.
    ui.horizontal(|ui| {
        let center = s.at.filter(|t| (w.from_ms..w.from_ms + w.span_ms).contains(t)).unwrap_or(w.from_ms + w.span_ms / 2);
        if ui.button("🔍+").on_hover_text("Zoom in (or scroll up on the waveform)").clicked() {
            (w.from_ms, w.span_ms) = zoom(w.from_ms, w.span_ms, center, 0.5);
        }
        if ui.button("🔍−").on_hover_text("Zoom out (or scroll down on the waveform)").clicked() {
            (w.from_ms, w.span_ms) = zoom(w.from_ms, w.span_ms, center, 2.0);
        }
        if ui.button("Fit").on_hover_text("Show all of it").clicked() {
            w.from_ms = a;
            w.span_ms = b - a;
        }
        ui.checkbox(&mut w.follow, "Follow").on_hover_text("Keep what's playing in view");
        let shown = time::duration_words(w.span_ms);
        let (x, y) = (label(w.from_ms, s.labels, 1000), label(w.from_ms + w.span_ms, s.labels, 1000));
        ui.label(RichText::new(format!("{x} – {y} · {shown} shown")).small().weak());
        ui.label(RichText::new("Scroll to zoom · drag to move · click to play from there").small().weak());
    });
    (w.from_ms, w.span_ms) = clamp_view(w.from_ms, w.span_ms, a, b);

    let height = RULER + 2.0 * LANE + STRIP + 4.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    let width = rect.width().max(1.0);
    let to_time = |x: f32, from: u64, span: u64| from + (((x - rect.left()) / width).clamp(0.0, 1.0) as f64 * span as f64) as u64;

    // Zoom and move.
    if resp.dragged() {
        let dx = resp.drag_delta().x;
        let moved = (dx.abs() / width) as f64 * w.span_ms as f64;
        w.from_ms = if dx > 0.0 { w.from_ms.saturating_sub(moved as u64) } else { w.from_ms + moved as u64 };
        w.follow = false;
    }
    if let Some(p) = resp.hover_pos() {
        let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
        let mut factor = 1.0f64;
        if scroll.y != 0.0 {
            factor *= f64::from(-scroll.y * 0.003).exp();
        }
        if (pinch - 1.0).abs() > f32::EPSILON && pinch > 0.0 {
            factor /= f64::from(pinch);
        }
        if (factor - 1.0).abs() > 1e-6 {
            let anchor = to_time(p.x, w.from_ms, w.span_ms);
            (w.from_ms, w.span_ms) = zoom(w.from_ms, w.span_ms, anchor, factor);
        }
        if scroll.x != 0.0 {
            let moved = (scroll.x.abs() / width) as f64 * w.span_ms as f64;
            w.from_ms = if scroll.x > 0.0 { w.from_ms.saturating_sub(moved as u64) } else { w.from_ms + moved as u64 };
            w.follow = false;
        }
        if scroll != Vec2::ZERO {
            ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
        }
    }
    (w.from_ms, w.span_ms) = clamp_view(w.from_ms, w.span_ms, a, b);
    let (from, span) = (w.from_ms, w.span_ms);
    if resp.clicked()
        && let Some(p) = resp.interact_pointer_pos()
    {
        clicked = Some(to_time(p.x, from, span));
        w.follow = true;
    }

    // What's there to draw.
    let cols = ((width / COLUMN) as usize).clamp(10, 2000);
    let stale = w.data.at.is_none_or(|t| t.elapsed() > Duration::from_secs(if s.live { 1 } else { 600 }));
    if w.data.key != (from, span, cols) || stale {
        read(&mut w.data, reader, from, span, cols);
    }

    let painter = ui.painter_at(rect);
    let visuals = ui.visuals();
    painter.rect_filled(rect, 6.0, visuals.extreme_bg_color);
    let weak = visuals.weak_text_color();
    let x_of = |t: u64| rect.left() + (t.saturating_sub(from) as f64 / span as f64) as f32 * width;

    // The ruler.
    let step = tick_step(span, width, 84.0);
    let origin = match s.labels {
        Labels::Since(start) => start,
        Labels::Clock => 0,
    };
    let mut t = origin + from.saturating_sub(origin).div_ceil(step) * step;
    for _ in 0..200 {
        if t > from + span {
            break;
        }
        let x = x_of(t);
        painter.line_segment([pos2(x, rect.top()), pos2(x, rect.top() + 5.0)], Stroke::new(1.0, weak));
        painter.line_segment([pos2(x, rect.top() + RULER), pos2(x, rect.bottom())], Stroke::new(1.0, weak.gamma_multiply(0.18)));
        painter.text(pos2(x + 3.0, rect.top() + 1.0), Align2::LEFT_TOP, label(t, s.labels, step), FontId::proportional(10.5), weak);
        t += step;
    }

    // The two lanes.
    let me = style::speaker(recallcraft_model::Speaker::Me, dark);
    let lanes = [(rect.top() + RULER + LANE / 2.0, &w.data.mic, me, s.you), (rect.top() + RULER + LANE * 1.5, &w.data.sys, style::TEAL, s.them)];
    let half = LANE / 2.0 - 3.0;
    let col_w = width / cols as f32;
    for (cy, data, color, name) in lanes {
        painter.line_segment([pos2(rect.left(), cy), pos2(rect.right(), cy)], Stroke::new(1.0, color.gamma_multiply(0.35)));
        for (i, (lo, hi)) in data.iter().enumerate() {
            if *lo == 0.0 && *hi == 0.0 {
                continue;
            }
            let x = rect.left() + (i as f32 + 0.5) * col_w;
            let (y0, y1) = (cy - hi * half, cy - lo * half);
            painter.line_segment([pos2(x, y0), pos2(x, y1.max(y0 + 1.0))], Stroke::new(col_w.max(1.0) * 0.8, color));
        }
        let tag = painter.layout_no_wrap(name.to_string(), FontId::proportional(10.5), visuals.text_color());
        let at = pos2(rect.left() + 6.0, cy - half);
        painter.rect_filled(Rect::from_min_size(at, tag.size()).expand2(vec2(3.0, 1.0)), 3.0, visuals.extreme_bg_color.gamma_multiply(0.85));
        painter.galley(at, tag, visuals.text_color());
    }

    // What's there: lines or calls.
    let strip = Rect::from_min_max(pos2(rect.left(), rect.bottom() - STRIP - 2.0), pos2(rect.right(), rect.bottom() - 2.0));
    for sp in s.spans.iter().filter(|sp| sp.to_ms > from && sp.from_ms < from + span) {
        let (x0, x1) = (x_of(sp.from_ms.max(from)), x_of(sp.to_ms.min(from + span)));
        painter.rect_filled(Rect::from_min_max(pos2(x0, strip.top()), pos2(x1.max(x0 + 2.0), strip.bottom())), 2.0, sp.color);
    }

    // The playhead.
    if let Some(t) = s.at.filter(|t| (from..=from + span).contains(t)) {
        let x = x_of(t);
        painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(2.0, visuals.strong_text_color()));
    }

    // Where the pointer is, and what's said there.
    if let Some(p) = resp.hover_pos() {
        painter.line_segment([pos2(p.x, rect.top() + RULER), pos2(p.x, rect.bottom())], Stroke::new(1.0, visuals.text_color().gamma_multiply(0.5)));
        let t = to_time(p.x, from, span);
        let here = s.spans.iter().find(|sp| (sp.from_ms..sp.to_ms.max(sp.from_ms + 1)).contains(&t)).map(|sp| format!("\n{}", sp.label));
        resp.clone().on_hover_text_at_pointer(format!("{}{}", label(t, s.labels, if span < 20_000 { 100 } else { 1000 }), here.unwrap_or_default()));
        ui.ctx().set_cursor_icon(if resp.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::PointingHand });
    }
    if s.live || s.playing || resp.hovered() {
        ui.ctx().request_repaint_after(Duration::from_millis(if resp.hovered() { 16 } else { 250 }));
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_stays_inside_what_there_is() {
        assert_eq!(clamp_view(0, 10_000, 1_000, 61_000), (1_000, 10_000));
        assert_eq!(clamp_view(58_000, 10_000, 1_000, 61_000), (51_000, 10_000), "not past the end");
        assert_eq!(clamp_view(5_000, 999_999, 1_000, 61_000), (1_000, 60_000), "no wider than all of it");
        assert_eq!(clamp_view(5_000, 10, 1_000, 61_000), (5_000, MIN_SPAN_MS), "no closer than the closest");
        // Less than the closest there is: it starts at the start.
        assert_eq!(clamp_view(5_000, 10_000, 1_000, 1_100), (1_000, MIN_SPAN_MS));
    }

    #[test]
    fn zooming_keeps_the_moment_under_the_pointer() {
        // The middle of 10 s from 0, closer by half: 5 s around 5 s.
        assert_eq!(zoom(0, 10_000, 5_000, 0.5), (2_500, 5_000));
        // At a quarter: it stays at a quarter.
        let (from, span) = zoom(10_000, 40_000, 20_000, 2.0);
        assert_eq!(span, 80_000);
        assert_eq!(from, 0);
        // Nonsense changes nothing.
        assert_eq!(zoom(1, 2_000, 1_000, f64::NAN), (1, 2_000));
        assert_eq!(zoom(1, 2_000, 1_000, -1.0), (1, 2_000));
        assert_eq!(zoom(1, 0, 1_000, 0.5), (1, 0));
        assert_eq!(zoom(0, 1_000, 500, 0.0001).1, MIN_SPAN_MS);
    }

    #[test]
    fn the_ruler_leaves_room_between_ticks() {
        assert_eq!(tick_step(60_000, 1000.0, 80.0), 5_000);
        assert_eq!(tick_step(1_000, 1000.0, 80.0), 100);
        assert_eq!(tick_step(7_200_000, 1000.0, 80.0), 600_000);
        assert_eq!(tick_step(u64::MAX, 1.0, 80.0), 21_600_000);
        assert_eq!(tick_step(0, 0.0, 80.0), 100);
    }

    #[test]
    fn following_turns_the_page() {
        assert_eq!(follow(0, 12_000, 5_000), 0, "in view: left alone");
        assert_eq!(follow(0, 12_000, 11_500), 10_500, "near the end: on to the next page");
        assert_eq!(follow(20_000, 12_000, 5_000), 4_000, "behind: back to it");
    }

    #[test]
    fn columns_are_safe_with_anything() {
        assert_eq!(columns_from_samples(&[], 4), vec![(0.0, 0.0); 4]);
        assert!(columns_from_samples(&[0.5], 0).is_empty());
        let c = columns_from_samples(&[0.0, 0.5, -0.5, 0.0, f32::NAN, 1.0], 3);
        assert_eq!(c.len(), 3);
        assert!(c[0].1 > 0.0 && c[1].0 < 0.0);
        let many = columns_from_samples(&[0.25; 3], 10);
        assert_eq!(many.len(), 10);
        assert_eq!(sample_height(0.0), 0.0);
        assert!(sample_height(-1.0) < 0.0);
    }
}
