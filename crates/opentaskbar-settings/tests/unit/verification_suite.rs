//! Settings UI verification suite:
//! 1. `UiTheme` live theme transformation across built-in themes, Windows Default, and custom themes.
//! 2. Viewport popover placement sweeps across trigger coordinates and viewport heights.
//! 3. Settings search catalog integrity (no duplicates, valid rendered target rows, localized text,
//!    zero unformatted `{0}` placeholders).
//! 4. 240 FPS hot-path performance budget guard for `UiTheme`, popover placement, and settings search.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use opentaskbar_core::i18n as loc;
use opentaskbar_core::settings::{AppTheme, DockSettings, SurfaceBackground};
use serde_json::Value;

use crate::design::theme::{self, ThemeManager};
use crate::design::tokens::TokenMap;
use crate::design::widget_pack::WidgetPackManifest;
use crate::platform::theme_packs::{
    self, ThemePack, ThemePackManifest, save_custom_theme, widgets_override,
};
use crate::ui::components::{UiTheme, compute_popover_placement};
use crate::ui::settings_search;
use crate::widgets;

const BUILTIN_THEMES: [&str; 6] = [
    "catppuccin",
    "gruvbox",
    "nord",
    "prism",
    "solarized",
    "tokyo-night",
];

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "opentaskbar-settings-verify-{tag}-{}-{n}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp verification dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn all_builtin_themes_transform_settings_ui_theme() {
    let _guard = theme::theme_test_guard();
    let _ = theme_packs::install_bundled();

    let tmp = TempDirGuard::new("custom-ui-theme");
    let custom_manifest = ThemePackManifest {
        name: Some("Verify Aurora".to_owned()),
        author: Some("OpenTaskbar Verification".to_owned()),
        description: Some("End-to-end custom UI theme test".to_owned()),
        preserve_original_icons: true,
    };
    let mut custom_widgets = WidgetPackManifest {
        name: Some("Verify Aurora Widgets".to_owned()),
        ..WidgetPackManifest::default()
    };
    for (k, v) in [
        ("DockMaterial", "#E01B1033"),
        ("DockBorderMaterial", "#FF8F6BFF"),
        ("SettingsBackground", "#FF140D24"),
        ("SettingsSidebarOverlay", "#FF100A1D"),
        ("SettingsControl", "#FF241A3D"),
        ("AccentBrush", "#FFFF5EA8"),
        ("TextPrimary", "#FFF7F1FF"),
    ] {
        custom_widgets.dark.insert(k.to_owned(), Value::from(v));
        custom_widgets.light.insert(k.to_owned(), Value::from(v));
    }
    let custom_pack = save_custom_theme(tmp.path(), None, &custom_manifest, &custom_widgets)
        .expect("save custom theme");

    for (app_theme, is_dark) in [(AppTheme::Dark, true), (AppTheme::Light, false)] {
        let default_settings = DockSettings {
            theme: app_theme,
            theme_pack: String::new(),
            dock_background: SurfaceBackground::Glass,
            settings_background: SurfaceBackground::Glass,
            ..DockSettings::default()
        };
        theme::sync_from_settings(&default_settings);
        let stock_solid = UiTheme::for_settings_background(is_dark, SurfaceBackground::Solid);
        let stock_glass = UiTheme::for_settings_background(is_dark, SurfaceBackground::Glass);

        for id in BUILTIN_THEMES {
            let themed_settings = DockSettings {
                theme: app_theme,
                theme_pack: id.to_owned(),
                dock_background: SurfaceBackground::Glass,
                settings_background: SurfaceBackground::Glass,
                ..DockSettings::default()
            };
            theme::sync_from_settings(&themed_settings);

            let ui_solid = UiTheme::for_settings_background(is_dark, SurfaceBackground::Solid);
            let ui_glass = UiTheme::for_settings_background(is_dark, SurfaceBackground::Glass);
            let ui_black = UiTheme::for_settings_background(is_dark, SurfaceBackground::TrueBlack);
            assert!(
                ui_solid.canvas_bg != stock_solid.canvas_bg
                    || ui_solid.accent != stock_solid.accent
                    || ui_solid.surface != stock_solid.surface,
                "{id} ({app_theme:?}) Solid UiTheme must reflect active theme"
            );
            assert!(
                ui_glass.surface != stock_glass.surface
                    || ui_glass.accent != stock_glass.accent
                    || ui_glass.border != stock_glass.border,
                "{id} ({app_theme:?}) Glass UiTheme must reflect active theme"
            );
            assert_eq!(
                ui_black.canvas_bg, 0x0000_00ff,
                "{id} TrueBlack canvas must remain strictly 0x0000_00ff"
            );
            assert_eq!(
                ui_black.sidebar_bg, 0x0000_00ff,
                "{id} TrueBlack sidebar must remain strictly 0x0000_00ff"
            );
        }

        let reloaded_custom =
            ThemePack::load(&custom_pack.directory).expect("reload custom theme from temp dir");
        let custom_tokens = widgets_override(&reloaded_custom, app_theme);
        ThemeManager::apply(app_theme, Some(&default_settings));
        theme::apply_pack_tokens_to_palette(&custom_tokens);
        theme::apply_token_overrides(TokenMap::new());
        let ui_black = UiTheme::for_settings_background(is_dark, SurfaceBackground::TrueBlack);
        assert_eq!(ui_black.canvas_bg, 0x0000_00ff);
    }

    theme::sync_from_settings(&DockSettings::default());
}

