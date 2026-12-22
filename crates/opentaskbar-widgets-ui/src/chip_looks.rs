//! Data of the opt-in dock chip looks.
//!
//! Everything here is read from state the original chip already keeps: a look never adds
//! a query, and a share the widget cannot know stays empty.

use crate::*;
use opentaskbar_core::settings::ChipLookFamily;
use opentaskbar_ui::chip_look::{ChipLookData, TimerKind, TimerState, permille};

/// Minutes before a prayer at which its chip changes tone.
const PRAYER_SOON_MIN: u16 = 15;
/// Seconds before the end at which a countdown changes tone.
const COUNTDOWN_ENDING_SECS: u64 = 60;

fn timer_label(state: TimerState) -> String {
    loc::t(match state {
        TimerState::Ready => loc::Key::StopwatchStateReady,
        TimerState::Running | TimerState::Ending => loc::Key::StopwatchStateRunning,
        TimerState::Paused => loc::Key::StopwatchStatePaused,
        TimerState::Done => loc::Key::CountdownFinished,
    })
    .to_owned()
}

fn countdown_state(running: bool, remaining: u64, total: u64) -> TimerState {
    match (running, remaining) {
        (true, remaining) if remaining <= COUNTDOWN_ENDING_SECS => TimerState::Ending,
        (true, _) => TimerState::Running,
        (false, 0) if total > 0 => TimerState::Done,
        (false, remaining) if remaining < total => TimerState::Paused,
        (false, _) => TimerState::Ready,
    }
}

fn share_left(remaining: u64, total: u64) -> Option<u16> {
    (total > 0).then(|| permille(remaining as f32 / total as f32))
}

impl WidgetRuntime {
    /// Chip of a dock widget in the look chosen for it.
    pub fn chip_spec(&self, id: &str, settings: &DockSettings, is_dark: bool) -> WidgetChipSpec {
        let base = self.original_chip_spec(id, settings, is_dark);
        let look = settings.chip_look(id);
        if look.is_original() {
            return base;
        }
        match self.chip_look_data(id, settings, &base) {
            Some(data) => WidgetChipSpec::Styled {
                base: Box::new(base),
                look,
                data,
            },
            None => base,
        }
    }

