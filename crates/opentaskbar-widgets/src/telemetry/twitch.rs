// Tokenless Twitch live telemetry.
//
// Uses Twitch's public web GraphQL endpoint with the publicly shipped web
// `Client-Id`, so no OAuth login, user token or account linking is ever needed.
// The widget makes zero network requests until it is enabled *and* the user has
// configured at least one channel login; polling is a single batched query every
// three minutes with `Retry-After` aware backoff.
use crate::telemetry::*;

/// Public web GraphQL client id used by twitch.tv itself (no user token required).
pub const TWITCH_GQL_CLIENT_ID: &str = "kimne78kx3ncx6brgo4mv6wki5h1ko";
pub const TWITCH_GQL_HOST: &str = "gql.twitch.tv";
pub const TWITCH_GQL_PATH: &str = "/gql";
pub const TWITCH_POLL_SECS: u64 = 180;
pub const TWITCH_MAX_CHANNELS: usize = 12;

/// One lightweight batched operation per configured login.
const TWITCH_GQL_QUERY: &str = "query($login:String!){user(login:$login){login displayName stream{id title viewersCount game{name}}}}";

/// Parsed live state for one configured Twitch channel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TwitchChannelStatus {
    pub login: String,
    pub display_name: String,
    pub is_live: bool,
    pub title: String,
    pub game_name: String,
    pub viewers: u64,
}

/// Normalizes a user-entered channel login to the Twitch rules `[a-z0-9_]{1,25}`.
pub fn normalize_twitch_channel(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches('#');
    if trimmed.is_empty() || trimmed.len() > 25 {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        .then_some(lower)
}

/// Normalizes, de-duplicates and caps a channel list at [`TWITCH_MAX_CHANNELS`].
pub fn normalize_twitch_channels<S: AsRef<str>>(channels: &[S]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(channels.len());
    for raw in channels {
        if let Some(login) = normalize_twitch_channel(raw.as_ref())
            && !out.iter().any(|existing| existing == &login)
        {
            out.push(login);
            if out.len() >= TWITCH_MAX_CHANNELS {
                break;
            }
        }
    }
    out
}

/// Reads the configured channels from the `TwitchChannels` setting value. Accepts
/// either a JSON array of logins or a single comma-separated string.
pub fn twitch_channels_from_value(value: Option<&serde_json::Value>) -> Vec<String> {
    let Some(value) = value else {
        return Vec::new();
    };
    match value {
        serde_json::Value::Array(items) => {
            let owned: Vec<String> = items
                .iter()
                .filter_map(|item| item.as_str())
                .map(str::to_owned)
                .collect();
            normalize_twitch_channels(&owned)
        }
        serde_json::Value::String(text) => {
            let parts: Vec<String> = text.split(',').map(str::to_owned).collect();
            normalize_twitch_channels(&parts)
        }
        _ => Vec::new(),
    }
}

/// Builds the batched GraphQL request body for the configured logins.
pub fn build_twitch_gql_body(channels: &[String]) -> String {
    let operations: Vec<serde_json::Value> = channels
        .iter()
        .map(|login| {
            serde_json::json!({
                "query": TWITCH_GQL_QUERY,
                "variables": { "login": login },
            })
        })
        .collect();
    serde_json::Value::Array(operations).to_string()
}

/// Sorts channels live-first, then by descending viewer count, then by login.
pub fn sort_twitch_live_first(channels: &mut [TwitchChannelStatus]) {
    channels.sort_by(|a, b| {
        b.is_live
            .cmp(&a.is_live)
            .then_with(|| b.viewers.cmp(&a.viewers))
            .then_with(|| a.login.cmp(&b.login))
    });
}

/// Parses a batched GraphQL response into channel statuses. `requested` supplies the
/// login for response entries whose `user.login` is null (renamed/unknown channel), so
/// a missing channel still appears as offline instead of silently disappearing.
pub fn parse_twitch_gql(body: &str, requested: &[String]) -> Vec<TwitchChannelStatus> {
    let root: serde_json::Value = match serde_json::from_str(body) {
        Ok(value) => value,
        Err(_) => return Vec::new(),
    };
    let entries: &[serde_json::Value] = match &root {
        serde_json::Value::Array(items) => items,
        serde_json::Value::Object(_) => std::slice::from_ref(&root),
        _ => return Vec::new(),
    };
    let mut out: Vec<TwitchChannelStatus> = Vec::with_capacity(requested.len());
    for (index, requested_login) in requested.iter().enumerate() {
        let user = entries
            .get(index)
            .and_then(|entry| entry.get("data"))
            .and_then(|data| data.get("user"))
            .filter(|user| !user.is_null());
        let Some(user) = user else {
            out.push(TwitchChannelStatus {
                login: requested_login.clone(),
                display_name: requested_login.clone(),
                ..Default::default()
            });
            continue;
        };
        let login = user
            .get("login")
            .and_then(|value| value.as_str())
            .and_then(normalize_twitch_channel)
            .unwrap_or_else(|| requested_login.clone());
        let display_name = user
            .get("displayName")
            .and_then(|value| value.as_str())
            .map(str::to_owned)
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| login.clone());
        let stream = user.get("stream").filter(|stream| !stream.is_null());
        let (is_live, title, game_name, viewers) = match stream {
            Some(stream) => (
                true,
                stream
                    .get("title")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .to_owned(),
                stream
                    .get("game")
                    .and_then(|game| game.get("name"))
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .to_owned(),
                stream
                    .get("viewersCount")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0),
            ),
            None => (false, String::new(), String::new(), 0),
        };
        out.push(TwitchChannelStatus {
            login,
            display_name,
            is_live,
            title,
            game_name,
            viewers,
        });
    }
    sort_twitch_live_first(&mut out);
    out
}

