//! Layout of the opt-in appearances of the AI usage chips (every provider except
//! OpenCode).
//!
//! [`layout`] turns the data of an existing chip spec into a short list of marks in
//! left-to-right DIPs. The width measurement and the painter share that list, so a chip
//! is always as wide as what it draws, and the painter only mirrors it for RTL.
//! Vertical positions are offsets from the chip centre.

use opentaskbar_core::settings::AiChipAppearance as Look;
use opentaskbar_design::{Rgb, remaining_quota_ratio};
use opentaskbar_widgets::telemetry::ai_provider_meta;

use crate::chip_spec::{WidgetChipSpec, format_percent};

/// Shown for a reading the provider did not report. Never replaced by a zero.
const MISSING: &str = "—";
const CONTENT_LEFT: f32 = 39.0;
const TRAILING_PAD: f32 = 10.0;
/// Height the natural width is measured at; shorter chips scale their graphics down.
const NOMINAL_HEIGHT: f32 = 40.0;

/// One quota window as printed on the chip.
#[derive(Clone, Debug, PartialEq)]
pub struct AiStyleWindow {
    pub label: String,
    pub percent: String,
    /// Fill in `[0, 1]`; `None` while the provider has not reported the window.
    pub ratio: Option<f32>,
    pub color: Rgb,
    pub reset: String,
}

