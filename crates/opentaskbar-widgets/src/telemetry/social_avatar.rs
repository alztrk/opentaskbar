//! Bounded, asynchronous profile-avatar loading for the Twitch and Kick flyouts.
//!
//! The UI asks for a cached image while building a flyout. A cache miss is
//! downloaded on the shared worker pool; callers may supply a repaint callback.
//! Only the providers' image hosts are accepted, redirects are disabled, and
//! encoded/decoded image sizes are capped before the pixels enter the cache.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// Notification invoked on a worker after an avatar request is cached.
pub type SocialAvatarNotify = Arc<dyn Fn() + Send + Sync + 'static>;

/// 36×36 premultiplied BGRA pixels suitable for `opentaskbar-ui::FlyoutIcon`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SocialAvatarImage {
    pub width: u32,
    pub height: u32,
    pub bgra: Arc<[u8]>,
}

const MAX_URL_BYTES: usize = 512;
const MAX_IMAGE_BYTES: usize = 256 * 1024;
const MAX_IMAGE_DIMENSION: u32 = 1024;
const MAX_DECODE_BYTES: u64 = 8 * 1024 * 1024;
const AVATAR_SIDE: u32 = 36;
const MAX_CACHE_ENTRIES: usize = 64;
const MAX_PENDING_REQUESTS: usize = 16;
const MAX_NOTIFIERS_PER_REQUEST: usize = 8;
const AVATAR_TTL: Duration = Duration::from_hours(24);
const FAILED_TTL: Duration = Duration::from_mins(15);

struct CachedAvatar {
    image: Option<SocialAvatarImage>,
    expires_at: Instant,
    used: u64,
}

#[derive(Default)]
struct AvatarCache {
    entries: HashMap<String, CachedAvatar>,
    pending: HashMap<String, Vec<SocialAvatarNotify>>,
    tick: u64,
}

enum AvatarRequestState {
    Cached(Option<SocialAvatarImage>),
    Pending,
    Start,
    Rejected,
}

impl AvatarCache {
    fn request(
        &mut self,
        url: &str,
        notify: Option<SocialAvatarNotify>,
        now: Instant,
    ) -> AvatarRequestState {
        if self
            .entries
            .get(url)
            .is_some_and(|entry| entry.expires_at <= now)
        {
            self.entries.remove(url);
        }
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        if let Some(entry) = self.entries.get_mut(url) {
            entry.used = tick;
            return AvatarRequestState::Cached(entry.image.clone());
        }
        if let Some(listeners) = self.pending.get_mut(url) {
            if let Some(notify) = notify
                && listeners.len() < MAX_NOTIFIERS_PER_REQUEST
            {
                listeners.push(notify);
            }
            return AvatarRequestState::Pending;
        }
        if self.pending.len() >= MAX_PENDING_REQUESTS {
            return AvatarRequestState::Rejected;
        }
        self.pending
            .insert(url.to_owned(), notify.into_iter().collect());
        AvatarRequestState::Start
    }

    fn complete(
        &mut self,
        url: &str,
        image: Option<SocialAvatarImage>,
        now: Instant,
    ) -> Vec<SocialAvatarNotify> {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        let expires_at = now
            + if image.is_some() {
                AVATAR_TTL
            } else {
                FAILED_TTL
            };
        self.entries.insert(
            url.to_owned(),
            CachedAvatar {
                image,
                expires_at,
                used: tick,
            },
        );
        while self.entries.len() > MAX_CACHE_ENTRIES {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            self.entries.remove(&oldest);
        }
        self.pending.remove(url).unwrap_or_default()
    }
}

static AVATARS: OnceLock<Mutex<AvatarCache>> = OnceLock::new();

fn avatars() -> &'static Mutex<AvatarCache> {
    AVATARS.get_or_init(|| Mutex::new(AvatarCache::default()))
}

fn cache_lock() -> std::sync::MutexGuard<'static, AvatarCache> {
    avatars().lock().unwrap_or_else(PoisonError::into_inner)
}

