//! OpenCode usage widget chip model, focus ordering, threshold coloring, and width rules.

use opentaskbar_core::settings::{
    AiUsageRing, DEFAULT_OPENCODE_WARNING_THRESHOLD, DockSettings, OPENCODE_WARNING_THRESHOLDS,
    OpenCodeAppearance, OpenCodeFocusPeriod,
};
use opentaskbar_design::{Palette, Rgb};
use opentaskbar_ui::chip_spec::WidgetChipSpec;

use crate::{format_percent, resolved_ai_usage_ring, telemetry};

/// Quota period column tuple carried inside [`WidgetChipSpec::AiOpenCode`].
pub type OpenCodeColumn = (String, String, Option<f32>, Rgb, String);

/// Resolves the semantic color for an OpenCode quota usage ratio (`0.0..=1.0`)
/// against the user's warning threshold (`70`, `75`, `80`, or `90`).
#[must_use]
pub fn opencode_quota_color(pal: &Palette, used: f32, threshold: u8) -> Rgb {
    let pct = (used.clamp(0.0, 1.0) * 100.0).round() as u8;
    let warn_at = threshold.clamp(50, 91);
    if pct >= 92 {
        pal.danger
    } else if pct >= warn_at {
        pal.warning
    } else if pct >= 50 {
        pal.success
    } else {
        pal.widget_blue
    }
}

/// Resolves the sanitized OpenCode warning threshold, defaulting to `75`.
#[must_use]
pub fn opencode_warning_threshold(settings: &DockSettings) -> u8 {
    if OPENCODE_WARNING_THRESHOLDS.contains(&settings.opencode_warning_threshold) {
        settings.opencode_warning_threshold
    } else {
        DEFAULT_OPENCODE_WARNING_THRESHOLD
    }
}

/// Resolves the active OpenCode priority period.
///
/// Honors explicit `opencode_focus_period` selections (`Session`, `Weekly`, `Monthly`),
/// and falls back to any existing `AiUsageRingOverrides` / global `ai_usage_ring`
/// when `opencode_focus_period` is at its default (`Highest`) so legacy profiles keep
/// their prior ordering.
#[must_use]
pub fn opencode_effective_focus_period(settings: &DockSettings) -> OpenCodeFocusPeriod {
    match settings.opencode_focus_period.resolved() {
        OpenCodeFocusPeriod::Highest | OpenCodeFocusPeriod::Unknown => {
            match resolved_ai_usage_ring(settings, "aiusage_opencode") {
                AiUsageRing::Session => OpenCodeFocusPeriod::Session,
                AiUsageRing::Weekly => OpenCodeFocusPeriod::Weekly,
                AiUsageRing::Highest | AiUsageRing::Unknown => OpenCodeFocusPeriod::Highest,
            }
        }
        other => other,
    }
}

/// Computes the dock chip width in DIPs for the OpenCode appearance and mode.
///
/// The default `Bars` + non-compact configuration returns `216.0` DIPs, matching the
/// pre-redesign catalog width.
#[must_use]
pub const fn opencode_width_dips(
    appearance: OpenCodeAppearance,
    compact: bool,
    show_reset: bool,
) -> f32 {
    match appearance.resolved() {
        OpenCodeAppearance::Bars | OpenCodeAppearance::Unknown => {
            if compact {
                112.0
            } else {
                216.0
            }
        }
        OpenCodeAppearance::Focus => {
            if compact {
                146.0
            } else {
                182.0
            }
        }
        OpenCodeAppearance::Rings => {
            if compact {
                118.0
            } else if show_reset {
                238.0
            } else {
                216.0
            }
        }
        OpenCodeAppearance::Columns => {
            if compact {
                if show_reset { 134.0 } else { 112.0 }
            } else if show_reset {
                162.0
            } else {
                136.0
            }
        }
        OpenCodeAppearance::Capsules => {
            if compact {
                if show_reset { 144.0 } else { 114.0 }
            } else {
                234.0
            }
        }
        OpenCodeAppearance::Reset => {
            if compact {
                164.0
            } else {
                232.0
            }
        }
    }
}

fn order_labels_for_focus(focus: OpenCodeFocusPeriod) -> [&'static str; 3] {
    match focus.resolved() {
        OpenCodeFocusPeriod::Weekly => ["7d", "30d", "5h"],
        OpenCodeFocusPeriod::Monthly => ["30d", "5h", "7d"],
        OpenCodeFocusPeriod::Session
        | OpenCodeFocusPeriod::Highest
        | OpenCodeFocusPeriod::Unknown => ["5h", "7d", "30d"],
    }
}

fn sort_columns_for_focus(cols: &mut [OpenCodeColumn], focus: OpenCodeFocusPeriod) {
    if focus.resolved() == OpenCodeFocusPeriod::Highest {
        cols.sort_by(|a, b| match (a.2, b.2) {
            (Some(a), Some(b)) => b.total_cmp(&a),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        });
    }
}

