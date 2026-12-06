//! Developer widget polling and presentation shared by all dock monitors.
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

use super::{
    DockSettings, FlyoutBlock, FlyoutSpec, Rgb, WidgetChipSpec, WidgetIcon, design, format, loc,
    telemetry::{
        self, DeveloperData as Data, DeveloperError as Error, DeveloperWidget as Widget,
        HEATMAP_DOCK_DAYS,
    },
    widget_name,
};

const POLL_INTERVAL: Duration = Duration::from_mins(5);
const MAX_CACHE_AGE: Duration = Duration::from_mins(30);
const GROUPS: [Widget; 5] = [
    Widget::Resend,
    Widget::Linear,
    Widget::Supabase,
    Widget::GitHubNotifications,
    Widget::LeetCode,
];

const STAR_GOLD: Rgb = (251, 191, 36);
const PR_GREEN: Rgb = (0x3f, 0xb9, 0x50);
const ISSUE_BLUE: Rgb = (0x58, 0xa6, 0xff);
const LEETCODE_AMBER: Rgb = (0xff, 0xb8, 0x30);

/// Selected time window in the GitHub Stars flyout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum StarPeriod {
    Day,
    Week,
    #[default]
    Month,
    Year,
}

impl StarPeriod {
    fn from_button_id(id: u32) -> Option<Self> {
        match id {
            1 => Some(Self::Day),
            2 => Some(Self::Week),
            3 => Some(Self::Month),
            4 => Some(Self::Year),
            _ => None,
        }
    }

    fn label_key(self) -> &'static str {
        match self {
            Self::Day => "DeveloperDay",
            Self::Week => "DeveloperWeekShort",
            Self::Month => "DeveloperMonthShort",
            Self::Year => "DeveloperYearShort",
        }
    }
}

/// Interactive state held by an open developer flyout session.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DeveloperFlyoutState {
    pub star_period: StarPeriod,
}

/// Result of clicking a row or period button in a developer widget flyout.
pub(crate) enum DeveloperClickOutcome {
    None,
    Refresh,
    OpenUrl(String),
}

#[derive(Default)]
struct Feed {
    widgets: Vec<Widget>,
    account: String,
    credential_stamp: Option<SystemTime>,
    generation: u64,
    busy: bool,
    next_poll: Option<Instant>,
    cooldown: Option<Instant>,
    cached: HashMap<Widget, Reading>,
}

#[derive(Default)]
struct Reading {
    data: Option<(Instant, Arc<Data>)>,
    error: Option<Error>,
}

static FEEDS: LazyLock<Mutex<HashMap<Widget, Feed>>> = LazyLock::new(Mutex::default);

fn account(widget: Widget, settings: &DockSettings) -> &str {
    match widget {
        Widget::Supabase => settings.supabase_project_ref.trim(),
        Widget::LeetCode => settings.leetcode_username.trim(),
        _ => "",
    }
}

/// Called from the dock tick and after a settings reload. Only a reload or an account
/// change probes the credential file, so idle ticks need no disk access.
pub(crate) fn poll(settings: &DockSettings, reloaded: bool) {
    let Ok(mut feeds) = FEEDS.lock() else { return };
    let now = Instant::now();
    for group in GROUPS {
        let enabled = Widget::ALL
            .into_iter()
            .filter(|widget| widget.group() == group && settings.is_widget_enabled(widget.id()));
        let identity = account(group, settings);
        if enabled.clone().next().is_none() && !feeds.contains_key(&group) {
            continue;
        }
        let feed = feeds.entry(group).or_default();
        let membership_changed = !enabled.clone().eq(feed.widgets.iter().copied());
        let identity_changed = feed.account != identity;
        let credential_stamp = if reloaded || membership_changed || identity_changed {
            group
                .secret_key()
                .and_then(telemetry::secret_file_path)
                .and_then(|path| std::fs::metadata(path).ok())
                .and_then(|metadata| metadata.modified().ok())
        } else {
            feed.credential_stamp
        };
        let credentials_changed = credential_stamp != feed.credential_stamp;
        if membership_changed || identity_changed || credentials_changed {
            feed.widgets = enabled.collect();
            identity.clone_into(&mut feed.account);
            feed.credential_stamp = credential_stamp;
            feed.generation = feed.generation.wrapping_add(1);
            feed.next_poll = None;
            if identity_changed || credentials_changed {
                feed.cached.clear();
            } else {
                feed.cached
                    .retain(|widget, _| feed.widgets.contains(widget));
            }
        }
        if feed.widgets.is_empty()
            || feed.busy
            || feed.next_poll.is_some_and(|next| now < next)
            || feed.cooldown.is_some_and(|next| now < next)
        {
            continue;
        }
        if !group.valid_account(identity)
            || (group.secret_key().is_some() && credential_stamp.is_none())
        {
            for &widget in &feed.widgets {
                feed.cached.entry(widget).or_default().error = Some(Error::Unconfigured);
            }
            feed.next_poll = Some(now + POLL_INTERVAL);
            continue;
        }
        feed.busy = true;
        let generation = feed.generation;
        let widgets = feed.widgets.clone();
        let account = feed.account.clone();
        if std::thread::Builder::new()
            .name("developer-widgets".to_owned())
            .spawn(move || refresh(group, generation, &widgets, &account))
            .is_err()
        {
            feed.busy = false;
            feed.next_poll = Some(now + POLL_INTERVAL);
            for &widget in &feed.widgets {
                feed.cached.entry(widget).or_default().error = Some(Error::Unavailable);
            }
        }
    }
}