/// Returns a decoded avatar when cached; otherwise schedules one bounded request.
///
/// The URL must point directly to an approved provider image host. Network access
/// is not started for invalid URLs, and failed requests are negatively cached to
/// avoid repeated requests during live flyout repaint.
#[must_use]
pub fn social_avatar_for_url(
    url: &str,
    notify: Option<SocialAvatarNotify>,
) -> Option<SocialAvatarImage> {
    let (host, path) = avatar_request_parts(url)?;
    let state = {
        let mut cache = cache_lock();
        cache.request(url, notify, Instant::now())
    };
    match state {
        AvatarRequestState::Cached(image) => return image,
        AvatarRequestState::Pending | AvatarRequestState::Rejected => return None,
        AvatarRequestState::Start => {}
    }

    let url_owned = url.to_owned();
    let host_owned = host.to_owned();
    let spawned = super::spawn_named(
        "opentaskbar-social-avatar".to_owned(),
        Box::new(move || {
            let image = fetch_social_avatar(&host_owned, &path);
            finish_request(&url_owned, image);
        }),
    );
    if spawned.is_err() {
        finish_request(url, None);
    }
    None
}

fn finish_request(url: &str, image: Option<SocialAvatarImage>) {
    let listeners = {
        let mut cache = cache_lock();
        cache.complete(url, image, Instant::now())
    };
    for notify in listeners {
        notify();
    }
}

fn avatar_request_parts(url: &str) -> Option<(&'static str, String)> {
    if url.len() > MAX_URL_BYTES
        || url
            .bytes()
            .any(|byte| byte <= 0x20 || byte == 0x7f || byte == b'\\')
    {
        return None;
    }
    let rest = url.strip_prefix("https://")?;
    let (authority, path) = rest.split_once('/')?;
    let host = if authority.eq_ignore_ascii_case("static-cdn.jtvnw.net") {
        "static-cdn.jtvnw.net"
    } else if authority.eq_ignore_ascii_case("files.kick.com") {
        "files.kick.com"
    } else {
        return None;
    };
    let request_target = path.split('#').next()?;
    let resource = request_target.split('?').next()?;
    if resource.split('/').any(|segment| {
        segment == "." || segment == ".." || segment.to_ascii_lowercase().contains("%2e")
    }) {
        return None;
    }
    (!resource.is_empty()).then(|| (host, format!("/{request_target}")))
}

#[cfg(windows)]
fn fetch_social_avatar(host: &str, path: &str) -> Option<SocialAvatarImage> {
    let headers = [("Accept", "image/png,image/jpeg")];
    let (status, bytes) = super::winhttp_get_bytes(host, path, MAX_IMAGE_BYTES, &headers)?;
    (status == 200)
        .then(|| decode_social_avatar(&bytes))
        .flatten()
}

#[cfg(not(windows))]
fn fetch_social_avatar(_host: &str, _path: &str) -> Option<SocialAvatarImage> {
    None
}

