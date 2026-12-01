// Best-effort filesystem/registration cleanup; failures are intentionally ignored.
#![allow(clippy::let_underscore_must_use, clippy::let_underscore_untyped)]
// Legacy lint debt in this module; new code must satisfy the workspace lints.
#![allow(clippy::map_unwrap_or, clippy::redundant_closure_for_method_calls)]
use crate::widgets::telemetry::*;

pub const PKEY_DEVICE_FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
    fmtid: windows::core::GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};

/// Summary of one active or paused SMTC media session (used by the multi-session switcher).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmtcSessionSummary {
    pub source_app_id: String,
    pub app_name: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

/// Live Windows SMTC (System Media Transport Controls) session snapshot.
#[derive(Clone, Debug, Default)]
pub struct MediaSessionSnapshot {
    pub title: String,
    pub artist: String,
    /// SMTC `SourceAppUserModelId`; used by `media_ext::librewolf_timeline` to gate the UIA scan.
    pub source_app_id: String,
    pub playing: bool,
    pub position_secs: u64,
    pub duration_secs: u64,
    /// Raw SMTC `LastUpdatedTime.UniversalTime` (100ns ticks since 1601-01-01 UTC), or `None`
    /// for unstamped providers and UIA live readouts.
    pub timeline_updated_100ns: Option<i64>,
    /// Monotonic instant corresponding to `timeline_updated_100ns`, preserved across repeated
    /// polls of an unchanged SMTC timeline so `MediaTimeline` does not rewind on every refresh.
    pub timeline_updated_at: Option<Instant>,
    /// Decoded, downsampled (<= `widget_icons::ARTWORK_MAX_EDGE`) artwork shared by every
    /// consumer; cloning the snapshot only bumps the `Arc` refcount.
    pub cover_pixels: Option<Arc<(u32, u32, Vec<u8>)>>,
    /// Monotonic revision bumped whenever `cover_pixels` is replaced or cleared, so consumers can
    /// cheaply detect "same artwork" without comparing pixels.
    pub artwork_revision: u64,
    /// Active/paused SMTC sessions reported by Windows for multi-session switching in the flyout.
    pub active_sessions: Vec<SmtcSessionSummary>,
    pub fetched_at: Option<Instant>,
    pub in_flight: bool,
    /// Consecutive polls that found no SMTC session. Drives the exponential poll backoff
    /// (3 s -> 10 s -> 30 s); reset to 0 by any live session or a forced refresh.
    pub(crate) empty_poll_streak: u32,
    pub(crate) artwork: ArtworkState,
    pub(crate) refresh_generation: u64,
    /// Brief optimistic Play/Pause override so a pre-command SMTC poll cannot flicker the
    /// transport icon back before the player publishes its updated state.
    pub(crate) optimistic_playing: Option<(bool, Instant)>,
}

pub type SmtcCoverPixels = Arc<(u32, u32, Vec<u8>)>;
pub type SmtcSession = windows::Media::Control::GlobalSystemMediaTransportControlsSession;

pub const ARTWORK_RECHECK_INTERVAL: Duration = Duration::from_secs(30);
pub const ARTWORK_MISSING_RETRY: Duration = Duration::from_millis(500);
const OPTIMISTIC_PLAYING_HOLD: Duration = Duration::from_millis(1200);

static FAST_MEDIA_REFRESH_GEN: AtomicU64 = AtomicU64::new(0);

/// Strict gate for the LibreWolf UIA timeline fallback so `EnumProcesses` + UIA never runs
/// for Spotify, Chrome, Edge, Firefox, or any other media app.
pub(crate) fn is_librewolf_source(source_app_id: &str) -> bool {
    source_app_id.to_ascii_lowercase().contains("librewolf")
}

#[derive(Clone, Debug, Default)]
pub struct ArtworkState {
    pub(crate) session: Option<Arc<SmtcSession>>,
    pub(crate) checked_at: Option<Instant>,
    pub(crate) thumbnail_hash: Option<u64>,
}

pub fn now_filetime_100ns() -> Option<i64> {
    const UNIX_EPOCH_FILETIME_100NS: i64 = 116_444_736_000_000_000;
    let since_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    let ticks = i64::try_from(since_unix.as_nanos() / 100).ok()?;
    UNIX_EPOCH_FILETIME_100NS.checked_add(ticks)
}