    fn chip_look_data(
        &self,
        id: &str,
        settings: &DockSettings,
        base: &WidgetChipSpec,
    ) -> Option<ChipLookData> {
        let family = ChipLookFamily::for_widget(id)?;
        match (family, base) {
            (ChipLookFamily::Progress, WidgetChipSpec::DayProgress { ratio, percent, .. }) => {
                let detail = telemetry::day_progress_detail();
                let days = |days: u32| {
                    loc::t(loc::Key::PeriodProgressRemainingDays.arg(&days.to_string()))
                };
                let (unit, left) = match canonical_widget_id(id) {
                    "dayprogress" => (
                        loc::Key::DayProgressUnit,
                        loc::t(
                            loc::Key::DayProgressRemaining.arg(&detail.remaining_hours.to_string()),
                        ),
                    ),
                    "weekprogress" => (
                        loc::Key::WeekProgressUnit,
                        days(detail.week_remaining_days()),
                    ),
                    "monthprogress" => (
                        loc::Key::MonthProgressUnit,
                        days(detail.month_remaining_days()),
                    ),
                    _ => (
                        loc::Key::YearProgressUnit,
                        days(detail.year_remaining_days()),
                    ),
                };
                Some(ChipLookData::Period {
                    percent: percent.clone(),
                    unit: loc::t(unit).to_owned(),
                    left,
                    share: permille(*ratio),
                })
            }
            (
                ChipLookFamily::WorldClock,
                WidgetChipSpec::WorldClock {
                    code,
                    city,
                    time,
                    utc_offset,
                    is_night,
                    ..
                },
            ) => Some(ChipLookData::City {
                code: code.clone(),
                city: city.clone(),
                time: time.clone(),
                utc: utc_offset.clone(),
                night: *is_night,
            }),
            (
                ChipLookFamily::Prayer,
                WidgetChipSpec::Prayer {
                    available,
                    next_name,
                    next_time,
                    countdown,
                    city,
                    status,
                    ..
                },
            ) => {
                let moment = self.prayer_moment_for(id, settings);
                Some(match (available, countdown) {
                    (true, Some(countdown)) => ChipLookData::Prayer {
                        name: next_name.clone(),
                        time: next_time.clone(),
                        countdown: countdown.clone(),
                        city: city.clone(),
                        share: moment.and_then(|m| m.progress).map(permille),
                        soon: moment.is_some_and(|m| m.remaining_min <= PRAYER_SOON_MIN),
                    },
                    _ => ChipLookData::Notice(status.clone().unwrap_or_default()),
                })
            }
            (ChipLookFamily::Stopwatch, WidgetChipSpec::Timed { running, text, .. }) => {
                let state = if *running {
                    TimerState::Running
                } else if self.stopwatch_secs == 0 && self.stopwatch_cs == 0 {
                    TimerState::Ready
                } else {
                    TimerState::Paused
                };
                Some(ChipLookData::Timer {
                    kind: TimerKind::Stopwatch,
                    state,
                    time: text.clone(),
                    total: None,
                    share: None,
                    label: timer_label(state),
                })
            }
            (ChipLookFamily::Countdown, WidgetChipSpec::Timed { running, text, .. }) => {
                let (remaining, total) = (self.countdown_remaining_secs, self.countdown_total_secs);
                let state = countdown_state(*running, remaining, total);
                Some(ChipLookData::Timer {
                    kind: TimerKind::Countdown,
                    state,
                    time: text.clone(),
                    total: (total > 0).then(|| format_mm_secs(total)),
                    share: share_left(remaining, total),
                    label: timer_label(state),
                })
            }
            (ChipLookFamily::Focus, WidgetChipSpec::Timed { running, text, .. }) => {
                let session = self.focus.snapshot();
                // Long breaks have their own length, so the phase reports its real total.
                let total = session.phase_duration_secs();
                let state = if *running {
                    TimerState::Running
                } else if session.remaining_secs >= total {
                    TimerState::Ready
                } else {
                    TimerState::Paused
                };
                let (kind, phase) = match session.phase {
                    FocusPhase::Focus => (TimerKind::Focus, loc::Key::Focus),
                    FocusPhase::Break => (TimerKind::Break, loc::Key::Break),
                };
                Some(ChipLookData::Timer {
                    kind,
                    state,
                    time: text.clone(),
                    total: Some(format_mm_secs(total)),
                    share: share_left(session.remaining_secs, total),
                    label: loc::t(phase).to_owned(),
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opentaskbar_core::settings::ChipLook;

    const WIDGETS: [&str; 9] = [
        "dayprogress",
        "weekprogress",
        "monthprogress",
        "yearprogress",
        "worldclock",
        "prayer",
        "stopwatch",
        "countdown",
        "focus",
    ];

    fn styled(runtime: &WidgetRuntime, id: &str, look: ChipLook) -> ChipLookData {
        let mut settings = DockSettings::default();
        settings.set_chip_look(id, look);
        match runtime.chip_spec(id, &settings, true) {
            WidgetChipSpec::Styled { data, .. } => data,
            other => panic!("{id} {look:?} must be styled: {other:?}"),
        }
    }

    #[test]
    fn looks_wrap_the_original_spec_and_leave_defaults_and_the_island_untouched() {
        let runtime = WidgetRuntime::with_settings(&DockSettings::default());
        let defaults = DockSettings::default();
        for id in WIDGETS {
            let original = runtime.chip_spec(id, &defaults, true);
            assert!(!matches!(original, WidgetChipSpec::Styled { .. }), "{id}");
            let family = ChipLookFamily::for_widget(id).expect(id);
            for &look in &family.looks()[1..] {
                let mut settings = DockSettings::default();
                settings.set_chip_look(id, look);
                let chip = runtime.chip_spec(id, &settings, true);
                assert!(matches!(chip, WidgetChipSpec::Styled { .. }), "{id}");
                assert_eq!(
                    format!("{:?}", chip.unstyled()),
                    format!("{original:?}"),
                    "{id} {look:?}"
                );
                assert_eq!(chip.details_lines(), original.details_lines());
                assert_eq!(
                    format!("{:?}", runtime.island_chip_spec(id, &settings, true)),
                    format!("{:?}", runtime.island_chip_spec(id, &defaults, true)),
                    "{id} {look:?} must not restyle the Dynamic Island"
                );
                assert_eq!(
                    runtime.widget_width_dips_with_settings(id, &settings),
                    runtime.widget_width_dips_with_settings(id, &defaults),
                    "{id} {look:?} must not resize the Dynamic Island"
                );
            }
        }
    }

    #[test]
    fn countdown_looks_use_the_running_total_and_never_invent_one() {
        let mut runtime = WidgetRuntime::with_settings(&DockSettings::default());
        let mut read = |running, remaining, total| {
            runtime.countdown_running = running;
            runtime.countdown_remaining_secs = remaining;
            runtime.countdown_total_secs = total;
            match styled(&runtime, "countdown", ChipLook::Ring) {
                ChipLookData::Timer {
                    state,
                    share,
                    total,
                    ..
                } => (state, share, total),
                other => panic!("{other:?}"),
            }
        };
        let full = Some("25:00".to_owned());
        for (running, remaining, state, share) in [
            (true, 750, TimerState::Running, 500),
            (true, 45, TimerState::Ending, 30),
            (false, 750, TimerState::Paused, 500),
            (false, 1500, TimerState::Ready, 1000),
            (false, 0, TimerState::Done, 0),
        ] {
            assert_eq!(
                read(running, remaining, 1500),
                (state, Some(share), full.clone())
            );
        }
        assert_eq!(read(false, 0, 0), (TimerState::Ready, None, None));
    }

    #[test]
    fn focus_looks_follow_the_phase_and_its_real_length() {
        use FocusPhase::{Break, Focus};
        let runtime = WidgetRuntime::with_settings(&DockSettings::default());
        let read = |phase, long, running, remaining| {
            runtime.focus.with_mut(|session| {
                session.phase = phase;
                session.is_long_break = long;
                session.running = running;
                session.remaining_secs = remaining;
                session.focus_minutes = 25;
                session.break_minutes = 5;
                session.long_break_minutes = 15;
            });
            match styled(&runtime, "focus", ChipLook::Capsule) {
                ChipLookData::Timer {
                    kind, state, share, ..
                } => (kind, state, share),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(
            read(Focus, false, false, 1500),
            (TimerKind::Focus, TimerState::Ready, Some(1000))
        );
        assert_eq!(
            read(Focus, false, true, 750),
            (TimerKind::Focus, TimerState::Running, Some(500))
        );
        assert_eq!(
            read(Break, false, false, 150),
            (TimerKind::Break, TimerState::Paused, Some(500))
        );
        assert_eq!(
            read(Break, true, true, 450),
            (TimerKind::Break, TimerState::Running, Some(500))
        );
    }

    #[test]
    fn each_location_reads_its_own_look() {
        let mut settings = DockSettings {
            worldclock_cities: vec!["tokyo".into(), "london".into()],
            ..DockSettings::default()
        };
        settings.set_chip_look("worldclock@london", ChipLook::UtcBadge);
        let runtime = WidgetRuntime::with_settings(&settings);
        assert!(matches!(
            runtime.chip_spec("worldclock", &settings, true),
            WidgetChipSpec::WorldClock { .. }
        ));
        let WidgetChipSpec::Styled { look, data, .. } =
            runtime.chip_spec("worldclock@london", &settings, true)
        else {
            panic!("london must be styled");
        };
        assert_eq!(look, ChipLook::UtcBadge);
        assert!(matches!(data, ChipLookData::City { code, .. } if code == "LON"));
    }
}