fn refresh(group: Widget, generation: u64, widgets: &[Widget], account: &str) {
    let active = || {
        FEEDS.lock().is_ok_and(|feeds| {
            feeds
                .get(&group)
                .is_some_and(|feed| feed.generation == generation)
        })
    };
    let results = telemetry::fetch_developer_group(widgets, account, &active);
    let Ok(mut feeds) = FEEDS.lock() else { return };
    let Some(feed) = feeds.get_mut(&group) else {
        return;
    };
    let now = Instant::now();
    feed.busy = false;
    for (_, result) in &results {
        if let Err(Error::RateLimited(delay)) = result {
            feed.cooldown = feed.cooldown.max(Some(now + *delay));
        }
    }
    if feed.generation != generation {
        return;
    }
    feed.next_poll = Some(now + POLL_INTERVAL);
    for (widget, result) in results {
        let reading = feed.cached.entry(widget).or_default();
        match result {
            Ok(data) => {
                reading.data = Some((now, Arc::new(data)));
                reading.error = None;
            }
            Err(error) => {
                if matches!(
                    error,
                    Error::Unconfigured | Error::Unauthorized | Error::Forbidden | Error::NotFound
                ) {
                    reading.data = None;
                }
                reading.error = Some(error);
            }
        }
    }
}

pub(crate) fn sample_value(id: &str) -> String {
    match Widget::from_id(id) {
        Some(Widget::Resend) => format::compact_count(124),
        Some(Widget::Linear) => format::compact_count(12),
        Some(Widget::Supabase) => format::compact_count(41_800),
        Some(Widget::GitHubNotifications) => "4 / 7".to_owned(),
        Some(Widget::GitHubOverview) => format!("{} +14", format::compact_count(1_240)),
        Some(Widget::GitHubActivity | Widget::LeetCode) => {
            let count = if id == Widget::GitHubActivity.id() {
                6
            } else {
                412
            };
            format!("{count} · {}", loc::t_fmt("DeveloperDays", &["14"]))
        }
        None => String::new(),
    }
}

/// Deterministic sample star count for Settings widget card preview.
pub(crate) fn sample_stars_value() -> String {
    format::compact_count(1_240)
}

/// Deterministic sample 3x10 heatmap cells for Settings widget card previews.
pub(crate) fn sample_heatmap_cells(id: &str) -> [u8; HEATMAP_DOCK_DAYS] {
    if id == Widget::LeetCode.id() {
        [
            0, 1, 2, 1, 0, 3, 2, 1, 0, 2, 4, 3, 1, 2, 0, 1, 3, 2, 0, 1, 2, 4, 3, 1, 2, 3, 4, 2, 3,
            4,
        ]
    } else {
        [
            1, 0, 2, 3, 1, 2, 0, 1, 4, 2, 1, 3, 2, 4, 1, 0, 2, 3, 1, 2, 3, 4, 2, 1, 3, 2, 4, 3, 2,
            4,
        ]
    }
}

fn snapshot(widget: Widget, settings: &DockSettings) -> (Option<Arc<Data>>, Option<Error>) {
    if !settings.is_widget_enabled(widget.id()) || !widget.valid_account(account(widget, settings))
    {
        return (None, Some(Error::Unconfigured));
    }
    let Ok(feeds) = FEEDS.lock() else {
        return (None, Some(Error::Unavailable));
    };
    let Some(feed) = feeds.get(&widget.group()) else {
        return (None, None);
    };
    let reading = feed
        .cached
        .get(&widget)
        .filter(|_| feed.account == account(widget, settings));
    let data = reading
        .and_then(|r| r.data.as_ref())
        .filter(|(at, _)| at.elapsed() < MAX_CACHE_AGE)
        .map(|(_, data)| Arc::clone(data));
    let error = reading.and_then(|r| r.error).or_else(|| {
        feed.cooldown
            .filter(|until| *until > Instant::now())
            .map(|until| Error::RateLimited(until.saturating_duration_since(Instant::now())))
    });
    (data, error)
}

