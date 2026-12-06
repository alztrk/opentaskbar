//! Dock chip, Dynamic Island, tooltip, and click-to-open detail flyout builders for
//! OpenTaskbar's 8 Finance / Revenue widgets.

use opentaskbar_core::i18n as loc;
use opentaskbar_core::settings::DockSettings;

use crate::design::{self, Rgb, brand_paths};
use crate::platform::pins;
use crate::ui::flyout::{BarTone, FlyoutBlock, FlyoutSpec};
use crate::widgets::telemetry::{
    self, FINANCE_DAILY_SERIES_DAYS, FinanceError, FinanceProviderMetrics, FinanceProviderSnapshot,
    FinanceWidget, TotalRevenueSummary,
};
use crate::widgets::{
    IslandDetailAction, IslandDetailRow, IslandDetailSpec, WidgetChipSpec, WidgetIcon,
    ai_provider_color_for_theme, format_percent, widget_has_flyout, widget_name,
};

/// Triggers a non-blocking poll of enabled & configured Finance widgets.
pub(crate) fn poll(settings: &DockSettings, force: bool) {
    telemetry::poll_finance_widgets(settings, force);
}

/// Sample preview value shown on the Settings catalog card before live credentials are added.
#[must_use]
pub(crate) fn sample_value(id: &str) -> String {
    match FinanceWidget::from_id(id) {
        Some(FinanceWidget::TotalRevenue) => "$12.4K".to_owned(),
        Some(FinanceWidget::Stripe) => "$4.8K".to_owned(),
        Some(FinanceWidget::Polar) => "$2.1K".to_owned(),
        Some(FinanceWidget::LemonSqueezy) => "$1.6K".to_owned(),
        Some(FinanceWidget::Paddle) => "$1.9K".to_owned(),
        Some(FinanceWidget::Gumroad) => "$840".to_owned(),
        Some(FinanceWidget::Dodo) => "$620".to_owned(),
        Some(FinanceWidget::Shopify) => "$3.4K".to_owned(),
        None => "$1.2K".to_owned(),
    }
}

fn currency_symbol(currency: &str) -> &'static str {
    match currency.trim().to_ascii_uppercase().as_str() {
        "EUR" => "€",
        "GBP" => "£",
        "JPY" | "CNY" => "¥",
        "TRY" => "₺",
        "INR" => "₹",
        "KRW" => "₩",
        "BRL" => "R$",
        _ => "$",
    }
}

/// Formats a monetary amount compactly for narrow Dock / Dynamic Island chips (e.g. `$12.4K`, `$840`).
#[must_use]
pub(crate) fn format_money_compact(amount: f64, currency: &str) -> String {
    let neg = amount < 0.0;
    let abs = amount.abs();
    let sym = currency_symbol(currency);
    let prefix = if neg { "-" } else { "" };

    for (divisor, key) in [
        (1_000_000_000.0, "FinanceCountB"),
        (1_000_000.0, "FinanceCountM"),
        (1_000.0, "FinanceCountK"),
    ] {
        if abs >= divisor {
            let scaled = abs / divisor;
            let tenths = (scaled * 10.0).round() as u64;
            let whole = tenths / 10;
            let digit = tenths % 10;
            let num = if digit == 0 || whole >= 100 {
                whole.to_string()
            } else {
                loc::t_fmt("FinanceDecimal", &[&whole.to_string(), &digit.to_string()])
            };
            let compact = loc::t_fmt(key, &[&num]);
            return format!("{prefix}{sym}{compact}");
        }
    }
    let rounded = abs.round() as u64;
    format!("{prefix}{sym}{rounded}")
}