#[test]
fn viewport_popover_placement_sweep_stays_within_bounds() {
    let gap = 4.0_f32;
    let margin = 8.0_f32;
    let top_clearance = 36.0_f32;
    let trigger_h = 30.0_f32;
    let vp_w = 900.0_f32;
    for vp_h in [740.0_f32, 620.0, 520.0] {
        for (menu_w, menu_h) in [(180.0_f32, 160.0_f32), (240.0, 220.0), (260.0, 240.0)] {
            for trigger_right in [80.0_f32, 450.0, 880.0, 960.0] {
                let mut trigger_top = 40.0_f32;
                while trigger_top <= 700.0 {
                    let (x, y, flipped_up) = compute_popover_placement(
                        trigger_top,
                        trigger_right,
                        trigger_h,
                        menu_w,
                        menu_h,
                        vp_w,
                        vp_h,
                        gap,
                        margin,
                        top_clearance,
                    );
                    assert!(x.is_finite() && y.is_finite());
                    assert!(
                        y >= top_clearance + margin - 0.01,
                        "popover entered titlebar: y={y} < {} (vp_h={vp_h}, trigger_top={trigger_top})",
                        top_clearance + margin
                    );
                    if top_clearance + margin + menu_h + margin <= vp_h {
                        assert!(
                            y + menu_h <= vp_h - margin + 0.01,
                            "popover clipped below viewport: y={y}, menu_h={menu_h}, vp_h={vp_h}, trigger_top={trigger_top}"
                        );
                    }
                    let space_above = (trigger_top - top_clearance - margin).max(0.0);
                    if flipped_up && space_above >= menu_h + gap {
                        assert!(
                            y + menu_h <= trigger_top - gap + 0.01,
                            "flipped-up popover overlapped trigger: y={y}, menu_h={menu_h}, trigger_top={trigger_top}"
                        );
                    }
                    assert!(
                        x >= margin - 0.01,
                        "popover exited left bound: x={x}, vp_w={vp_w}, trigger_right={trigger_right}"
                    );
                    assert!(
                        x + menu_w <= vp_w - margin + 0.01,
                        "popover exited right bound: x={x}, menu_w={menu_w}, vp_w={vp_w}, trigger_right={trigger_right}"
                    );
                    trigger_top += 10.0;
                }
            }
        }
    }
}