pub fn smtc_updated_instant(
    last_updated_100ns: Option<i64>,
    now_ft_100ns: i64,
    now_mono: Instant,
) -> Option<Instant> {
    let ticks = last_updated_100ns.filter(|&t| t > 0)?;
    let age_100ns = now_ft_100ns.checked_sub(ticks)?;
    if age_100ns < 0 {
        return None;
    }
    let age_nanos = (age_100ns as u64).checked_mul(100)?;
    now_mono.checked_sub(Duration::from_nanos(age_nanos))
}

impl MediaSessionSnapshot {
    pub(crate) fn apply_artwork(&mut self, cover: Option<SmtcCoverPixels>, state: ArtworkState) {
        let same_pixels = match (&self.cover_pixels, &cover) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        if !same_pixels {
            self.cover_pixels = cover;
            self.artwork_revision = self.artwork_revision.saturating_add(1);
        }
        self.artwork = state;
    }

    pub(crate) fn publish(&mut self, next: Self) {
        let now = Instant::now();
        // An empty title means this poll found no SMTC session: grow the empty-session
        // backoff. Any live session resets it so playback is picked up at the fast cadence.
        let had_session = !next.title.is_empty();
        let same_track = self.title == next.title
            && self.artist == next.artist
            && self.source_app_id == next.source_app_id;
        let same_timeline = same_track
            && self.position_secs == next.position_secs
            && self.duration_secs == next.duration_secs
            && self.timeline_updated_100ns == next.timeline_updated_100ns;
        self.apply_artwork(next.cover_pixels, next.artwork);
        self.title = next.title;
        self.artist = next.artist;
        self.source_app_id = next.source_app_id;
        if let Some((expected, at)) = self.optimistic_playing {
            if !same_track
                || !had_session
                || next.playing == expected
                || at.elapsed() >= OPTIMISTIC_PLAYING_HOLD
            {
                self.optimistic_playing = None;
                self.playing = next.playing;
            } else {
                self.playing = expected;
            }
        } else {
            self.playing = next.playing;
        }
        self.position_secs = next.position_secs;
        self.duration_secs = next.duration_secs;
        self.active_sessions = next.active_sessions;
        if !same_timeline {
            self.timeline_updated_100ns = next.timeline_updated_100ns;
            self.timeline_updated_at = next.timeline_updated_at.or_else(|| {
                now_filetime_100ns()
                    .and_then(|ft| smtc_updated_instant(next.timeline_updated_100ns, ft, now))
            });
        }
        self.fetched_at = Some(now);
        self.empty_poll_streak = if had_session {
            0
        } else {
            self.empty_poll_streak.saturating_add(1)
        };
    }
}

pub fn clear_media_session(cache: &Mutex<MediaSessionSnapshot>) {
    let mut snapshot = cache.lock().unwrap_or_else(|e| e.into_inner());
    if !snapshot.in_flight && snapshot.fetched_at.is_none() && snapshot.cover_pixels.is_none() {
        return;
    }
    let empty = MediaSessionSnapshot {
        artwork_revision: snapshot
            .artwork_revision
            .saturating_add(u64::from(snapshot.cover_pixels.is_some())),
        refresh_generation: snapshot.refresh_generation.wrapping_add(1),
        in_flight: snapshot.in_flight,
        ..MediaSessionSnapshot::default()
    };
    let previous = std::mem::replace(&mut *snapshot, empty);
    drop(snapshot);
    drop(previous);
}

/// RAII reset of `in_flight`: runs on thread-spawn failure (closure dropped), early return and
/// panic unwinding, so the media refresh can never stay wedged.
pub struct MediaInFlightGuard(pub Arc<Mutex<MediaSessionSnapshot>>);

impl Drop for MediaInFlightGuard {
    fn drop(&mut self) {
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        guard.in_flight = false;
    }
}

/// Minimum seconds between background SMTC polls when idle (no active session). Grown
/// exponentially while consecutive polls find no session so an idle desktop stops paying the
/// WinRT session-manager cost. Any live session - or a forced refresh - resets the streak.
pub(crate) fn smtc_poll_interval_secs(empty_poll_streak: u32) -> u64 {
    match empty_poll_streak {
        0 => 3,
        1 => 10,
        _ => 30,
    }
}

