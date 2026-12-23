//! Data of the opt-in dock chip looks.
//!
//! Everything here is read from state the original chip already keeps: a look never adds
//! a query, and a share the widget cannot know stays empty.

use crate::*;
use opentaskbar_core::settings::ChipLookFamily;
use opentaskbar_ui::atmosphere::CaffeineMood;
use opentaskbar_ui::chip_look::{ChipLookData, TimerKind, TimerState, permille};
use opentaskbar_ui::chip_marks::MarkTone;

/// Minutes before a prayer at which its chip changes tone.
const PRAYER_SOON_MIN: u16 = 15;
/// Seconds before the end at which a countdown changes tone.
const COUNTDOWN_ENDING_SECS: u64 = 60;
/// Charge at which the original battery chip turns red as well.
const BATTERY_LOW_PERCENT: u32 = 25;

/// Look data of the chips whose original spec already holds every value they show.
#[must_use]
pub fn control_look_data(base: &WidgetChipSpec) -> Option<ChipLookData> {
    let text = |key: loc::Key| loc::t(key).to_owned();
    let share = |percent: u32| Some(permille(percent as f32 / 100.0));
    Some(match base {
        WidgetChipSpec::BatteryLiquid { present: false, .. } => ChipLookData::Level {
            glyph: '\u{E83E}',
            value: text(loc::Key::BatteryAc),
            caption: text(loc::Key::WidgetDetailNoBattery),
            share: None,
            tone: MarkTone::Muted,
        },
        WidgetChipSpec::BatteryLiquid {
            percent, charging, ..
        } => {
            let (glyph, caption, tone) = if *charging {
                ('\u{E945}', loc::Key::Charging, MarkTone::Accent)
            } else if *percent <= BATTERY_LOW_PERCENT {
                ('\u{E851}', loc::Key::ChipLookBatteryLow, MarkTone::Alert)
            } else {
                ('\u{E83F}', loc::Key::WidgetDetailOnBattery, MarkTone::Good)
            };
            ChipLookData::Level {
                glyph,
                value: format_percent(*percent),
                caption: text(caption),
                share: share(*percent),
                tone,
            }
        }
        WidgetChipSpec::Audio { volume, muted } => {
            let volume = *volume;
            let (glyph, value, level, tone) = if *muted {
                let label = text(loc::Key::WidgetDetailMuted);
                ('\u{E74F}', label, 0, MarkTone::Alert)
            } else {
                let (glyph, tone) = match volume {
                    0 => ('\u{E74F}', MarkTone::Muted),
                    1..50 => ('\u{E993}', MarkTone::Accent),
                    _ => ('\u{E995}', MarkTone::Accent),
                };
                (glyph, format_percent(volume), volume, tone)
            };
            ChipLookData::Level {
                glyph,
                value,
                caption: String::new(),
                share: share(level),
                tone,
            }
        }
        WidgetChipSpec::Brightness {
            percent,
            monitor_count,
            linked,
            show_percent,
        } => ChipLookData::Level {
            glyph: '\u{E706}',
            value: match percent {
                Some(_) if !show_percent => String::new(),
                Some(percent) => format_percent(u32::from(*percent)),
                None => "—".to_owned(),
            },
            caption: match monitor_count {
                0 => String::new(),
                count if *linked && *count > 1 => {
                    format!("{count} · {}", loc::t(loc::Key::BrightnessLinked))
                }
                // The plural sentence does not fit a single display.
                1 => "1".to_owned(),
                count => loc::t(loc::Key::BrightnessDisplayCount.arg(&count.to_string())),
            },
            share: percent.and_then(|percent| share(u32::from(percent))),
            tone: if percent.is_some() {
                MarkTone::Warn
            } else {
                MarkTone::Muted
            },
        },
        WidgetChipSpec::QuickSettings { pills } => ChipLookData::Controls {
            on: pills.each_ref().map(|(_, on)| *on),
            labels: [
                text(loc::Key::WiFi),
                "BT".to_owned(),
                text(loc::Key::ChipLookNightShort),
            ],
        },
        WidgetChipSpec::Keyboard { code, display_name } => ChipLookData::Layout {
            code: code.clone(),
            name: display_name.clone(),
        },
        WidgetChipSpec::Awake {
            mood,
            label,
            remaining,
            keep_display,
        } => {
            let active = mood.is_active();
            let label = (*label).to_owned();
            ChipLookData::Awake {
                active,
                value: match remaining {
                    Some(remaining) if active => remaining.clone(),
                    _ => label,
                },
                status: text(if active {
                    loc::Key::WidgetDetailOn
                } else {
                    loc::Key::WidgetDetailOff
                }),
                detail: text(match (active, keep_display) {
                    (false, _) => loc::Key::WidgetDetailOff,
                    (true, true) => loc::Key::ChipLookDisplayOn,
                    (true, false) => loc::Key::AwakeSystemOnly,
                }),
                tone: match mood {
                    CaffeineMood::Off => MarkTone::Muted,
                    CaffeineMood::ActiveTimed => MarkTone::Warn,
                    CaffeineMood::ActiveIndefinite => MarkTone::Alert,
                },
            }
        }
        WidgetChipSpec::Screenshot {
            region_label,
            window_label,
            fullscreen_label,
        } => ChipLookData::Capture(
            [region_label, window_label, fullscreen_label].map(|label| (*label).to_owned()),
        ),
        _ => return None,
    })
}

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
            (_, base) => control_look_data(base),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opentaskbar_core::settings::ChipLook;

    const WIDGETS: [&str; 16] = [
        "dayprogress",
        "weekprogress",
        "monthprogress",
        "yearprogress",
        "worldclock",
        "prayer",
        "stopwatch",
        "countdown",
        "focus",
        "battery",
        "audio",
        "brightness",
        "quicksettings",
        "keyboard",
        "awake",
        "screenshot",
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

    fn level(base: WidgetChipSpec) -> (String, String, Option<u16>, MarkTone) {
        match control_look_data(&base) {
            Some(ChipLookData::Level {
                value,
                caption,
                share,
                tone,
                ..
            }) => (value, caption, share, tone),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn level_looks_report_the_state_and_leave_missing_readings_empty() {
        let battery = |present, percent, charging| {
            level(WidgetChipSpec::BatteryLiquid {
                present,
                percent,
                charging,
                wave_phase: 0.0,
            })
        };
        let read = |(_, _, share, tone)| (share, tone);
        assert_eq!(read(battery(true, 78, false)), (Some(780), MarkTone::Good));
        assert_eq!(read(battery(true, 14, true)), (Some(140), MarkTone::Accent));
        assert_eq!(read(battery(true, 25, false)), (Some(250), MarkTone::Alert));
        assert_eq!(read(battery(false, 0, false)), (None, MarkTone::Muted));

        let audio = |volume, muted| level(WidgetChipSpec::Audio { volume, muted });
        assert_eq!(read(audio(68, false)), (Some(680), MarkTone::Accent));
        assert_eq!(read(audio(68, true)), (Some(0), MarkTone::Alert));
        assert_eq!(audio(68, true).0, loc::t(loc::Key::WidgetDetailMuted));

        let brightness = |percent, monitor_count, linked, show_percent| {
            level(WidgetChipSpec::Brightness {
                percent,
                monitor_count,
                linked,
                show_percent,
            })
        };
        let (value, caption, share, _) = brightness(Some(75), 2, true, true);
        assert_eq!((value, share), (format_percent(75), Some(750)));
        assert!(caption.starts_with("2 · "), "{caption}");
        assert_eq!(brightness(Some(75), 2, true, false).0, "");
        let (value, caption, share, _) = brightness(None, 0, false, true);
        assert_eq!((value.as_str(), caption.as_str(), share), ("—", "", None));
    }

    #[test]
    fn awake_looks_follow_the_session() {
        let read = |mood, remaining: Option<&str>, keep_display| {
            let base = WidgetChipSpec::Awake {
                mood,
                label: "Awake",
                remaining: remaining.map(str::to_owned),
                keep_display,
            };
            match control_look_data(&base) {
                Some(ChipLookData::Awake {
                    active,
                    value,
                    detail,
                    tone,
                    ..
                }) => (active, value, detail, tone),
                other => panic!("{other:?}"),
            }
        };
        let text = |key: loc::Key| loc::t(key).to_owned();
        assert_eq!(
            read(CaffeineMood::Off, None, true),
            (
                false,
                "Awake".to_owned(),
                text(loc::Key::WidgetDetailOff),
                MarkTone::Muted
            )
        );
        assert_eq!(
            read(CaffeineMood::ActiveTimed, Some("1h 30m"), true),
            (
                true,
                "1h 30m".to_owned(),
                text(loc::Key::ChipLookDisplayOn),
                MarkTone::Warn
            )
        );
        assert_eq!(
            read(CaffeineMood::ActiveIndefinite, Some("∞"), false),
            (
                true,
                "∞".to_owned(),
                text(loc::Key::AwakeSystemOnly),
                MarkTone::Alert
            )
        );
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