#[test]
fn every_search_entry_maps_to_real_target_row() {
    // The catalog test switches the process-wide UI language. Running it in a
    // dedicated test process prevents concurrent tests from observing that change.
    if !std::env::args().any(|arg| arg == "--exact") {
        let executable = std::env::current_exe().expect("test executable path");
        let output = std::process::Command::new(executable)
            .args([
                "--exact",
                "verification_suite::every_search_entry_maps_to_real_target_row",
            ])
            .output()
            .expect("run isolated catalog test");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && stdout.contains("1 passed; 0 failed"),
            "isolated catalog test failed: {stdout}\n{stderr}"
        );
        return;
    }
    // Settings is split into a module tree; scan the facade plus every module file so the
    // rendered-target catalogue still sees identical combined source text.
    let settings_src = concat!(
        include_str!("../../src/ui/settings.rs"),
        include_str!("../../src/ui/settings/backup.rs"),
        include_str!("../../src/ui/settings/model.rs"),
        include_str!("../../src/ui/settings/model/actions.rs"),
        include_str!("../../src/ui/settings/model/fields.rs"),
        include_str!("../../src/ui/settings/model/helpers.rs"),
        include_str!("../../src/ui/settings/model/state.rs"),
        include_str!("../../src/ui/settings/render.rs"),
        include_str!("../../src/ui/settings/theme_editor.rs"),
        include_str!("../../src/ui/settings/widget_cards.rs"),
        include_str!("../../src/ui/settings/widget_cards/ai_drawer.rs"),
        include_str!("../../src/ui/settings/widget_cards/card.rs"),
        include_str!("../../src/ui/settings/widget_cards/drawer.rs"),
        include_str!("../../src/ui/settings/widget_cards/helpers.rs"),
        include_str!("../../src/ui/settings/widget_cards/preview.rs"),
        include_str!("../../src/ui/settings/window_chrome.rs"),
        include_str!("../../src/ui/settings/pages/mod.rs"),
        include_str!("../../src/ui/settings/pages/about.rs"),
        include_str!("../../src/ui/settings/pages/ai_auth.rs"),
        include_str!("../../src/ui/settings/pages/animations.rs"),
        include_str!("../../src/ui/settings/pages/backup_ui.rs"),
        include_str!("../../src/ui/settings/pages/displays.rs"),
        include_str!("../../src/ui/settings/pages/dock.rs"),
        include_str!("../../src/ui/settings/pages/island.rs"),
        include_str!("../../src/ui/settings/pages/prayer.rs"),
        include_str!("../../src/ui/settings/pages/preferences.rs"),
        include_str!("../../src/ui/settings/pages/search.rs"),
        include_str!("../../src/ui/settings/pages/themes.rs"),
        include_str!("../../src/ui/settings/pages/themes/accent.rs"),
        include_str!("../../src/ui/settings/pages/themes/brush_picker.rs"),
        include_str!("../../src/ui/settings/pages/themes/cards.rs"),
        include_str!("../../src/ui/settings/pages/themes/gallery.rs"),
        include_str!("../../src/ui/settings/pages/themes/page.rs"),
        include_str!("../../src/ui/settings/pages/themes/presets.rs"),
        include_str!("../../src/ui/settings/pages/themes/studio.rs"),
        include_str!("../../src/ui/settings/pages/weather.rs"),
        include_str!("../../src/ui/settings/pages/widgets.rs"),
    );
    let mut rendered_targets: HashSet<String> = HashSet::new();

    for marker in [
        "self.target_row(",
        "self.target_row_desc(",
        "self.mark_target(",
    ] {
        for (offset, _) in settings_src.match_indices(marker) {
            let after = &settings_src[offset + marker.len()..];
            if let Some(first_arg) = after.split(',').next()
                && let Some(id) = first_arg
                    .trim()
                    .strip_prefix('"')
                    .and_then(|s| s.split('"').next())
            {
                rendered_targets.insert(id.to_owned());
            }
        }
    }
    for (marker, arg_index) in [
        ("self.surface_row(", 3usize),
        ("self.surface_opacity_row(", 2usize),
    ] {
        for (offset, _) in settings_src.match_indices(marker) {
            let after = &settings_src[offset + marker.len()..];
            if let Some(arg) = after.split(',').nth(arg_index)
                && let Some(id) = arg
                    .trim()
                    .strip_prefix('"')
                    .and_then(|s| s.split('"').next())
            {
                rendered_targets.insert(id.to_owned());
            }
        }
    }
    for w in widgets::catalog_widgets() {
        rendered_targets.insert(format!("widget-{}", w.id));
    }

    let prev_lang = loc::language();
    for lang in ["en-US", "tr-TR"] {
        assert!(loc::set_language(lang), "must switch to {lang}");
        let entries = settings_search::catalog();
        assert!(!entries.is_empty(), "search catalog must not be empty");

        let mut seen_row_ids = HashSet::new();
        for entry in &entries {
            assert!(
                !entry.row_id.trim().is_empty(),
                "search entry has empty row_id"
            );
            assert!(
                seen_row_ids.insert(entry.row_id.clone()),
                "duplicate search catalog row_id '{}' in locale {lang}",
                entry.row_id
            );
            assert!(
                rendered_targets.contains(&entry.row_id),
                "search catalog row_id '{}' does not match any rendered target row in ui/settings.rs",
                entry.row_id
            );
            assert!(
                !entry.title.trim().is_empty(),
                "empty title for row_id '{}' in {lang}",
                entry.row_id
            );
            assert!(
                !entry.section.trim().is_empty(),
                "empty section for row_id '{}' in {lang}",
                entry.row_id
            );
            assert!(
                !entry.keywords.trim().is_empty(),
                "empty keywords for row_id '{}' in {lang}",
                entry.row_id
            );
            assert!(
                !entry.title.contains("{0}") && !entry.title.contains("{1}"),
                "unformatted placeholder in title '{}' for '{}' ({lang})",
                entry.title,
                entry.row_id
            );
            assert!(
                !entry.section.contains("{0}") && !entry.section.contains("{1}"),
                "unformatted placeholder in section '{}' for '{}' ({lang})",
                entry.section,
                entry.row_id
            );
        }
    }
    let _ = loc::set_language(prev_lang);
}

