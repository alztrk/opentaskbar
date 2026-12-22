//! Layout of the opt-in looks of the time and progress chips.
//!
//! [`ChipLookData`] is what the chip knows at the moment it is drawn. A share that the
//! widget cannot report stays `None` and draws an empty track, never a made-up value.

use opentaskbar_core::settings::ChipLook as Look;

use crate::chip_marks::{ChipLayout, ChipMark, MarkAlign, MarkInk, MarkTone, Pen, fit};

const CONTENT_LEFT: f32 = 12.0;
/// Longest city or prayer name before it is trimmed.
const NAME_MAX: f32 = 120.0;

const GLYPH_SUN: char = '\u{E706}';
const GLYPH_MOON: char = '\u{E708}';
const GLYPH_GLOBE: char = '\u{E774}';
const GLYPH_STOPWATCH: char = '\u{E916}';
const GLYPH_COUNTDOWN: char = '\u{EA8F}';
const GLYPH_FOCUS: char = '\u{E7C8}';

/// Share in thousandths, so equal chips compare equal and share one cached surface.
#[must_use]
pub fn permille(ratio: f32) -> u16 {
    (ratio.clamp(0.0, 1.0) * 1000.0).round() as u16
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerKind {
    Stopwatch,
    Countdown,
    Focus,
    Break,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerState {
    /// Not started.
    Ready,
    Running,
    Paused,
    /// Running, with a minute or less to go.
    Ending,
    Done,
}

/// Values a look can draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChipLookData {
    /// Day, week, month or year progress.
    Period {
        percent: String,
        /// Localized period name.
        unit: String,
        /// Localized time left.
        left: String,
        share: u16,
    },
    City {
        code: String,
        city: String,
        time: String,
        utc: String,
        night: bool,
    },
    Prayer {
        name: String,
        time: String,
        countdown: String,
        city: String,
        /// Elapsed share of the current period, when its start is known.
        share: Option<u16>,
        soon: bool,
    },
    /// Message shown while the prayer times are not available.
    Notice(String),
    Timer {
        kind: TimerKind,
        state: TimerState,
        time: String,
        /// Full length of the countdown or focus phase, when there is one.
        total: Option<String>,
        /// Share of `total` still left.
        share: Option<u16>,
        /// Localized state, or the phase of a focus session.
        label: String,
    },
}

/// How much of a look is drawn on a narrowing chip.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Detail {
    Full,
    /// Main value with its shortest marker.
    Lean,
    /// Main value only, in smaller type.
    Tiny,
}

/// Lays out `data` with `look`; see [`crate::chip_marks`] for the arguments.
pub fn layout(
    data: &ChipLookData,
    look: Look,
    available: Option<(f32, f32)>,
    measure: &dyn Fn(&str, f32, bool) -> f32,
) -> ChipLayout {
    let details = [Detail::Full, Detail::Lean, Detail::Tiny];
    fit(CONTENT_LEFT, available, &details, measure, |pen, detail| {
        pen.x = if detail == Detail::Tiny {
            7.0
        } else {
            CONTENT_LEFT
        };
        pen.trailing = pen.x;
        pen.draw_look(data, look, detail);
    })
}

fn ratio(share: u16) -> f32 {
    f32::from(share) / 1000.0
}

/// `time` with every digit widened, so a running timer never resizes its chip.
fn steady(time: &str) -> String {
    time.chars()
        .map(|ch| if ch.is_ascii_digit() { '0' } else { ch })
        .collect()
}