/// Compact viewer count (`12.4K`, `1.2M`, `987`).
pub fn format_twitch_viewers(viewers: u64) -> String {
    if viewers >= 1_000_000 {
        format!("{:.1}M", viewers as f64 / 1_000_000.0)
    } else if viewers >= 1_000 {
        format!("{:.1}K", viewers as f64 / 1_000.0)
    } else {
        viewers.to_string()
    }
}

/// Cached Twitch live state. Its contents stay empty until the widget is enabled and
/// configured, so a disabled widget never starts a thread, timer or HTTP request.
#[derive(Clone, Default)]
pub struct TwitchCache {
    pub channels: Vec<TwitchChannelStatus>,
    /// Normalized comma-joined login list this cache belongs to.
    pub requested_key: String,
    pub last_fetch: Option<Instant>,
    pub loading: bool,
    /// A non-empty error marker (localized in the flyout, not stored translated here).
    pub error: bool,
    /// Earliest automatic retry after a rate limit or failure.
    pub retry_at: Option<Instant>,
}

impl TwitchCache {
    pub fn live_count(&self) -> u16 {
        let count = self.channels.iter().filter(|c| c.is_live).count();
        u16::try_from(count).unwrap_or(u16::MAX)
    }

    pub fn live_channels(&self) -> impl Iterator<Item = &TwitchChannelStatus> {
        self.channels.iter().filter(|c| c.is_live)
    }

    pub fn offline_channels(&self) -> impl Iterator<Item = &TwitchChannelStatus> {
        self.channels.iter().filter(|c| !c.is_live)
    }
}

fn twitch_cache_key(channels: &[String]) -> String {
    channels.join(",")
}

/// Refreshes the Twitch cache off the UI thread. Returns immediately (touching no
/// network) while disabled/unconfigured, cooling down after a failure, or before the
/// three-minute polling interval elapses.
pub fn refresh_twitch(cache: &Arc<Mutex<TwitchCache>>, channels: &[String], force: bool) {
    refresh_twitch_with_spawner(cache, channels, force, |name, work| {
        std::thread::Builder::new()
            .name(name)
            .spawn(work)
            .map(|_| ())
    });
}

