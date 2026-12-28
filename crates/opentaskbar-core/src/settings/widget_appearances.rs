//! Opt-in dock chip appearance and customization enums for the Clock and Power Mode widgets.
//!
//! All defaults preserve the pre-existing dock rendering, measurements, and user settings:
//! - [`ClockAppearance::Original`] keeps the existing OpenTaskbar clock painter and
//!   [`ClockDateLayout`](super::ClockDateLayout) options.
//! - [`PowerModeAppearance::GaugeLabel`] with [`PowerModeLabelMode::Short`] and
//!   `power_mode_color_emphasis = false` keeps the existing Power Mode pill pixel-identical.

use serde::{Deserialize, Serialize};

/// Dock chip visual appearance for the Date & Time (`clock`) widget.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ClockAppearance {
    /// Existing OpenTaskbar clock layout (honors `ClockDateLayout`: Beside / DateFirst / Below).
    #[default]
    #[serde(
        alias = "original",
        alias = "classic",
        alias = "default",
        alias = "TimezoneCapsule",
        alias = "tz-capsule",
        alias = "tz_capsule",
        alias = "timezone-capsule"
    )]
    Original,
    /// Two-line centered stack: time on top, compact date below.
    #[serde(alias = "stacked-classic", alias = "stacked_classic")]
    StackedClassic,
    /// Horizontal split with a thin vertical divider between time and date/subline.
    #[serde(alias = "beside-split", alias = "beside_split")]
    BesideSplit,
    /// Mini calendar leaf badge (month header + day) paired with time and weekday/date.
    #[serde(alias = "calendar-leaf", alias = "calendar_leaf")]
    CalendarLeaf,
    /// Vector analog clock dial (hour & minute hands) alongside digital time and date.
    #[serde(alias = "analog-dial", alias = "analog_dial")]
    AnalogDial,
    /// Time and date with a 24-hour day progress percentage pill and 2.5 DIP bottom progress bar.
    #[serde(alias = "day-progress", alias = "day_progress")]
    DayProgress,
    /// Unrecognised value written by another build; behaves as [`Self::Original`].
    #[serde(other)]
    Unknown,
}

impl ClockAppearance {
    /// Ordered user-selectable appearances shown in the Settings drawer picker.
    pub const ALL: [Self; 6] = [
        Self::Original,
        Self::StackedClassic,
        Self::BesideSplit,
        Self::CalendarLeaf,
        Self::AnalogDial,
        Self::DayProgress,
    ];

    /// The five opt-in appearances introduced by the clock appearance pack.
    pub const OPT_IN: [Self; 5] = [
        Self::StackedClassic,
        Self::BesideSplit,
        Self::CalendarLeaf,
        Self::AnalogDial,
        Self::DayProgress,
    ];

    /// Resolves `Unknown` to [`Self::Original`].
    #[must_use]
    pub const fn resolved(self) -> Self {
        match self {
            Self::Unknown => Self::Original,
            other => other,
        }
    }

    /// Locale key for the appearance's short card title.
    #[must_use]
    pub const fn label_key(self) -> &'static str {
        match self.resolved() {
            Self::Original | Self::Unknown => "ClockAppearanceOriginal",
            Self::StackedClassic => "ClockAppearanceStackedClassic",
            Self::BesideSplit => "ClockAppearanceBesideSplit",
            Self::CalendarLeaf => "ClockAppearanceCalendarLeaf",
            Self::AnalogDial => "ClockAppearanceAnalogDial",
            Self::DayProgress => "ClockAppearanceDayProgress",
        }
    }

    /// Locale key for the appearance's concise card description.
    #[must_use]
    pub const fn desc_key(self) -> &'static str {
        match self.resolved() {
            Self::Original | Self::Unknown => "ClockAppearanceOriginalDesc",
            Self::StackedClassic => "ClockAppearanceStackedClassicDesc",
            Self::BesideSplit => "ClockAppearanceBesideSplitDesc",
            Self::CalendarLeaf => "ClockAppearanceCalendarLeafDesc",
            Self::AnalogDial => "ClockAppearanceAnalogDialDesc",
            Self::DayProgress => "ClockAppearanceDayProgressDesc",
        }
    }
}

/// Dock chip visual appearance for the Power Mode (`powermode`) widget.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PowerModeAppearance {
    /// Vector gauge needle and profile label (exact existing default layout).
    #[default]
    #[serde(
        alias = "gauge-label",
        alias = "gauge_label",
        alias = "classic",
        alias = "default",
        alias = "IconOnly",
        alias = "icon-only",
        alias = "icon_only",
        alias = "AccentCapsule",
        alias = "accent-capsule",
        alias = "accent_capsule"
    )]
    GaugeLabel,
    /// Three rising vertical step bars (1/2/3 lit) paired with the profile label.
    #[serde(alias = "step-bars", alias = "step_bars")]
    StepBars,
    /// Profile label and `tier/3` indicator over a 3-segment horizontal tier bar.
    #[serde(alias = "segmented-tier", alias = "segmented_tier")]
    SegmentedTier,
    /// Rounded icon box with two-line stack: profile label and power source (`On battery` / `Plugged in`).
    #[serde(alias = "dual-stack", alias = "dual_stack")]
    DualStack,
    /// Unrecognised value written by another build; behaves as [`Self::GaugeLabel`].
    #[serde(other)]
    Unknown,
}

impl PowerModeAppearance {
    /// Ordered user-selectable appearances shown in the Settings drawer picker.
    pub const ALL: [Self; 1] = [Self::GaugeLabel];

    /// Resolves `Unknown` to [`Self::GaugeLabel`].
    #[must_use]
    pub const fn resolved(self) -> Self {
        match self {
            Self::StepBars | Self::SegmentedTier | Self::DualStack | Self::Unknown => {
                Self::GaugeLabel
            }
            Self::GaugeLabel => Self::GaugeLabel,
        }
    }
}

/// Text label format displayed on the Power Mode dock chip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PowerModeLabelMode {
    /// Short mode name (or pinned active plan name when pinned, exact existing default).
    #[default]
    #[serde(alias = "short")]
    Short,
    /// Full localized power mode name (Efficiency / Balanced / Performance).
    #[serde(alias = "full")]
    Full,
    /// Active Windows power plan display name (falls back to short mode name when unavailable).
    #[serde(alias = "plan")]
    Plan,
    /// Unrecognised value written by another build; behaves as [`Self::Short`].
    #[serde(other)]
    Unknown,
}

impl PowerModeLabelMode {
    /// Resolves `Unknown` to [`Self::Short`].
    #[must_use]
    pub const fn resolved(self) -> Self {
        match self {
            Self::Unknown => Self::Short,
            other => other,
        }
    }
}