impl Pen<'_> {
    fn draw_look(&mut self, data: &ChipLookData, look: Look, detail: Detail) {
        match data {
            ChipLookData::Period {
                percent,
                unit,
                left,
                share,
            } => self.draw_period((percent, unit, left), ratio(*share), look, detail),
            ChipLookData::City {
                code,
                city,
                time,
                utc,
                night,
            } => self.draw_city((code, city, time, utc), *night, look, detail),
            ChipLookData::Prayer {
                name,
                time,
                countdown,
                city,
                share,
                soon,
            } => {
                let tone = if *soon {
                    MarkTone::Warn
                } else {
                    MarkTone::Good
                };
                self.draw_prayer(
                    (name, time, countdown, city),
                    share.map(ratio),
                    MarkInk::Tone(tone),
                    look,
                    detail,
                );
            }
            ChipLookData::Notice(text) => {
                if detail != Detail::Tiny {
                    self.glyph(GLYPH_MOON, MarkInk::Secondary);
                }
                let width = self.text_width(text, 11.0, false).min(150.0);
                self.run(text, 11.0, false, width, MarkInk::Primary);
            }
            ChipLookData::Timer {
                kind,
                state,
                time,
                total,
                share,
                label,
            } => self.draw_timer(
                *kind,
                *state,
                (time, total.as_deref(), label),
                share.map(ratio),
                look,
                detail,
            ),
        }
    }

    /// One centred text run, advancing past it.
    fn run(&mut self, text: &str, size: f32, bold: bool, width: f32, ink: MarkInk) {
        let right = self.x + width;
        self.text(
            text,
            size,
            bold,
            MarkAlign::Leading,
            self.x,
            right,
            0.0,
            ink,
        );
        self.x = right;
    }

    fn caption(&mut self, text: &str) {
        let width = self.text_width(text, 11.0, false).min(NAME_MAX);
        self.run(text, 11.0, false, width, MarkInk::Secondary);
    }

    fn time_width(&self, time: &str, size: f32) -> f32 {
        self.text_width(&steady(time), size, true)
    }

    fn time(&mut self, time: &str, size: f32) {
        let width = self.time_width(time, size);
        self.value_only(time, size, width);
    }

    fn glyph(&mut self, glyph: char, ink: MarkInk) {
        self.marks.push(ChipMark::Glyph {
            glyph,
            cx: self.x + 7.0,
            size: 14.0,
            ink,
        });
        self.x += 20.0;
    }

    fn dot(&mut self, ink: MarkInk) {
        self.marks.push(ChipMark::Dot {
            cx: self.x + 3.5,
            radius: 3.5,
            ink,
        });
        self.x += 13.0;
    }

    fn ring(&mut self, ratio: Option<f32>, ink: MarkInk) {
        self.x -= 3.0;
        self.marks.push(ChipMark::Arc {
            cx: self.x + self.graphic * 0.5,
            dy: 0.0,
            radius: self.graphic * 0.5 - 3.0,
            stroke: 3.0,
            half: false,
            ratio,
            ink,
        });
        self.x += self.graphic + 5.0;
    }

    fn body(&mut self, ratio: Option<f32>, ink: MarkInk) {
        self.marks.push(ChipMark::Body { ratio, ink });
    }

    fn badge(&mut self, text: &str, ink: MarkInk) {
        let right = self.x + self.text_width(text, 10.0, true).min(NAME_MAX) + 14.0;
        self.marks.push(ChipMark::Pill {
            left: self.x,
            right,
            height: 20.0 * self.font * self.scale,
            ratio: Some(1.0),
            ink,
        });
        self.text(
            text,
            10.0,
            true,
            MarkAlign::Center,
            self.x + 6.0,
            right - 6.0,
            0.0,
            MarkInk::Primary,
        );
        self.x = right;
    }

    /// Small details over the main value.
    fn captioned_time(&mut self, caption: &str, time: &str) {
        let width = self
            .text_width(caption, 9.5, false)
            .min(NAME_MAX + 40.0)
            .max(self.time_width(time, 12.5));
        let (left, right, lead) = (self.x, self.x + width, MarkAlign::Leading);
        self.text(
            caption,
            9.5,
            false,
            lead,
            left,
            right,
            -7.0,
            MarkInk::Secondary,
        );
        self.text(time, 12.5, true, lead, left, right, 6.0, MarkInk::Primary);
        self.x = right;
    }

    fn tiny(&mut self, text: &str) {
        let width = self.time_width(text, 10.5);
        self.value_only(text, 10.5, width);
    }

    fn draw_period(
        &mut self,
        (percent, unit, left): (&str, &str, &str),
        share: f32,
        look: Look,
        detail: Detail,
    ) {
        let (share, ink) = (Some(share), MarkInk::Tone(MarkTone::Accent));
        let value = if look == Look::Remaining {
            left
        } else {
            percent
        };
        if detail == Detail::Tiny {
            self.tiny(value);
            return;
        }
        let full = detail == Detail::Full;
        match look {
            Look::Ring => {
                self.ring(share, ink);
                let width = self.percent_width(percent, 13.0);
                self.value_only(percent, 13.0, width);
                if full {
                    self.x += 6.0;
                    self.caption(unit);
                }
            }
            Look::Segments => {
                let value_width = self.percent_width(percent, 12.0);
                let left_width = if full {
                    self.text_width(left, 9.5, false)
                } else {
                    0.0
                };
                let right = self.x + (value_width + left_width + 8.0).max(64.0);
                let lead = MarkAlign::Leading;
                let value_right = self.x + value_width;
                self.text(
                    percent,
                    12.0,
                    true,
                    lead,
                    self.x,
                    value_right,
                    -5.0,
                    MarkInk::Primary,
                );
                if full {
                    self.text(
                        left,
                        9.5,
                        false,
                        MarkAlign::Trailing,
                        right - left_width,
                        right,
                        -5.0,
                        MarkInk::Secondary,
                    );
                }
                self.segments(6, right, share, ink);
                self.x = right;
            }
            Look::Remaining => {
                if full {
                    self.marks.push(ChipMark::Clock {
                        cx: self.x + 6.0,
                        radius: 6.0,
                    });
                    self.x += 19.0;
                }
                let right = self.x + self.time_width(left, 12.0).max(48.0);
                self.over_bar(left, right, share, ink);
            }
            Look::Capsule => {
                self.body(share, ink);
                let width = self.percent_width(percent, 13.0);
                self.value_only(percent, 13.0, width);
                if full {
                    self.x += 6.0;
                    self.caption(unit);
                }
            }
            _ => {
                let width = self.percent_width(percent, 14.0);
                self.value_only(percent, 14.0, width);
            }
        }
    }

    /// Main value from the pen to `right` over a thin progress bar.
    fn over_bar(&mut self, value: &str, right: f32, share: Option<f32>, ink: MarkInk) {
        let lead = MarkAlign::Leading;
        self.text(
            value,
            12.0,
            true,
            lead,
            self.x,
            right,
            -4.0,
            MarkInk::Primary,
        );
        self.bar(self.x, right, 9.0, 3.0, share, ink);
        self.x = right;
    }

    fn draw_city(
        &mut self,
        (code, city, time, utc): (&str, &str, &str, &str),
        night: bool,
        look: Look,
        detail: Detail,
    ) {
        let (glyph, tone) = if night {
            (GLYPH_MOON, MarkTone::Night)
        } else {
            (GLYPH_SUN, MarkTone::Warn)
        };
        let sky = MarkInk::Tone(tone);
        match detail {
            Detail::Tiny => return self.tiny(time),
            Detail::Lean => {
                if look == Look::DayNight {
                    self.body(Some(1.0), sky);
                }
                self.caption(code);
                self.x += 6.0;
                self.time(time, 12.0);
                return;
            }
            Detail::Full => {}
        }
        match look {
            Look::City => {
                self.glyph(GLYPH_GLOBE, MarkInk::Tone(MarkTone::Accent));
                self.caption(city);
                self.x += 7.0;
                self.time(time, 13.0);
            }
            Look::UtcBadge => {
                self.time(time, 13.0);
                self.x += 8.0;
                self.badge(utc, MarkInk::Tone(MarkTone::Accent));
            }
            Look::Stacked => {
                self.glyph(glyph, sky);
                self.captioned_time(&format!("{city} · {utc}"), time);
            }
            Look::DayNight => {
                self.body(Some(1.0), sky);
                self.glyph(glyph, sky);
                let width = self.text_width(code, 12.0, true);
                self.value_only(code, 12.0, width);
                self.x += 7.0;
                self.time(time, 13.0);
            }
            _ => {
                self.caption(code);
                self.x += 6.0;
                self.time(time, 14.0);
            }
        }
    }

    fn draw_prayer(
        &mut self,
        (name, time, countdown, city): (&str, &str, &str, &str),
        share: Option<f32>,
        ink: MarkInk,
        look: Look,
        detail: Detail,
    ) {
        let main = if matches!(look, Look::Remaining | Look::Capsule) {
            countdown
        } else {
            time
        };
        match detail {
            Detail::Tiny => return self.tiny(main),
            Detail::Lean => {
                if look == Look::Capsule {
                    self.body(share, ink);
                }
                self.glyph(GLYPH_MOON, ink);
                return self.time(main, 12.0);
            }
            Detail::Full => {}
        }
        let name_width = self.text_width(name, 12.0, true).min(NAME_MAX);
        match look {
            Look::Remaining => {
                self.glyph(GLYPH_MOON, ink);
                self.time(countdown, 13.0);
                self.x += 7.0;
                self.caption(name);
            }
            Look::Stacked => {
                self.glyph(GLYPH_MOON, ink);
                self.captioned_time(&format!("{name} · {city}"), time);
            }
            Look::Bar => {
                self.glyph(GLYPH_MOON, ink);
                let time_left = self.x + name_width + 7.0;
                let right = time_left + self.time_width(time, 11.0);
                self.text(
                    time,
                    11.0,
                    true,
                    MarkAlign::Trailing,
                    time_left,
                    right,
                    -4.0,
                    MarkInk::Secondary,
                );
                self.text(
                    name,
                    12.0,
                    true,
                    MarkAlign::Leading,
                    self.x,
                    self.x + name_width,
                    -4.0,
                    MarkInk::Primary,
                );
                self.bar(self.x, right, 9.0, 3.0, share, ink);
                self.x = right;
            }
            Look::Capsule => {
                self.body(share, ink);
                self.glyph(GLYPH_MOON, ink);
                self.value_only(name, 12.0, name_width);
                self.x += 7.0;
                self.caption(countdown);
            }
            _ => {
                self.value_only(name, 12.0, name_width);
                self.x += 7.0;
                let width = self.time_width(time, 12.0);
                self.run(time, 12.0, true, width, MarkInk::Secondary);
            }
        }
    }

    fn draw_timer(
        &mut self,
        kind: TimerKind,
        state: TimerState,
        (time, total, label): (&str, Option<&str>, &str),
        share: Option<f32>,
        look: Look,
        detail: Detail,
    ) {
        let tone = match (state, kind) {
            (TimerState::Ready, _) => MarkTone::Muted,
            (TimerState::Paused, _) => MarkTone::Warn,
            (TimerState::Ending, _) => MarkTone::Alert,
            (TimerState::Done, _) => MarkTone::Good,
            (TimerState::Running, TimerKind::Countdown) => MarkTone::Accent,
            (TimerState::Running, TimerKind::Focus) => MarkTone::Alert,
            (TimerState::Running, TimerKind::Stopwatch | TimerKind::Break) => MarkTone::Good,
        };
        let ink = MarkInk::Tone(tone);
        let glyph = match kind {
            TimerKind::Stopwatch => GLYPH_STOPWATCH,
            TimerKind::Countdown => GLYPH_COUNTDOWN,
            TimerKind::Focus => GLYPH_FOCUS,
            TimerKind::Break => GLYPH_MOON,
        };
        // A stopwatch has no end to fill towards: the tint only tells that it is running.
        let fill = if kind == TimerKind::Stopwatch {
            (state == TimerState::Running).then_some(1.0)
        } else {
            share
        };
        // Reserve the full length, so the chip does not shrink when hours run out.
        let width = |pen: &Self, size: f32| {
            total
                .map_or(0.0, |total| pen.time_width(total, size))
                .max(pen.time_width(time, size))
        };
        if look == Look::Capsule {
            self.body(fill, ink);
        }
        match detail {
            Detail::Tiny => {
                let width = width(self, 10.5);
                return self.value_only(time, 10.5, width);
            }
            Detail::Lean => {
                self.dot(ink);
                let width = width(self, 12.0);
                return self.value_only(time, 12.0, width);
            }
            Detail::Full => {}
        }
        let time_width = width(self, 13.0);
        match look {
            Look::Ring => {
                self.ring(share, ink);
                self.value_only(time, 13.0, time_width);
            }
            Look::Capsule => {
                self.glyph(glyph, ink);
                self.value_only(time, 13.0, time_width);
            }
            Look::Badge if matches!(kind, TimerKind::Focus | TimerKind::Break) => {
                self.badge(label, ink);
                self.x += 8.0;
                self.value_only(time, 13.0, time_width);
            }
            Look::Badge => {
                self.value_only(time, 13.0, time_width);
                self.x += 8.0;
                self.badge(label, ink);
            }
            Look::Stacked if kind == TimerKind::Countdown => {
                self.glyph(glyph, ink);
                let total = total.map_or_else(|| label.to_owned(), |total| format!("/ {total}"));
                let width = width(self, 12.0);
                self.stack(time, width, &total, 12.0);
            }
            Look::Stacked => {
                self.glyph(glyph, ink);
                self.captioned_time(label, time);
            }
            Look::Stripe => {
                self.marks.push(ChipMark::Column {
                    left: self.x,
                    width: 3.0,
                    height: self.graphic - 8.0,
                    ratio: Some(1.0),
                    ink,
                });
                self.x += 10.0;
                self.value_only(time, 13.0, time_width);
                self.x += 7.0;
                self.caption(label);
            }
            Look::Minimal if kind == TimerKind::Stopwatch || kind == TimerKind::Countdown => {
                let width = width(self, 14.0);
                self.value_only(time, 14.0, width);
            }
            _ => {
                self.dot(ink);
                self.value_only(time, 13.0, time_width);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opentaskbar_core::settings::ChipLookFamily as Family;

    fn measure(text: &str, size: f32, _bold: bool) -> f32 {
        text.chars().count() as f32 * size * 0.56
    }

    fn timer(kind: TimerKind, state: TimerState, time: &str, share: Option<u16>) -> ChipLookData {
        ChipLookData::Timer {
            kind,
            state,
            time: time.into(),
            total: share.map(|_| "25:00".into()),
            share,
            label: "Running".into(),
        }
    }

    fn samples() -> Vec<(Family, ChipLookData)> {
        let period = |percent: &str, share| ChipLookData::Period {
            percent: percent.into(),
            unit: "month".into(),
            left: "9d left".into(),
            share,
        };
        let city = |city: &str, night| ChipLookData::City {
            code: "TYO".into(),
            city: city.into(),
            time: "14:25".into(),
            utc: "UTC+5:30".into(),
            night,
        };
        let prayer = |name: &str, share| ChipLookData::Prayer {
            name: name.into(),
            time: "16:12".into(),
            countdown: "in 78 min".into(),
            city: "Istanbul".into(),
            share,
            soon: share == Some(920),
        };
        let mut samples = vec![
            (Family::Progress, period("0%", 0)),
            (Family::Progress, period("71%", 710)),
            (Family::Progress, period("100%", 1000)),
            (Family::WorldClock, city("Tokyo", false)),
            (
                Family::WorldClock,
                city("A city with a very long name", true),
            ),
            (Family::Prayer, prayer("Asr", Some(540))),
            (
                Family::Prayer,
                prayer("A long localized prayer name", Some(920)),
            ),
            (Family::Prayer, prayer("Fajr", None)),
            (Family::Prayer, ChipLookData::Notice("Choose a city".into())),
        ];
        for state in [
            TimerState::Ready,
            TimerState::Running,
            TimerState::Paused,
            TimerState::Ending,
            TimerState::Done,
        ] {
            for (family, kind, time, share) in [
                (Family::Stopwatch, TimerKind::Stopwatch, "104:18.42", None),
                (Family::Countdown, TimerKind::Countdown, "12:40", Some(510)),
                (Family::Countdown, TimerKind::Countdown, "00:00", None),
                (Family::Focus, TimerKind::Focus, "18:45", Some(750)),
                (Family::Focus, TimerKind::Break, "04:10", Some(830)),
            ] {
                samples.push((family, timer(kind, state, time, share)));
            }
        }
        samples
    }

    fn texts(layout: &ChipLayout) -> Vec<&str> {
        layout
            .marks
            .iter()
            .filter_map(|mark| match mark {
                ChipMark::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn natural_layouts_fit_their_width_and_keep_marks_apart() {
        for (family, data) in samples() {
            for &look in &family.looks()[1..] {
                let layout = layout(&data, look, None, &measure);
                let context = format!("{look:?} {data:?}");
                let mut boxes: Vec<(f32, f32, f32)> = Vec::new();
                for mark in &layout.marks {
                    let (left, right) = mark.span();
                    let dy = match mark {
                        ChipMark::Body { .. } | ChipMark::Pill { .. } => continue,
                        ChipMark::Text { dy, .. } | ChipMark::Bar { dy, .. } => *dy,
                        _ => 0.0,
                    };
                    assert!(
                        left >= 7.0 && right <= layout.width - 7.0,
                        "{context}: {mark:?}"
                    );
                    for (other_left, other_right, other_dy) in &boxes {
                        let same_line = (dy - other_dy).abs() < 8.0;
                        let apart = left >= *other_right || right <= *other_left;
                        assert!(!same_line || apart, "{context}: overlap at {mark:?}");
                    }
                    boxes.push((left, right, dy));
                }
            }
        }
    }

    #[test]
    fn narrow_and_short_chips_stay_inside_and_keep_a_value() {
        for (family, data) in samples() {
            for &look in &family.looks()[1..] {
                let natural = layout(&data, look, None, &measure).width;
                for (width, height) in [(natural * 0.8, 40.0), (natural, 26.0), (52.0, 26.0)] {
                    let fitted = layout(&data, look, Some((width, height)), &measure);
                    for mark in &fitted.marks {
                        let (left, right) = mark.span();
                        assert!(
                            left >= 0.0 && right <= width + 0.5,
                            "{look:?} {width}x{height}: {mark:?}"
                        );
                    }
                    assert!(!texts(&fitted).is_empty(), "{look:?} {data:?}");
                }
            }
        }
    }

    #[test]
    fn running_values_never_resize_the_chip() {
        for &look in &Family::Countdown.looks()[1..] {
            let width = |time: &str| {
                let mut data = timer(TimerKind::Countdown, TimerState::Running, time, Some(300));
                if let ChipLookData::Timer { total, .. } = &mut data {
                    *total = Some("01:30:00".into());
                }
                layout(&data, look, None, &|text, size, _| {
                    text.chars()
                        .map(|c| if c == '1' { 0.3 } else { 0.6 })
                        .sum::<f32>()
                        * size
                })
                .width
            };
            assert_eq!(width("01:11:11"), width("58:47"), "{look:?}");
        }
    }

    #[test]
    fn an_unknown_share_is_never_drawn_as_a_reading() {
        let filled = |data: &ChipLookData, look| {
            layout(data, look, None, &measure).marks.iter().any(|mark| {
                matches!(
                    mark,
                    ChipMark::Bar { ratio: Some(_), .. }
                        | ChipMark::Arc { ratio: Some(_), .. }
                        | ChipMark::Body { ratio: Some(_), .. }
                )
            })
        };
        let empty = timer(TimerKind::Countdown, TimerState::Ready, "00:00", None);
        let set = timer(TimerKind::Countdown, TimerState::Ready, "25:00", Some(1000));
        for look in [Look::Ring, Look::Capsule] {
            assert!(!filled(&empty, look) && filled(&set, look), "{look:?}");
        }
        let stopped = timer(TimerKind::Stopwatch, TimerState::Paused, "04:18.42", None);
        let running = timer(TimerKind::Stopwatch, TimerState::Running, "04:18.42", None);
        assert!(!filled(&stopped, Look::Capsule) && filled(&running, Look::Capsule));
    }
}