/// Builds the OpenCode dock chip specification from the cached telemetry snapshot
/// without triggering any additional network or disk queries.
#[must_use]
pub fn build_opencode_chip_spec(
    snap: &telemetry::AiUsageSnapshot,
    settings: &DockSettings,
    pal: &Palette,
) -> WidgetChipSpec {
    let focus = opencode_effective_focus_period(settings);
    let threshold = opencode_warning_threshold(settings);
    let appearance = settings.opencode_appearance.resolved();
    let order_labels = order_labels_for_focus(focus);

    let mut cols: Vec<OpenCodeColumn> = order_labels
        .into_iter()
        .map(|lbl| {
            if let Some(w) = snap.windows.iter().find(|w| w.label == lbl) {
                let used = w.used.clamp(0.0, 1.0);
                let pct = (used * 100.0).round() as u32;
                let col = opencode_quota_color(pal, used, threshold);
                (
                    lbl.to_owned(),
                    format_percent(pct),
                    Some(used),
                    col,
                    w.reset_text.clone(),
                )
            } else {
                (
                    lbl.to_owned(),
                    "—".to_owned(),
                    None,
                    pal.text_secondary,
                    "—".to_owned(),
                )
            }
        })
        .collect();
    sort_columns_for_focus(&mut cols, focus);

    WidgetChipSpec::AiOpenCode {
        columns: cols,
        appearance,
        warning_threshold: threshold,
        show_reset: settings.opencode_show_reset,
        compact: settings.opencode_compact,
    }
}

/// Builds deterministic sample OpenCode columns for the Settings live preview and
/// appearance picker cards (zero network queries).
#[must_use]
pub fn sample_opencode_columns(
    focus: OpenCodeFocusPeriod,
    threshold: u8,
    pal: &Palette,
) -> Vec<OpenCodeColumn> {
    const SAMPLES: [(&str, f32, &str); 3] = [
        ("5h", 0.82, "1h 42m"),
        ("7d", 0.54, "4d 11h"),
        ("30d", 0.31, "18d"),
    ];
    let order_labels = order_labels_for_focus(focus);
    let mut cols: Vec<OpenCodeColumn> = order_labels
        .into_iter()
        .map(|lbl| {
            let (_, used, reset) = SAMPLES
                .iter()
                .copied()
                .find(|(id, _, _)| *id == lbl)
                .unwrap_or(SAMPLES[0]);
            let pct = (used * 100.0).round() as u32;
            (
                lbl.to_owned(),
                format_percent(pct),
                Some(used),
                opencode_quota_color(pal, used, threshold),
                reset.to_owned(),
            )
        })
        .collect();
    sort_columns_for_focus(&mut cols, focus);
    cols
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_snapshot() -> telemetry::AiUsageSnapshot {
        telemetry::AiUsageSnapshot {
            windows: vec![
                telemetry::AiWindowData {
                    label: "5h".to_owned(),
                    used: 0.82,
                    reset_text: "1h 42m".to_owned(),
                    reset_unix_ms: None,
                },
                telemetry::AiWindowData {
                    label: "7d".to_owned(),
                    used: 0.54,
                    reset_text: "4d 11h".to_owned(),
                    reset_unix_ms: None,
                },
                telemetry::AiWindowData {
                    label: "30d".to_owned(),
                    used: 0.31,
                    reset_text: "18d".to_owned(),
                    reset_unix_ms: None,
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn default_opencode_preserves_bars_appearance_and_width() {
        let settings = DockSettings::default();
        let pal = opentaskbar_design::active_palette(true);
        let WidgetChipSpec::AiOpenCode {
            columns,
            appearance,
            warning_threshold,
            show_reset,
            compact,
        } = build_opencode_chip_spec(&sample_snapshot(), &settings, &pal)
        else {
            panic!("expected AiOpenCode");
        };
        assert_eq!(appearance, OpenCodeAppearance::Bars);
        assert_eq!(warning_threshold, 75);
        assert!(show_reset);
        assert!(!compact);
        assert_eq!(columns.len(), 3);
        assert_eq!(columns[0].0, "5h");
        assert_eq!(opencode_width_dips(appearance, compact, show_reset), 216.0);
    }

    #[test]
    fn focus_period_reorders_primary_window() {
        let pal = opentaskbar_design::active_palette(true);
        let snap = sample_snapshot();
        for (focus, expected_first) in [
            (OpenCodeFocusPeriod::Highest, "5h"),
            (OpenCodeFocusPeriod::Session, "5h"),
            (OpenCodeFocusPeriod::Weekly, "7d"),
            (OpenCodeFocusPeriod::Monthly, "30d"),
        ] {
            let mut settings = DockSettings::default();
            settings.opencode_focus_period = focus;
            let WidgetChipSpec::AiOpenCode { columns, .. } =
                build_opencode_chip_spec(&snap, &settings, &pal)
            else {
                panic!("expected AiOpenCode");
            };
            assert_eq!(columns[0].0, expected_first, "focus={focus:?}");
        }
    }

    #[test]
    fn quota_color_respects_warning_threshold_boundaries() {
        let pal = opentaskbar_design::active_palette(true);
        assert_eq!(opencode_quota_color(&pal, 0.31, 75), pal.widget_blue);
        assert_eq!(opencode_quota_color(&pal, 0.54, 75), pal.success);
        assert_eq!(opencode_quota_color(&pal, 0.74, 75), pal.success);
        assert_eq!(opencode_quota_color(&pal, 0.75, 75), pal.warning);
        assert_eq!(opencode_quota_color(&pal, 0.82, 90), pal.success);
        assert_eq!(opencode_quota_color(&pal, 0.90, 90), pal.warning);
        assert_eq!(opencode_quota_color(&pal, 0.92, 90), pal.danger);
    }

    #[test]
    fn compact_widths_are_strictly_narrower_than_full_widths() {
        for appearance in OpenCodeAppearance::ALL {
            for show_reset in [false, true] {
                let full = opencode_width_dips(appearance, false, show_reset);
                let compact = opencode_width_dips(appearance, true, show_reset);
                assert!(
                    compact < full,
                    "{appearance:?} (show_reset={show_reset}): compact {compact} >= full {full}"
                );
            }
        }
    }
}