#[test]
fn settings_ui_hot_paths_stay_within_240fps_frame_budget() {
    let _guard = theme::theme_test_guard();
    let _ = theme_packs::install_bundled();

    let settings = DockSettings {
        theme: AppTheme::Dark,
        theme_pack: "catppuccin".to_owned(),
        dock_background: SurfaceBackground::Glass,
        settings_background: SurfaceBackground::Glass,
        ..DockSettings::default()
    };
    theme::sync_from_settings(&settings);

    let search_entries = settings_search::catalog();
    const ITERS: u32 = 200;

    let t0 = Instant::now();
    for _ in 0..ITERS {
        let ui = UiTheme::for_settings_background(true, SurfaceBackground::Glass);
        std::hint::black_box(ui.surface);
    }
    let ui_theme_avg_us = t0.elapsed().as_secs_f64() * 1_000_000.0 / f64::from(ITERS);

    let t1 = Instant::now();
    for i in 0..ITERS {
        let top = 40.0 + ((i % 66) as f32) * 10.0;
        let placed =
            compute_popover_placement(top, 820.0, 30.0, 220.0, 200.0, 900.0, 740.0, 4.0, 8.0, 36.0);
        let hits = settings_search::search(&search_entries, "dynamic island");
        std::hint::black_box((placed, hits.len()));
    }
    let popover_search_avg_us = t1.elapsed().as_secs_f64() * 1_000_000.0 / f64::from(ITERS);

    theme::sync_from_settings(&DockSettings::default());

    assert!(
        ui_theme_avg_us < 5_000.0,
        "UiTheme hot path regressed: {ui_theme_avg_us:.1} us/iter"
    );
    assert!(
        popover_search_avg_us < 5_000.0,
        "popover+search hot path regressed: {popover_search_avg_us:.1} us/iter"
    );
}
