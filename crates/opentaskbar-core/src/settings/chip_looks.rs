//! Opt-in dock chip looks shared by simple widgets.
//!
//! A [`ChipLookFamily`] groups widgets that show the same kind of data and lists the
//! looks that data can fill. A new widget joins by naming its family; it needs no
//! settings field of its own. A widget without a stored look keeps
//! [`ChipLook::Original`]: the existing painter and width.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::{DockSettings, prayer_instance_id_at, split_location_instance, widget_comparison_id};

/// Kind of data a widget's chip shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChipLookFamily {
    /// Day, week, month and year progress.
    Progress,
    WorldClock,
    Prayer,
    Stopwatch,
    Countdown,
    Focus,
    /// Battery of this PC.
    Battery,
    Audio,
    Brightness,
    QuickSettings,
    Keyboard,
    Awake,
    Screenshot,
}

impl ChipLookFamily {
    #[must_use]
    pub fn for_widget(id: &str) -> Option<Self> {
        match widget_comparison_id(id) {
            "DayProgress" | "WeekProgress" | "MonthProgress" | "YearProgress" => {
                Some(Self::Progress)
            }
            "WorldClock" => Some(Self::WorldClock),
            "Prayer" => Some(Self::Prayer),
            "Stopwatch" => Some(Self::Stopwatch),
            "Countdown" => Some(Self::Countdown),
            "Focus" => Some(Self::Focus),
            "Battery" => Some(Self::Battery),
            "Audio" => Some(Self::Audio),
            "Brightness" => Some(Self::Brightness),
            "QuickSettings" => Some(Self::QuickSettings),
            "KeyboardLayout" => Some(Self::Keyboard),
            "Awake" => Some(Self::Awake),
            "Screenshot" => Some(Self::Screenshot),
            _ => None,
        }
    }

    /// Looks offered in Settings, in display order.
    #[must_use]
    pub const fn looks(self) -> &'static [ChipLook] {
        use ChipLook as Look;
        match self {
            Self::Progress => &[
                Look::Original,
                Look::Ring,
                Look::Segments,
                Look::Remaining,
                Look::Capsule,
                Look::Minimal,
            ],
            Self::WorldClock => &[
                Look::Original,
                Look::City,
                Look::UtcBadge,
                Look::Stacked,
                Look::DayNight,
                Look::Minimal,
            ],
            Self::Prayer => &[
                Look::Original,
                Look::Remaining,
                Look::Stacked,
                Look::Bar,
                Look::Capsule,
                Look::Minimal,
            ],
            Self::Stopwatch => &[
                Look::Original,
                Look::Badge,
                Look::Dot,
                Look::Stripe,
                Look::Capsule,
                Look::Minimal,
            ],
            Self::Countdown => &[
                Look::Original,
                Look::Ring,
                Look::Capsule,
                Look::Stacked,
                Look::Badge,
                Look::Minimal,
            ],
            Self::Focus => &[
                Look::Original,
                Look::Ring,
                Look::Badge,
                Look::Capsule,
                Look::Stacked,
                Look::Minimal,
            ],
            Self::Battery => &[
                Look::Original,
                Look::Ring,
                Look::Capsule,
                Look::Bar,
                Look::Stacked,
                Look::Minimal,
            ],
            Self::Audio => &[
                Look::Original,
                Look::Slider,
                Look::Levels,
                Look::Capsule,
                Look::Ring,
                Look::Icon,
            ],
            Self::Brightness => &[
                Look::Original,
                Look::Minimal,
                Look::Badge,
                Look::Ring,
                Look::Capsule,
                Look::Icon,
            ],
            Self::QuickSettings => &[
                Look::Original,
                Look::Dot,
                Look::Count,
                Look::Joined,
                Look::Active,
                Look::Labels,
            ],
            Self::Keyboard => &[Look::Original, Look::Keycap, Look::Name, Look::Stacked],
            Self::Awake => &[
                Look::Original,
                Look::Badge,
                Look::Stripe,
                Look::Stacked,
                Look::Capsule,
                Look::Icon,
            ],
            Self::Screenshot => &[Look::Original, Look::Labels, Look::Single, Look::Split],
        }
    }
}