fn status(error: Option<Error>, cached: bool) -> String {
    let label = loc::t(match error {
        None => "AiUsageStatusLoading",
        Some(Error::Unconfigured) => "DeveloperConfigure",
        Some(Error::Unauthorized | Error::Forbidden) => "DeveloperAccessDenied",
        Some(Error::NotFound) => "DeveloperAccountNotFound",
        Some(Error::RateLimited(_)) => "DeveloperRateLimited",
        Some(Error::InvalidResponse | Error::Unavailable) => "SystemDataUnavailable",
    });
    if cached && error.is_some() {
        format!("{} · {label}", loc::t("DeveloperCached"))
    } else {
        label
    }
}

fn project_status(provider_status: &str) -> String {
    if provider_status == "ACTIVE_HEALTHY" {
        loc::t("DeveloperHealthy")
    } else {
        provider_status.to_owned()
    }
}

fn format_delta(growth: u64) -> String {
    format!("+{}", format::compact_count(growth))
}

fn format_rank(ranking: Option<u64>) -> String {
    ranking.map_or_else(|| "—".to_owned(), |r| format!("#{r}"))
}

fn short_date(iso: &str) -> Option<String> {
    let date = iso.split('T').next()?.trim();
    if date.len() >= 10 {
        Some(date[5..10].to_owned())
    } else {
        None
    }
}

fn normalize_sparkline(series: &[u64]) -> Vec<f32> {
    if series.is_empty() {
        return Vec::new();
    }
    let peak = series.iter().copied().max().unwrap_or(0);
    if peak == 0 {
        return vec![0.14; series.len().clamp(2, 12)];
    }
    series
        .iter()
        .map(|&v| (v as f32 / peak as f32).clamp(0.08, 1.0))
        .collect()
}

fn is_safe_github_url(url: &str) -> bool {
    url.starts_with("https://github.com/")
}

fn summary(data: &Data) -> String {
    let count = format::compact_count;
    let with_streak = |n, streak: u64| {
        format!(
            "{} · {}",
            count(n),
            loc::t_fmt("DeveloperDays", &[&streak.to_string()])
        )
    };
    match data {
        Data::Resend { sent, .. } => count(*sent),
        Data::Linear { assigned, .. } => count(*assigned),
        Data::Supabase {
            requests, status, ..
        } => requests.map_or_else(|| project_status(status), count),
        Data::GitHubNotifications {
            open_prs,
            open_issues,
            ..
        } => format!("{} / {}", count(*open_prs), count(*open_issues)),
        Data::GitHubActivity { today, streak, .. } => with_streak(*today, *streak),
        Data::GitHubOverview {
            stars,
            month_growth,
            ..
        } => {
            if *month_growth > 0 {
                format!("{} {}", count(*stars), format_delta(*month_growth))
            } else {
                count(*stars)
            }
        }
        Data::LeetCode { solved, streak, .. } => with_streak(*solved, *streak),
    }
}

fn subtitle(data: &Data) -> Option<String> {
    match data {
        Data::Linear { name, .. } | Data::Supabase { name, .. } => Some(name.clone()),
        Data::GitHubNotifications { login, .. }
        | Data::GitHubActivity { login, .. }
        | Data::GitHubOverview { login, .. } => Some(format!("@{login}")),
        Data::LeetCode { username, .. } => Some(format!("@{username}")),
        Data::Resend { .. } => None,
    }
}

fn metrics(data: &Data) -> Vec<(String, String)> {
    let metric = |key, value: u64| (loc::t(key), value.to_string());
    match data {
        Data::Resend {
            sent, delivered, ..
        } => {
            let rate = if *sent == 0 {
                "—".to_owned()
            } else {
                format::format_percent(
                    (delivered.saturating_mul(100) + sent / 2)
                        .checked_div(*sent)
                        .unwrap_or(0) as u32,
                )
            };
            vec![
                metric("DeveloperSentWeek", *sent),
                metric("DeveloperDelivered", *delivered),
                (loc::t("DeveloperDeliveryRate"), rate),
            ]
        }
        Data::Linear {
            assigned, started, ..
        } => vec![
            metric("DeveloperAssigned", *assigned),
            metric("DeveloperInProgress", *started),
        ],
        Data::Supabase {
            project_ref,
            status,
            requests,
            ..
        } => vec![
            (loc::t("DeveloperProjectRef"), project_ref.clone()),
            (loc::t("WidgetDetailStatus"), project_status(status)),
            (
                loc::t("DeveloperRequestsDay"),
                requests.map_or_else(|| "—".to_owned(), |n| n.to_string()),
            ),
        ],
        Data::GitHubNotifications {
            open_prs,
            open_issues,
            ..
        } => vec![
            metric("DeveloperOpenPulls", *open_prs),
            metric("DeveloperOpenIssues", *open_issues),
        ],
        Data::GitHubActivity {
            today,
            week,
            month,
            year,
            streak,
            ..
        } => vec![
            metric("Today", *today),
            metric("DeveloperWeek", *week),
            metric("DeveloperMonth", *month),
            metric("DeveloperYear", *year),
            (
                loc::t("DeveloperStreak"),
                loc::t_fmt("DeveloperDays", &[&streak.to_string()]),
            ),
        ],
        Data::GitHubOverview {
            stars,
            day_growth,
            week_growth,
            month_growth,
            year_growth,
            ..
        } => vec![
            metric("DeveloperTotalStars", *stars),
            (loc::t("DeveloperDay"), format_delta(*day_growth)),
            (loc::t("DeveloperWeek"), format_delta(*week_growth)),
            (loc::t("DeveloperMonth"), format_delta(*month_growth)),
            (loc::t("DeveloperYear"), format_delta(*year_growth)),
        ],
        Data::LeetCode {
            solved,
            easy,
            medium,
            hard,
            streak,
            ranking,
            ..
        } => vec![
            metric("DeveloperSolved", *solved),
            (
                loc::t("DeveloperStreak"),
                loc::t_fmt("DeveloperDays", &[&streak.to_string()]),
            ),
            (loc::t("DeveloperRank"), format_rank(*ranking)),
            metric("DeveloperEasy", *easy),
            metric("DeveloperMedium", *medium),
            metric("DeveloperHard", *hard),
        ],
    }
}