pub(crate) fn refresh_twitch_with_spawner<S>(
    cache: &Arc<Mutex<TwitchCache>>,
    channels: &[String],
    force: bool,
    spawn: S,
) where
    S: FnOnce(String, Box<dyn FnOnce() + Send + 'static>) -> std::io::Result<()>,
{
    let channels = normalize_twitch_channels(channels);
    if channels.is_empty() {
        if let Ok(mut guard) = cache.lock() {
            *guard = TwitchCache::default();
        }
        return;
    }
    let key = twitch_cache_key(&channels);
    let should = if let Ok(mut guard) = cache.lock() {
        let changed = guard.requested_key != key;
        if changed {
            guard.requested_key.clone_from(&key);
            guard.channels.clear();
            guard.last_fetch = None;
            guard.retry_at = None;
        }
        let now = Instant::now();
        let stale = guard
            .last_fetch
            .is_none_or(|at| at.elapsed().as_secs() >= TWITCH_POLL_SECS);
        let cooling = guard.retry_at.is_some_and(|at| now < at);
        if !guard.loading && !cooling && (force || stale || changed) {
            guard.loading = true;
            true
        } else {
            false
        }
    } else {
        false
    };
    if !should {
        return;
    }
    let worker_cache = Arc::clone(cache);
    let body = build_twitch_gql_body(&channels);
    let requested = channels.clone();
    let spawned = spawn(
        "opentaskbar-twitch".into(),
        Box::new(move || {
            let headers = [
                ("Client-Id", TWITCH_GQL_CLIENT_ID),
                ("Content-Type", "application/json"),
                ("Accept", "application/json"),
            ];
            let reply = winhttp_json(
                "POST",
                TWITCH_GQL_HOST,
                TWITCH_GQL_PATH,
                &headers,
                Some(&body),
            );
            let now = Instant::now();
            let mut parsed = None;
            let mut retry_after = None;
            let mut failed = true;
            if let Some((status, text, retry)) = reply {
                retry_after = retry;
                if status == 200 {
                    let statuses = parse_twitch_gql(&text, &requested);
                    if !statuses.is_empty() {
                        parsed = Some(statuses);
                        failed = false;
                    }
                }
            }
            if let Ok(mut guard) = worker_cache.lock() {
                // A different configured list started while this fetch was in flight:
                // never publish results that belong to the previous selection.
                if guard.requested_key != key {
                    guard.loading = false;
                    return;
                }
                guard.loading = false;
                guard.error = failed;
                if let Some(statuses) = parsed {
                    guard.channels = statuses;
                    guard.last_fetch = Some(now);
                    guard.retry_at = None;
                } else {
                    let backoff = retry_after.map_or(120, u64::from).clamp(30, 900);
                    guard.retry_at = Some(now + Duration::from_secs(backoff));
                }
            }
        }),
    )
    .is_ok();
    if !spawned && let Ok(mut guard) = cache.lock() {
        guard.loading = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_valid_logins_and_rejects_invalid() {
        assert_eq!(
            normalize_twitch_channel("  Elraenn "),
            Some("elraenn".to_owned())
        );
        assert_eq!(
            normalize_twitch_channel("#shroud"),
            Some("shroud".to_owned())
        );
        assert_eq!(
            normalize_twitch_channel("lirik_123"),
            Some("lirik_123".to_owned())
        );
        assert_eq!(normalize_twitch_channel("bad name"), None);
        assert_eq!(normalize_twitch_channel("toolonglogin_toolonglogins"), None);
        assert_eq!(normalize_twitch_channel(""), None);
    }

    #[test]
    fn normalizes_dedupes_and_caps_channel_lists() {
        let input = vec!["Elraenn", "shroud", "ELRAENN", "bad name", "lirik"];
        let out = normalize_twitch_channels(&input);
        assert_eq!(out, vec!["elraenn", "shroud", "lirik"]);
        let many: Vec<String> = (0..20).map(|i| format!("channel{i}")).collect();
        assert_eq!(normalize_twitch_channels(&many).len(), TWITCH_MAX_CHANNELS);
    }

    #[test]
    fn parses_comma_string_and_array_settings() {
        let string = serde_json::json!("elraenn, shroud ,lirik");
        assert_eq!(
            twitch_channels_from_value(Some(&string)),
            vec!["elraenn", "shroud", "lirik"]
        );
        let array = serde_json::json!(["elraenn", "Shroud", "bad name"]);
        assert_eq!(
            twitch_channels_from_value(Some(&array)),
            vec!["elraenn", "shroud"]
        );
        assert_eq!(twitch_channels_from_value(None), Vec::<String>::new());
    }

    #[test]
    fn parses_live_and_offline_channels_and_sorts_live_first() {
        let body = serde_json::json!([
            {
                "data": {
                    "user": {
                        "login": "offlinech",
                        "displayName": "OfflineCh",
                        "stream": null
                    }
                }
            },
            {
                "data": {
                    "user": {
                        "login": "livech",
                        "displayName": "LiveCh",
                        "stream": {
                            "id": "1",
                            "title": "Ranked grind",
                            "viewersCount": 12450,
                            "game": { "name": "Valorant" }
                        }
                    }
                }
            }
        ])
        .to_string();
        let requested = vec!["offlinech".to_owned(), "livech".to_owned()];
        let parsed = parse_twitch_gql(&body, &requested);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].login, "livech");
        assert!(parsed[0].is_live);
        assert_eq!(parsed[0].game_name, "Valorant");
        assert_eq!(parsed[0].viewers, 12450);
        assert_eq!(parsed[1].login, "offlinech");
        assert!(!parsed[1].is_live);
    }

    #[test]
    fn missing_user_still_reports_offline_channel() {
        let body = serde_json::json!([{ "data": { "user": null } }]).to_string();
        let requested = vec!["ghost".to_owned()];
        let parsed = parse_twitch_gql(&body, &requested);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].login, "ghost");
        assert!(!parsed[0].is_live);
    }

    #[test]
    fn sorts_by_descending_viewers_among_live_channels() {
        let mut channels = vec![
            TwitchChannelStatus {
                login: "a".into(),
                is_live: true,
                viewers: 10,
                ..Default::default()
            },
            TwitchChannelStatus {
                login: "b".into(),
                is_live: true,
                viewers: 500,
                ..Default::default()
            },
            TwitchChannelStatus {
                login: "c".into(),
                is_live: false,
                viewers: 0,
                ..Default::default()
            },
        ];
        sort_twitch_live_first(&mut channels);
        assert_eq!(
            channels
                .iter()
                .map(|c| c.login.as_str())
                .collect::<Vec<_>>(),
            vec!["b", "a", "c"]
        );
    }

    #[test]
    fn formats_viewer_counts_compactly() {
        assert_eq!(format_twitch_viewers(987), "987");
        assert_eq!(format_twitch_viewers(12_400), "12.4K");
        assert_eq!(format_twitch_viewers(1_200_000), "1.2M");
    }

    #[test]
    fn builds_one_batched_operation_per_login() {
        let body = build_twitch_gql_body(&["elraenn".to_owned(), "shroud".to_owned()]);
        let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
        let ops = parsed.as_array().unwrap();
        assert_eq!(ops.len(), 2);
        assert_eq!(ops[0]["variables"]["login"], "elraenn");
        assert_eq!(ops[1]["variables"]["login"], "shroud");
    }

    #[test]
    fn empty_channel_list_makes_no_request() {
        let cache = Arc::new(Mutex::new(TwitchCache::default()));
        let spawned = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = Arc::clone(&spawned);
        refresh_twitch_with_spawner(&cache, &[], true, move |_name, _work| {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        });
        assert!(!spawned.load(std::sync::atomic::Ordering::SeqCst));
        assert_eq!(
            cache.lock().unwrap().channels,
            Vec::<TwitchChannelStatus>::new()
        );
    }

    #[test]
    fn rejects_invalid_response_login_and_falls_back_to_requested() {
        let raw =
            r#"[{"data":{"user":{"login":"../evil?x=1","displayName":"Bad","stream":null}}}]"#;
        let parsed = parse_twitch_gql(raw, &["elraenn".to_owned()]);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].login, "elraenn");
    }

    #[test]
    fn forced_refresh_runs_immediately_after_a_successful_fetch() {
        let cache = Arc::new(Mutex::new(TwitchCache {
            requested_key: "elraenn".to_owned(),
            last_fetch: Some(Instant::now()),
            retry_at: None,
            ..Default::default()
        }));
        let spawned = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = Arc::clone(&spawned);
        refresh_twitch_with_spawner(
            &cache,
            &["elraenn".to_owned()],
            true,
            move |_name, _work| {
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            },
        );
        assert!(spawned.load(std::sync::atomic::Ordering::SeqCst));
    }
}
