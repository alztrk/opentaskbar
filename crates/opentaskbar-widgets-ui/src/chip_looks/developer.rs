//! Look data of the source code widgets, read from the caches their original chips show.

use super::*;
use crate::developer::{format_delta, snapshot, status};
use opentaskbar_ui::chip_marks::DAY_COLUMNS;
use telemetry::{DeveloperData as Data, DeveloperError as Error, DeveloperWidget as Widget};

/// Placeholder of a value that is still loading, or that cannot be read.
fn placeholder(loading: bool) -> String {
    if loading { "…" } else { "—" }.to_owned()
}

/// Look data of a widget backed by the shared account feed.
pub(super) fn account_look_data(id: &str, settings: &DockSettings) -> Option<ChipLookData> {
    let widget = Widget::from_id(canonical_widget_id(id))?;
    let (data, error) = snapshot(widget, settings);
    account_look(widget, data.as_deref(), error)
}

fn account_look(widget: Widget, data: Option<&Data>, error: Option<Error>) -> Option<ChipLookData> {
    let count = format::compact_count;
    let stale = error.is_some();
    Some(match (widget, data) {
        (
            Widget::GitHubNotifications,
            Some(Data::GitHubNotifications {
                login,
                open_prs,
                open_issues,
                ..
            }),
        ) => pulls_look(
            format!("@{login}"),
            Some(*open_prs),
            Some(*open_issues),
            stale,
        ),
        (
            Widget::GitHubActivity,
            Some(Data::GitHubActivity {
                today,
                streak,
                dock_cells,
                ..
            }),
        ) => ChipLookData::Contributions {
            today: count(*today),
            label: loc::t(loc::Key::Today).to_owned(),
            active: *today > 0,
            streak: loc::t(loc::Key::DeveloperDays.arg(&streak.to_string())),
            days: last_days(dock_cells),
            stale,
        },
        (
            Widget::GitHubOverview,
            Some(Data::GitHubOverview {
                stars,
                month_growth,
                ..
            }),
        ) => stars_look(*stars, *month_growth, stale),
        (Widget::GitHubNotifications, _) => waiting(IslandDevIcon::PullRequest, error),
        (Widget::GitHubActivity, _) => waiting(IslandDevIcon::GitHub, error),
        (Widget::GitHubOverview, _) => waiting(IslandDevIcon::Star, error),
        _ => return None,
    })
}

fn waiting(icon: IslandDevIcon, error: Option<Error>) -> ChipLookData {
    ChipLookData::Waiting {
        icon,
        placeholder: placeholder(error.is_none()),
        status: status(error, false),
    }
}

/// Newest days of the dock heatmap, which is stored oldest first.
fn last_days(cells: &[u8; telemetry::HEATMAP_DOCK_DAYS]) -> [u8; DAY_COLUMNS] {
    std::array::from_fn(|index| cells[cells.len() - DAY_COLUMNS + index])
}

fn pulls_look(title: String, pulls: Option<u64>, issues: Option<u64>, stale: bool) -> ChipLookData {
    let total = pulls
        .zip(issues)
        .map(|(pulls, issues)| pulls.saturating_add(issues));
    ChipLookData::Pulls {
        title,
        pulls: pulls.map(format::compact_count),
        issues: issues.map(format::compact_count),
        total: total.map(format::compact_count),
        open: [pulls, issues].into_iter().flatten().any(|count| count > 0),
        stale,
    }
}

fn stars_look(stars: u64, growth: u64, stale: bool) -> ChipLookData {
    ChipLookData::Stars {
        stars: format::compact_count(stars),
        growth: if growth > 0 {
            format_delta(growth)
        } else {
            format::compact_count(0)
        },
        growing: growth > 0,
        period: loc::t(loc::Key::DeveloperMonth).to_owned(),
        stale,
    }
}