fn recent_rows(data: &Data) -> Vec<(String, String)> {
    match data {
        Data::Resend { statuses, .. } => statuses
            .iter()
            .take(7)
            .map(|(status, count)| (status.clone(), count.to_string()))
            .collect(),
        Data::Linear { issues, .. } => issues
            .iter()
            .map(|issue| {
                (
                    format!("{} · {}", issue.identifier, issue.title),
                    issue.state.name.clone(),
                )
            })
            .collect(),
        _ => Vec::new(),
    }
}

pub(super) fn chip(widget: Widget, settings: &DockSettings, is_dark: bool) -> WidgetChipSpec {
    let (data, error) = snapshot(widget, settings);
    let placeholder = || {
        if error.is_none() {
            "…".to_owned()
        } else {
            "—".to_owned()
        }
    };
    match widget {
        Widget::GitHubNotifications => {
            if let Some(Data::GitHubNotifications {
                open_prs,
                open_issues,
                ..
            }) = data.as_deref()
            {
                WidgetChipSpec::GitHubPrIssues {
                    prs: format::compact_count(*open_prs),
                    issues: format::compact_count(*open_issues),
                    available: true,
                }
            } else {
                WidgetChipSpec::GitHubPrIssues {
                    prs: placeholder(),
                    issues: placeholder(),
                    available: false,
                }
            }
        }
        Widget::GitHubOverview => {
            if let Some(Data::GitHubOverview {
                stars,
                month_growth,
                month_series,
                ..
            }) = data.as_deref()
            {
                WidgetChipSpec::GitHubStars {
                    stars: format::compact_count(*stars),
                    delta: Some(format_delta(*month_growth)),
                    sparkline: normalize_sparkline(month_series),
                    available: true,
                }
            } else {
                WidgetChipSpec::GitHubStars {
                    stars: placeholder(),
                    delta: None,
                    sparkline: Vec::new(),
                    available: false,
                }
            }
        }
        Widget::GitHubActivity => {
            let (cells, summary_lines) = if let Some(d @ Data::GitHubActivity { dock_cells, .. }) =
                data.as_deref()
            {
                (*dock_cells, metrics(d))
            } else {
                (
                    [0u8; HEATMAP_DOCK_DAYS],
                    vec![(loc::t("WidgetDetailStatus"), status(error, false))],
                )
            };
            WidgetChipSpec::Heatmap {
                palette: design::HeatmapPalette::GitHubGreen,
                cells,
                summary_lines,
            }
        }
        Widget::LeetCode => {
            let (cells, summary_lines) =
                if let Some(d @ Data::LeetCode { dock_cells, .. }) = data.as_deref() {
                    (*dock_cells, metrics(d))
                } else {
                    (
                        [0u8; HEATMAP_DOCK_DAYS],
                        vec![(loc::t("WidgetDetailStatus"), status(error, false))],
                    )
                };
            WidgetChipSpec::Heatmap {
                palette: design::HeatmapPalette::LeetCodeAmber,
                cells,
                summary_lines,
            }
        }
        Widget::Resend | Widget::Linear | Widget::Supabase => {
            let palette = design::active_palette(is_dark);
            let label = if let Some(Data::Linear { started, .. }) = data.as_deref()
                && opentaskbar_core::settings::resolve_widget_density(settings, widget.id())
                    != opentaskbar_core::settings::WidgetDensityMode::Compact
            {
                format!(
                    "{} · {}",
                    loc::t("DeveloperInProgress"),
                    format::compact_count(*started)
                )
            } else {
                widget_name(widget.id())
            };
            let value = data.as_deref().map_or_else(placeholder, summary);
            let icon = design::brand_paths::brand_path_data(widget.id())
                .map_or(WidgetIcon::Glyph(0xe943), |path| {
                    WidgetIcon::PathData(path.to_owned())
                });
            WidgetChipSpec::Custom {
                label,
                value,
                ratio: None,
                icon,
                color: palette.text_primary,
                details: Vec::new(),
            }
        }
    }
}

