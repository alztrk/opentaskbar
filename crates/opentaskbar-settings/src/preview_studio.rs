//! Standalone native GPUI Preview Studio (`OpenTaskBar.exe --preview` or
//! `cargo xtask preview`).
//!
//! Renders widgets, flyouts, Dynamic Island pills/cards, isolated Settings
//! pages, and right-click context menus offscreen using the production painters
//! without starting the dock, acquiring its mutex, hiding Explorer's taskbar,
//! registering global hooks, starting telemetry workers, or saving settings.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Bounds, Context, FocusHandle, InteractiveElement, KeyDownEvent, MouseButton,
    RenderImage, ScrollHandle, SharedString, TitlebarOptions, Window, WindowBackgroundAppearance,
    WindowBounds, WindowOptions, div, prelude::*, px, rgba, size,
};
use opentaskbar_core::i18n as loc;
use opentaskbar_core::settings::{AppTheme, DockSettings};
use opentaskbar_design::fonts;
use opentaskbar_design::icons::glyph_for_icon;
use opentaskbar_ui::chip_spec::{ChipChrome, WidgetInteraction};
use opentaskbar_ui::flyout::{
    CalendarView, FlyoutEdge, FlyoutOptions, FlyoutSpec, render_flyout_spec_offscreen,
    show_flyout_interactive_with_options,
};
use opentaskbar_ui::menu::{
    BorderStyle, MenuEntry, MenuIcon, show_popup_menu_with_anchor, to_app_icon,
};
use opentaskbar_ui::settings_search::SettingsPage;
use opentaskbar_widgets_ui as widgets;

use crate::components::{
    ButtonVariant, SidebarNavState, UiTheme, button, icon_glyph, segmented_item, segmented_track,
    sidebar_nav_item,
};
use crate::{PreviewStudioOptions, SettingsTeardownGuard, SettingsView, fit_settings_size};