/// Effective SMTC poll cadence: 1 s while a live session is active so track changes and
/// external play/pause toggles surface quickly; exponential backoff (`3 s -> 10 s -> 30 s`)
/// when idle so idle CPU stays near 0%.
pub(crate) fn effective_smtc_poll_interval(has_session: bool, empty_poll_streak: u32) -> Duration {
    if has_session && empty_poll_streak == 0 {
        Duration::from_secs(1)
    } else {
        Duration::from_secs(smtc_poll_interval_secs(empty_poll_streak))
    }
}

/// Resolves the user-selected SMTC session (when chosen via the multi-session switcher)
/// or falls back to Windows' current SMTC session.
pub fn select_smtc_session(
    manager: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager,
) -> Option<SmtcSession> {
    if let Some(selected_id) = crate::widgets::media_ext::selected_media_source_id()
        && let Ok(sessions) = manager.GetSessions()
        && let Ok(count) = sessions.Size()
    {
        for i in 0..count {
            if let Ok(session) = sessions.GetAt(i)
                && let Ok(id) = session.SourceAppUserModelId()
                && id.to_string().eq_ignore_ascii_case(&selected_id)
            {
                return Some(session);
            }
        }
    }
    manager.GetCurrentSession().ok()
}

/// Collects lightweight metadata for all active/paused SMTC sessions so the Media flyout
/// can list and switch between multiple players (e.g. Spotify + YouTube in browser).
fn enumerate_smtc_sessions(
    manager: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager,
) -> Vec<SmtcSessionSummary> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus;
    let Ok(sessions) = manager.GetSessions() else {
        return Vec::new();
    };
    let Ok(count) = sessions.Size() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for i in 0..count {
        let Ok(session) = sessions.GetAt(i) else {
            continue;
        };
        let status = session
            .GetPlaybackInfo()
            .ok()
            .and_then(|info| info.PlaybackStatus().ok());
        let playing =
            status == Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
        let active_or_paused = playing
            || status == Some(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Paused);
        if !active_or_paused {
            continue;
        }
        let source_app_id = session
            .SourceAppUserModelId()
            .map(|s| s.to_string())
            .unwrap_or_default();
        if source_app_id.is_empty() {
            continue;
        }
        let (title, artist) = session
            .TryGetMediaPropertiesAsync()
            .ok()
            .and_then(|op| op.join().ok())
            .map(|props| {
                (
                    props.Title().map(|s| s.to_string()).unwrap_or_default(),
                    props.Artist().map(|s| s.to_string()).unwrap_or_default(),
                )
            })
            .unwrap_or_default();
        if title.is_empty() && artist.is_empty() {
            continue;
        }
        if out
            .iter()
            .any(|s: &SmtcSessionSummary| s.source_app_id.eq_ignore_ascii_case(&source_app_id))
        {
            continue;
        }
        let app_name = crate::widgets::media_ext::friendly_source_app_name(&source_app_id);
        out.push(SmtcSessionSummary {
            source_app_id,
            app_name,
            title,
            artist,
            playing,
        });
    }
    out
}

/// Clears the poll throttle and schedules fast coalesced follow-up SMTC refreshes (~200 ms and
/// ~600 ms) after a transport command (Play/Pause/Next/Prev) so new track metadata and cover
/// art appear immediately instead of waiting for the next background tick.
pub fn schedule_fast_media_refresh(cache: &Arc<Mutex<MediaSessionSnapshot>>) {
    {
        let mut snapshot = cache.lock().unwrap_or_else(|e| e.into_inner());
        snapshot.fetched_at = None;
        snapshot.empty_poll_streak = 0;
    }
    let generation = FAST_MEDIA_REFRESH_GEN.fetch_add(1, Ordering::AcqRel) + 1;
    let worker_cache = Arc::clone(cache);
    let _ = std::thread::Builder::new()
        .name("media-smtc-fast".to_owned())
        .spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            if FAST_MEDIA_REFRESH_GEN.load(Ordering::Acquire) != generation {
                return;
            }
            refresh_media_session(&worker_cache, true);
            std::thread::sleep(Duration::from_millis(400));
            if FAST_MEDIA_REFRESH_GEN.load(Ordering::Acquire) != generation {
                return;
            }
            refresh_media_session(&worker_cache, true);
        });
}