pub(super) fn tooltip(widget: Widget, settings: &DockSettings) -> String {
    let (data, error) = snapshot(widget, settings);
    let mut lines = vec![widget_name(widget.id())];
    if let Some(data) = data.as_deref() {
        lines.extend(
            metrics(data)
                .into_iter()
                .map(|(label, value)| format!("{label} · {value}")),
        );
    }
    if data.is_none() || error.is_some() {
        lines.push(status(error, data.is_some()));
    }
    lines.join("\n")
}

pub(crate) fn flyout(widget: Widget, settings: &DockSettings) -> FlyoutSpec {
    flyout_with_state(widget, settings, DeveloperFlyoutState::default())
}

pub(crate) fn flyout_with_state(
    widget: Widget,
    settings: &DockSettings,
    state: DeveloperFlyoutState,
) -> FlyoutSpec {
    let (data, error) = snapshot(widget, settings);
    let mut blocks = Vec::new();
    if let Some(data) = data.as_deref() {
        build_flyout_blocks(data, state, &mut blocks);
    }
    if data.is_none() || error.is_some() {
        blocks.push(FlyoutBlock::Note(status(error, data.is_some())));
    }
    FlyoutSpec {
        atmosphere: None,
        title: widget_name(widget.id()),
        subtitle: data.as_deref().and_then(subtitle),
        width_dips: 360.0,
        blocks,
    }
}