const STUDIO_MIN_W: f32 = 920.0;
const STUDIO_MIN_H: f32 = 640.0;
const STUDIO_DEFAULT_W: f32 = 1280.0;
const STUDIO_DEFAULT_H: f32 = 820.0;
const SIDEBAR_W: f32 = 216.0;
const ISLAND_PILL_H: f32 = 38.0;
const ISLAND_CARD_W: f32 = 420.0;
const ISLAND_CARD_H: f32 = 320.0;
const PREVIEW_LOCALES: [&str; 5] = ["en-US", "tr-TR", "ar", "ja-JP", "de-DE"];
const PREVIEW_SCALES: [f32; 3] = [1.0, 1.5, 2.0];
const ISLAND_PREVIEW_IDS: [&str; 16] = [
    "clock",
    "media",
    "weather",
    "prayer",
    "quicksettings",
    "stats",
    "audio",
    "focus",
    "awake",
    "stopwatch",
    "countdown",
    "storage",
    "screentime",
    "bluetoothbattery",
    "powermode",
    "dayprogress",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PreviewTab {
    Widgets,
    Flyouts,
    DynamicIsland,
    Settings,
    ContextMenus,
}

impl PreviewTab {
    pub(crate) const ALL: [Self; 5] = [
        Self::Widgets,
        Self::Flyouts,
        Self::DynamicIsland,
        Self::Settings,
        Self::ContextMenus,
    ];

    pub(crate) fn from_cli(value: Option<&str>) -> Self {
        let Some(raw) = value.map(str::trim) else {
            return Self::Widgets;
        };
        match raw.to_ascii_lowercase().as_str() {
            "widget" | "widgets" | "chip" | "chips" => Self::Widgets,
            "flyout" | "flyouts" | "panel" | "panels" => Self::Flyouts,
            "island" | "dynamic-island" | "dynamicisland" | "dynamic_island" => Self::DynamicIsland,
            "setting" | "settings" => Self::Settings,
            "menu" | "menus" | "context" | "context-menu" | "context-menus" | "context_menus" => {
                Self::ContextMenus
            }
            _ => Self::Widgets,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Widgets => "tab-widgets",
            Self::Flyouts => "tab-flyouts",
            Self::DynamicIsland => "tab-island",
            Self::Settings => "tab-settings",
            Self::ContextMenus => "tab-menus",
        }
    }

    fn glyph(self) -> &'static str {
        match self {
            Self::Widgets => "\u{E71D}",
            Self::Flyouts => "\u{E8A7}",
            Self::DynamicIsland => "\u{EC4F}",
            Self::Settings => "\u{E713}",
            Self::ContextMenus => "\u{E700}",
        }
    }

    fn label(self) -> String {
        match self {
            Self::Widgets => loc::t("SurfaceWidget").to_owned(),
            Self::Flyouts => "Flyouts".to_owned(),
            Self::DynamicIsland => loc::t("DynamicIslandTitle").to_owned(),
            Self::Settings => loc::t("Settings").to_owned(),
            Self::ContextMenus => loc::t("SurfaceMenu").to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PreviewStateKind {
    Idle,
    Hovered,
    Pressed,
}

impl PreviewStateKind {
    const ALL: [Self; 3] = [Self::Idle, Self::Hovered, Self::Pressed];

    fn to_interaction(self) -> WidgetInteraction {
        match self {
            Self::Idle => WidgetInteraction::Idle,
            Self::Hovered => WidgetInteraction::Hovered(None),
            Self::Pressed => WidgetInteraction::Pressed(None),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Idle => loc::t("Idle"),
            Self::Hovered => "Hover",
            Self::Pressed => "Pressed",
        }
    }
}

const CHROME_OPTIONS: [ChipChrome; 4] = [
    ChipChrome::Card,
    ChipChrome::Glass,
    ChipChrome::Bare,
    ChipChrome::FrostedPill,
];

fn chrome_index(chrome: ChipChrome) -> usize {
    CHROME_OPTIONS
        .iter()
        .position(|candidate| *candidate == chrome)
        .unwrap_or(0)
}

fn chrome_label(chrome: ChipChrome) -> &'static str {
    match chrome {
        ChipChrome::Card => "Card",
        ChipChrome::Glass => loc::t("SurfaceGlass"),
        ChipChrome::Bare => "Bare",
        ChipChrome::FrostedPill => "Frosted",
    }
}

fn scale_index(scale: f32) -> usize {
    PREVIEW_SCALES
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| ((*a - scale).abs()).total_cmp(&((*b - scale).abs())))
        .map_or(0, |(idx, _)| idx)
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RenderCacheKey {
    surface: PreviewTab,
    id: String,
    variant: String,
    is_dark: bool,
    scale_bits: u32,
    locale: String,
    chrome: u8,
    interaction: u8,
}

struct CachedSurface {
    width: f32,
    height: f32,
    image: Option<Arc<RenderImage>>,
}

struct FlyoutPreviewItem {
    id: &'static str,
    title: String,
    spec: FlyoutSpec,
}

struct ContextMenuPreviewItem {
    id: &'static str,
    title: String,
    entries: Vec<MenuEntry>,
}

/// Converts a premultiplied 32-bit BGRA buffer (returned by D2D flyout
/// offscreen rendering) into straight-alpha BGRA for GPUI `RenderImage`.
pub(crate) fn unpremultiply_bgra(
    width: u32,
    height: u32,
    mut bgra: Vec<u8>,
) -> Option<image::RgbaImage> {
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if bgra.len() < expected {
        return None;
    }
    bgra.truncate(expected);
    for px in bgra.as_chunks_mut::<4>().0 {
        let a = px[3];
        if a > 0 && a < 255 {
            let alpha = u16::from(a);
            px[0] = ((u16::from(px[0]) * 255 + alpha / 2) / alpha).min(255) as u8;
            px[1] = ((u16::from(px[1]) * 255 + alpha / 2) / alpha).min(255) as u8;
            px[2] = ((u16::from(px[2]) * 255 + alpha / 2) / alpha).min(255) as u8;
        }
    }
    image::RgbaImage::from_raw(width, height, bgra)
}

fn matches_filter(filter: &str, parts: &[&str]) -> bool {
    let needle = filter.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return true;
    }
    parts
        .iter()
        .any(|part| part.to_ascii_lowercase().contains(&needle))
}

fn deterministic_flyout_catalog(settings: &DockSettings, is_dark: bool) -> Vec<FlyoutPreviewItem> {
    let runtime = crate::widget_cards::preview_runtime(settings);
    let reminders = widgets::reminders::ReminderBook::default();
    let calendar_spec = widgets::WidgetRuntime::build_calendar_spec_with_now(
        2026,
        12,
        Some((2026, 12, 26)),
        CalendarView::Days,
        &reminders,
        None,
        settings,
        (2026, 12, 26),
        14,
        35,
        "14:35".to_owned(),
    );
    let drives = [
        opentaskbar_widgets::telemetry::DriveSpace {
            letter: 'C',
            free_gb: 148.5,
            total_gb: 512.0,
        },
        opentaskbar_widgets::telemetry::DriveSpace {
            letter: 'D',
            free_gb: 612.0,
            total_gb: 1000.0,
        },
    ];
    let awake_snapshot = widgets::awake::AwakeSnapshot {
        mood: widgets::awake::CaffeineMood::ActiveTimed,
        remaining_secs: Some(42 * 60),
        preset_minutes: Some(60),
        keep_display: true,
        default_minutes: 60,
    };
    let focus_session = widgets::focus_break::FocusSession {
        running: true,
        remaining_secs: 18 * 60 + 24,
        sessions_completed: 1,
        ..Default::default()
    };
    let power_snapshot = opentaskbar_platform::power_mode::PowerModeSnapshot {
        has_battery: true,
        source: opentaskbar_platform::power_mode::PowerSource::PluggedIn,
        battery_mode: opentaskbar_platform::power_mode::PowerMode::Balanced,
        plugged_in_mode: opentaskbar_platform::power_mode::PowerMode::BestPerformance,
        effective_mode: opentaskbar_platform::power_mode::PowerMode::BestPerformance,
        overlay_supported: true,
        plans: Vec::new(),
        active_plan: None,
        available: true,
    };
    let power_session = widgets::power_mode::PowerModeFlyoutSession::default();

    vec![
        FlyoutPreviewItem {
            id: "calendar",
            title: "Calendar".to_owned(),
            spec: calendar_spec,
        },
        FlyoutPreviewItem {
            id: "stats",
            title: "System Stats".to_owned(),
            spec: runtime.build_stats_spec(settings, is_dark),
        },
        FlyoutPreviewItem {
            id: "storage",
            title: "Storage".to_owned(),
            spec: widgets::WidgetRuntime::build_storage_spec(&drives),
        },
        FlyoutPreviewItem {
            id: "audio",
            title: "Audio Mixer".to_owned(),
            spec: runtime.build_audio_mixer_spec(is_dark),
        },
        FlyoutPreviewItem {
            id: "stopwatch",
            title: "Stopwatch".to_owned(),
            spec: runtime.build_stopwatch_spec(is_dark),
        },
        FlyoutPreviewItem {
            id: "countdown",
            title: "Countdown".to_owned(),
            spec: runtime.build_countdown_spec(is_dark),
        },
        FlyoutPreviewItem {
            id: "focus",
            title: "Focus".to_owned(),
            spec: widgets::focus_break::build_focus_flyout(&focus_session, is_dark),
        },
        FlyoutPreviewItem {
            id: "awake",
            title: "Awake".to_owned(),
            spec: widgets::awake::build_awake_flyout(&awake_snapshot, false, is_dark),
        },
        FlyoutPreviewItem {
            id: "powermode",
            title: "Power Mode".to_owned(),
            spec: widgets::power_mode::build_power_mode_flyout(&power_snapshot, &power_session),
        },
        FlyoutPreviewItem {
            id: "screentime",
            title: "Screen Time".to_owned(),
            spec: widgets::screen_time::sample_screen_time_flyout_spec(0),
        },
        FlyoutPreviewItem {
            id: "bluetooth-grid",
            title: "Wireless Battery (Grid)".to_owned(),
            spec: widgets::wireless_battery_flyout::sample_wireless_flyout_grid(4),
        },
        FlyoutPreviewItem {
            id: "bluetooth-detail",
            title: "Wireless Battery (Detail)".to_owned(),
            spec: widgets::wireless_battery_flyout::sample_wireless_flyout_detail_hover(),
        },
        FlyoutPreviewItem {
            id: "dayprogress",
            title: "Day Progress".to_owned(),
            spec: widgets::WidgetRuntime::build_period_progress_spec_at(
                "dayprogress",
                2026,
                12,
                26,
                14,
                35,
                is_dark,
            ),
        },
        FlyoutPreviewItem {
            id: "weekprogress",
            title: "Week Progress".to_owned(),
            spec: widgets::WidgetRuntime::build_period_progress_spec_at(
                "weekprogress",
                2026,
                12,
                26,
                14,
                35,
                is_dark,
            ),
        },
        FlyoutPreviewItem {
            id: "monthprogress",
            title: "Month Progress".to_owned(),
            spec: widgets::WidgetRuntime::build_period_progress_spec_at(
                "monthprogress",
                2026,
                12,
                26,
                14,
                35,
                is_dark,
            ),
        },
        FlyoutPreviewItem {
            id: "yearprogress",
            title: "Year Progress".to_owned(),
            spec: widgets::WidgetRuntime::build_period_progress_spec_at(
                "yearprogress",
                2026,
                12,
                26,
                14,
                35,
                is_dark,
            ),
        },
    ]
}

fn context_menu_catalog() -> Vec<ContextMenuPreviewItem> {
    vec![
        ContextMenuPreviewItem {
            id: "dock",
            title: loc::t("Dock").to_owned(),
            entries: vec![
                MenuEntry::submenu(
                    MenuIcon::Profile,
                    loc::t("Profiles"),
                    vec![
                        MenuEntry::with_shortcut(1, MenuIcon::Profile, "Default", loc::t("Active")),
                        MenuEntry::item(2, MenuIcon::Profile, loc::t("WidgetPresetWork")),
                    ],
                ),
                MenuEntry::submenu(
                    MenuIcon::Folder,
                    loc::t("FolderStacks"),
                    vec![MenuEntry::item(3, MenuIcon::Folder, loc::t("Downloads"))],
                ),
                MenuEntry::item(4, MenuIcon::Focus, loc::t("FocusMode")),
                MenuEntry::item(5, MenuIcon::EditDock, loc::t("DockEditEnter")),
                MenuEntry::item(6, MenuIcon::Settings, loc::t("Settings")),
                MenuEntry::Separator,
                MenuEntry::with_shortcut(
                    7,
                    MenuIcon::Settings,
                    loc::t("QuickSettingsPanel"),
                    "Win+A",
                ),
                MenuEntry::with_shortcut(8, MenuIcon::Bell, loc::t("NotificationCenter"), "Win+N"),
                MenuEntry::item(9, MenuIcon::Tray, loc::t("WindowsTray")),
                MenuEntry::Separator,
                MenuEntry::with_shortcut(
                    10,
                    MenuIcon::Activity,
                    loc::t("TaskManager"),
                    "Ctrl+Shift+Esc",
                ),
                MenuEntry::with_shortcut(11, MenuIcon::Monitor, loc::t("ShowDesktop"), "Win+D"),
                MenuEntry::item(12, MenuIcon::Refresh, loc::t("RestoreWindowsTaskbar")),
                MenuEntry::Separator,
                MenuEntry::destructive(13, MenuIcon::Power, loc::t("Exit")),
            ],
        },
        ContextMenuPreviewItem {
            id: "start",
            title: "Start".to_owned(),
            entries: vec![
                MenuEntry::with_shortcut(
                    1,
                    MenuIcon::Activity,
                    loc::t("TaskManager"),
                    "Ctrl+Shift+Esc",
                ),
                MenuEntry::item(2, MenuIcon::Terminal, loc::t("OpenTerminal")),
                MenuEntry::item(3, MenuIcon::Shield, loc::t("OpenTerminalAdmin")),
                MenuEntry::Separator,
                MenuEntry::item(4, MenuIcon::Folder, loc::t("OpenFileExplorer")),
                MenuEntry::with_shortcut(5, MenuIcon::Search, "Search", "Win+S"),
                MenuEntry::item(6, MenuIcon::Settings, loc::t("Settings")),
                MenuEntry::Separator,
                MenuEntry::submenu(
                    MenuIcon::Power,
                    loc::t("WidgetPowerMode"),
                    vec![
                        MenuEntry::item(7, MenuIcon::Focus, loc::t("SleepComputer")),
                        MenuEntry::item(8, MenuIcon::Refresh, loc::t("RestartComputer")),
                        MenuEntry::destructive(9, MenuIcon::Power, loc::t("ShutDownComputer")),
                    ],
                ),
            ],
        },
        ContextMenuPreviewItem {
            id: "app",
            title: "Application".to_owned(),
            entries: vec![
                MenuEntry::item(1, MenuIcon::Play, loc::t("Open")),
                MenuEntry::item(2, MenuIcon::Plus, loc::t("NewInstance")),
                MenuEntry::Separator,
                MenuEntry::item(3, MenuIcon::Pin, loc::t("Unpin")),
                MenuEntry::item(4, MenuIcon::Group, loc::t("AppGroupEditGroup")),
                MenuEntry::Separator,
                MenuEntry::destructive(5, MenuIcon::Close, loc::t("Close")),
            ],
        },
        ContextMenuPreviewItem {
            id: "widget",
            title: loc::t("SurfaceWidget").to_owned(),
            entries: vec![
                MenuEntry::item(1, MenuIcon::Refresh, loc::t("AiUsageRefresh")),
                MenuEntry::item(2, MenuIcon::Settings, loc::t("Settings")),
                MenuEntry::Separator,
                MenuEntry::destructive(3, MenuIcon::Trash, loc::t("RemoveWidget")),
            ],
        },
        ContextMenuPreviewItem {
            id: "tray",
            title: loc::t("WindowsTray").to_owned(),
            entries: vec![
                MenuEntry::item(1, MenuIcon::Monitor, loc::t("SectionDisplays")),
                MenuEntry::item(2, MenuIcon::Bell, loc::t("NotificationCenter")),
                MenuEntry::Separator,
                MenuEntry::item(3, MenuIcon::Settings, loc::t("Settings")),
            ],
        },
        ContextMenuPreviewItem {
            id: "stack",
            title: loc::t("FolderStacks").to_owned(),
            entries: vec![
                MenuEntry::item(1, MenuIcon::Folder, loc::t("OpenFolder")),
                MenuEntry::item(2, MenuIcon::Refresh, loc::t("AiUsageRefresh")),
                MenuEntry::Separator,
                MenuEntry::destructive(3, MenuIcon::Trash, loc::t("RemoveStack")),
            ],
        },
    ]
}

struct PreviewStudioView {
    tab: PreviewTab,
    settings: DockSettings,
    is_dark: bool,
    scale: f32,
    locale: String,
    chrome: ChipChrome,
    interaction: PreviewStateKind,
    filter: String,
    filter_focus: FocusHandle,
    theme_focus: FocusHandle,
    scale_focus: FocusHandle,
    chrome_focus: FocusHandle,
    state_focus: FocusHandle,
    scroll: ScrollHandle,
    cache: HashMap<RenderCacheKey, CachedSurface>,
    status: String,
    hovered_menu_row: Option<(&'static str, usize)>,
    hovered_widget_card: Option<String>,
    pressed_widget_card: Option<String>,
    live_island_active: Option<String>,
}

impl PreviewStudioView {
    fn new(settings: DockSettings, options: PreviewStudioOptions, cx: &mut Context<Self>) -> Self {
        let is_dark = match options
            .theme
            .as_deref()
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("light") => false,
            Some("dark") => true,
            _ => match settings.theme {
                AppTheme::Light => false,
                AppTheme::Dark => true,
                AppTheme::System | AppTheme::Unknown => {
                    opentaskbar_design::windows_palette::system_is_dark()
                }
            },
        };
        let locale = options
            .locale
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| loc::language().to_owned());
        loc::init(Some(&locale));
        let scale = options
            .scale
            .filter(|value| value.is_finite() && (0.5..=4.0).contains(value))
            .unwrap_or(1.0);
        let tab = PreviewTab::from_cli(options.surface.as_deref());
        let filter = options.filter.unwrap_or_default();
        let initial_theme = UiTheme::new(is_dark);
        crate::plainui_theme::sync_global_theme(&initial_theme, is_dark);
        Self {
            tab,
            settings,
            is_dark,
            scale,
            locale,
            chrome: ChipChrome::Card,
            interaction: PreviewStateKind::Idle,
            filter,
            filter_focus: cx.focus_handle(),
            theme_focus: cx.focus_handle(),
            scale_focus: cx.focus_handle(),
            chrome_focus: cx.focus_handle(),
            state_focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            cache: HashMap::new(),
            status: String::new(),
            hovered_menu_row: None,
            hovered_widget_card: None,
            pressed_widget_card: None,
            live_island_active: None,
        }
    }

    fn invalidate_cache(&mut self) {
        self.cache.clear();
    }

    fn set_dark(&mut self, is_dark: bool, cx: &mut Context<Self>) {
        if self.is_dark != is_dark {
            self.is_dark = is_dark;
            let theme = UiTheme::new(is_dark);
            crate::plainui_theme::sync_global_theme(&theme, is_dark);
            self.invalidate_cache();
            cx.notify();
        }
    }

    fn set_scale(&mut self, scale: f32, cx: &mut Context<Self>) {
        if (self.scale - scale).abs() > f32::EPSILON {
            self.scale = scale;
            self.invalidate_cache();
            cx.notify();
        }
    }

    fn set_locale(&mut self, locale: &str, cx: &mut Context<Self>) {
        if self.locale != locale {
            locale.clone_into(&mut self.locale);
            loc::init(Some(locale));
            self.invalidate_cache();
            cx.notify();
        }
    }

    fn set_chrome(&mut self, chrome: ChipChrome, cx: &mut Context<Self>) {
        if self.chrome != chrome {
            self.chrome = chrome;
            self.invalidate_cache();
            cx.notify();
        }
    }

    fn set_interaction(&mut self, interaction: PreviewStateKind, cx: &mut Context<Self>) {
        if self.interaction != interaction {
            self.interaction = interaction;
            self.invalidate_cache();
            cx.notify();
        }
    }

    fn handle_filter_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let mut changed = false;
        if key.eq_ignore_ascii_case("backspace") {
            changed = self.filter.pop().is_some();
        } else if key.eq_ignore_ascii_case("escape") {
            if !self.filter.is_empty() {
                self.filter.clear();
                changed = true;
            }
        } else if !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.alt
            && let Some(ch) = event.keystroke.key_char.as_deref()
            && !ch.chars().any(char::is_control)
        {
            self.filter.push_str(ch);
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    fn open_isolated_settings(&mut self, page: SettingsPage, cx: &mut Context<Self>) {
        let mut settings = self.settings.clone();
        settings.theme = if self.is_dark {
            AppTheme::Dark
        } else {
            AppTheme::Light
        };
        settings.language.clone_from(&self.locale);
        let display_bounds: Vec<Bounds<gpui::Pixels>> =
            cx.displays().into_iter().map(|d| d.bounds()).collect();
        let primary_bounds = cx.primary_display().map(|d| d.bounds());
        let work = crate::window_chrome::active_work_area(&display_bounds, primary_bounds);
        let win_size = fit_settings_size(work.map(|w| w.size));
        let bounds = match work {
            Some(work) => Bounds::centered_at(work.center(), win_size),
            None => Bounds::centered(None, win_size, cx),
        };
        let window_options =
            crate::settings_window_options(Some(WindowBounds::Windowed(bounds)), false);
        let opened = cx.open_window(window_options, move |window, cx| {
            let view = cx.new(|cx| {
                SettingsView::new_isolated_preview(settings.clone(), page, win_size, window, cx)
            });
            let weak_view = view.downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                let handle = gpui::Window::window_handle(window);
                let hwnd = SettingsView::window_hwnd(window) as isize;
                weak_view
                    .update(cx, |view, cx| view.request_window_close(handle, hwnd, cx))
                    .unwrap_or(true)
            });
            view
        });
        let page_title = page.title();
        let owner = cx.entity().downgrade();
        cx.spawn(async move |_, cx| {
            let result = opened.await;
            let _ = owner.update(cx, |this, cx| {
                match result {
                    Ok(_) => this.status = format!("{page_title} (read-only)"),
                    Err(error) => {
                        this.status = format!("Failed: {error}");
                        opentaskbar_core::log::error(format!(
                            "PreviewStudio: failed to open isolated settings window: {error}"
                        ));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn cache_key(&self, id: &str, variant: &str) -> RenderCacheKey {
        RenderCacheKey {
            surface: self.tab,
            id: id.to_owned(),
            variant: variant.to_owned(),
            is_dark: self.is_dark,
            scale_bits: self.scale.to_bits(),
            locale: self.locale.clone(),
            chrome: chrome_index(self.chrome) as u8,
            interaction: self.interaction as u8,
        }
    }

    fn open_live_flyout(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let settings = self.settings.clone();
        let is_dark = self.is_dark;
        let Some(item) = deterministic_flyout_catalog(&settings, is_dark)
            .into_iter()
            .find(|item| item.id == id)
        else {
            return;
        };
        let border = BorderStyle::from_widget_settings(is_dark, &settings);
        let options = FlyoutOptions::default().with_edge(FlyoutEdge::Bottom);
        let (anchor_x, anchor_y) = active_monitor_anchor();
        let title = item.title.clone();
        let spawned = std::thread::Builder::new()
            .name("otb-preview-flyout".to_owned())
            .spawn(move || {
                let _ = show_flyout_interactive_with_options(
                    item.id, 0, is_dark, anchor_x, anchor_y, item.spec, None, border, options,
                );
            });
        match spawned {
            Ok(_) => self.status = format!("Live flyout: {title}"),
            Err(error) => {
                self.status = format!("Failed: {error}");
                opentaskbar_core::log::error(format!(
                    "PreviewStudio: failed to spawn live flyout thread: {error}"
                ));
            }
        }
        cx.notify();
    }

    fn open_live_menu(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let settings = self.settings.clone();
        let is_dark = self.is_dark;
        let Some(menu) = context_menu_catalog()
            .into_iter()
            .find(|item| item.id == id)
        else {
            return;
        };
        let border = BorderStyle::from_menu_settings(is_dark, &settings);
        let title = menu.title.clone();
        let spawned = std::thread::Builder::new()
            .name("otb-preview-menu".to_owned())
            .spawn(move || {
                let _ = show_popup_menu_with_anchor(0, is_dark, &menu.entries, border, None);
            });
        match spawned {
            Ok(_) => self.status = format!("Live menu: {title}"),
            Err(error) => {
                self.status = format!("Failed: {error}");
                opentaskbar_core::log::error(format!(
                    "PreviewStudio: failed to spawn live menu thread: {error}"
                ));
            }
        }
        cx.notify();
    }

    fn open_live_island(&mut self, id: &'static str, cx: &mut Context<Self>) {
        let Some(renderer) = crate::preview_studio_renderer() else {
            loc::t("PreviewUnavailable").clone_into(&mut self.status);
            cx.notify();
            return;
        };
        match renderer.open_live_island(id, &self.settings, self.is_dark) {
            Ok(()) => {
                self.live_island_active = Some(id.to_owned());
                self.status = format!("Live island: {id}");
            }
            Err(error) => {
                self.status = format!("Failed: {error}");
                opentaskbar_core::log::error(format!(
                    "PreviewStudio: failed to open live island: {error}"
                ));
            }
        }
        cx.notify();
    }

    fn close_live_island(&mut self, cx: &mut Context<Self>) {
        if let Some(renderer) = crate::preview_studio_renderer() {
            renderer.close_live_island();
        }
        self.live_island_active = None;
        self.status.clear();
        cx.notify();
    }

    fn render_widgets_tab(&mut self, theme: &UiTheme, cx: &mut Context<Self>) -> AnyElement {
        let samples = crate::appearance_samples(&self.settings, self.is_dark);
        let renderer = crate::chip_preview_renderer();
        let border_color = self
            .settings
            .widget_border_color
            .as_deref()
            .and_then(opentaskbar_design::parse_hex_rgb);
        let border_thickness = self.settings.widget_border_thickness.clamp(0.0, 8.0) as f32;
        let mut cards = Vec::new();
        for sample in samples {
            let look_title = loc::t(sample.look);
            if !matches_filter(&self.filter, &[&sample.widget, sample.look, look_title]) {
                continue;
            }
            let card_token = format!("{}:{}", sample.widget, sample.look);
            let effective_interaction =
                if self.pressed_widget_card.as_deref() == Some(card_token.as_str()) {
                    PreviewStateKind::Pressed
                } else if self.hovered_widget_card.as_deref() == Some(card_token.as_str()) {
                    PreviewStateKind::Hovered
                } else {
                    self.interaction
                };
            let key = RenderCacheKey {
                surface: self.tab,
                id: sample.widget.clone(),
                variant: sample.look.to_owned(),
                is_dark: self.is_dark,
                scale_bits: self.scale.to_bits(),
                locale: self.locale.clone(),
                chrome: chrome_index(self.chrome) as u8,
                interaction: effective_interaction as u8,
            };
            let cached = self.cache.entry(key).or_insert_with(|| {
                let chip = &sample.live;
                let image = renderer.as_ref().and_then(|renderer| {
                    renderer
                        .paint_widget_chip_with_state(
                            &chip.spec,
                            &chip.data,
                            chip.width,
                            chip.height,
                            self.scale,
                            self.is_dark,
                            effective_interaction.to_interaction(),
                            border_color,
                            border_thickness,
                            self.chrome,
                        )
                        .ok()
                        .map(|pixels| Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
                });
                CachedSurface {
                    width: chip.width * self.scale,
                    height: chip.height * self.scale,
                    image,
                }
            });
            let preview = surface_image_element(cached, 320.0, 96.0, theme);
            let hover_token = card_token.clone();
            let press_token = card_token.clone();
            let release_token = card_token.clone();
            let is_hovered = self.hovered_widget_card.as_deref() == Some(card_token.as_str());
            cards.push(
                div()
                    .id(SharedString::from(format!("widget-card-{card_token}")))
                    .w(px(340.0))
                    .p(px(12.0))
                    .rounded(px(10.0))
                    .bg(rgba(theme.surface))
                    .border_1()
                    .border_color(rgba(if is_hovered {
                        theme.accent
                    } else {
                        theme.border
                    }))
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.hovered_widget_card = Some(hover_token.clone());
                        } else {
                            if this.hovered_widget_card.as_deref() == Some(hover_token.as_str()) {
                                this.hovered_widget_card = None;
                            }
                            if this.pressed_widget_card.as_deref() == Some(hover_token.as_str()) {
                                this.pressed_widget_card = None;
                            }
                        }
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.pressed_widget_card = Some(press_token.clone());
                            cx.notify();
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if this.pressed_widget_card.as_deref() == Some(release_token.as_str()) {
                                this.pressed_widget_card = None;
                                cx.notify();
                            }
                        }),
                    )
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgba(theme.text_primary))
                                    .child(sample.widget.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(rgba(theme.text_secondary))
                                    .child(look_title.to_owned()),
                            ),
                    )
                    .child(
                        div()
                            .min_h(px(64.0))
                            .px(px(8.0))
                            .py(px(10.0))
                            .rounded(px(8.0))
                            .bg(rgba(theme.surface_muted))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(preview),
                    )
                    .into_any_element(),
            );
        }
        if cards.is_empty() {
            return div()
                .text_size(px(13.0))
                .text_color(rgba(theme.text_secondary))
                .child(loc::t("SettingsSearchEmpty"))
                .into_any_element();
        }
        div()
            .flex()
            .flex_wrap()
            .gap(px(12.0))
            .children(cards)
            .into_any_element()
    }

    fn render_flyouts_tab(&mut self, theme: &UiTheme, cx: &mut Context<Self>) -> AnyElement {
        let items = deterministic_flyout_catalog(&self.settings, self.is_dark);
        let mut cards = Vec::new();
        for item in items {
            if !matches_filter(&self.filter, &[item.id, &item.title]) {
                continue;
            }
            let item_id = item.id;
            let key = self.cache_key(item.id, "flyout");
            let cached = self.cache.entry(key).or_insert_with(|| {
                let rendered = render_flyout_spec_offscreen(&item.spec, self.is_dark, self.scale)
                    .and_then(|(w, h, bgra)| {
                        let image = unpremultiply_bgra(w, h, bgra)?;
                        Some((
                            w as f32,
                            h as f32,
                            Arc::new(RenderImage::new(vec![image::Frame::new(image)])),
                        ))
                    });
                match rendered {
                    Some((width, height, image)) => CachedSurface {
                        width,
                        height,
                        image: Some(image),
                    },
                    None => CachedSurface {
                        width: 240.0,
                        height: 80.0,
                        image: None,
                    },
                }
            });
            let preview = surface_image_element(cached, 360.0, 320.0, theme);
            let open_btn = button(
                SharedString::from(format!("open-flyout-{item_id}")),
                theme,
                loc::t("Open"),
                ButtonVariant::Primary,
                cx.listener(move |this, _, _, cx| this.open_live_flyout(item_id, cx)),
            );
            cards.push(
                div()
                    .p(px(14.0))
                    .rounded(px(12.0))
                    .bg(rgba(theme.surface))
                    .border_1()
                    .border_color(rgba(theme.border))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(rgba(theme.text_primary))
                                            .child(item.title),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(rgba(theme.text_secondary))
                                            .child(format!(
                                                "{}x{}px",
                                                cached.width as u32, cached.height as u32
                                            )),
                                    ),
                            )
                            .child(open_btn),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("flyout-preview-{item_id}")))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.open_live_flyout(item_id, cx);
                                }),
                            )
                            .p(px(10.0))
                            .rounded(px(10.0))
                            .bg(rgba(theme.surface_muted))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(preview),
                    )
                    .into_any_element(),
            );
        }
        if cards.is_empty() {
            return div()
                .text_size(px(13.0))
                .text_color(rgba(theme.text_secondary))
                .child(loc::t("SettingsSearchEmpty"))
                .into_any_element();
        }
        div()
            .flex()
            .flex_wrap()
            .gap(px(14.0))
            .children(cards)
            .into_any_element()
    }

    fn render_island_tab(&mut self, theme: &UiTheme, cx: &mut Context<Self>) -> AnyElement {
        let renderer = crate::preview_studio_renderer();
        let mut cards = Vec::new();
        for id in ISLAND_PREVIEW_IDS {
            if !matches_filter(&self.filter, &[id]) {
                continue;
            }
            let pill_key = self.cache_key(id, "pill");
            let pill_cached = self.cache.entry(pill_key).or_insert_with(|| {
                let image = renderer.as_ref().and_then(|r| {
                    r.paint_island_pill(
                        id,
                        &self.settings,
                        180.0,
                        ISLAND_PILL_H,
                        self.scale,
                        self.is_dark,
                    )
                    .ok()
                    .map(|pixels| Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
                });
                CachedSurface {
                    width: 180.0 * self.scale,
                    height: ISLAND_PILL_H * self.scale,
                    image,
                }
            });
            let pill_el = surface_image_element(pill_cached, 260.0, 64.0, theme);

            let card_key = self.cache_key(id, "card");
            let card_cached = self.cache.entry(card_key).or_insert_with(|| {
                let image = renderer.as_ref().and_then(|r| {
                    r.paint_island_card(
                        id,
                        &self.settings,
                        ISLAND_CARD_W,
                        ISLAND_CARD_H,
                        self.scale,
                        self.is_dark,
                    )
                    .ok()
                    .map(|pixels| Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
                });
                CachedSurface {
                    width: ISLAND_CARD_W * self.scale,
                    height: ISLAND_CARD_H * self.scale,
                    image,
                }
            });
            let card_el = surface_image_element(card_cached, 420.0, 320.0, theme);
            let is_active = self.live_island_active.as_deref() == Some(id);
            let action_btn = if is_active {
                button(
                    SharedString::from(format!("close-island-{id}")),
                    theme,
                    loc::t("Close"),
                    ButtonVariant::Secondary,
                    cx.listener(|this, _, _, cx| this.close_live_island(cx)),
                )
                .into_any_element()
            } else {
                button(
                    SharedString::from(format!("open-island-{id}")),
                    theme,
                    loc::t("Open"),
                    ButtonVariant::Primary,
                    cx.listener(move |this, _, _, cx| this.open_live_island(id, cx)),
                )
                .into_any_element()
            };

            cards.push(
                div()
                    .p(px(14.0))
                    .rounded(px(12.0))
                    .bg(rgba(theme.surface))
                    .border_1()
                    .border_color(rgba(if is_active {
                        theme.accent
                    } else {
                        theme.border
                    }))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(rgba(theme.text_primary))
                                            .child(id),
                                    )
                                    .child(
                                        div()
                                            .px(px(10.0))
                                            .py(px(4.0))
                                            .rounded(px(999.0))
                                            .bg(rgba(if self.is_dark {
                                                0x1616_18ff
                                            } else {
                                                0xf4f4_f6ff
                                            }))
                                            .border_1()
                                            .border_color(rgba(theme.border))
                                            .child(pill_el),
                                    ),
                            )
                            .child(action_btn),
                    )
                    .child(
                        div()
                            .p(px(12.0))
                            .rounded(px(10.0))
                            .bg(rgba(theme.surface_muted))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(card_el),
                    )
                    .into_any_element(),
            );
        }
        if cards.is_empty() {
            return div()
                .text_size(px(13.0))
                .text_color(rgba(theme.text_secondary))
                .child(loc::t("SettingsSearchEmpty"))
                .into_any_element();
        }
        div()
            .flex()
            .flex_wrap()
            .gap(px(14.0))
            .children(cards)
            .into_any_element()
    }

    fn render_settings_tab(&self, theme: &UiTheme, cx: &mut Context<Self>) -> AnyElement {
        let mut cards = Vec::new();
        for page in SettingsPage::TOP.into_iter().chain(SettingsPage::BOTTOM) {
            let title = page.title();
            let desc = page.description();
            if !matches_filter(&self.filter, &[&title, &desc]) {
                continue;
            }
            let open_btn = button(
                SharedString::from(format!("open-settings-{page:?}")),
                theme,
                loc::t("Open"),
                ButtonVariant::Secondary,
                cx.listener(move |this, _, _, cx| this.open_isolated_settings(page, cx)),
            );
            cards.push(
                div()
                    .w(px(320.0))
                    .p(px(14.0))
                    .rounded(px(12.0))
                    .bg(rgba(theme.surface))
                    .border_1()
                    .border_color(rgba(theme.border))
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(icon_glyph(page.glyph(), 16.0, theme.accent))
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(rgba(theme.text_primary))
                                            .child(title),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgba(theme.text_secondary))
                                    .child(desc),
                            ),
                    )
                    .child(div().flex().justify_end().child(open_btn))
                    .into_any_element(),
            );
        }
        div()
            .flex()
            .flex_wrap()
            .gap(px(12.0))
            .children(cards)
            .into_any_element()
    }

    fn render_menus_tab(&self, theme: &UiTheme, cx: &mut Context<Self>) -> AnyElement {
        let menus = context_menu_catalog();
        let mut cards = Vec::new();
        for menu in menus {
            if !matches_filter(&self.filter, &[menu.id, &menu.title]) {
                continue;
            }
            let menu_id = menu.id;
            let mut rows = Vec::new();
            for (index, entry) in menu.entries.into_iter().enumerate() {
                match entry {
                    MenuEntry::Separator => {
                        rows.push(
                            div()
                                .my(px(4.0))
                                .mx(px(8.0))
                                .h(px(1.0))
                                .bg(rgba(theme.separator))
                                .into_any_element(),
                        );
                    }
                    MenuEntry::Item {
                        icon,
                        label,
                        shortcut,
                        destructive,
                        ..
                    } => {
                        let hovered = self.hovered_menu_row == Some((menu_id, index));
                        let fg = if destructive {
                            theme.destructive
                        } else {
                            theme.text_primary
                        };
                        let bg = if hovered {
                            if destructive {
                                theme.destructive_soft
                            } else {
                                theme.surface_hover
                            }
                        } else {
                            0x0000_0000
                        };
                        let glyph = to_app_icon(icon).map(glyph_for_icon);
                        let row = div()
                            .id(SharedString::from(format!("menu-{menu_id}-{index}")))
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(rgba(bg))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(16.0))
                            .on_hover(cx.listener(move |this, is_hovered: &bool, _, cx| {
                                if *is_hovered {
                                    this.hovered_menu_row = Some((menu_id, index));
                                } else if this.hovered_menu_row == Some((menu_id, index)) {
                                    this.hovered_menu_row = None;
                                }
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .w(px(16.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .when_some(glyph, |slot, g| {
                                                slot.child(icon_glyph(g, 13.0, fg))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(rgba(fg))
                                            .child(Cow::into_owned(label)),
                                    ),
                            )
                            .when_some(shortcut, |r, sc| {
                                r.child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(rgba(theme.text_secondary))
                                        .child(Cow::into_owned(sc)),
                                )
                            });
                        rows.push(row.into_any_element());
                    }
                    MenuEntry::Submenu { icon, label, .. } => {
                        let hovered = self.hovered_menu_row == Some((menu_id, index));
                        let bg = if hovered {
                            theme.surface_hover
                        } else {
                            0x0000_0000
                        };
                        let glyph = to_app_icon(icon).map(glyph_for_icon);
                        rows.push(
                            div()
                                .id(SharedString::from(format!("menu-{menu_id}-{index}")))
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(px(6.0))
                                .bg(rgba(bg))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(16.0))
                                .on_hover(cx.listener(move |this, is_hovered: &bool, _, cx| {
                                    if *is_hovered {
                                        this.hovered_menu_row = Some((menu_id, index));
                                    } else if this.hovered_menu_row == Some((menu_id, index)) {
                                        this.hovered_menu_row = None;
                                    }
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .w(px(16.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .when_some(glyph, |slot, g| {
                                                    slot.child(icon_glyph(
                                                        g,
                                                        13.0,
                                                        theme.text_primary,
                                                    ))
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .text_color(rgba(theme.text_primary))
                                                .child(Cow::into_owned(label)),
                                        ),
                                )
                                .child(icon_glyph("\u{E76C}", 11.0, theme.text_secondary))
                                .into_any_element(),
                        );
                    }
                }
            }
            let open_menu_btn = button(
                SharedString::from(format!("open-menu-{menu_id}")),
                theme,
                loc::t("Open"),
                ButtonVariant::Secondary,
                cx.listener(move |this, _, _, cx| this.open_live_menu(menu_id, cx)),
            );
            cards.push(
                div()
                    .w(px(280.0))
                    .p(px(12.0))
                    .rounded(px(12.0))
                    .bg(rgba(theme.surface))
                    .border_1()
                    .border_color(rgba(theme.border))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgba(theme.text_secondary))
                                    .child(menu.title),
                            )
                            .child(open_menu_btn),
                    )
                    .child(
                        div()
                            .p(px(6.0))
                            .rounded(px(10.0))
                            .bg(rgba(theme.popover_bg))
                            .border_1()
                            .border_color(rgba(theme.border))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .children(rows),
                    )
                    .into_any_element(),
            );
        }
        div()
            .flex()
            .flex_wrap()
            .gap(px(14.0))
            .children(cards)
            .into_any_element()
    }
}

impl gpui::Render for PreviewStudioView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = UiTheme::new(self.is_dark);
        let nav_items: Vec<AnyElement> = PreviewTab::ALL
            .into_iter()
            .map(|tab| {
                let active = self.tab == tab;
                sidebar_nav_item(
                    tab.id(),
                    &theme,
                    tab.glyph(),
                    tab.label(),
                    SidebarNavState {
                        count_badge: None,
                        active,
                        icon_only: false,
                    },
                    36.0,
                    cx.listener(move |this, _, _, cx| {
                        this.tab = tab;
                        this.scroll.set_offset(gpui::point(px(0.0), px(0.0)));
                        cx.notify();
                    }),
                )
                .into_any_element()
            })
            .collect();

        let theme_owner = cx.entity().downgrade();
        let theme_switch = segmented_track(
            &theme,
            vec![
                segmented_item(
                    &theme,
                    self.is_dark,
                    loc::t("Theme"),
                    self.theme_focus.clone(),
                    usize::from(!self.is_dark),
                    [
                        ("preview-dark", loc::t("Dark")),
                        ("preview-light", loc::t("Light")),
                    ],
                    move |idx, _, cx| {
                        let _ = theme_owner.update(cx, |this, cx| this.set_dark(idx == 0, cx));
                    },
                )
                .into_any_element(),
            ],
        );
        let scale_owner = cx.entity().downgrade();
        let scale_switch = segmented_track(
            &theme,
            vec![
                segmented_item(
                    &theme,
                    self.is_dark,
                    loc::t("DockScale"),
                    self.scale_focus.clone(),
                    scale_index(self.scale),
                    [
                        ("scale-1", "1.0x"),
                        ("scale-15", "1.5x"),
                        ("scale-2", "2.0x"),
                    ],
                    move |idx, _, cx| {
                        let _ = scale_owner.update(cx, |this, cx| {
                            this.set_scale(PREVIEW_SCALES[idx.min(PREVIEW_SCALES.len() - 1)], cx);
                        });
                    },
                )
                .into_any_element(),
            ],
        );
        let locale_buttons: Vec<AnyElement> = PREVIEW_LOCALES
            .into_iter()
            .map(|code| {
                let variant = if self.locale.eq_ignore_ascii_case(code) {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                };
                button(
                    SharedString::from(format!("locale-{code}")),
                    &theme,
                    code,
                    variant,
                    cx.listener(move |this, _, _, cx| this.set_locale(code, cx)),
                )
                .into_any_element()
            })
            .collect();

        let filter_box = div()
            .id("preview-filter")
            .track_focus(&self.filter_focus)
            .w(px(220.0))
            .h(px(32.0))
            .px(px(10.0))
            .rounded(px(8.0))
            .bg(rgba(theme.surface))
            .border_1()
            .border_color(rgba(if self.filter_focus.is_focused(_window) {
                theme.accent
            } else {
                theme.border
            }))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.filter_focus.focus(window, cx);
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                this.handle_filter_key(event, cx);
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_size(px(12.0))
                    .text_color(rgba(if self.filter.is_empty() {
                        theme.text_secondary
                    } else {
                        theme.text_primary
                    }))
                    .child(if self.filter.is_empty() {
                        loc::t("DropdownSearchPlaceholder").to_owned()
                    } else {
                        self.filter.clone()
                    }),
            )
            .when(!self.filter.is_empty(), |box_el| {
                box_el.child(
                    div()
                        .id("preview-filter-clear")
                        .cursor_pointer()
                        .text_color(rgba(theme.text_secondary))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.filter.clear();
                                cx.notify();
                            }),
                        )
                        .child(icon_glyph("\u{E711}", 10.0, theme.text_secondary)),
                )
            });

        let widget_controls = (self.tab == PreviewTab::Widgets).then(|| {
            let chrome_owner = cx.entity().downgrade();
            let chrome_switch = segmented_track(
                &theme,
                vec![
                    segmented_item(
                        &theme,
                        self.is_dark,
                        loc::t("Appearance"),
                        self.chrome_focus.clone(),
                        chrome_index(self.chrome),
                        CHROME_OPTIONS
                            .into_iter()
                            .enumerate()
                            .map(|(idx, chrome)| (format!("chrome-{idx}"), chrome_label(chrome))),
                        move |idx, _, cx| {
                            let _ = chrome_owner.update(cx, |this, cx| {
                                this.set_chrome(
                                    CHROME_OPTIONS[idx.min(CHROME_OPTIONS.len() - 1)],
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                ],
            );
            let state_owner = cx.entity().downgrade();
            let state_switch = segmented_track(
                &theme,
                vec![
                    segmented_item(
                        &theme,
                        self.is_dark,
                        loc::t("WidgetDetailState"),
                        self.state_focus.clone(),
                        self.interaction as usize,
                        PreviewStateKind::ALL
                            .into_iter()
                            .enumerate()
                            .map(|(idx, st)| (format!("state-{idx}"), st.label())),
                        move |idx, _, cx| {
                            let _ = state_owner.update(cx, |this, cx| {
                                this.set_interaction(
                                    PreviewStateKind::ALL[idx.min(PreviewStateKind::ALL.len() - 1)],
                                    cx,
                                );
                            });
                        },
                    )
                    .into_any_element(),
                ],
            );
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.0))
                .child(chrome_switch)
                .child(state_switch)
        });

        let body = match self.tab {
            PreviewTab::Widgets => self.render_widgets_tab(&theme, cx),
            PreviewTab::Flyouts => self.render_flyouts_tab(&theme, cx),
            PreviewTab::DynamicIsland => self.render_island_tab(&theme, cx),
            PreviewTab::Settings => self.render_settings_tab(&theme, cx),
            PreviewTab::ContextMenus => self.render_menus_tab(&theme, cx),
        };

        div()
            .size_full()
            .bg(rgba(theme.canvas_bg))
            .flex()
            .child(
                div()
                    .w(px(SIDEBAR_W))
                    .flex_shrink_0()
                    .h_full()
                    .bg(rgba(theme.sidebar_bg))
                    .border_r_1()
                    .border_color(rgba(theme.border))
                    .p(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(6.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgba(theme.text_primary))
                                    .child("Preview Studio"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(rgba(theme.text_secondary))
                                    .child(loc::t("WidgetPreviewSampleData")),
                            ),
                    )
                    .children(nav_items)
                    .when(!self.status.is_empty(), |side| {
                        side.child(
                            div()
                                .mt_auto()
                                .p(px(8.0))
                                .rounded(px(8.0))
                                .bg(rgba(theme.surface))
                                .border_1()
                                .border_color(rgba(theme.border))
                                .text_size(px(11.0))
                                .text_color(rgba(theme.text_secondary))
                                .child(self.status.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px(px(18.0))
                            .py(px(12.0))
                            .border_b_1()
                            .border_color(rgba(theme.border))
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(theme_switch)
                                            .child(scale_switch)
                                            .children(locale_buttons),
                                    )
                                    .child(filter_box),
                            )
                            .when_some(widget_controls, gpui::ParentElement::child),
                    )
                    .child(
                        div()
                            .id("preview-studio-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .p(px(18.0))
                            .child(body),
                    ),
            )
    }
}

fn surface_image_element(
    cached: &CachedSurface,
    max_w: f32,
    max_h: f32,
    theme: &UiTheme,
) -> AnyElement {
    match &cached.image {
        Some(image) => {
            let fit = (max_w / cached.width.max(1.0))
                .min(max_h / cached.height.max(1.0))
                .min(1.0);
            let w = (cached.width * fit).max(1.0);
            let h = (cached.height * fit).max(1.0);
            let img = image.clone();
            gpui::canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    let rect = Bounds::centered_at(bounds.center(), size(px(w), px(h)));
                    let _ = window.paint_image(
                        rect,
                        rect,
                        gpui::Corners::default(),
                        img.clone(),
                        0,
                        false,
                    );
                },
            )
            .w(px(w))
            .h(px(h))
            .into_any_element()
        }
        None => div()
            .text_size(px(12.0))
            .text_color(rgba(theme.text_secondary))
            .child(loc::t("PreviewUnavailable"))
            .into_any_element(),
    }
}

fn active_monitor_anchor() -> (i32, i32) {
    let monitors = opentaskbar_platform::monitors::enumerate_display_monitors();
    let Some(monitor) = monitors
        .iter()
        .find(|m| m.is_primary)
        .or_else(|| monitors.first())
    else {
        return (640, 680);
    };
    let cx = (monitor.left + monitor.right) / 2;
    let cy = monitor.bottom - 120;
    (cx, cy)
}

/// Launches the standalone GPUI Preview Studio window.
pub fn run_preview_studio(initial: DockSettings, options: PreviewStudioOptions) {
    let _teardown_guard = SettingsTeardownGuard;
    opentaskbar_core::log::info("PreviewStudio: startup requested");
    let platform = match gpui_platform_windows::WindowsPlatform::new(false) {
        Ok(platform) => platform,
        Err(error) => {
            opentaskbar_core::log::error(format!(
                "PreviewStudio: failed to initialize Windows platform: {error:#}"
            ));
            return;
        }
    };
    gpui::Application::with_platform(std::rc::Rc::new(platform))
        .with_assets(fonts::EmbeddedAssets)
        .run(move |cx: &mut App| {
            let _ = fonts::load_bundled_fonts(cx);
            plainui::components::text_input::bind_keys(cx);
            let display_bounds: Vec<Bounds<gpui::Pixels>> =
                cx.displays().into_iter().map(|d| d.bounds()).collect();
            let primary_bounds = cx.primary_display().map(|d| d.bounds());
            let work = crate::window_chrome::active_work_area(&display_bounds, primary_bounds);
            let desired = match work {
                Some(work) => size(
                    work.size.width.min(px(STUDIO_DEFAULT_W)),
                    work.size.height.min(px(STUDIO_DEFAULT_H)),
                ),
                None => size(px(STUDIO_DEFAULT_W), px(STUDIO_DEFAULT_H)),
            };
            let bounds = match work {
                Some(work) => Bounds::centered_at(work.center(), desired),
                None => Bounds::centered(None, desired, cx),
            };
            let window_options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(STUDIO_MIN_W), px(STUDIO_MIN_H))),
                window_background: WindowBackgroundAppearance::Opaque,
                is_resizable: true,
                titlebar: Some(TitlebarOptions {
                    title: Some("OpenTaskbar Preview Studio".into()),
                    appears_transparent: false,
                    traffic_light_position: None,
                }),
                ..Default::default()
            };
            let opened = cx.open_window(window_options, move |_window, cx| {
                cx.new(|cx| PreviewStudioView::new(initial.clone(), options.clone(), cx))
            });
            cx.spawn(async move |cx| {
                let result = opened.await;
                cx.update(|cx| match result {
                    Ok(_) => {
                        opentaskbar_core::log::info("PreviewStudio: window created");
                        cx.activate(true);
                    }
                    Err(error) => {
                        opentaskbar_core::log::error(format!(
                            "PreviewStudio: window creation failed: {error}"
                        ));
                        cx.quit();
                    }
                });
            })
            .detach();
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_preview_tab_accepts_known_names_and_defaults_to_widgets() {
        assert_eq!(PreviewTab::from_cli(None), PreviewTab::Widgets);
        assert_eq!(PreviewTab::from_cli(Some("widgets")), PreviewTab::Widgets);
        assert_eq!(PreviewTab::from_cli(Some("flyouts")), PreviewTab::Flyouts);
        assert_eq!(
            PreviewTab::from_cli(Some("dynamic-island")),
            PreviewTab::DynamicIsland
        );
        assert_eq!(
            PreviewTab::from_cli(Some("island")),
            PreviewTab::DynamicIsland
        );
        assert_eq!(PreviewTab::from_cli(Some("settings")), PreviewTab::Settings);
        assert_eq!(
            PreviewTab::from_cli(Some("context-menus")),
            PreviewTab::ContextMenus
        );
        assert_eq!(PreviewTab::from_cli(Some("unknown")), PreviewTab::Widgets);
    }

    #[test]
    fn unpremultiply_bgra_restores_straight_alpha_channels() {
        // 50% alpha white premultiplied -> B=128, G=128, R=128, A=128
        let img = unpremultiply_bgra(1, 1, vec![128, 128, 128, 128]).expect("valid buffer");
        assert_eq!(img.get_pixel(0, 0).0, [255, 255, 255, 128]);
        assert!(unpremultiply_bgra(2, 2, vec![0; 4]).is_none());
    }

    #[test]
    fn flyout_catalog_builds_non_empty_specs_for_both_themes() {
        let settings = DockSettings::default();
        for is_dark in [true, false] {
            let items = deterministic_flyout_catalog(&settings, is_dark);
            assert!(items.len() >= 12);
            for item in items {
                assert!(
                    !item.spec.blocks.is_empty(),
                    "flyout {} had no blocks (dark={is_dark})",
                    item.id
                );
            }
        }
    }

    #[test]
    fn context_menu_catalog_covers_all_surfaces_with_entries() {
        let menus = context_menu_catalog();
        assert_eq!(menus.len(), 6);
        for menu in menus {
            assert!(
                !menu.entries.is_empty(),
                "context menu {} had no entries",
                menu.id
            );
        }
    }

    #[test]
    fn cache_key_distinguishes_theme_scale_locale_chrome_and_state() {
        let base = RenderCacheKey {
            surface: PreviewTab::Widgets,
            id: "clock".to_owned(),
            variant: "Original".to_owned(),
            is_dark: true,
            scale_bits: 1.0_f32.to_bits(),
            locale: "en-US".to_owned(),
            chrome: 0,
            interaction: 0,
        };
        let mut light = base.clone();
        light.is_dark = false;
        let mut scaled = base.clone();
        scaled.scale_bits = 2.0_f32.to_bits();
        let mut localized = base.clone();
        localized.locale = "tr-TR".to_owned();
        let mut chrome = base.clone();
        chrome.chrome = 1;
        let mut hovered = base.clone();
        hovered.interaction = 1;
        assert_ne!(base, light);
        assert_ne!(base, scaled);
        assert_ne!(base, localized);
        assert_ne!(base, chrome);
        assert_ne!(base, hovered);
    }

    #[test]
    fn filter_matches_case_insensitively_on_label_and_id() {
        assert!(matches_filter("", &["clock", "Original"]));
        assert!(matches_filter("CLK", &["clk_widget", "Original"]));
        assert!(matches_filter("orig", &["clock", "Original"]));
        assert!(!matches_filter("weather", &["clock", "Original"]));
    }
}