/// Queries the active Windows SMTC media session on a background thread (non-blocking).
///
/// The worker computes the *entire* snapshot (SMTC, thumbnail decode and the LibreWolf UIA
/// fallback) without holding the cache mutex; the lock is taken only briefly to claim the
/// in-flight slot and to publish the result, so UI snapshot reads never wait on UIA walks.
pub fn refresh_media_session(cache: &Arc<Mutex<MediaSessionSnapshot>>, force: bool) {
    let (guard, previous) = {
        let mut snapshot = cache.lock().unwrap_or_else(|e| e.into_inner());
        let has_session = !snapshot.title.is_empty();
        if snapshot.in_flight
            || (!force
                && snapshot.fetched_at.is_some_and(|t| {
                    t.elapsed()
                        < effective_smtc_poll_interval(has_session, snapshot.empty_poll_streak)
                }))
        {
            return;
        }
        let previous = snapshot.clone();
        if force {
            // A user-visible action (media key, controls, explicit refresh) must observe
            // playback immediately; also reset the empty-session backoff.
            snapshot.empty_poll_streak = 0;
        }
        snapshot.in_flight = true;
        drop(snapshot);
        (MediaInFlightGuard(cache.clone()), previous)
    };

    // If spawn fails, dropping the closure also resets the slot.
    let _ = std::thread::Builder::new()
        .name("media-smtc".to_owned())
        .spawn(move || {
            let guard = guard;
            use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager;
            let next = match GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                .and_then(|op| op.join())
            {
                Ok(manager) => {
                    let active_sessions = enumerate_smtc_sessions(&manager);
                    let session = select_smtc_session(&manager);
                    let mut next = session
                        .as_ref()
                        .and_then(|session| query_smtc_session(session, &previous))
                        .unwrap_or_default();
                    next.active_sessions = active_sessions;
                    // LibreWolf can publish a frozen SMTC timeline. Strictly gate the UIA
                    // scan on LibreWolf so `EnumProcesses` + UIA never runs for Spotify,
                    // Chrome, Edge, Firefox, or any other player.
                    if !next.title.is_empty()
                        && is_librewolf_source(&next.source_app_id)
                        && let Some((pos, dur)) = crate::widgets::media_ext::librewolf_timeline(
                            &next.source_app_id,
                            &next.title,
                        )
                    {
                        next.position_secs = pos.round().max(0.0) as u64;
                        next.duration_secs = dur.round().max(0.0) as u64;
                        next.timeline_updated_100ns = None;
                        next.timeline_updated_at = None;
                    }
                    if select_smtc_session(&manager) != session {
                        return;
                    }
                    next
                }
                Err(_) => MediaSessionSnapshot::default(),
            };
            let mut snapshot = guard.0.lock().unwrap_or_else(|e| e.into_inner());
            if snapshot.refresh_generation == previous.refresh_generation {
                // The worker holds an extra reference to the previous session until unlock.
                snapshot.publish(next);
            }
        });
}