fn build_flyout_blocks(
    data: &Data,
    state: DeveloperFlyoutState,
    blocks: &mut Vec<FlyoutBlock>,
) {
    match data {
        Data::GitHubNotifications {
            open_prs,
            open_issues,
            prs,
            issues,
            ..
        } => {
            blocks.push(FlyoutBlock::IconMetricTiles(vec![
                (
                    0xE8AB,
                    PR_GREEN,
                    loc::t("DeveloperOpenPulls"),
                    open_prs.to_string(),
                ),
                (
                    0xE946,
                    ISSUE_BLUE,
                    loc::t("DeveloperOpenIssues"),
                    open_issues.to_string(),
                ),
            ]));
            blocks.push(FlyoutBlock::StatusHeader {
                title: loc::t("DeveloperOpenPulls"),
                status_label: open_prs.to_string(),
                status_color: PR_GREEN,
                action_id: None,
                action_label: None,
            });
            if prs.is_empty() {
                blocks.push(FlyoutBlock::Note(loc::t("DeveloperNoOpenPrs")));
            } else {
                for (i, item) in prs.iter().enumerate() {
                    blocks.push(FlyoutBlock::GlyphActionRow {
                        id: 100 + i as u32,
                        glyph: 0xE8AB,
                        glyph_color: PR_GREEN,
                        title: item.title.clone(),
                        subtitle: Some(format!("{} #{}", item.repo, item.number)),
                        badge: short_date(&item.updated_at),
                    });
                }
            }
            blocks.push(FlyoutBlock::Separator);
            blocks.push(FlyoutBlock::StatusHeader {
                title: loc::t("DeveloperOpenIssues"),
                status_label: open_issues.to_string(),
                status_color: ISSUE_BLUE,
                action_id: None,
                action_label: None,
            });
            if issues.is_empty() {
                blocks.push(FlyoutBlock::Note(loc::t("DeveloperNoOpenIssues")));
            } else {
                for (i, item) in issues.iter().enumerate() {
                    blocks.push(FlyoutBlock::GlyphActionRow {
                        id: 200 + i as u32,
                        glyph: 0xE946,
                        glyph_color: ISSUE_BLUE,
                        title: item.title.clone(),
                        subtitle: Some(format!("{} #{}", item.repo, item.number)),
                        badge: short_date(&item.updated_at),
                    });
                }
            }
        }
        Data::GitHubOverview {
            stars,
            day_growth,
            week_growth,
            month_growth,
            year_growth,
            day_series,
            week_series,
            month_series,
            year_series,
            top_repos,
            ..
        } => {
            let (selected_growth, raw_series) = match state.star_period {
                StarPeriod::Day => (*day_growth, day_series.as_slice()),
                StarPeriod::Week => (*week_growth, week_series.as_slice()),
                StarPeriod::Month => (*month_growth, month_series.as_slice()),
                StarPeriod::Year => (*year_growth, year_series.as_slice()),
            };
            blocks.push(FlyoutBlock::HeroHeader {
                glyph: 0xE735,
                glyph_color: STAR_GOLD,
                title: stars.to_string(),
                subtitle: Some(loc::t("DeveloperTotalStars")),
                right_value: Some(format_delta(selected_growth)),
            });
            blocks.push(FlyoutBlock::ButtonBar(vec![
                (1, loc::t("DeveloperDay"), state.star_period == StarPeriod::Day),
                (
                    2,
                    loc::t("DeveloperWeekShort"),
                    state.star_period == StarPeriod::Week,
                ),
                (
                    3,
                    loc::t("DeveloperMonthShort"),
                    state.star_period == StarPeriod::Month,
                ),
                (
                    4,
                    loc::t("DeveloperYearShort"),
                    state.star_period == StarPeriod::Year,
                ),
            ]));
            let period_label = loc::t(state.star_period.label_key());
            let chart_points: Vec<f32> = raw_series.iter().map(|&v| v as f32).collect();
            blocks.push(FlyoutBlock::Chart {
                label: loc::t_fmt("DeveloperStarGrowthPeriod", &[&period_label]),
                series: vec![(loc::t("DeveloperStars"), chart_points)],
                accent: STAR_GOLD,
            });
            blocks.push(FlyoutBlock::IconMetricTiles(vec![
                (
                    0xEC92,
                    STAR_GOLD,
                    loc::t("DeveloperDay"),
                    format_delta(*day_growth),
                ),
                (
                    0xE8BF,
                    (0x38, 0xbd, 0xf8),
                    loc::t("DeveloperWeek"),
                    format_delta(*week_growth),
                ),
                (
                    0xE787,
                    PR_GREEN,
                    loc::t("DeveloperMonth"),
                    format_delta(*month_growth),
                ),
                (
                    0xE9D2,
                    (0xa7, 0x8b, 0xfa),
                    loc::t("DeveloperYear"),
                    format_delta(*year_growth),
                ),
            ]));
            if !top_repos.is_empty() {
                blocks.push(FlyoutBlock::Separator);
                blocks.push(FlyoutBlock::StatusHeader {
                    title: loc::t("DeveloperTopRepos"),
                    status_label: top_repos.len().to_string(),
                    status_color: STAR_GOLD,
                    action_id: None,
                    action_label: None,
                });
                for (i, repo) in top_repos.iter().enumerate() {
                    let sub = (repo.recent_growth > 0).then(|| {
                        loc::t_fmt(
                            "DeveloperStarsRecent",
                            &[&format_delta(repo.recent_growth)],
                        )
                    });
                    blocks.push(FlyoutBlock::GlyphActionRow {
                        id: 100 + i as u32,
                        glyph: 0xE735,
                        glyph_color: STAR_GOLD,
                        title: repo.name.clone(),
                        subtitle: sub,
                        badge: Some(format!("★ {}", format::compact_count(repo.stars))),
                    });
                }
            }
        }
        Data::GitHubActivity {
            today,
            week,
            month,
            year,
            streak,
            flyout_cells,
            ..
        } => {
            blocks.push(FlyoutBlock::IconMetricTiles(vec![
                (0xEC92, (0x39, 0xd3, 0x53), loc::t("Today"), today.to_string()),
                (
                    0xE8BF,
                    (0x26, 0xa6, 0x41),
                    loc::t("DeveloperWeek"),
                    week.to_string(),
                ),
                (
                    0xE787,
                    (0x38, 0xbd, 0xf8),
                    loc::t("DeveloperMonth"),
                    month.to_string(),
                ),
                (
                    0xE9D2,
                    (0xa7, 0x8b, 0xfa),
                    loc::t("DeveloperYear"),
                    year.to_string(),
                ),
                (
                    0xE945,
                    STAR_GOLD,
                    loc::t("DeveloperStreak"),
                    loc::t_fmt("DeveloperDays", &[&streak.to_string()]),
                ),
            ]));
            blocks.push(FlyoutBlock::HeatmapGrid {
                label: loc::t("DeveloperContributions"),
                palette: design::HeatmapPalette::GitHubGreen,
                rows: 7,
                cols: 16,
                cells: flyout_cells.clone(),
                less_label: loc::t("DeveloperHeatmapLess"),
                more_label: loc::t("DeveloperHeatmapMore"),
            });
        }
        Data::LeetCode {
            solved,
            easy,
            medium,
            hard,
            streak,
            active,
            ranking,
            flyout_cells,
            ..
        } => {
            blocks.push(FlyoutBlock::IconMetricTiles(vec![
                (
                    0xE930,
                    LEETCODE_AMBER,
                    loc::t("DeveloperSolved"),
                    solved.to_string(),
                ),
                (
                    0xE945,
                    (0xf5, 0x9e, 0x0b),
                    loc::t("DeveloperStreak"),
                    loc::t_fmt("DeveloperDays", &[&streak.to_string()]),
                ),
                (
                    0xE735,
                    STAR_GOLD,
                    loc::t("DeveloperRank"),
                    format_rank(*ranking),
                ),
                (
                    0xE787,
                    (0x38, 0xbd, 0xf8),
                    loc::t("DeveloperActiveDays"),
                    active.to_string(),
                ),
            ]));
            blocks.push(FlyoutBlock::IconMetricTiles(vec![
                (
                    0xE930,
                    (0x22, 0xc5, 0x5e),
                    loc::t("DeveloperEasy"),
                    easy.to_string(),
                ),
                (
                    0xE945,
                    (0xf5, 0x9e, 0x0b),
                    loc::t("DeveloperMedium"),
                    medium.to_string(),
                ),
                (
                    0xE7BA,
                    (0xef, 0x44, 0x44),
                    loc::t("DeveloperHard"),
                    hard.to_string(),
                ),
            ]));
            blocks.push(FlyoutBlock::HeatmapGrid {
                label: loc::t("DeveloperSubmissions"),
                palette: design::HeatmapPalette::LeetCodeAmber,
                rows: 7,
                cols: 16,
                cells: flyout_cells.clone(),
                less_label: loc::t("DeveloperHeatmapLess"),
                more_label: loc::t("DeveloperHeatmapMore"),
            });
        }
        Data::Resend { .. } | Data::Linear { .. } | Data::Supabase { .. } => {
            blocks.push(FlyoutBlock::MetricTiles(metrics(data)));
            let recent = recent_rows(data);
            if !recent.is_empty() {
                blocks.push(FlyoutBlock::Separator);
                blocks.extend(
                    recent
                        .into_iter()
                        .map(|(label, value)| FlyoutBlock::StatRow { label, value }),
                );
            }
        }
    }
}