/// Dock chip look of a widget in a [`ChipLookFamily`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChipLook {
    /// Existing chip of the widget.
    #[default]
    Original,
    /// Progress ring beside the value.
    Ring,
    /// Value over a short stepped meter.
    Segments,
    /// Time left as the main value.
    Remaining,
    /// Whole chip filled to the current share, or tinted while running.
    Capsule,
    /// Main value only.
    Minimal,
    /// Full city name and time.
    City,
    /// Time with a UTC offset badge.
    UtcBadge,
    /// Two lines: value and details.
    Stacked,
    /// Chip tinted for day or night.
    DayNight,
    /// Value over a thin progress bar.
    Bar,
    /// Time with a state label.
    Badge,
    /// Time with a state dot.
    Dot,
    /// Time with a state stripe at the leading edge.
    Stripe,
    /// Icon, level bar and value.
    Slider,
    /// Icon and five rising level steps.
    Levels,
    /// Icon in its state colour, without text.
    Icon,
    /// Controls with the number of active ones.
    Count,
    /// Controls in one divided strip.
    Joined,
    /// Icons of the active controls only.
    Active,
    /// Controls named by short labels.
    Labels,
    /// Keyboard layout code on a key.
    Keycap,
    /// Full keyboard layout name.
    Name,
    /// One button for the primary action.
    Single,
    /// Primary action beside two quick ones.
    Split,
    /// Unrecognised value written by another build; behaves as [`Self::Original`].
    #[serde(other)]
    Unknown,
}

impl ChipLook {
    #[must_use]
    pub const fn is_original(self) -> bool {
        matches!(self, Self::Original | Self::Unknown)
    }

    /// Localized title and description keys, worded for the data of `family`.
    #[must_use]
    pub const fn text_keys(self, family: ChipLookFamily) -> (&'static str, &'static str) {
        use ChipLookFamily as Family;
        match (self, family) {
            (Self::Original | Self::Unknown, _) => {
                ("ClockAppearanceOriginal", "ChipLookOriginalDesc")
            }
            (Self::Ring, _) => ("ChipLookRing", "ChipLookRingDesc"),
            (Self::Segments, _) => ("ChipLookSegments", "ChipLookSegmentsDesc"),
            (Self::Remaining, Family::Prayer) => {
                ("ChipLookRemaining", "ChipLookPrayerRemainingDesc")
            }
            (Self::Remaining, _) => ("ChipLookRemaining", "ChipLookRemainingDesc"),
            (Self::Capsule, Family::Stopwatch | Family::Awake) => {
                ("ChipLookTint", "ChipLookTintDesc")
            }
            (Self::Capsule, _) => ("OpenCodeAppearanceCapsules", "ChipLookCapsuleDesc"),
            (Self::Minimal, Family::Battery | Family::Brightness) => {
                ("ChipLookMinimal", "ChipLookIconValueDesc")
            }
            (Self::Minimal, _) => ("ChipLookMinimal", "ChipLookMinimalDesc"),
            (Self::City, _) => ("ChipLookCity", "ChipLookCityDesc"),
            (Self::UtcBadge, _) => ("ChipLookUtcBadge", "ChipLookUtcBadgeDesc"),
            (Self::Stacked, _) => ("ClockAppearanceStackedClassic", "ChipLookStackedDesc"),
            (Self::DayNight, _) => ("ChipLookDayNight", "ChipLookDayNightDesc"),
            (Self::Bar, Family::Battery) => ("ChipLookBar", "ChipLookPercentBarDesc"),
            (Self::Bar, _) => ("ChipLookBar", "ChipLookBarDesc"),
            (Self::Badge, Family::Brightness) => ("ChipLookDisplays", "ChipLookDisplaysDesc"),
            (Self::Badge, _) => ("ChipLookBadge", "ChipLookBadgeDesc"),
            (Self::Dot, Family::QuickSettings) => ("ChipLookDot", "ChipLookControlDotsDesc"),
            (Self::Dot, _) => ("ChipLookDot", "ChipLookDotDesc"),
            (Self::Stripe, _) => ("ChipLookStripe", "ChipLookStripeDesc"),
            (Self::Slider, _) => ("ChipLookSlider", "ChipLookSliderDesc"),
            (Self::Levels, _) => ("ChipLookLevels", "ChipLookLevelsDesc"),
            (Self::Icon, _) => ("ChipLookIcon", "ChipLookIconDesc"),
            (Self::Count, _) => ("ChipLookCount", "ChipLookCountDesc"),
            (Self::Joined, _) => ("ChipLookJoined", "ChipLookJoinedDesc"),
            (Self::Active, _) => ("ChipLookActive", "ChipLookActiveDesc"),
            (Self::Labels, Family::Screenshot) => ("ChipLookLabels", "ChipLookCaptureLabelsDesc"),
            (Self::Labels, _) => ("ChipLookLabels", "ChipLookLabelsDesc"),
            (Self::Keycap, _) => ("ChipLookKeycap", "ChipLookKeycapDesc"),
            (Self::Name, _) => ("ChipLookLayoutName", "ChipLookLayoutNameDesc"),
            (Self::Single, _) => ("ChipLookSingle", "ChipLookSingleDesc"),
            (Self::Split, _) => ("ChipLookSplit", "ChipLookSplitDesc"),
        }
    }
}