/// Reads at most 5 MiB of compressed thumbnail data.
pub fn read_smtc_thumbnail(
    props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Option<Vec<u8>> {
    use windows::Storage::Streams::DataReader;
    let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > 5 * 1024 * 1024 {
        return None;
    }
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let loaded = reader.LoadAsync(size as u32).ok()?.join().ok()?;
    if u64::from(loaded) != size {
        return None;
    }
    let mut bytes = vec![0; size as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    Some(bytes)
}

pub fn query_smtc_session(
    session: &SmtcSession,
    previous: &MediaSessionSnapshot,
) -> Option<MediaSessionSnapshot> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus;
    let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = props.Title().map(|s| s.to_string()).unwrap_or_default();
    let artist = props.Artist().map(|s| s.to_string()).unwrap_or_default();
    if title.is_empty() && artist.is_empty() {
        return None;
    }
    let source_app_id = session
        .SourceAppUserModelId()
        .map(|s| s.to_string())
        .unwrap_or_default();
    let same_track = title == previous.title
        && artist == previous.artist
        && source_app_id == previous.source_app_id
        && previous.artwork.session.as_deref() == Some(session);
    let recheck = if previous.artwork.thumbnail_hash.is_some() {
        ARTWORK_RECHECK_INTERVAL
    } else {
        ARTWORK_MISSING_RETRY
    };
    let (artwork, cover_pixels) = if same_track
        && previous
            .artwork
            .checked_at
            .is_some_and(|at| at.elapsed() < recheck)
    {
        (previous.artwork.clone(), previous.cover_pixels.clone())
    } else {
        let bytes = read_smtc_thumbnail(&props);
        let thumbnail_hash = bytes.as_ref().map(|bytes| {
            let mut hasher = DefaultHasher::new();
            bytes.hash(&mut hasher);
            hasher.finish()
        });
        let cover = if same_track && thumbnail_hash == previous.artwork.thumbnail_hash {
            previous.cover_pixels.clone()
        } else {
            bytes
                .as_deref()
                .and_then(crate::widgets::widget_icons::decode_artwork_bounded)
        };
        let session = if same_track {
            previous.artwork.session.clone()
        } else {
            Some(Arc::new(session.clone()))
        };
        (
            ArtworkState {
                session,
                checked_at: Some(Instant::now()),
                thumbnail_hash,
            },
            cover,
        )
    };
    let playing = session
        .GetPlaybackInfo()
        .ok()
        .and_then(|info| info.PlaybackStatus().ok())
        .is_some_and(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
    let (pos_secs, dur_secs, timeline_updated_100ns) = session
        .GetTimelineProperties()
        .ok()
        .map(|tl| {
            let start = tl
                .StartTime()
                .map(|t| (t.Duration.max(0) / 10_000_000) as u64)
                .unwrap_or(0);
            let pos = tl
                .Position()
                .map(|t| (t.Duration.max(0) / 10_000_000) as u64)
                .unwrap_or(0);
            let end = tl
                .EndTime()
                .map(|t| (t.Duration.max(0) / 10_000_000) as u64)
                .unwrap_or(0);
            let dur = end.saturating_sub(start);
            let rel_pos = pos.saturating_sub(start).min(dur);
            let updated = tl
                .LastUpdatedTime()
                .ok()
                .map(|dt| dt.UniversalTime)
                .filter(|&ticks| ticks > 0);
            (rel_pos, dur, updated)
        })
        .unwrap_or((0, 0, None));
    Some(MediaSessionSnapshot {
        title,
        artist,
        source_app_id,
        playing,
        position_secs: pos_secs,
        duration_secs: dur_secs,
        timeline_updated_100ns,
        artwork,
        cover_pixels,
        ..MediaSessionSnapshot::default()
    })
}

#[cfg(test)]
mod smtc_policy_tests {
    use super::*;

    #[test]
    fn librewolf_gate_strictly_matches_only_librewolf() {
        assert!(is_librewolf_source("LibreWolf.exe"));
        assert!(is_librewolf_source("org.librewolf.browser"));
        assert!(!is_librewolf_source("Spotify.exe"));
        assert!(!is_librewolf_source("chrome.exe"));
        assert!(!is_librewolf_source("msedge.exe"));
        assert!(!is_librewolf_source("firefox.exe"));
        assert!(!is_librewolf_source(""));
    }

    #[test]
    fn active_session_polls_every_1s_while_idle_backs_off() {
        assert_eq!(
            effective_smtc_poll_interval(true, 0),
            Duration::from_secs(1)
        );
        assert_eq!(
            effective_smtc_poll_interval(false, 0),
            Duration::from_secs(3)
        );
        assert_eq!(
            effective_smtc_poll_interval(false, 1),
            Duration::from_secs(10)
        );
        assert_eq!(
            effective_smtc_poll_interval(false, 2),
            Duration::from_secs(30)
        );
    }

    #[test]
    fn optimistic_playing_holds_against_stale_smtc_echo() {
        let mut snap = MediaSessionSnapshot {
            title: "Song".into(),
            artist: "Artist".into(),
            source_app_id: "Spotify.exe".into(),
            playing: false,
            optimistic_playing: Some((false, Instant::now())),
            ..Default::default()
        };
        // Stale pre-command poll still says playing == true: hold optimistic false.
        snap.publish(MediaSessionSnapshot {
            title: "Song".into(),
            artist: "Artist".into(),
            source_app_id: "Spotify.exe".into(),
            playing: true,
            ..Default::default()
        });
        assert!(!snap.playing);
        assert!(snap.optimistic_playing.is_some());

        // Real confirmation clears the hold.
        snap.publish(MediaSessionSnapshot {
            title: "Song".into(),
            artist: "Artist".into(),
            source_app_id: "Spotify.exe".into(),
            playing: false,
            ..Default::default()
        });
        assert!(!snap.playing);
        assert!(snap.optimistic_playing.is_none());
    }
}