/// Formats a monetary amount with thousands grouping and two decimals for flyouts (e.g. `$12,450.00`).
#[must_use]
pub(crate) fn format_money_exact(amount: f64, currency: &str) -> String {
    let neg = amount < 0.0;
    let abs = if amount.is_finite() {
        amount.abs()
    } else {
        0.0
    };
    let sym = currency_symbol(currency);
    let prefix = if neg { "-" } else { "" };

    let total_cents = (abs * 100.0).round() as u64;
    let whole = total_cents / 100;
    let cents = total_cents % 100;

    let digits = whole.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (idx, ch) in digits.chars().enumerate() {
        let remaining = digits.len() - idx;
        if idx > 0 && remaining.is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    if cents == 0 {
        format!("{prefix}{sym}{grouped}")
    } else {
        format!("{prefix}{sym}{grouped}.{cents:02}")
    }
}

fn finance_error_label(err: FinanceError) -> String {
    match err {
        FinanceError::Unauthorized => loc::t("FinanceAccessDenied"),
        FinanceError::RateLimited => loc::t("FinanceRateLimited"),
        FinanceError::InvalidDomain => loc::t("FinanceInvalidDomain"),
        FinanceError::Network | FinanceError::InvalidResponse => loc::t("SystemDataUnavailable"),
    }
}

fn widget_icon(widget: FinanceWidget) -> WidgetIcon {
    brand_paths::brand_path_data(widget.id()).map_or(WidgetIcon::Glyph(0xE8C7), |data| {
        WidgetIcon::PathData(data.to_owned())
    })
}

fn total_revenue_chip(summary: &TotalRevenueSummary, is_dark: bool) -> WidgetChipSpec {
    let pal = design::active_palette(is_dark);
    let color = ai_provider_color_for_theme(FinanceWidget::TotalRevenue.id(), is_dark);
    let icon = widget_icon(FinanceWidget::TotalRevenue);

    if summary.configured_count == 0 {
        return WidgetChipSpec::Custom {
            label: loc::t("FinanceConfigure"),
            value: "—".to_owned(),
            ratio: None,
            icon,
            color: pal.text_secondary,
            details: Vec::new(),
        };
    }
    if summary.connected_count == 0 && summary.any_loading {
        return WidgetChipSpec::Custom {
            label: loc::t("AiUsageStatusLoading"),
            value: "…".to_owned(),
            ratio: None,
            icon,
            color,
            details: Vec::new(),
        };
    }
    if summary.connected_count == 0 {
        return WidgetChipSpec::Custom {
            label: loc::t("SystemDataUnavailable"),
            value: "—".to_owned(),
            ratio: None,
            icon,
            color: pal.warning,
            details: Vec::new(),
        };
    }

    let goal_pct_str = format_percent(summary.goal_pct.round() as u32);
    let pace_pct_str = format_percent(summary.month_pace_pct.round() as u32);
    let label = format!(
        "{goal_pct_str} · {}",
        loc::t_fmt("FinancePaceShort", &[&pace_pct_str])
    );
    WidgetChipSpec::Custom {
        label,
        value: format_money_compact(summary.total_net_30d, "USD"),
        ratio: Some(summary.goal_ratio),
        icon,
        color,
        details: Vec::new(),
    }
}

fn provider_chip(
    widget: FinanceWidget,
    configured: bool,
    snap: &FinanceProviderSnapshot,
    is_dark: bool,
) -> WidgetChipSpec {
    let pal = design::active_palette(is_dark);
    let color = ai_provider_color_for_theme(widget.id(), is_dark);
    let icon = widget_icon(widget);

    if !configured {
        return WidgetChipSpec::Custom {
            label: loc::t("FinanceConfigure"),
            value: "—".to_owned(),
            ratio: None,
            icon,
            color: pal.text_secondary,
            details: Vec::new(),
        };
    }
    if let Some(m) = &snap.metrics {
        let label = if snap.stale {
            format!("{} · {}", widget.short_name(), loc::t("FinanceCached"))
        } else {
            widget.short_name().to_owned()
        };
        return WidgetChipSpec::Custom {
            label,
            value: format_money_compact(m.net_30d, &m.currency),
            ratio: None,
            icon,
            color,
            details: Vec::new(),
        };
    }
    if snap.loading {
        return WidgetChipSpec::Custom {
            label: loc::t("AiUsageStatusLoading"),
            value: "…".to_owned(),
            ratio: None,
            icon,
            color,
            details: Vec::new(),
        };
    }
    let err_label = snap
        .error
        .map_or_else(|| loc::t("SystemDataUnavailable"), finance_error_label);
    WidgetChipSpec::Custom {
        label: err_label,
        value: "—".to_owned(),
        ratio: None,
        icon,
        color: pal.warning,
        details: Vec::new(),
    }
}

/// Builds the Dock chip spec for any of the 8 Finance widgets.
#[must_use]
pub(crate) fn chip(
    widget: FinanceWidget,
    settings: &DockSettings,
    is_dark: bool,
) -> WidgetChipSpec {
    if widget == FinanceWidget::TotalRevenue {
        let summary = telemetry::finance_total_revenue_summary(settings);
        return total_revenue_chip(&summary, is_dark);
    }
    let configured = widget.is_configured(settings);
    let snap = telemetry::finance_provider_snapshot(widget);
    provider_chip(widget, configured, &snap, is_dark)
}

/// Builds the hover tooltip string for a Finance widget chip.
#[must_use]
pub(crate) fn tooltip(widget: FinanceWidget, settings: &DockSettings) -> String {
    let title = widget_name(widget.id());
    if widget == FinanceWidget::TotalRevenue {
        let summary = telemetry::finance_total_revenue_summary(settings);
        if summary.configured_count == 0 {
            return format!("{title} · {}", loc::t("FinanceConfigure"));
        }
        if summary.connected_count == 0 {
            return format!("{title} · {}", loc::t("AiUsageStatusLoading"));
        }
        return format!(
            "{title} · {} ({} · {})",
            format_money_exact(summary.total_net_30d, "USD"),
            format_percent(summary.goal_pct.round() as u32),
            loc::t_fmt(
                "FinancePaceShort",
                &[&format_percent(summary.month_pace_pct.round() as u32)]
            )
        );
    }
    if !widget.is_configured(settings) {
        return format!("{title} · {}", loc::t("FinanceConfigure"));
    }
    let snap = telemetry::finance_provider_snapshot(widget);
    if let Some(m) = &snap.metrics {
        format!(
            "{title} · {} ({})",
            format_money_exact(m.net_30d, &m.currency),
            loc::t("FinanceNet30d")
        )
    } else if snap.loading {
        format!("{title} · {}", loc::t("AiUsageStatusLoading"))
    } else if let Some(err) = snap.error {
        format!("{title} · {}", finance_error_label(err))
    } else {
        title
    }
}

fn island_row(
    label: impl Into<String>,
    value: impl Into<String>,
    progress: Option<f32>,
) -> IslandDetailRow {
    IslandDetailRow {
        label: label.into(),
        value: value.into(),
        progress: progress
            .filter(|p| p.is_finite())
            .map(|p| p.clamp(0.0, 1.0)),
    }
}

fn island_action(
    id: impl Into<String>,
    label: impl Into<String>,
    primary: bool,
) -> IslandDetailAction {
    IslandDetailAction {
        id: id.into(),
        label: label.into(),
        primary,
    }
}

/// Builds the expanded Dynamic Island detail spec for any of the 8 Finance widgets.
#[must_use]
pub(crate) fn island(widget: FinanceWidget, settings: &DockSettings) -> IslandDetailSpec {
    let title = widget_name(widget.id());
    let has_full_flyout = widget_has_flyout(widget.id());

    if widget == FinanceWidget::TotalRevenue {
        let summary = telemetry::finance_total_revenue_summary(settings);
        let headline = if summary.configured_count == 0 {
            "—".to_owned()
        } else if summary.connected_count == 0 && summary.any_loading {
            "…".to_owned()
        } else if summary.connected_count > 0 {
            format_money_exact(summary.total_net_30d, "USD")
        } else {
            "—".to_owned()
        };
        let subtitle = if summary.configured_count == 0 {
            loc::t("FinanceConfigure")
        } else {
            format!(
                "{} · {}",
                format_percent(summary.goal_pct.round() as u32),
                format_money_compact(summary.goal_usd, "USD")
            )
        };
        let mut rows = Vec::new();
        if summary.connected_count > 0 {
            rows.push(island_row(
                loc::t("FinanceGoalProgress"),
                format_percent(summary.goal_pct.round() as u32),
                Some(summary.goal_ratio),
            ));
            rows.push(island_row(
                loc::t("FinanceMonthPace"),
                format!(
                    "{} · {}",
                    format_percent(summary.month_pace_pct.round() as u32),
                    format_money_compact(summary.projected_month_usd, "USD")
                ),
                Some((summary.month_pace_pct / 100.0).clamp(0.0, 1.0) as f32),
            ));
            let total_pos = summary.total_net_30d.max(0.01);
            for (prov, amount, _, _) in summary.breakdown.iter().take(2) {
                rows.push(island_row(
                    widget_name(prov.id()),
                    format_money_compact(*amount, "USD"),
                    Some((*amount / total_pos).clamp(0.0, 1.0) as f32),
                ));
            }
        } else {
            rows.push(island_row(
                loc::t("FinanceMonthlyGoal"),
                format_money_compact(summary.goal_usd, "USD"),
                None,
            ));
        }
        rows.truncate(4);
        return IslandDetailSpec {
            widget_id: widget.id().to_owned(),
            title,
            headline,
            subtitle,
            rows,
            actions: vec![
                island_action("refresh", loc::t("AiUsageRefresh"), true),
                island_action("configure", loc::t("FinanceConfigure"), false),
            ],
            has_full_flyout,
        };
    }

    let configured = widget.is_configured(settings);
    let snap = telemetry::finance_provider_snapshot(widget);
    let headline = if !configured {
        "—".to_owned()
    } else if let Some(m) = &snap.metrics {
        format_money_exact(m.net_30d, &m.currency)
    } else if snap.loading {
        "…".to_owned()
    } else {
        "—".to_owned()
    };
    let subtitle = if !configured {
        loc::t("FinanceConfigure")
    } else if let Some(err) = snap.error {
        finance_error_label(err)
    } else if snap.stale {
        loc::t("FinanceCached")
    } else {
        loc::t("FinanceNet30d")
    };
    let mut rows = Vec::new();
    if let Some(m) = &snap.metrics {
        let avg = m.net_14d / FINANCE_DAILY_SERIES_DAYS as f64;
        rows.push(island_row(
            loc::t("FinanceNet30d"),
            format_money_exact(m.net_30d, &m.currency),
            None,
        ));
        rows.push(island_row(
            loc::t("FinanceNet14d"),
            format_money_exact(m.net_14d, &m.currency),
            None,
        ));
        rows.push(island_row(
            loc::t("FinanceDailyAvg"),
            format_money_exact(avg, &m.currency),
            None,
        ));
        rows.push(island_row(
            loc::t("FinanceTransactions"),
            m.tx_count_30d.to_string(),
            None,
        ));
    } else {
        rows.push(island_row(
            loc::t("WidgetDetailStatus"),
            subtitle.clone(),
            None,
        ));
    }
    IslandDetailSpec {
        widget_id: widget.id().to_owned(),
        title,
        headline,
        subtitle,
        rows,
        actions: vec![
            island_action("refresh", loc::t("AiUsageRefresh"), true),
            island_action("open_dashboard", loc::t("AiUsageOpenDashboard"), false),
        ],
        has_full_flyout,
    }
}

/// Dispatches a Dynamic Island expanded detail action for a Finance widget.
pub(crate) fn handle_island_action(
    widget: FinanceWidget,
    action_id: &str,
    settings: &DockSettings,
) -> bool {
    match action_id {
        "refresh" => {
            telemetry::poll_finance_widget(widget, settings, true);
            true
        }
        "open_dashboard" => {
            if let Some(url) = widget.dashboard_url(settings) {
                pins::launch(url);
            }
            true
        }
        "configure" => {
            crate::dock::spawn_settings_for_widget(widget.id());
            true
        }
        _ => false,
    }
}

fn daily_breakdown_rows(
    daily: &[f64; FINANCE_DAILY_SERIES_DAYS],
    currency: &str,
) -> Vec<FlyoutBlock> {
    let mut rows = Vec::new();
    // Show the 5 most recent days from today backwards so the user immediately sees daily revenue.
    for days_ago in 0..5 {
        let idx = FINANCE_DAILY_SERIES_DAYS - 1 - days_ago;
        let amount = daily[idx];
        let label = if days_ago == 0 {
            loc::t("FinanceToday")
        } else {
            loc::t_fmt("FinanceDaysAgo", &[&days_ago.to_string()])
        };
        rows.push(FlyoutBlock::StatRow {
            label,
            value: format_money_exact(amount, currency),
        });
    }
    rows
}

fn chart_points(daily: &[f64; FINANCE_DAILY_SERIES_DAYS]) -> Vec<f32> {
    daily.iter().map(|&v| v.max(0.0) as f32).collect()
}

fn build_total_revenue_flyout(summary: &TotalRevenueSummary, is_dark: bool) -> FlyoutSpec {
    let pal = design::active_palette(is_dark);
    let accent = ai_provider_color_for_theme(FinanceWidget::TotalRevenue.id(), is_dark);
    let title = widget_name(FinanceWidget::TotalRevenue.id());

    let (status_label, status_color) = if summary.configured_count == 0 {
        (loc::t("FinanceConfigure"), pal.text_secondary)
    } else if summary.any_loading && summary.connected_count == 0 {
        (loc::t("AiUsageStatusLoading"), pal.widget_blue)
    } else if summary.any_stale {
        (loc::t("FinanceCached"), pal.warning)
    } else if summary.connected_count > 0 {
        (loc::t("FinanceLive"), pal.success)
    } else {
        (loc::t("SystemDataUnavailable"), pal.warning)
    };

    let mut blocks = vec![FlyoutBlock::StatusHeader {
        title: title.clone(),
        status_label,
        status_color,
        action_id: Some(2),
        action_label: Some(loc::t("FinanceConfigure")),
    }];

    if summary.configured_count == 0 {
        blocks.push(FlyoutBlock::Note(loc::t("FinanceNoProvidersConnected")));
        blocks.push(FlyoutBlock::StatRow {
            label: loc::t("FinanceMonthlyGoal"),
            value: format_money_exact(summary.goal_usd, "USD"),
        });
        blocks.push(FlyoutBlock::Separator);
        blocks.push(FlyoutBlock::ButtonBar(vec![(
            2,
            loc::t("FinanceConfigure"),
            true,
        )]));
        return FlyoutSpec {
            atmosphere: None,
            title,
            subtitle: None,
            width_dips: 336.0,
            blocks,
        };
    }

    blocks.push(FlyoutBlock::Hero {
        value: format_money_exact(summary.total_net_30d, "USD"),
        caption: Some(loc::t("FinanceNet30d")),
        centered: false,
        large: false,
        right_meta: Some(format_percent(summary.goal_pct.round() as u32)),
    });

    blocks.push(FlyoutBlock::MetricTiles(vec![
        (
            loc::t("FinanceMonthlyGoal"),
            format_money_exact(summary.goal_usd, "USD"),
        ),
        (
            loc::t("FinanceMonthPace"),
            format!(
                "{} ({})",
                format_percent(summary.month_pace_pct.round() as u32),
                format_money_compact(summary.projected_month_usd, "USD")
            ),
        ),
        (
            loc::t("FinanceNet14d"),
            format_money_exact(summary.total_net_14d, "USD"),
        ),
        (
            loc::t("FinanceConnectedProviders"),
            format!("{}/{}", summary.connected_count, summary.configured_count),
        ),
    ]));

    blocks.push(FlyoutBlock::ProgressBar {
        label: loc::t("FinanceGoalProgress"),
        value_text: format!(
            "{} / {}",
            format_money_compact(summary.total_net_30d, "USD"),
            format_money_compact(summary.goal_usd, "USD")
        ),
        ratio: summary.goal_ratio,
        tone: BarTone::Level,
    });

    if !summary.breakdown.is_empty() {
        blocks.push(FlyoutBlock::Separator);
        blocks.push(FlyoutBlock::Note(loc::t("FinanceProviderBreakdown")));
        let denom = summary.total_net_30d.max(0.01);
        for (prov, amount, _, stale) in &summary.breakdown {
            let share = (*amount / denom).clamp(0.0, 1.0) as f32;
            let share_pct = format_percent((share * 100.0).round() as u32);
            let value_text = if *stale {
                format!(
                    "{} · {} ({})",
                    format_money_exact(*amount, "USD"),
                    share_pct,
                    loc::t("FinanceCached")
                )
            } else {
                format!("{} · {share_pct}", format_money_exact(*amount, "USD"))
            };
            blocks.push(FlyoutBlock::ProgressBar {
                label: widget_name(prov.id()),
                value_text,
                ratio: share,
                tone: BarTone::Accent,
            });
        }
    }

    blocks.push(FlyoutBlock::Separator);
    blocks.push(FlyoutBlock::Chart {
        label: loc::t("FinanceTrend14d"),
        series: vec![(title.clone(), chart_points(&summary.daily_14d))],
        accent,
    });

    blocks.push(FlyoutBlock::Separator);
    blocks.push(FlyoutBlock::ButtonBar(vec![
        (1, loc::t("AiUsageRefresh"), true),
        (2, loc::t("FinanceConfigure"), false),
    ]));

    FlyoutSpec {
        atmosphere: None,
        title,
        subtitle: None,
        width_dips: 336.0,
        blocks,
    }
}

fn build_provider_flyout(
    widget: FinanceWidget,
    configured: bool,
    snap: &FinanceProviderSnapshot,
    accent: Rgb,
    is_dark: bool,
) -> FlyoutSpec {
    let pal = design::active_palette(is_dark);
    let title = widget_name(widget.id());

    let (status_label, status_color) = if !configured {
        (loc::t("FinanceConfigure"), pal.text_secondary)
    } else if snap.loading && snap.metrics.is_none() {
        (loc::t("AiUsageStatusLoading"), pal.widget_blue)
    } else if let Some(err) = snap.error {
        let color = if err == FinanceError::Unauthorized {
            pal.danger
        } else {
            pal.warning
        };
        (finance_error_label(err), color)
    } else if snap.stale {
        (loc::t("FinanceCached"), pal.warning)
    } else if snap.metrics.is_some() {
        (loc::t("FinanceLive"), pal.success)
    } else {
        (loc::t("SystemDataUnavailable"), pal.warning)
    };

    let mut blocks = vec![FlyoutBlock::StatusHeader {
        title: title.clone(),
        status_label,
        status_color,
        action_id: Some(2),
        action_label: Some(loc::t("AiUsageOpenDashboard")),
    }];

    if !configured {
        blocks.push(FlyoutBlock::Note(loc::t("FinancePollingHelp")));
        blocks.push(FlyoutBlock::Separator);
        blocks.push(FlyoutBlock::ButtonBar(vec![
            (3, loc::t("FinanceConfigure"), true),
            (2, loc::t("AiUsageOpenDashboard"), false),
        ]));
        return FlyoutSpec {
            atmosphere: None,
            title,
            subtitle: None,
            width_dips: 336.0,
            blocks,
        };
    }

    if let Some(m) = &snap.metrics {
        let avg = m.net_14d / FINANCE_DAILY_SERIES_DAYS as f64;
        blocks.push(FlyoutBlock::Hero {
            value: format_money_exact(m.net_30d, &m.currency),
            caption: Some(loc::t("FinanceNet30d")),
            centered: false,
            large: false,
            right_meta: Some(m.currency.clone()),
        });
        blocks.push(FlyoutBlock::MetricTiles(vec![
            (
                loc::t("FinanceNet14d"),
                format_money_exact(m.net_14d, &m.currency),
            ),
            (
                loc::t("FinanceDailyAvg"),
                format_money_exact(avg, &m.currency),
            ),
            (loc::t("FinanceTransactions"), m.tx_count_30d.to_string()),
            (
                loc::t("WidgetDetailStatus"),
                if snap.stale {
                    loc::t("FinanceCached")
                } else {
                    loc::t("FinanceLive")
                },
            ),
        ]));
        blocks.push(FlyoutBlock::Separator);
        blocks.push(FlyoutBlock::Chart {
            label: loc::t("FinanceTrend14d"),
            series: vec![(title.clone(), chart_points(&m.daily_14d))],
            accent,
        });
        blocks.push(FlyoutBlock::Separator);
        blocks.push(FlyoutBlock::Note(loc::t("FinanceDailyBreakdown")));
        blocks.extend(daily_breakdown_rows(&m.daily_14d, &m.currency));
    } else if snap.loading {
        blocks.push(FlyoutBlock::Note(loc::t("AiUsageStatusLoading")));
    } else if let Some(err) = snap.error {
        blocks.push(FlyoutBlock::Note(finance_error_label(err)));
    } else {
        blocks.push(FlyoutBlock::Note(loc::t("SystemDataUnavailable")));
    }

    blocks.push(FlyoutBlock::Separator);
    blocks.push(FlyoutBlock::ButtonBar(vec![
        (1, loc::t("AiUsageRefresh"), true),
        (2, loc::t("AiUsageOpenDashboard"), false),
        (3, loc::t("FinanceConfigure"), false),
    ]));

    FlyoutSpec {
        atmosphere: None,
        title,
        subtitle: None,
        width_dips: 336.0,
        blocks,
    }
}

/// Builds the click-to-open detail flyout spec for any of the 8 Finance widgets.
#[must_use]
pub(crate) fn flyout(widget: FinanceWidget, settings: &DockSettings, is_dark: bool) -> FlyoutSpec {
    if widget == FinanceWidget::TotalRevenue {
        let summary = telemetry::finance_total_revenue_summary(settings);
        return build_total_revenue_flyout(&summary, is_dark);
    }
    let configured = widget.is_configured(settings);
    let snap = telemetry::finance_provider_snapshot(widget);
    let accent = ai_provider_color_for_theme(widget.id(), is_dark);
    build_provider_flyout(widget, configured, &snap, accent, is_dark)
}

/// Handles a click inside a Finance widget flyout (`true` = close flyout, `false` = stay open & update).
pub(crate) fn handle_flyout_action(
    widget: FinanceWidget,
    action_id: u32,
    settings: &DockSettings,
) -> bool {
    match action_id {
        1 => {
            telemetry::poll_finance_widget(widget, settings, true);
            false
        }
        2 => {
            if widget == FinanceWidget::TotalRevenue {
                crate::dock::spawn_settings_for_widget(widget.id());
            } else if let Some(url) = widget.dashboard_url(settings) {
                pins::launch(url);
            }
            true
        }
        3 => {
            crate::dock::spawn_settings_for_widget(widget.id());
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_formatting_handles_compact_and_exact_ranges() {
        loc::init(Some("en-US"));
        assert_eq!(format_money_compact(0.0, "USD"), "$0");
        assert_eq!(format_money_compact(840.4, "USD"), "$840");
        assert_eq!(format_money_compact(12_400.0, "USD"), "$12.4K");
        assert_eq!(format_money_compact(1_250_000.0, "USD"), "$1.3M");
        assert_eq!(format_money_compact(4_500.0, "EUR"), "€4.5K");
        assert_eq!(format_money_exact(12_450.5, "USD"), "$12,450.50");
        assert_eq!(format_money_exact(15_000.0, "USD"), "$15,000");
    }

    #[test]
    fn total_revenue_chip_and_flyout_render_breakdown_and_14d_chart() {
        loc::init(Some("en-US"));
        let mut daily = [100.0; FINANCE_DAILY_SERIES_DAYS];
        daily[13] = 500.0;
        let summary = TotalRevenueSummary {
            total_net_30d: 12_000.0,
            total_net_14d: 1_800.0,
            daily_14d: daily,
            goal_usd: 15_000.0,
            goal_pct: 80.0,
            goal_ratio: 0.8,
            projected_month_usd: 13_500.0,
            month_pace_pct: 90.0,
            configured_count: 2,
            connected_count: 2,
            breakdown: vec![
                (FinanceWidget::Stripe, 8_000.0, 20, false),
                (FinanceWidget::Polar, 4_000.0, 10, false),
            ],
            any_loading: false,
            any_stale: false,
        };
        let chip_spec = total_revenue_chip(&summary, true);
        match chip_spec {
            WidgetChipSpec::Custom {
                value,
                label,
                ratio,
                ..
            } => {
                assert_eq!(value, "$12K");
                assert!(label.contains("80%"));
                assert!(label.contains("90%"));
                assert_eq!(ratio, Some(0.8));
            }
            other => panic!("expected Custom chip, got {other:?}"),
        }
        let flyout_spec = build_total_revenue_flyout(&summary, true);
        assert!(
            flyout_spec
                .blocks
                .iter()
                .any(|b| matches!(b, FlyoutBlock::Chart { series, .. } if series[0].1.len() == 14))
        );
        assert!(
            flyout_spec
                .blocks
                .iter()
                .any(|b| matches!(b, FlyoutBlock::ProgressBar { .. }))
        );
    }

    #[test]
    fn provider_flyout_renders_14d_chart_and_daily_rows() {
        loc::init(Some("en-US"));
        let snap = FinanceProviderSnapshot {
            metrics: Some(FinanceProviderMetrics {
                net_30d: 4_820.5,
                net_14d: 2_100.0,
                daily_14d: [150.0; FINANCE_DAILY_SERIES_DAYS],
                tx_count_30d: 32,
                currency: "USD".to_owned(),
            }),
            ..Default::default()
        };
        let spec =
            build_provider_flyout(FinanceWidget::Stripe, true, &snap, (0x81, 0x8c, 0xf8), true);
        assert!(
            spec.blocks
                .iter()
                .any(|b| matches!(b, FlyoutBlock::Chart { series, .. } if series[0].1.len() == 14))
        );
        let stat_rows = spec
            .blocks
            .iter()
            .filter(|b| matches!(b, FlyoutBlock::StatRow { .. }))
            .count();
        assert_eq!(stat_rows, 5);
    }
}