/// Counts of a repository or account chip of the activity widget.
pub(super) fn activity_look(display: &GitHubActivityDisplay) -> ChipLookData {
    let pulls = display.open_pull_requests.map(u64::from);
    let issues = display.open_issues.map(u64::from);
    if pulls.is_none() && issues.is_none() {
        return ChipLookData::Waiting {
            icon: IslandDevIcon::PullRequest,
            placeholder: placeholder(display.state_key == "GitHubActivityLoading"),
            status: loc::t(display.state_key).to_owned(),
        };
    }
    let (title, _) = github_activity_chip_text(display);
    pulls_look(title, pulls, issues, display.stale)
}

/// State of a local repository, without the parts the user hides.
pub(super) fn repo_look(display: &GitStatusDisplay, settings: &DockSettings) -> ChipLookData {
    let (Some(name), Some(changed)) = (&display.repository_name, display.changed_files) else {
        return ChipLookData::Waiting {
            icon: IslandDevIcon::GitBranch,
            placeholder: placeholder(display.state_key == "GitStatusLoading"),
            status: loc::t(display.state_key).to_owned(),
        };
    };
    let (ahead, behind) = (display.ahead.unwrap_or(0), display.behind.unwrap_or(0));
    let sync = match (ahead, behind) {
        (0, 0) => None,
        (ahead, 0) => Some(format!("↑{ahead}")),
        (0, behind) => Some(format!("↓{behind}")),
        (ahead, behind) => Some(format!("↑{ahead} ↓{behind}")),
    };
    let clean = settings.git_status_show_changes().then_some(changed == 0);
    let tone = if behind > 0 {
        MarkTone::Warn
    } else if clean == Some(true) && ahead == 0 {
        MarkTone::Good
    } else {
        MarkTone::Accent
    };
    ChipLookData::Repo {
        name: name.clone(),
        branch: display
            .branch
            .clone()
            .filter(|_| settings.git_status_show_branch()),
        sync,
        changes: clean.map(|clean| changes_text(clean, changed)),
        clean,
        commit: display.last_commit_sha.clone(),
        tone,
        // Every state but the available one keeps the readings of the last success.
        stale: display.state_key != "GitStatusAvailable",
    }
}

fn changes_text(clean: bool, changed: usize) -> String {
    if clean {
        loc::t(loc::Key::GitStatusClean).to_owned()
    } else {
        loc::t(loc::Key::GitStatusChangedFiles.arg(&changed.to_string()))
    }
}

/// Fills a source code chip without data with sample values for a settings preview, the
/// original chip included. Reported values, zeros among them, are left alone.
pub(super) fn fill_sample(spec: &mut WidgetChipSpec, id: &str, settings: &DockSettings) {
    const PULLS: (u64, u64) = (4, 7);
    let id = canonical_widget_id(id);
    let data = match spec {
        WidgetChipSpec::Styled {
            data: data @ ChipLookData::Waiting { .. },
            ..
        } => data,
        // The original repository chip shows the widget's name until it has data.
        WidgetChipSpec::IslandDevPill {
            icon: IslandDevIcon::GitBranch,
            primary,
            secondary: secondary @ None,
            ..
        } => {
            "main".clone_into(primary);
            *secondary = Some(changes_text(false, 3));
            return;
        }
        _ => return,
    };
    *data = match id {
        "dev_github_notifications" | "githubactivity" => {
            pulls_look(widget_name(id), Some(PULLS.0), Some(PULLS.1), false)
        }
        "dev_github_activity" => ChipLookData::Contributions {
            today: format::compact_count(6),
            label: loc::t(loc::Key::Today).to_owned(),
            active: true,
            streak: loc::t(loc::Key::DeveloperDays.arg("14")),
            days: last_days(&crate::developer::sample_heatmap_cells(id)),
            stale: false,
        },
        "dev_github_overview" => stars_look(1_240, 34, false),
        "gitstatus" => repo_look(&sample_repository(), settings),
        _ => return,
    };
}