#[cfg(windows)]
fn decode_social_avatar(bytes: &[u8]) -> Option<SocialAvatarImage> {
    use std::io::Cursor;

    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let format = reader.format()?;
    if !matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg) {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    if decoded.width() == 0
        || decoded.height() == 0
        || decoded.width() > MAX_IMAGE_DIMENSION
        || decoded.height() > MAX_IMAGE_DIMENSION
    {
        return None;
    }

    let resized = decoded
        .resize_to_fill(
            AVATAR_SIDE,
            AVATAR_SIDE,
            image::imageops::FilterType::Lanczos3,
        )
        .to_rgba8();
    let radius_sq = (AVATAR_SIDE as f32 * 0.5).powi(2);
    let center = AVATAR_SIDE as f32 * 0.5;
    let mut bgra = Vec::with_capacity((AVATAR_SIDE * AVATAR_SIDE * 4) as usize);
    for (x, y, pixel) in resized.enumerate_pixels() {
        let dx = x as f32 + 0.5 - center;
        let dy = y as f32 + 0.5 - center;
        let alpha = if dx * dx + dy * dy <= radius_sq {
            pixel.0[3]
        } else {
            0
        };
        let premultiply = |channel: u8| ((u16::from(channel) * u16::from(alpha) + 127) / 255) as u8;
        bgra.extend_from_slice(&[
            premultiply(pixel.0[2]),
            premultiply(pixel.0[1]),
            premultiply(pixel.0[0]),
            alpha,
        ]);
    }
    Some(SocialAvatarImage {
        width: AVATAR_SIDE,
        height: AVATAR_SIDE,
        bgra: bgra.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use image::ImageEncoder as _;

    #[test]
    fn avatar_requests_accept_only_provider_hosts_and_safe_https_paths() {
        assert_eq!(
            avatar_request_parts(
                "https://static-cdn.jtvnw.net/jtv_user_pictures/abc.png?width=300#preview"
            ),
            Some((
                "static-cdn.jtvnw.net",
                "/jtv_user_pictures/abc.png?width=300".to_owned()
            ))
        );
        assert_eq!(
            avatar_request_parts("https://files.kick.com/images/user/abc/profile_pic/def"),
            Some((
                "files.kick.com",
                "/images/user/abc/profile_pic/def".to_owned()
            ))
        );
        for url in [
            "http://static-cdn.jtvnw.net/user.png",
            "https://evil.example/user.png",
            "https://files.kick.com:443/user.png",
            "https://user@files.kick.com/user.png",
            "https://files.kick.com/../user.png",
            "https://files.kick.com/user\\avatar.png",
        ] {
            assert_eq!(avatar_request_parts(url), None, "{url}");
        }
    }

    #[test]
    fn avatar_cache_deduplicates_pending_work_notifies_waiters_and_expires_failures() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let now = Instant::now();
        let mut cache = AvatarCache::default();
        let notified = Arc::new(AtomicUsize::new(0));
        let waiter: SocialAvatarNotify = {
            let notified = Arc::clone(&notified);
            Arc::new(move || {
                notified.fetch_add(1, Ordering::SeqCst);
            })
        };
        assert!(matches!(
            cache.request("avatar-a", Some(waiter.clone()), now),
            AvatarRequestState::Start
        ));
        assert!(matches!(
            cache.request("avatar-a", Some(waiter), now),
            AvatarRequestState::Pending
        ));
        let listeners = cache.complete("avatar-a", None, now);
        for notify in listeners {
            notify();
        }
        assert_eq!(notified.load(Ordering::SeqCst), 2);
        assert!(matches!(
            cache.request("avatar-a", None, now),
            AvatarRequestState::Cached(None)
        ));
        assert!(matches!(
            cache.request("avatar-a", None, now + FAILED_TTL),
            AvatarRequestState::Start
        ));
    }

    #[test]
    fn avatar_cache_bounds_pending_and_cached_entries() {
        let now = Instant::now();
        let mut cache = AvatarCache::default();
        for index in 0..MAX_PENDING_REQUESTS {
            assert!(matches!(
                cache.request(&format!("pending-{index}"), None, now),
                AvatarRequestState::Start
            ));
        }
        assert!(matches!(
            cache.request("pending-overflow", None, now),
            AvatarRequestState::Rejected
        ));

        for index in 0..=MAX_CACHE_ENTRIES {
            let key = format!("cached-{index}");
            cache.complete(&key, None, now);
        }
        assert_eq!(cache.entries.len(), MAX_CACHE_ENTRIES);
        assert!(!cache.entries.contains_key("cached-0"));
        assert!(cache.entries.contains_key("cached-64"));
    }

    #[cfg(windows)]
    #[test]
    fn avatar_decode_is_circular_bgra_bounded_and_transparent_outside_the_circle() {
        let source =
            image::RgbaImage::from_fn(48, 32, |x, y| image::Rgba([x as u8, y as u8, 200, 255]));
        let mut encoded = Vec::new();
        image::codecs::png::PngEncoder::new(&mut encoded)
            .write_image(
                source.as_raw(),
                source.width(),
                source.height(),
                image::ExtendedColorType::Rgba8,
            )
            .expect("encode deterministic test avatar");

        let decoded = decode_social_avatar(&encoded).expect("decode test avatar");
        assert_eq!((decoded.width, decoded.height), (AVATAR_SIDE, AVATAR_SIDE));
        assert_eq!(decoded.bgra.len(), (AVATAR_SIDE * AVATAR_SIDE * 4) as usize);
        assert_eq!(&decoded.bgra[0..4], &[0, 0, 0, 0]);
        let center = ((AVATAR_SIDE / 2 * AVATAR_SIDE + AVATAR_SIDE / 2) * 4) as usize;
        assert_eq!(decoded.bgra[center + 3], 255);
        assert_eq!(decode_social_avatar(b"GIF89a"), None);
        assert_eq!(decode_social_avatar(&vec![0; MAX_IMAGE_BYTES + 1]), None);

        let oversized = image::RgbaImage::from_pixel(
            MAX_IMAGE_DIMENSION + 1,
            1,
            image::Rgba([30, 20, 10, 255]),
        );
        let mut encoded_oversized = Vec::new();
        image::codecs::png::PngEncoder::new(&mut encoded_oversized)
            .write_image(
                oversized.as_raw(),
                oversized.width(),
                oversized.height(),
                image::ExtendedColorType::Rgba8,
            )
            .expect("encode oversized test dimensions");
        assert_eq!(decode_social_avatar(&encoded_oversized), None);
    }
}