pub(crate) fn handle_flyout_click(
    widget: Widget,
    settings: &DockSettings,
    state: &mut DeveloperFlyoutState,
    action_id: u32,
) -> DeveloperClickOutcome {
    let (data, _) = snapshot(widget, settings);
    let Some(data) = data.as_deref() else {
        return DeveloperClickOutcome::None;
    };
    match data {
        Data::GitHubNotifications { prs, issues, .. } => {
            let item = if (100..200).contains(&action_id) {
                prs.get((action_id - 100) as usize)
            } else if (200..300).contains(&action_id) {
                issues.get((action_id - 200) as usize)
            } else {
                None
            };
            if let Some(item) = item
                && is_safe_github_url(&item.url)
            {
                return DeveloperClickOutcome::OpenUrl(item.url.clone());
            }
            DeveloperClickOutcome::None
        }
        Data::GitHubOverview { top_repos, .. } => {
            if let Some(period) = StarPeriod::from_button_id(action_id) {
                state.star_period = period;
                return DeveloperClickOutcome::Refresh;
            }
            if (100..200).contains(&action_id)
                && let Some(repo) = top_repos.get((action_id - 100) as usize)
                && is_safe_github_url(&repo.url)
            {
                return DeveloperClickOutcome::OpenUrl(repo.url.clone());
            }
            DeveloperClickOutcome::None
        }
        _ => DeveloperClickOutcome::None,
    }
}