/// Provider data in the shape the styled layouts draw.
#[derive(Clone, Debug, PartialEq)]
pub enum AiStyleData {
    /// Quota windows, priority window first.
    Quota(Vec<AiStyleWindow>),
    Balance {
        name: String,
        value: String,
        ratio: Option<f32>,
    },
    /// Sign-in or availability message in place of data.
    Status(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct AiStyleView {
    pub provider_id: &'static str,
    pub brand: Option<Rgb>,
    pub data: AiStyleData,
}

impl AiStyleView {
    /// Reads the chip data of an AI usage spec; `None` for every other widget.
    #[must_use]
    pub fn from_spec(spec: &WidgetChipSpec) -> Option<Self> {
        match spec {
            WidgetChipSpec::AiDual {
                provider_id,
                brand_color,
                rows,
                percent,
                ..
            } => Some(Self {
                provider_id,
                brand: *brand_color,
                data: AiStyleData::Quota(
                    rows.iter()
                        .map(|(label, used, color, reset)| {
                            let ratio = used.map(|used| percent.bar_ratio(used));
                            AiStyleWindow {
                                label: label.clone(),
                                percent: ratio.map_or_else(|| MISSING.to_owned(), percent_text),
                                ratio,
                                color: *color,
                                reset: reset.clone(),
                            }
                        })
                        .collect(),
                ),
            }),
            WidgetChipSpec::AiCopilot {
                value_text,
                meta_text,
                used,
                bar_color,
            } => {
                let provider_id = "aiusage_copilot";
                let data = match used {
                    Some(used) => AiStyleData::Quota(vec![AiStyleWindow {
                        label: ai_provider_meta(provider_id)
                            .map_or_else(String::new, |meta| meta.short.to_owned()),
                        percent: value_text.clone(),
                        ratio: Some(remaining_quota_ratio(*used)),
                        color: *bar_color,
                        reset: meta_text.clone(),
                    }]),
                    None if meta_text.is_empty() => AiStyleData::Status(value_text.clone()),
                    None => AiStyleData::Status(meta_text.clone()),
                };
                Some(Self {
                    provider_id,
                    brand: None,
                    data,
                })
            }
            WidgetChipSpec::AiBalance {
                credit_ratio,
                provider_id,
                name,
                brand_color,
                value_text,
            } => Some(Self {
                provider_id,
                brand: Some(*brand_color),
                data: AiStyleData::Balance {
                    name: (*name).to_owned(),
                    value: value_text.clone(),
                    ratio: credit_ratio.map(|ratio| ratio.clamp(0.0, 1.0)),
                },
            }),
            _ => None,
        }
    }

    /// Layout actually drawn. A provider can switch data shape at runtime (Ollama reports
    /// either a balance or quota windows), so a look made for the other shape maps to its
    /// closest counterpart instead of drawing an empty chip.
    #[must_use]
    pub fn effective_look(&self, look: Look) -> Look {
        match (&self.data, look) {
            (AiStyleData::Quota(_), Look::Headline) => Look::Focus,
            (AiStyleData::Quota(_), Look::Split) => Look::Columns,
            (AiStyleData::Quota(_), Look::Badge) => Look::Capsules,
            (AiStyleData::Balance { ratio: None, .. }, Look::Rings | Look::Segments) => {
                Look::Headline
            }
            _ => look,
        }
    }
}

fn percent_text(ratio: f32) -> String {
    format_percent((ratio * 100.0).round() as u32)
}

/// Ink of a text or fill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AiInk {
    Primary,
    Secondary,
    Brand,
    Level(Rgb),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiTextAlign {
    Leading,
    Center,
    Trailing,
}

/// One drawable of a styled AI chip.
#[derive(Clone, Debug, PartialEq)]
pub enum AiMark {
    Logo {
        cx: f32,
        size: f32,
    },
    /// Vertical hairline.
    Divider {
        x: f32,
        height: f32,
    },
    Text {
        text: String,
        /// Font size in points before the user's font scale.
        size: f32,
        bold: bool,
        align: AiTextAlign,
        left: f32,
        right: f32,
        dy: f32,
        ink: AiInk,
    },
    /// Horizontal meter; `None` draws the empty track only.
    Bar {
        left: f32,
        right: f32,
        dy: f32,
        thickness: f32,
        ratio: Option<f32>,
        ink: AiInk,
    },
    /// Vertical meter filled from the bottom.
    Column {
        left: f32,
        width: f32,
        height: f32,
        ratio: Option<f32>,
        ink: AiInk,
    },
    /// Rounded chamber with a translucent level fill.
    Pill {
        left: f32,
        right: f32,
        height: f32,
        ratio: Option<f32>,
        ink: AiInk,
    },
    /// Progress arc: a full ring, or the upper half when `half` is set.
    Arc {
        cx: f32,
        dy: f32,
        radius: f32,
        stroke: f32,
        half: bool,
        ratio: Option<f32>,
        ink: AiInk,
    },
    /// Small clock face in front of a reset time.
    Clock {
        cx: f32,
        radius: f32,
    },
}

impl AiMark {
    /// Horizontal extent in DIPs.
    #[must_use]
    pub fn span(&self) -> (f32, f32) {
        match *self {
            Self::Logo { cx, size } => (cx - size * 0.5, cx + size * 0.5),
            Self::Divider { x, .. } => (x, x + 1.0),
            Self::Text { left, right, .. }
            | Self::Bar { left, right, .. }
            | Self::Pill { left, right, .. } => (left, right),
            Self::Column { left, width, .. } => (left, left + width),
            Self::Arc {
                cx, radius, stroke, ..
            } => (cx - radius - stroke * 0.5, cx + radius + stroke * 0.5),
            Self::Clock { cx, radius } => (cx - radius, cx + radius),
        }
    }

    fn shift(&mut self, by: f32) {
        match self {
            Self::Logo { cx, .. } | Self::Arc { cx, .. } | Self::Clock { cx, .. } => *cx += by,
            Self::Divider { x, .. } => *x += by,
            Self::Column { left, .. } => *left += by,
            Self::Text { left, right, .. }
            | Self::Bar { left, right, .. }
            | Self::Pill { left, right, .. } => {
                *left += by;
                *right += by;
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AiStyleLayout {
    pub width: f32,
    /// Scale of text sizes and vertical offsets on a chip too short for the nominal stack.
    pub scale: f32,
    pub marks: Vec<AiMark>,
}

/// How much of a look is drawn. Narrow chips step down instead of overlapping.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Detail {
    Full,
    NoReset,
    /// Logo and the main reading.
    Essential,
    /// [`Self::Essential`] in smaller type, so an amount is not cut to `$1…`.
    Tiny,
}

/// Lays out `view` with `look`.
///
/// `available` is the chip's `(width, height)`; `None` returns the natural layout.
/// `measure(text, size, bold)` returns the text width at the user's font scale.
pub fn layout(
    view: &AiStyleView,
    look: Look,
    show_reset: bool,
    available: Option<(f32, f32)>,
    measure: &dyn Fn(&str, f32, bool) -> f32,
) -> AiStyleLayout {
    let look = view.effective_look(look);
    let font = opentaskbar_design::fonts::scaled_size(1.0).max(1.0);
    let height = available.map_or(NOMINAL_HEIGHT, |(_, height)| height);
    let scale = ((height - 6.0) / (28.0 * font)).clamp(0.5, 1.0);
    let build = |detail: Detail| {
        let mut pen = Pen {
            marks: Vec::with_capacity(12),
            x: CONTENT_LEFT,
            trailing: TRAILING_PAD,
            font,
            scale,
            graphic: (height - 10.0).clamp(14.0, 28.0),
            measure,
        };
        pen.draw(view, look, show_reset, detail);
        pen.finish()
    };
    let Some((width, _)) = available else {
        return build(Detail::Full);
    };
    let mut chosen = build(Detail::Full);
    for detail in [Detail::NoReset, Detail::Essential, Detail::Tiny] {
        if chosen.width <= width + 0.5 {
            break;
        }
        chosen = build(detail);
    }
    // Centre a layout that is smaller than the chip after dropping a part or scaling.
    let spare = width - chosen.width;
    if spare > 1.0 {
        for mark in &mut chosen.marks {
            mark.shift(spare * 0.5);
        }
    }
    // Last resort: texts are trimmed at the chip's own padding.
    let limit = (width - 6.0).max(0.0);
    for mark in &mut chosen.marks {
        if let AiMark::Text { left, right, .. } | AiMark::Pill { left, right, .. } = mark {
            *right = right.min(limit).max(*left);
        }
    }
    chosen.width = width;
    chosen
}

struct Pen<'a> {
    marks: Vec<AiMark>,
    x: f32,
    trailing: f32,
    font: f32,
    scale: f32,
    /// Height available to rings, columns and dials.
    graphic: f32,
    measure: &'a dyn Fn(&str, f32, bool) -> f32,
}

impl Pen<'_> {
    fn finish(self) -> AiStyleLayout {
        AiStyleLayout {
            width: (self.x + self.trailing).ceil(),
            scale: self.scale,
            marks: self.marks,
        }
    }

    fn text_width(&self, text: &str, size: f32, bold: bool) -> f32 {
        ((self.measure)(text, size, bold) * self.scale).ceil() + 1.0
    }

    /// Percent column width that also fits `100%`, so the chip keeps its width while the
    /// reading changes.
    fn percent_width(&self, text: &str, size: f32) -> f32 {
        self.text_width(text, size, true)
            .max(self.text_width(&format_percent(100), size, true))
    }

    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        text: &str,
        size: f32,
        bold: bool,
        align: AiTextAlign,
        left: f32,
        right: f32,
        dy: f32,
        ink: AiInk,
    ) {
        if !text.is_empty() {
            self.marks.push(AiMark::Text {
                text: text.to_owned(),
                size,
                bold,
                align,
                left,
                right,
                dy: dy * self.font * self.scale,
                ink,
            });
        }
    }

    fn lead(&mut self) {
        self.marks.push(AiMark::Logo {
            cx: 18.0,
            size: 16.0,
        });
        self.marks.push(AiMark::Divider {
            x: 32.0,
            height: 18.0,
        });
    }

    /// Tight logo and one reading for the narrowest chips.
    fn essential(&mut self, text: &str, detail: Detail, bold: bool, ink: AiInk) {
        let size = if detail == Detail::Tiny { 10.0 } else { 12.0 };
        self.marks.push(AiMark::Logo {
            cx: 15.0,
            size: 14.0,
        });
        self.x = 26.0;
        self.trailing = 7.0;
        let right = self.x + self.text_width(text, size, bold);
        self.text(
            text,
            size,
            bold,
            AiTextAlign::Leading,
            self.x,
            right,
            0.0,
            ink,
        );
        self.x = right;
    }

    /// Value over a small caption, advancing past both.
    fn stack(&mut self, value: &str, value_width: f32, caption: &str, size: f32) {
        let caption_width = self.text_width(caption, 9.0, true);
        let right = self.x + value_width.max(caption_width);
        let lead = AiTextAlign::Leading;
        self.text(value, size, true, lead, self.x, right, -5.5, AiInk::Primary);
        self.text(
            caption,
            9.0,
            true,
            lead,
            self.x,
            right,
            7.5,
            AiInk::Secondary,
        );
        self.x = right;
    }

    fn reset_width(&self, reset: &str) -> f32 {
        // Countdowns shrink from `2h 14m` to `9m`; a floor keeps the dock from shifting.
        self.text_width(reset, 10.0, true).max(38.0 * self.font)
    }

    fn reset_tail(&mut self, reset: &str) {
        self.x += 8.0;
        self.marks.push(AiMark::Divider {
            x: self.x,
            height: 16.0,
        });
        self.x += 8.0;
        let right = self.x + self.reset_width(reset);
        self.text(
            reset,
            10.0,
            true,
            AiTextAlign::Center,
            self.x,
            right,
            0.0,
            AiInk::Secondary,
        );
        self.x = right;
    }

    fn draw(&mut self, view: &AiStyleView, look: Look, show_reset: bool, detail: Detail) {
        let minimal = matches!(detail, Detail::Essential | Detail::Tiny);
        match &view.data {
            AiStyleData::Status(status) if minimal => {
                self.essential(status, detail, false, AiInk::Secondary);
            }
            AiStyleData::Status(status) => {
                self.lead();
                let right = self.x + self.text_width(status, 11.0, false).min(150.0);
                self.text(
                    status,
                    11.0,
                    false,
                    AiTextAlign::Leading,
                    self.x,
                    right,
                    0.0,
                    AiInk::Secondary,
                );
                self.x = right;
            }
            AiStyleData::Balance { name, value, ratio } => {
                self.draw_balance(name, value, *ratio, look, detail);
            }
            AiStyleData::Quota(windows) => {
                let Some(first) = windows.first() else {
                    self.lead();
                    return;
                };
                if minimal {
                    self.essential(&first.percent, detail, true, AiInk::Primary);
                    return;
                }
                let reported = !first.reset.is_empty() && first.reset != MISSING;
                if look == Look::Reset && detail == Detail::NoReset && reported {
                    // The countdown is the point of this look: it replaces the caption.
                    self.lead();
                    let width = self.percent_width(&first.percent, 12.0);
                    self.stack(&first.percent, width, &first.reset, 12.0);
                    return;
                }
                let has_reset = detail == Detail::Full && reported;
                self.draw_quota(windows, first, look, has_reset);
                if has_reset && show_reset && look != Look::Reset {
                    self.reset_tail(&first.reset);
                }
            }
        }
    }

    fn value_only(&mut self, value: &str, size: f32, width: f32) {
        let right = self.x + width;
        self.text(
            value,
            size,
            true,
            AiTextAlign::Leading,
            self.x,
            right,
            0.0,
            AiInk::Primary,
        );
        self.x = right;
    }

    /// Ring wrapped around the provider logo, in place of the logo and divider.
    fn logo_ring(&mut self, ratio: Option<f32>, ink: AiInk) {
        let radius = self.graphic * 0.5 - 1.5;
        let cx = 8.0 + self.graphic * 0.5;
        self.marks.push(AiMark::Arc {
            cx,
            dy: 0.0,
            radius,
            stroke: 3.0,
            half: false,
            ratio,
            ink,
        });
        self.marks.push(AiMark::Logo {
            cx,
            size: (radius * 0.98).min(13.0),
        });
        self.x = 8.0 + self.graphic + 7.0;
    }

    fn draw_quota(
        &mut self,
        windows: &[AiStyleWindow],
        first: &AiStyleWindow,
        look: Look,
        has_reset: bool,
    ) {
        let ink = AiInk::Level(first.color);
        match look {
            Look::Rings if windows.len() == 1 => {
                self.logo_ring(first.ratio, ink);
                let width = self.percent_width(&first.percent, 12.0);
                self.stack(&first.percent, width, &first.label, 12.0);
            }
            Look::Rings => {
                self.lead();
                let cx = self.x + self.graphic * 0.5;
                let step = 4.6 * self.graphic / 28.0;
                for (index, window) in windows.iter().take(2).enumerate() {
                    self.marks.push(AiMark::Arc {
                        cx,
                        dy: 0.0,
                        radius: self.graphic * 0.5 - 1.5 - index as f32 * step,
                        stroke: 3.0 * self.graphic / 28.0,
                        half: false,
                        ratio: window.ratio,
                        ink: AiInk::Level(window.color),
                    });
                }
                self.x += self.graphic + 7.0;
                let labels = self.max_width(windows, |pen, window| {
                    pen.text_width(&window.label, 9.0, true)
                });
                let values = self.max_width(windows, |pen, window| {
                    pen.percent_width(&window.percent, 11.0)
                });
                let value_left = self.x + labels + 4.0;
                for (index, window) in windows.iter().take(2).enumerate() {
                    let dy = if index == 0 { -6.5 } else { 6.5 };
                    let lead = AiTextAlign::Leading;
                    self.text(
                        &window.label,
                        9.0,
                        true,
                        lead,
                        self.x,
                        self.x + labels,
                        dy,
                        AiInk::Secondary,
                    );
                    self.text(
                        &window.percent,
                        11.0,
                        true,
                        lead,
                        value_left,
                        value_left + values,
                        dy,
                        AiInk::Primary,
                    );
                }
                self.x = value_left + values;
            }
            Look::Columns => {
                self.lead();
                for (index, window) in windows.iter().take(2).enumerate() {
                    if index > 0 {
                        self.x += 10.0;
                    }
                    self.marks.push(AiMark::Column {
                        left: self.x,
                        width: 5.0,
                        height: self.graphic - 4.0,
                        ratio: window.ratio,
                        ink: AiInk::Level(window.color),
                    });
                    self.x += 10.0;
                    let width = self.percent_width(&window.percent, 12.0);
                    self.stack(&window.percent, width, &window.label, 12.0);
                }
            }
            Look::Capsules => {
                self.lead();
                let min = if windows.len() == 1 { 84.0 } else { 50.0 };
                for (index, window) in windows.iter().take(2).enumerate() {
                    if index > 0 {
                        self.x += 5.0;
                    }
                    self.capsule(window, min);
                }
            }
            Look::Reset => {
                self.lead();
                let width = self.percent_width(&first.percent, 12.0);
                self.stack(&first.percent, width, &first.label, 12.0);
                if has_reset {
                    self.x += 8.0;
                    let text_left = self.x + 20.0;
                    let text_right = text_left + self.reset_width(&first.reset);
                    self.marks.push(AiMark::Pill {
                        left: self.x,
                        right: text_right + 8.0,
                        height: 20.0 * self.font * self.scale,
                        ratio: None,
                        ink: AiInk::Secondary,
                    });
                    self.marks.push(AiMark::Clock {
                        cx: self.x + 12.0,
                        radius: 4.5,
                    });
                    self.text(
                        &first.reset,
                        10.0,
                        true,
                        AiTextAlign::Leading,
                        text_left,
                        text_right,
                        0.0,
                        AiInk::Primary,
                    );
                    self.x = text_right + 8.0;
                }
            }
            Look::Gauge => {
                self.lead();
                let radius = 14.0 * self.graphic / 28.0;
                self.marks.push(AiMark::Arc {
                    cx: self.x + radius + 1.5,
                    dy: radius * 0.5,
                    radius,
                    stroke: 3.5,
                    half: true,
                    ratio: first.ratio,
                    ink,
                });
                self.x += radius * 2.0 + 10.0;
                let width = self.percent_width(&first.percent, 12.0);
                self.stack(&first.percent, width, &first.label, 12.0);
            }
            Look::Segments => {
                self.lead();
                let label = self.text_width(&first.label, 9.0, true);
                let value = self.percent_width(&first.percent, 12.0);
                let right = self.x + (label + value + 6.0).max(64.0);
                self.text(
                    &first.percent,
                    12.0,
                    true,
                    AiTextAlign::Leading,
                    self.x,
                    self.x + value,
                    -5.0,
                    AiInk::Primary,
                );
                self.text(
                    &first.label,
                    9.0,
                    true,
                    AiTextAlign::Trailing,
                    right - label,
                    right,
                    -5.0,
                    AiInk::Secondary,
                );
                self.segments(right, first.ratio, ink);
                self.x = right;
            }
            _ => {
                // Focus: the priority window alone, in large type over one bar.
                self.lead();
                let label = self.text_width(&first.label, 10.0, true);
                let value = self.percent_width(&first.percent, 13.0);
                let right = self.x + (label + value + 6.0).max(60.0);
                self.text(
                    &first.label,
                    10.0,
                    true,
                    AiTextAlign::Leading,
                    self.x,
                    self.x + label,
                    -4.5,
                    AiInk::Secondary,
                );
                self.text(
                    &first.percent,
                    13.0,
                    true,
                    AiTextAlign::Trailing,
                    right - value,
                    right,
                    -4.5,
                    AiInk::Primary,
                );
                self.bar(self.x, right, 8.0, 4.0, first.ratio, ink);
                self.x = right;
            }
        }
    }

    fn draw_balance(
        &mut self,
        name: &str,
        value: &str,
        ratio: Option<f32>,
        look: Look,
        detail: Detail,
    ) {
        // Balances are provider text: long currencies are trimmed, not allowed to sprawl.
        let width_of = |pen: &Self, size: f32| pen.text_width(value, size, true).min(130.0);
        match detail {
            Detail::Full => {}
            Detail::NoReset => {
                self.lead();
                let width = width_of(self, 12.0);
                self.value_only(value, 12.0, width);
                return;
            }
            Detail::Essential | Detail::Tiny => {
                self.essential(value, detail, true, AiInk::Primary);
                return;
            }
        }
        match look {
            Look::Rings => {
                self.logo_ring(ratio, AiInk::Brand);
                let width = width_of(self, 12.0);
                let caption = ratio.map_or_else(|| name.to_owned(), percent_text);
                self.stack(value, width, &caption, 12.0);
            }
            Look::Segments => {
                self.lead();
                let right = self.x + width_of(self, 12.0).max(64.0);
                self.text(
                    value,
                    12.0,
                    true,
                    AiTextAlign::Leading,
                    self.x,
                    right,
                    -5.0,
                    AiInk::Primary,
                );
                self.segments(right, ratio, AiInk::Brand);
                self.x = right;
            }
            Look::Split => {
                self.lead();
                let (whole, rest) = split_amount(value);
                let whole_width = self.text_width(whole, 16.0, true).min(130.0);
                self.value_only(whole, 16.0, whole_width);
                if !rest.is_empty() {
                    let right = self.x + self.text_width(rest, 10.0, true).min(70.0);
                    self.text(
                        rest,
                        10.0,
                        true,
                        AiTextAlign::Leading,
                        self.x,
                        right,
                        2.5,
                        AiInk::Secondary,
                    );
                    self.x = right;
                }
            }
            Look::Badge => {
                self.lead();
                let right = self.x + self.text_width(name, 10.0, true);
                self.text(
                    name,
                    10.0,
                    true,
                    AiTextAlign::Leading,
                    self.x,
                    right,
                    0.0,
                    AiInk::Secondary,
                );
                self.x = right + 7.0;
                let right = self.x + width_of(self, 11.0) + 16.0;
                self.marks.push(AiMark::Pill {
                    left: self.x,
                    right,
                    height: 20.0 * self.font * self.scale,
                    ratio: (value != MISSING).then(|| ratio.unwrap_or(1.0)),
                    ink: AiInk::Brand,
                });
                self.text(
                    value,
                    11.0,
                    true,
                    AiTextAlign::Center,
                    self.x + 7.0,
                    right - 7.0,
                    0.0,
                    AiInk::Primary,
                );
                self.x = right;
            }
            _ => {
                self.lead();
                let width = width_of(self, 14.0);
                self.value_only(value, 14.0, width);
            }
        }
    }

    fn max_width(
        &self,
        windows: &[AiStyleWindow],
        width: impl Fn(&Self, &AiStyleWindow) -> f32,
    ) -> f32 {
        windows
            .iter()
            .take(2)
            .map(|window| width(self, window))
            .fold(0.0, f32::max)
    }

    fn capsule(&mut self, window: &AiStyleWindow, min: f32) {
        let label = self.text_width(&window.label, 9.0, true);
        let value = self.percent_width(&window.percent, 11.0);
        let right = self.x + (label + value + 20.0).max(min);
        self.marks.push(AiMark::Pill {
            left: self.x,
            right,
            height: 22.0 * self.font * self.scale,
            ratio: window.ratio,
            ink: AiInk::Level(window.color),
        });
        self.text(
            &window.label,
            9.0,
            true,
            AiTextAlign::Leading,
            self.x + 8.0,
            self.x + 8.0 + label,
            0.0,
            AiInk::Primary,
        );
        self.text(
            &window.percent,
            11.0,
            true,
            AiTextAlign::Trailing,
            right - 8.0 - value,
            right - 8.0,
            0.0,
            AiInk::Primary,
        );
        self.x = right;
    }

    fn bar(
        &mut self,
        left: f32,
        right: f32,
        dy: f32,
        thickness: f32,
        ratio: Option<f32>,
        ink: AiInk,
    ) {
        self.marks.push(AiMark::Bar {
            left,
            right,
            dy: dy * self.font * self.scale,
            thickness,
            ratio,
            ink,
        });
    }

    /// Ten-step meter from the pen to `right`; the last lit step fills partially.
    fn segments(&mut self, right: f32, ratio: Option<f32>, ink: AiInk) {
        const STEPS: usize = 10;
        const GAP: f32 = 2.0;
        let step = (right - self.x - GAP * (STEPS - 1) as f32) / STEPS as f32;
        for index in 0..STEPS {
            let left = self.x + index as f32 * (step + GAP);
            let fill = ratio.map(|ratio| (ratio * STEPS as f32 - index as f32).clamp(0.0, 1.0));
            self.bar(left, left + step, 8.0, 5.0, fill, ink);
        }
    }
}

/// Splits `$12.50` into `$12` and `.50`; amounts without decimals stay whole.
fn split_amount(value: &str) -> (&str, &str) {
    match value.rfind('.') {
        Some(at) if value[at + 1..].starts_with(|c: char| c.is_ascii_digit()) => value.split_at(at),
        _ => (value, ""),
    }
}

/// Appends everything the styled painter reads, quantized to what is visible.
pub(crate) fn write_cache_key(
    base: &WidgetChipSpec,
    look: Look,
    show_reset: bool,
    out: &mut String,
) {
    use std::fmt::Write as _;
    let Some(view) = AiStyleView::from_spec(base) else {
        base.write_cache_key(out);
        return;
    };
    let look = view.effective_look(look);
    let permille = |ratio: Option<f32>| ratio.map_or(-1, |ratio| (ratio * 1000.0).round() as i32);
    let _ = write!(
        out,
        "AiStyled|{look:?}|{}|{:?}",
        view.provider_id, view.brand
    );
    match &view.data {
        AiStyleData::Quota(windows) => {
            let shown = match look {
                Look::Rings | Look::Columns | Look::Capsules => 2,
                _ => 1,
            };
            for (index, window) in windows.iter().take(shown).enumerate() {
                let _ = write!(
                    out,
                    "|{}:{}:{}:{:?}",
                    window.label,
                    window.percent,
                    permille(window.ratio),
                    window.color
                );
                if index == 0 && (show_reset || look == Look::Reset) {
                    let _ = write!(out, ":{}", window.reset);
                }
            }
        }
        AiStyleData::Balance { name, value, ratio } => {
            let _ = write!(out, "|{name}|{value}|{}", permille(*ratio));
        }
        AiStyleData::Status(status) => {
            let _ = write!(out, "|{status}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opentaskbar_core::settings::AiWidgetFamily;
    use opentaskbar_widgets::telemetry::AiPercentMode;

    fn measure(text: &str, size: f32, _bold: bool) -> f32 {
        text.chars().count() as f32 * size * 0.56
    }

    fn quota(provider_id: &'static str, used: &[Option<f32>]) -> WidgetChipSpec {
        WidgetChipSpec::AiDual {
            provider_id,
            brand_color: Some((200, 120, 90)),
            rows: used
                .iter()
                .zip(["5h", "7d"])
                .map(|(used, label)| {
                    let reset = if used.is_some() { "2h 14m" } else { "—" };
                    (label.to_owned(), *used, (10, 200, 90), reset.to_owned())
                })
                .collect(),
            session_row: 0,
            percent: AiPercentMode::Off,
        }
    }

    fn copilot(used: Option<f32>) -> WidgetChipSpec {
        WidgetChipSpec::AiCopilot {
            value_text: used.map_or("—".into(), |used| percent_text(1.0 - used)),
            meta_text: if used.is_some() { "01-04" } else { "Sign in" }.into(),
            used,
            bar_color: (10, 200, 90),
        }
    }

    fn balance(
        provider_id: &'static str,
        name: &'static str,
        value: &str,
        credit_ratio: Option<f32>,
    ) -> WidgetChipSpec {
        WidgetChipSpec::AiBalance {
            credit_ratio,
            provider_id,
            name,
            brand_color: (80, 110, 250),
            value_text: value.to_owned(),
        }
    }

    /// Every provider with regular, full, empty and missing data.
    fn samples() -> Vec<(&'static str, WidgetChipSpec)> {
        let mut samples = Vec::new();
        for id in ["aiusage_claude", "aiusage_codex", "aiusage_ollama"] {
            for used in [
                [Some(0.42), Some(0.1)],
                [Some(0.0), Some(1.0)],
                [None, None],
            ] {
                samples.push((id, quota(id, &used)));
            }
        }
        for used in [Some(0.42), Some(0.0), Some(1.0), None] {
            samples.push(("aiusage_cursor", quota("aiusage_cursor", &[used])));
            samples.push(("aiusage_copilot", copilot(used)));
        }
        for (id, name) in [
            ("aiusage_openrouter", "OpenRouter"),
            ("aiusage_ollama", "Ollama"),
            ("aiusage_deepseek", "DeepSeek"),
            ("aiusage_kimi", "Kimi"),
        ] {
            let ratio = matches!(id, "aiusage_openrouter" | "aiusage_ollama").then_some(0.62);
            samples.push((id, balance(id, name, "$12.50", ratio)));
            samples.push((id, balance(id, name, "104250.75 CNY", ratio)));
            samples.push((id, balance(id, name, "—", None)));
        }
        samples
    }

    fn texts(layout: &AiStyleLayout) -> Vec<&str> {
        layout
            .marks
            .iter()
            .filter_map(|mark| match mark {
                AiMark::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn natural_layouts_fit_their_width_and_keep_texts_apart() {
        for (id, spec) in samples() {
            let view = AiStyleView::from_spec(&spec).expect("AI spec");
            let family = AiWidgetFamily::for_widget(id).expect("family");
            for &look in &family.appearances()[1..] {
                for show_reset in [false, true] {
                    let layout = layout(&view, look, show_reset, None, &measure);
                    let context = format!("{id} {look:?} {:?}", view.data);
                    let mut boxes: Vec<(f32, f32, f32)> = Vec::new();
                    for mark in &layout.marks {
                        let (left, right) = mark.span();
                        assert!(left >= 7.0 && right <= layout.width - 7.0, "{context}");
                        if let AiMark::Text {
                            left, right, dy, ..
                        } = mark
                        {
                            for (other_left, other_right, other_dy) in &boxes {
                                let same_line = (dy - other_dy).abs() < 8.0;
                                let apart = left >= other_right || right <= other_left;
                                assert!(!same_line || apart, "{context}: overlap");
                            }
                            boxes.push((*left, *right, *dy));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn narrow_chips_stay_inside_and_keep_the_primary_reading() {
        for (id, spec) in samples() {
            let view = AiStyleView::from_spec(&spec).expect("AI spec");
            let family = AiWidgetFamily::for_widget(id).expect("family");
            for &look in &family.appearances()[1..] {
                let natural = layout(&view, look, true, None, &measure).width;
                for (width, height) in [(natural * 0.82, 40.0), (76.0, 26.0)] {
                    let fitted = layout(&view, look, true, Some((width, height)), &measure);
                    for mark in &fitted.marks {
                        let (left, right) = mark.span();
                        assert!(
                            left >= 0.0 && right <= width + 0.5,
                            "{id} {look:?} {width}x{height}: {mark:?}"
                        );
                    }
                    assert!(!texts(&fitted).is_empty(), "{id} {look:?}");
                }
            }
        }
    }

    #[test]
    fn compact_chips_keep_whole_amounts_and_the_reset_countdown() {
        let amount = balance("aiusage_ollama", "Ollama", "$6.20", Some(0.3));
        let amount = AiStyleView::from_spec(&amount).unwrap();
        for &look in &AiWidgetFamily::CreditBalance.appearances()[1..] {
            let natural = layout(&amount, look, true, None, &measure).width;
            let fitted = layout(&amount, look, true, Some((natural * 0.82, 40.0)), &measure);
            let whole = fitted.marks.iter().any(|mark| {
                matches!(mark, AiMark::Text { text, size, left, right, .. }
                    if text == "$6.20" && right - left >= measure(text, *size, true))
            });
            assert!(whole, "{look:?}: {:?}", fitted.marks);
        }
        let quota = AiStyleView::from_spec(&quota("aiusage_claude", &[Some(0.4); 2])).unwrap();
        let natural = layout(&quota, Look::Reset, true, None, &measure).width;
        let fitted = layout(
            &quota,
            Look::Reset,
            true,
            Some((natural * 0.82, 40.0)),
            &measure,
        );
        assert!(texts(&fitted).contains(&"2h 14m"));
    }

    #[test]
    fn missing_data_differs_from_an_exhausted_quota() {
        let missing = AiStyleView::from_spec(&quota("aiusage_claude", &[None, None])).unwrap();
        let exhausted =
            AiStyleView::from_spec(&quota("aiusage_claude", &[Some(1.0), Some(1.0)])).unwrap();
        for &look in &AiWidgetFamily::DualQuota.appearances()[1..] {
            let missing = layout(&missing, look, true, None, &measure);
            let exhausted = layout(&exhausted, look, true, None, &measure);
            assert!(texts(&missing).contains(&"—"), "{look:?}");
            assert!(!texts(&missing).contains(&percent_text(0.0).as_str()));
            assert!(texts(&exhausted).contains(&percent_text(0.0).as_str()));
            assert!(missing.marks.iter().all(|mark| !matches!(
                mark,
                AiMark::Bar { ratio: Some(_), .. }
                    | AiMark::Column { ratio: Some(_), .. }
                    | AiMark::Pill { ratio: Some(_), .. }
                    | AiMark::Arc { ratio: Some(_), .. }
            )));
        }
    }

    #[test]
    fn width_does_not_change_between_one_and_three_digit_percentages() {
        for &look in &AiWidgetFamily::DualQuota.appearances()[1..] {
            let width = |used: f32| {
                let view = AiStyleView::from_spec(&quota("aiusage_claude", &[Some(used); 2]));
                layout(&view.unwrap(), look, true, None, &measure).width
            };
            assert_eq!(width(0.0), width(0.95), "{look:?}");
        }
    }

    #[test]
    fn looks_follow_the_data_shape_a_provider_currently_reports() {
        let windows = quota("aiusage_ollama", &[Some(0.4), Some(0.2)]);
        let windows = AiStyleView::from_spec(&windows).unwrap();
        assert_eq!(windows.effective_look(Look::Headline), Look::Focus);
        assert_eq!(windows.effective_look(Look::Rings), Look::Rings);
        let plain = balance("aiusage_openrouter", "OpenRouter", "$5.00", None);
        let plain = AiStyleView::from_spec(&plain).unwrap();
        assert_eq!(plain.effective_look(Look::Segments), Look::Headline);
        assert_eq!(plain.effective_look(Look::Badge), Look::Badge);
    }

    #[test]
    fn used_percent_mode_flips_text_and_fill_together() {
        let mut spec = quota("aiusage_codex", &[Some(0.3), Some(0.2)]);
        if let WidgetChipSpec::AiDual { percent, .. } = &mut spec {
            *percent = AiPercentMode::Used;
        }
        let AiStyleData::Quota(windows) = AiStyleView::from_spec(&spec).unwrap().data else {
            panic!("expected quota windows");
        };
        assert_eq!(windows[0].ratio, Some(0.3));
        assert_eq!(windows[0].percent, percent_text(0.3));
    }

    #[test]
    fn cache_key_tracks_only_what_the_look_paints() {
        let key = |spec: &WidgetChipSpec, look, show_reset| {
            let mut out = String::new();
            write_cache_key(spec, look, show_reset, &mut out);
            out
        };
        let base = quota("aiusage_claude", &[Some(0.42), Some(0.1)]);
        let mut ticked = base.clone();
        if let WidgetChipSpec::AiDual { rows, .. } = &mut ticked {
            "2h 13m".clone_into(&mut rows[0].3);
        }
        assert_eq!(
            key(&base, Look::Rings, false),
            key(&ticked, Look::Rings, false)
        );
        assert_ne!(
            key(&base, Look::Rings, true),
            key(&ticked, Look::Rings, true)
        );
        assert_ne!(
            key(&base, Look::Reset, false),
            key(&ticked, Look::Reset, false)
        );
        let other_week = quota("aiusage_claude", &[Some(0.42), Some(0.9)]);
        assert_eq!(
            key(&base, Look::Focus, false),
            key(&other_week, Look::Focus, false)
        );
        assert_ne!(
            key(&base, Look::Columns, false),
            key(&other_week, Look::Columns, false)
        );
    }

    #[test]
    fn amounts_split_only_at_decimals() {
        assert_eq!(split_amount("$12.50"), ("$12", ".50"));
        assert_eq!(split_amount("104.20 CNY"), ("104", ".20 CNY"));
        assert_eq!(split_amount("$12"), ("$12", ""));
        assert_eq!(split_amount("—"), ("—", ""));
    }
}