/// Reads the look map entry by entry, so one malformed value falls back to the original
/// chip instead of rejecting the whole settings document.
pub(super) fn deserialize_chip_looks<'de, D>(
    deserializer: D,
) -> Result<BTreeMap<String, ChipLook>, D::Error>
where
    D: Deserializer<'de>,
{
    let Value::Object(entries) = Value::deserialize(deserializer)? else {
        return Ok(BTreeMap::new());
    };
    Ok(entries
        .into_iter()
        .filter_map(|(id, look)| Some((id, serde_json::from_value(look).ok()?)))
        .collect())
}

impl DockSettings {
    /// Effective look of a dock chip. A single location of World Clock or Prayer Times
    /// uses its own look when it has one and the widget's look otherwise.
    #[must_use]
    pub fn chip_look(&self, id: &str) -> ChipLook {
        if self.chip_looks.is_empty() {
            return ChipLook::Original;
        }
        self.chip_look_location_key(widget_comparison_id(id), id)
            .and_then(|location| self.stored_chip_look(id, &location))
            .unwrap_or_else(|| self.widget_chip_look(id))
    }

    /// Look shared by every location of a widget that has none of its own.
    #[must_use]
    pub fn widget_chip_look(&self, id: &str) -> ChipLook {
        self.stored_chip_look(id, widget_comparison_id(id))
            .unwrap_or_default()
    }

    fn stored_chip_look(&self, id: &str, key: &str) -> Option<ChipLook> {
        let looks = ChipLookFamily::for_widget(id)?.looks();
        self.chip_looks
            .get(key)
            .copied()
            .filter(|look| looks.contains(look))
    }

    /// ID that names the primary prayer location on its own. Its dock chip keeps the
    /// plain `prayer` ID, which stands for every location when a look is stored.
    #[must_use]
    pub fn primary_prayer_look_id(&self) -> Option<String> {
        let (country, city) = self.prayer_location()?;
        Some(prayer_instance_id_at(country, city, 0))
    }

    /// Stores a chip look. A plain widget ID covers every location and drops their own
    /// looks; `worldclock@<city>` and `prayer@<place>` change that location only.
    pub fn set_chip_look(&mut self, id: &str, look: ChipLook) {
        let Some(family) = ChipLookFamily::for_widget(id) else {
            return;
        };
        let key = widget_comparison_id(id);
        if !family.looks().contains(&look) {
            return;
        }
        if split_location_instance(id).is_some() {
            let Some(location) = self.chip_look_location_key(key, id) else {
                return;
            };
            if self.chip_looks.get(key).copied().unwrap_or_default() == look {
                self.chip_looks.remove(&location);
            } else {
                self.chip_looks.insert(location, look);
            }
            return;
        }
        self.chip_looks.retain(|stored, _| {
            split_location_instance(stored).is_none_or(|(base, _)| base != key)
        });
        if look.is_original() {
            self.chip_looks.remove(key);
        } else {
            self.chip_looks.insert(key.to_owned(), look);
        }
    }

    /// Map key of the location a chip shows. The plain widget ID is the chip of the
    /// first location, so its look follows that location when the list is reordered.
    fn chip_look_location_key(&self, key: &str, id: &str) -> Option<String> {
        if !matches!(key, "WorldClock" | "Prayer") {
            return None;
        }
        let primary;
        let slug = if let Some((_, slug)) = split_location_instance(id) {
            slug
        } else if key == "Prayer" {
            primary = self.primary_prayer_look_id()?;
            split_location_instance(&primary)?.1
        } else {
            self.worldclock_cities.first()?.trim()
        };
        Some(format!("{key}@{}", slug.to_ascii_lowercase()))
    }
}