pub(super) fn island(widget: Widget, settings: &DockSettings) -> super::IslandDetailSpec {
    let (data, error) = snapshot(widget, settings);
    let mut rows: Vec<_> = data
        .as_deref()
        .map_or_else(Vec::new, |data| match data {
            Data::LeetCode {
                solved,
                easy,
                medium,
                hard,
                streak,
                ranking,
                ..
            } => vec![
                (loc::t("DeveloperSolved"), solved.to_string()),
                (
                    format!(
                        "{} / {} / {}",
                        loc::t("DeveloperEasy"),
                        loc::t("DeveloperMedium"),
                        loc::t("DeveloperHard")
                    ),
                    format!("{easy} / {medium} / {hard}"),
                ),
                (
                    loc::t("DeveloperStreak"),
                    loc::t_fmt("DeveloperDays", &[&streak.to_string()]),
                ),
                (loc::t("DeveloperRank"), format_rank(*ranking)),
            ],
            _ => metrics(data),
        })
        .into_iter()
        .take(4)
        .map(|(label, value)| super::WidgetRuntime::island_detail_row(label, value, None))
        .collect();
    if rows.is_empty() {
        rows.push(super::WidgetRuntime::island_detail_row(
            loc::t("WidgetDetailStatus"),
            status(error, false),
            None,
        ));
    }
    super::IslandDetailSpec {
        widget_id: widget.id().to_owned(),
        title: widget_name(widget.id()),
        headline: data.as_deref().map_or_else(|| "—".to_owned(), summary),
        subtitle: if error.is_some() || data.is_none() {
            status(error, data.is_some())
        } else {
            data.as_deref().and_then(subtitle).unwrap_or_default()
        },
        rows,
        actions: Vec::new(),
        has_full_flyout: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::telemetry::{GitHubItem, HEATMAP_FLYOUT_DAYS, StarredRepo};

    #[test]
    fn github_pr_issues_flyout_renders_clickable_rows() {
        let data = Data::GitHubNotifications {
            login: "octocat".to_owned(),
            open_prs: 2,
            open_issues: 1,
            prs: vec![GitHubItem {
                number: 365,
                title: "Redesign widgets".to_owned(),
                repo: "org/repo".to_owned(),
                url: "https://github.com/org/repo/pull/365".to_owned(),
                updated_at: "2026-12-06T12:00:00Z".to_owned(),
            }],
            issues: vec![GitHubItem {
                number: 42,
                title: "Track stars".to_owned(),
                repo: "org/repo".to_owned(),
                url: "https://github.com/org/repo/issues/42".to_owned(),
                updated_at: "2026-12-05T09:00:00Z".to_owned(),
            }],
        };
        let mut blocks = Vec::new();
        build_flyout_blocks(&data, DeveloperFlyoutState::default(), &mut blocks);
        assert!(blocks.iter().any(|b| matches!(b, FlyoutBlock::IconMetricTiles(t) if t.len() == 2)));
        assert!(blocks.iter().any(|b| matches!(b, FlyoutBlock::GlyphActionRow { id: 100, .. })));
        assert!(blocks.iter().any(|b| matches!(b, FlyoutBlock::GlyphActionRow { id: 200, .. })));
    }

    #[test]
    fn github_stars_flyout_includes_amber_chart_period_buttons_and_top_repos() {
        let data = Data::GitHubOverview {
            login: "octocat".to_owned(),
            stars: 1_240,
            day_growth: 2,
            week_growth: 8,
            month_growth: 14,
            year_growth: 210,
            day_series: vec![0, 1, 2],
            week_series: vec![1, 3, 8],
            month_series: vec![0, 4, 9, 14],
            year_series: vec![20, 80, 150, 210],
            top_repos: vec![StarredRepo {
                name: "octocat/opentaskbar".to_owned(),
                url: "https://github.com/octocat/opentaskbar".to_owned(),
                stars: 1_200,
                recent_growth: 14,
            }],
        };
        let mut blocks = Vec::new();
        build_flyout_blocks(&data, DeveloperFlyoutState { star_period: StarPeriod::Week }, &mut blocks);
        assert!(blocks.iter().any(|b| matches!(b, FlyoutBlock::HeroHeader { glyph: 0xE735, .. })));
        assert!(blocks.iter().any(|b| matches!(b, FlyoutBlock::ButtonBar(btns) if btns.len() == 4 && btns[1].2)));
        assert!(blocks.iter().any(|b| matches!(b, FlyoutBlock::Chart { accent, .. } if *accent == STAR_GOLD)));
        assert!(blocks.iter().any(|b| matches!(b, FlyoutBlock::GlyphActionRow { id: 100, .. })));
    }

    #[test]
    fn github_activity_and_leetcode_flyouts_render_icon_tiles_and_heatmaps() {
        let gh = Data::GitHubActivity {
            login: "octocat".to_owned(),
            today: 4,
            week: 22,
            month: 85,
            year: 912,
            streak: 14,
            dock_cells: [1; HEATMAP_DOCK_DAYS],
            flyout_cells: vec![2; HEATMAP_FLYOUT_DAYS],
        };
        let mut gh_blocks = Vec::new();
        build_flyout_blocks(&gh, DeveloperFlyoutState::default(), &mut gh_blocks);
        assert!(gh_blocks.iter().any(|b| matches!(b, FlyoutBlock::IconMetricTiles(t) if t.len() == 5)));
        assert!(gh_blocks.iter().any(|b| matches!(
            b,
            FlyoutBlock::HeatmapGrid {
                palette: design::HeatmapPalette::GitHubGreen,
                rows: 7,
                cols: 16,
                ..
            }
        )));

        let lc = Data::LeetCode {
            username: "coder".to_owned(),
            solved: 412,
            easy: 150,
            medium: 210,
            hard: 52,
            streak: 19,
            active: 140,
            ranking: Some(14_280),
            dock_cells: [2; HEATMAP_DOCK_DAYS],
            flyout_cells: vec![3; HEATMAP_FLYOUT_DAYS],
        };
        let mut lc_blocks = Vec::new();
        build_flyout_blocks(&lc, DeveloperFlyoutState::default(), &mut lc_blocks);
        assert!(lc_blocks.iter().any(|b| matches!(b, FlyoutBlock::IconMetricTiles(t) if t.len() == 4)));
        assert!(lc_blocks.iter().any(|b| matches!(b, FlyoutBlock::IconMetricTiles(t) if t.len() == 3)));
        assert!(lc_blocks.iter().any(|b| matches!(
            b,
            FlyoutBlock::HeatmapGrid {
                palette: design::HeatmapPalette::LeetCodeAmber,
                rows: 7,
                cols: 16,
                ..
            }
        )));
    }
}
