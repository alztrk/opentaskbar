use super::*;

#[test]
fn taskbar_mode_takes_precedence_over_app_mode() {
    assert!(system_theme_is_dark(Some(0), || Some(1)));
    assert!(!system_theme_is_dark(Some(1), || Some(0)));
    assert!(system_theme_is_dark(None, || Some(0)));
    assert!(!system_theme_is_dark(None, || Some(1)));
    assert!(system_theme_is_dark(None, || None));
}

fn sample() -> [Rgba; 8] {
    let mut stops = [Rgba::from_rgb(0, 0, 0); 8];
    stops[3] = Rgba::from_rgb(0x38, 0xBD, 0xF8);
    stops[2] = Rgba::from_rgb(0x7D, 0xD3, 0xFB);
    stops[5] = Rgba::from_rgb(0x1E, 0x5C, 0x7A);
    stops
}

#[test]
fn derives_23_tokens_and_wcag_foreground() {
    let palette = WindowsPalette::from_stops(sample(), true);
    assert_eq!(palette.len(), WindowsPalette::TOKEN_COUNT);
    assert_eq!(
        palette.get("AccentBrush"),
        Some(&TokenValue::Solid(Rgba::from_rgb(0x38, 0xBD, 0xF8)))
    );
    assert_eq!(palette.color("AccentText"), Some(Rgba::from_rgb(0, 0, 0)));
    assert_eq!(
        palette.color("IndicatorBrush"),
        Some(Rgba::from_rgb(0x38, 0xBD, 0xF8).with_alpha(0x90))
    );
    assert!(matches!(
        palette.get("DockMaterial"),
        Some(TokenValue::Gradient(_))
    ));
    assert_eq!(
        palette.color("TextSecondary"),
        Some(Rgba::from_rgb(170, 178, 192))
    );
}

fn expected_fallback_stops(accent: Rgba, stop_accent: Rgba) -> [Rgba; 8] {
    let white = Rgba::from_rgb(255, 255, 255);
    let black = Rgba::from_rgb(0, 0, 0);
    [
        accent.mix(white, 0.75),
        accent.mix(white, 0.55),
        accent.mix(white, 0.35),
        stop_accent,
        accent.mix(black, 0.25),
        accent.mix(black, 0.45),
        accent.mix(black, 0.65),
        accent.mix(black, 0.65),
    ]
}

#[test]
fn fallback_stops_follow_dwm_mix_rule() {
    let rgb = Rgba::from_rgb(0x38, 0xBD, 0xF8);
    // AccentColor is ABGR: the red channel is in the least significant byte.
    let abgr = u32::from(rgb.r) | (u32::from(rgb.g) << 8) | (u32::from(rgb.b) << 16) | (0xC0 << 24);
    let abgr_accent = Rgba::new(rgb.r, rgb.g, rgb.b, 0xC0);
    let expected_abgr = expected_fallback_stops(rgb, abgr_accent);
    let from_accent = dwm_fallback_palette(false, Some(abgr), None);
    assert_eq!(from_accent.stops(), &expected_abgr);
    assert_eq!(from_accent.accent(), abgr_accent);

    // ColorizationColor is ARGB: the red channel is in bits 16..24.
    let argb = (u32::from(rgb.r) << 16) | (u32::from(rgb.g) << 8) | u32::from(rgb.b) | (0xFF << 24);
    let from_colorization = dwm_fallback_palette(false, None, Some(argb));
    assert_eq!(
        from_colorization.stops(),
        &expected_fallback_stops(rgb, Rgba::from_rgb(rgb.r, rgb.g, rgb.b))
    );
    assert_eq!(from_colorization.accent(), rgb);

    // AccentColor wins when both values are present.
    assert_eq!(
        dwm_fallback_palette(true, Some(abgr), Some(argb)).stops(),
        &expected_abgr
    );
    // No DWM values yields the empty default palette.
    let empty = dwm_fallback_palette(true, None, None);
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);
}
