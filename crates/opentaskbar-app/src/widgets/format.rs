use crate::widgets::*;

/// Locale-aware percentage formatting (`"{0}%"` in English, `"%{0}"` in Turkish, etc.).
pub fn format_percent(n: u32) -> String {
    loc::t_fmt("OpacityPercent", &[&n.to_string()])
}

/// Returns `true` when `weekday` is empty or already present inside `date` (e.g.
/// `"Fri, Nov 27"` + `"Fri"`), preventing duplicate weekday rendering on the Clock chip.
pub fn clock_weekday_is_redundant(date: &str, weekday: &str) -> bool {
    let wd = weekday.trim();
    if wd.is_empty() {
        return true;
    }
    date.to_lowercase().contains(&wd.to_lowercase())
}

/// Locale-aware percentage label for a `0.0..=1.0` day progress ratio.
pub fn day_progress_percent_text(ratio: f32) -> String {
    format_percent((ratio.clamp(0.0, 1.0) * 100.0).round() as u32)
}

pub fn network_speed_text(value: Option<u64>) -> String {
    value.map_or_else(|| loc::t("SystemDataUnavailable"), telemetry::format_speed)
}

pub fn network_total_text(value: Option<u64>, current_sample: bool) -> String {
    if current_sample {
        value.map_or_else(|| loc::t("SystemDataUnavailable"), telemetry::format_bytes)
    } else {
        loc::t("SystemDataUnavailable")
    }
}

pub fn battery_wave_phase_with_os(
    settings: &DockSettings,
    present: bool,
    charging: bool,
    elapsed: Duration,
    os_animations: bool,
) -> f32 {
    if present
        && charging
        && resolve_motion_policy(
            settings.animations_enabled,
            settings.focus_mode,
            os_animations,
        )
        .allows_motion()
    {
        (((elapsed.as_millis() % 1600) / 67) as f32) / 24.0
    } else {
        0.0
    }
}

pub fn battery_wave_phase(
    settings: &DockSettings,
    present: bool,
    charging: bool,
    elapsed: Duration,
) -> f32 {
    battery_wave_phase_with_os(
        settings,
        present,
        charging,
        elapsed,
        crate::platform::win32::client_area_animations_enabled(),
    )
}

/// CPU/RAM/GPU threshold coloring with a widget-specific base color.
pub fn threshold_color(pal: &design::Palette, pct: u32, base: Rgb) -> Rgb {
    if pct >= 90 {
        pal.danger
    } else if pct >= 75 {
        pal.warning
    } else {
        base
    }
}

pub fn ai_provider_color(id: &str) -> Rgb {
    ai_provider_color_for_theme(id, true)
}

/// Theme-aware brand color for AI usage chips: keeps vibrant hues in Dark mode and uses
/// high-contrast darkened shades in Light mode so logos never wash out on light glass.
pub fn ai_provider_color_for_theme(id: &str, is_dark: bool) -> Rgb {
    if is_dark {
        match id {
            "aiusage_claude" => (0xd9, 0x77, 0x57),
            "aiusage_codex" => (0x8d, 0x99, 0xff),
            "aiusage_opencode" => (0x58, 0xd8, 0xb2),
            "aiusage_copilot" => (0x9f, 0x9f, 0xf2),
            "aiusage_deepseek" => (0x4d, 0x6b, 0xfe),
            "aiusage_openrouter" => (0xb7, 0x9b, 0xf8),
            "aiusage_cursor" => (0xf3, 0xf4, 0xf6),
            "fin_total_revenue" => (0x34, 0xd3, 0x99),
            "fin_stripe" => (0x81, 0x8c, 0xf8),
            "fin_polar" => (0x60, 0xa5, 0xfa),
            "fin_lemon_squeezy" => (0xfb, 0xbf, 0x24),
            "fin_paddle" => (0x2d, 0xd4, 0xbf),
            "fin_gumroad" => (0xf4, 0x72, 0xb6),
            "fin_dodo" => (0xfb, 0x92, 0x3c),
            "fin_shopify" => (0x95, 0xbf, 0x47),
            _ => (0xaa, 0xb2, 0xc0),
        }
    } else {
        match id {
            "aiusage_claude" => (0xc2, 0x5a, 0x38),
            "aiusage_codex" => (0x4f, 0x46, 0xe5),
            "aiusage_opencode" => (0x05, 0x96, 0x69),
            "aiusage_copilot" => (0x4f, 0x46, 0xe5),
            "aiusage_deepseek" => (0x25, 0x63, 0xeb),
            "aiusage_openrouter" => (0x7c, 0x3a, 0xed),
            "aiusage_cursor" => (0x18, 0x18, 0x1b),
            "fin_total_revenue" => (0x05, 0x96, 0x69),
            "fin_stripe" => (0x63, 0x5b, 0xff),
            "fin_polar" => (0x00, 0x62, 0xff),
            "fin_lemon_squeezy" => (0xb4, 0x53, 0x09),
            "fin_paddle" => (0x0f, 0x76, 0x6e),
            "fin_gumroad" => (0xdb, 0x27, 0x77),
            "fin_dodo" => (0xea, 0x58, 0x0c),
            "fin_shopify" => (0x4d, 0x7c, 0x0f),
            _ => (0x47, 0x55, 0x69),
        }
    }
}