fn sample_repository() -> GitStatusDisplay {
    GitStatusDisplay {
        repository_name: Some("opentaskbar".to_owned()),
        branch: Some("main".to_owned()),
        ahead: Some(2),
        behind: Some(0),
        changed_files: Some(3),
        last_commit_sha: Some("0496ac2".to_owned()),
        last_commit_subject: None,
        state_key: "GitStatusAvailable",
        stale: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overview(stars: u64, month_growth: u64) -> Data {
        Data::GitHubOverview {
            login: "octo-cat".into(),
            stars,
            day_growth: 0,
            week_growth: 0,
            month_growth,
            year_growth: 900,
            day_series: Vec::new(),
            week_series: Vec::new(),
            month_series: Vec::new(),
            year_series: Vec::new(),
            top_repos: Vec::new(),
        }
    }

    #[test]
    fn missing_data_waits_with_a_reason_instead_of_zeros() {
        for widget in [
            Widget::GitHubNotifications,
            Widget::GitHubActivity,
            Widget::GitHubOverview,
        ] {
            for (error, mark) in [(None, "…"), (Some(Error::Unconfigured), "—")] {
                match account_look(widget, None, error) {
                    Some(ChipLookData::Waiting {
                        placeholder,
                        status: reason,
                        ..
                    }) => assert_eq!((placeholder.as_str(), reason), (mark, status(error, false))),
                    other => panic!("{other:?}"),
                }
            }
        }
        assert_eq!(account_look(Widget::Resend, None, None), None);
    }

    #[test]
    fn cached_account_data_stays_and_is_marked_stale() {
        let read =
            |data: &Data, error| match account_look(Widget::GitHubOverview, Some(data), error) {
                Some(ChipLookData::Stars {
                    stars,
                    growth,
                    growing,
                    stale,
                    ..
                }) => (stars, growth, growing, stale),
                other => panic!("{other:?}"),
            };
        let count = format::compact_count;
        assert_eq!(
            read(&overview(1_240, 34), None),
            (count(1_240), "+34".to_owned(), true, false)
        );
        // No growth in the period is a zero, not the growth of a longer one.
        assert_eq!(
            read(&overview(0, 0), Some(Error::Unavailable)),
            (count(0), count(0), false, true)
        );
    }

    #[test]
    fn contributions_show_the_newest_days_in_order() {
        let mut dock_cells = [0; telemetry::HEATMAP_DOCK_DAYS];
        for (index, cell) in dock_cells.iter_mut().enumerate() {
            *cell = (index % 5) as u8;
        }
        let data = Data::GitHubActivity {
            login: "octo-cat".into(),
            today: 0,
            week: 9,
            month: 30,
            year: 200,
            streak: 0,
            dock_cells,
            flyout_cells: Vec::new(),
            flyout_total: 0,
            island_cells: Vec::new(),
            island_start_day: 0,
        };
        match account_look(Widget::GitHubActivity, Some(&data), None) {
            Some(ChipLookData::Contributions {
                today,
                active,
                streak,
                days,
                ..
            }) => {
                assert_eq!((today.as_str(), active), ("0", false));
                assert_eq!(streak, loc::t(loc::Key::DeveloperDays.arg("0")));
                assert_eq!(days, [0, 1, 2, 3, 4, 0, 1, 2, 3, 4]);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn activity_counts_keep_zeros_and_leave_unknown_issues_unknown() {
        let mut display = GitHubActivityDisplay {
            repository: Some("octo-cat/opentaskbar".into()),
            open_pull_requests: Some(0),
            open_issues: Some(0),
            state_key: "GitHubActivityAvailable",
            ..GitHubActivityDisplay::default()
        };
        let read = |display: &GitHubActivityDisplay| match activity_look(display) {
            ChipLookData::Pulls {
                title,
                pulls,
                issues,
                total,
                open,
                stale,
            } => (title, pulls, issues, total, open, stale),
            other => panic!("{other:?}"),
        };
        let zero = Some("0".to_owned());
        let title = "opentaskbar".to_owned();
        assert_eq!(
            read(&display),
            (
                title.clone(),
                zero.clone(),
                zero.clone(),
                zero,
                false,
                false
            )
        );
        display.open_pull_requests = Some(4);
        display.open_issues = None;
        display.stale = true;
        assert_eq!(
            read(&display),
            (title, Some("4".to_owned()), None, None, true, true)
        );
        display.open_pull_requests = None;
        assert!(matches!(
            activity_look(&display),
            ChipLookData::Waiting { .. }
        ));
    }

    #[test]
    fn repository_looks_follow_the_snapshot_and_the_display_settings() {
        let mut settings = DockSettings::default();
        let read = |display: &GitStatusDisplay, settings: &DockSettings| match repo_look(
            display, settings,
        ) {
            ChipLookData::Repo {
                branch,
                sync,
                changes,
                clean,
                tone,
                stale,
                ..
            } => (branch, sync, changes, clean, tone, stale),
            other => panic!("{other:?}"),
        };
        let some = |text: &str| Some(text.to_owned());
        let mut display = sample_repository();
        let changed = Some(changes_text(false, 3));
        assert_eq!(
            read(&display, &settings),
            (
                some("main"),
                some("↑2"),
                changed.clone(),
                Some(false),
                MarkTone::Accent,
                false
            )
        );
        display.behind = Some(4);
        display.state_key = "GitStatusNotRepository";
        let (_, sync, _, _, tone, stale) = read(&display, &settings);
        assert_eq!((sync, tone, stale), (some("↑2 ↓4"), MarkTone::Warn, true));

        // Without an upstream there is nothing to compare with.
        (display.ahead, display.behind) = (None, None);
        display.changed_files = Some(0);
        let (_, sync, changes, clean, tone, _) = read(&display, &settings);
        assert_eq!((sync, clean, tone), (None, Some(true), MarkTone::Good));
        assert_eq!(changes, some(loc::t(loc::Key::GitStatusClean)));

        // Hidden parts are neither shown nor hinted at by the colour.
        settings.set_git_status_show_branch(false);
        settings.set_git_status_show_changes(false);
        let (branch, _, changes, clean, tone, _) = read(&display, &settings);
        assert_eq!((branch, changes, clean), (None, None, None));
        assert_eq!(tone, MarkTone::Accent);

        let empty = GitStatusDisplay {
            state_key: "GitStatusChooseRepository",
            ..GitStatusDisplay::default()
        };
        assert!(matches!(
            repo_look(&empty, &settings),
            ChipLookData::Waiting { placeholder, .. } if placeholder == "—"
        ));
    }

    #[test]
    fn every_chip_reads_the_cache_of_its_own_repository() {
        let mut settings = DockSettings::default();
        settings.set_git_status_extra_repo_paths(vec![r"C:\one".into(), r"C:\two".into()]);
        settings.set_chip_look("gitstatus:2", ChipLook::Commit);
        let mut runtime = WidgetRuntime::with_settings(&settings);
        let cache = |branch: &str| {
            let mut cache = telemetry::GitStatusCache::default();
            cache.state = telemetry::GitStatusState::Available;
            cache.snapshot = Some(telemetry::GitStatusSnapshot {
                repository_name: "repo".into(),
                branch: Some(branch.into()),
                ahead: None,
                behind: None,
                changed_files: 0,
                last_commit: None,
                retrieved_at_unix: 0,
            });
            std::sync::Arc::new(std::sync::Mutex::new(cache))
        };
        runtime.git_status_extra = vec![cache("first"), cache("second")];
        assert!(!matches!(
            runtime.chip_spec("gitstatus:1", &settings, true),
            WidgetChipSpec::Styled { .. }
        ));
        match runtime.chip_spec("gitstatus:2", &settings, true) {
            WidgetChipSpec::Styled {
                look: ChipLook::Commit,
                data: ChipLookData::Repo { branch, commit, .. },
                ..
            } => assert_eq!((branch.as_deref(), commit), (Some("second"), None)),
            other => panic!("{other:?}"),
        }
    }
}
