//! Widget icon resolution.
//!
//! An icon is data, not code. Resolution order (first hit wins):
//! 1. per-widget override in `settings.json` (`CustomWidgetIcons`),
//! 2. the active theme's `widgets/icons/pack.json`,
//! 3. an `icon.png` bundled in the widget's own data folder,
//! 4. the caller's default glyph.
//!
//! File I/O is cached so the 144 Hz dock render path never touches the disk.

use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, LazyLock, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use opentaskbar_core::paths;
use opentaskbar_core::settings::DockSettings;
use serde_json::Value;

use crate::design::widget_pack::parse_json_lenient;
use crate::dock::dcomp::WidgetIcon;

use super::catalog_ops::setting_value;

const MAX_ICON_DIMENSION: u32 = 256;
const MAX_DECODE_CACHE: usize = 64;
const MAX_ICON_CACHE: usize = 64;
const MAX_MANIFEST_BYTES: u64 = 128 * 1024;

struct CachedIcon {
    fingerprint: String,
    icon: WidgetIcon,
}

static ICON_CACHE: LazyLock<RwLock<HashMap<String, CachedIcon>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

struct DecodedIcon {
    modified: SystemTime,
    pixels: Arc<(u32, u32, Vec<u8>)>,
}

static DECODE_CACHE: LazyLock<RwLock<HashMap<PathBuf, DecodedIcon>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

/// Rejects ids that could escape their folder when used as a path component.
pub fn safe_id(id: &str) -> Option<&str> {
    let trimmed = id.trim();
    (!trimmed.is_empty()
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
    .then_some(trimmed)
}

/// Resolves a relative path inside `base`, rejecting absolute paths and `..`.
fn inside_dir(base: &Path, relative: &str) -> Option<PathBuf> {
    let normalized = relative.replace('\\', "/");
    let rel = Path::new(&normalized);
    if rel.is_absolute() || rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    let canonical_base = base.canonicalize().ok()?;
    let canonical = base.join(rel).canonicalize().ok()?;
    canonical.starts_with(&canonical_base).then_some(canonical)
}

/// An override string is either inline `StreamGeometry` path data or a PNG path.
pub(crate) fn icon_from_text(text: &str) -> Option<WidgetIcon> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with('M') || trimmed.starts_with('m') {
        return Some(WidgetIcon::PathData(trimmed.to_owned()));
    }
    let path = PathBuf::from(trimmed);
    let is_file = path.is_file();
    is_file.then_some(WidgetIcon::Asset(path))
}

fn lookup_key<'a>(object: &'a Value, key_widget: &str, id: &str) -> Option<&'a str> {
    object
        .as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key_widget) || k.eq_ignore_ascii_case(id))
        .and_then(|(_, v)| v.as_str())
}

/// Reads an icon mapping from a theme's `widgets/icons/pack.json`. `pathData`
/// wins over image files so a monochrome, theme-tinted glyph stays crisp.
fn icon_from_manifest(value: &Value, id: &str, dir: &Path) -> Option<WidgetIcon> {
    let key_widget = format!("widget:{id}");
    if let Some(data) = value
        .get("pathData")
        .and_then(|v| lookup_key(v, &key_widget, id))
    {
        return Some(WidgetIcon::PathData(data.to_owned()));
    }
    if let Some(relative) = value
        .get("icons")
        .and_then(|v| lookup_key(v, &key_widget, id))
    {
        return inside_dir(dir, relative).map(WidgetIcon::Asset);
    }
    None
}

fn user_override(settings: &DockSettings, id: &str) -> Option<String> {
    setting_value(settings, "CustomWidgetIcons")?
        .as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(id))
        .and_then(|(_, v)| v.as_str())
        .map(str::to_owned)
}

fn resolve_uncached(id: &str, settings: &DockSettings) -> Option<WidgetIcon> {
    if let Some(text) = user_override(settings, id)
        && let Some(icon) = icon_from_text(&text)
    {
        return Some(icon);
    }

    let safe = safe_id(id)?;
    let theme = settings.theme_pack.trim();
    if !theme.is_empty() {
        let dir = paths::theme_root()
            .join(theme)
            .join("widgets")
            .join("icons");
        if let Ok(meta) = fs::metadata(dir.join("pack.json"))
            && meta.len() <= MAX_MANIFEST_BYTES
            && let Ok(text) = fs::read_to_string(dir.join("pack.json"))
            && let Ok(value) = parse_json_lenient(&text)
            && let Some(icon) = icon_from_manifest(&value, safe, &dir)
        {
            return Some(icon);
        }
        if let Some(path) = inside_dir(&dir, &format!("{safe}.png")) {
            return Some(WidgetIcon::Asset(path));
        }
    }

    let own = paths::shared_app_data_dir()
        .join("Widgets")
        .join(safe)
        .join("icon.png");
    let is_file = own.is_file();
    is_file.then_some(WidgetIcon::Asset(own))
}

/// Modification time of the active theme's icon manifest. Part of the cache fingerprint so
/// editing `pack.json` (or reloading widgets) cannot keep serving a stale icon.
fn pack_fingerprint(settings: &DockSettings) -> String {
    let theme = settings.theme_pack.trim();
    if theme.is_empty() {
        return String::new();
    }
    paths::theme_root()
        .join(theme)
        .join("widgets")
        .join("icons")
        .join("pack.json")
        .metadata()
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or_else(String::new, |age| age.as_millis().to_string())
}

/// Resolves the icon for `id`, falling back to `default`. Cached on the settings
/// fingerprint so repeated `chip_spec()` calls during animation stay allocation-light.
pub fn resolve_widget_icon(id: &str, settings: &DockSettings, default: WidgetIcon) -> WidgetIcon {
    let fingerprint = format!(
        "{}|{}|{}",
        settings.theme_pack,
        user_override(settings, id).unwrap_or_default(),
        pack_fingerprint(settings)
    );
    if let Ok(cache) = ICON_CACHE.read()
        && let Some(cached) = cache.get(id)
        && cached.fingerprint == fingerprint
    {
        return cached.icon.clone();
    }
    let icon = resolve_uncached(id, settings).unwrap_or(default);
    if let Ok(mut cache) = ICON_CACHE.write() {
        if cache.len() >= MAX_ICON_CACHE
            && let Some(oldest) = cache.keys().next().cloned()
        {
            cache.remove(&oldest);
        }
        cache.insert(
            id.to_owned(),
            CachedIcon {
                fingerprint,
                icon: icon.clone(),
            },
        );
    }
    icon
}

/// Drops icon resolutions after a widget Reload / theme change. The decode cache stays:
/// it is keyed by path + modification time and invalidates its own entries lazily.
pub fn invalidate() {
    if let Ok(mut cache) = ICON_CACHE.write() {
        cache.clear();
    }
}

/// Decodes a PNG into premultiplied BGRA32 pixels for Direct2D upload. Results
/// are cached by path + modification time.
pub fn load_bgra(path: &Path) -> Option<Arc<(u32, u32, Vec<u8>)>> {
    let modified = fs::metadata(path).and_then(|m| m.modified()).ok()?;
    if let Ok(cache) = DECODE_CACHE.read()
        && let Some(cached) = cache.get(path)
        && cached.modified == modified
    {
        return Some(cached.pixels.clone());
    }

    let image = decode_icon_rgba(path)?;
    let decoded = rgba_to_premultiplied_bgra(image);
    if let Ok(mut cache) = DECODE_CACHE.write() {
        if cache.len() >= MAX_DECODE_CACHE {
            cache.clear();
        }
        cache.insert(
            path.to_path_buf(),
            DecodedIcon {
                modified,
                pixels: decoded.clone(),
            },
        );
    }
    Some(decoded)
}

/// Hard decoder allocation ceiling for widget icons (covers every format the `image` crate
/// may need for a [`MAX_ICON_DIMENSION`]-square source).
const ICON_MAX_ALLOC: u64 = 8 * 1024 * 1024;

/// Decodes a widget icon with the dimension limits applied *before* pixel data is read.
///
/// `image::open` decoded the whole file first, so an oversized `icon.png` (a stray screenshot,
/// or a hostile theme pack) allocated `w * h * 4` bytes before the [`MAX_ICON_DIMENSION`] check
/// could reject it — enough to abort the dock process on allocation failure.
fn decode_icon_rgba(path: &Path) -> Option<image::RgbaImage> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_ICON_DIMENSION);
    limits.max_image_height = Some(MAX_ICON_DIMENSION);
    limits.max_alloc = Some(ICON_MAX_ALLOC);
    let mut reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    reader.limits(limits);
    let image = reader.decode().ok()?.to_rgba8();
    let (w, h) = image.dimensions();
    (w != 0 && h != 0 && w <= MAX_ICON_DIMENSION && h <= MAX_ICON_DIMENSION).then_some(image)
}

fn rgba_to_premultiplied_bgra(image: image::RgbaImage) -> Arc<(u32, u32, Vec<u8>)> {
    let (w, h) = image.dimensions();
    let mut bgra = Vec::with_capacity(w as usize * h as usize * 4);
    for pixel in image.pixels() {
        let [r, g, b, a] = pixel.0;
        bgra.extend_from_slice(&[
            (u16::from(b) * u16::from(a) / 255) as u8,
            (u16::from(g) * u16::from(a) / 255) as u8,
            (u16::from(r) * u16::from(a) / 255) as u8,
            a,
        ]);
    }
    Arc::new((w, h, bgra))
}

/// Largest source edge (pixels) accepted *before* decoding SMTC artwork.
pub const ARTWORK_MAX_SOURCE_EDGE: u32 = 4096;
/// Largest source pixel count accepted before decoding (bounds the decoder allocation).
pub const ARTWORK_MAX_SOURCE_PIXELS: u64 = 12_000_000;
/// Decoded artwork is downsampled so neither edge exceeds this (covers 160 dip at 150% DPI).
pub const ARTWORK_MAX_EDGE: u32 = 256;
/// Hard decoder allocation ceiling handed to the `image` crate.
const ARTWORK_MAX_ALLOC: u64 = 96 * 1024 * 1024;

/// Pre-decode guard: rejects zero-sized, over-wide and over-budget images.
pub fn artwork_dimensions_ok(w: u32, h: u32) -> bool {
    w != 0
        && h != 0
        && w <= ARTWORK_MAX_SOURCE_EDGE
        && h <= ARTWORK_MAX_SOURCE_EDGE
        && u64::from(w) * u64::from(h) <= ARTWORK_MAX_SOURCE_PIXELS
}

/// Edge-capped target size preserving aspect ratio (never upscales, never zero).
pub fn artwork_target_size(w: u32, h: u32, max_edge: u32) -> (u32, u32) {
    let longest = w.max(h);
    if longest <= max_edge || longest == 0 {
        return (w.max(1), h.max(1));
    }
    let scale = f64::from(max_edge) / f64::from(longest);
    (
        ((f64::from(w) * scale).round() as u32).max(1),
        ((f64::from(h) * scale).round() as u32).max(1),
    )
}

/// Decodes untrusted in-memory artwork with strict pre-decode dimension/allocation bounds and
/// downsamples it to at most [`ARTWORK_MAX_EDGE`] on the long edge (premultiplied BGRA32).
pub fn decode_artwork_bounded(bytes: &[u8]) -> Option<Arc<(u32, u32, Vec<u8>)>> {
    use image::ImageDecoder;
    use std::io::Cursor;
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(ARTWORK_MAX_SOURCE_EDGE);
    limits.max_image_height = Some(ARTWORK_MAX_SOURCE_EDGE);
    limits.max_alloc = Some(ARTWORK_MAX_ALLOC);
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    if !artwork_dimensions_ok(w, h) {
        return None;
    }
    limits.reserve(decoder.total_bytes()).ok()?;
    decoder.set_limits(limits).ok()?;

    let mut img = image::DynamicImage::from_decoder(decoder).ok()?;
    let (tw, th) = artwork_target_size(w, h, ARTWORK_MAX_EDGE);
    if (tw, th) != (w, h) {
        img = img.thumbnail_exact(tw, th);
    }
    Some(rgba_to_premultiplied_bgra(img.into_rgba8()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::UNIX_EPOCH;

    #[test]
    fn artwork_dimension_guard_rejects_oversize_and_zero() {
        assert!(artwork_dimensions_ok(600, 600));
        assert!(artwork_dimensions_ok(4096, 2048));
        assert!(!artwork_dimensions_ok(0, 10));
        assert!(!artwork_dimensions_ok(4097, 10));
        assert!(!artwork_dimensions_ok(4096, 4096), "pixel budget exceeded");
    }

    #[test]
    fn artwork_target_size_caps_long_edge() {
        assert_eq!(artwork_target_size(1000, 500, 256), (256, 128));
        assert_eq!(artwork_target_size(100, 50, 256), (100, 50));
        assert_eq!(artwork_target_size(4000, 1, 256), (256, 1));
    }

    #[test]
    fn artwork_decode_downsamples_and_rejects_garbage() {
        let img = image::RgbaImage::from_pixel(600, 300, image::Rgba([10, 20, 30, 255]));
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let out = decode_artwork_bounded(&png).expect("valid png decodes");
        assert_eq!((out.0, out.1), (256, 128));
        assert_eq!(out.2.len(), 256 * 128 * 4);
        assert!(decode_artwork_bounded(b"not an image").is_none());
    }

    #[test]
    fn artwork_decode_rejects_oversized_image_header() {
        let img = image::RgbaImage::new(ARTWORK_MAX_SOURCE_EDGE + 1, 1);
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        assert!(decode_artwork_bounded(&png).is_none());
    }

    static TEST_UNIQUE: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "otb-icon-{tag}-{}-{}-{nanos}",
                std::process::id(),
                TEST_UNIQUE.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn safe_ids_reject_traversal() {
        assert_eq!(safe_id("usd-try"), Some("usd-try"));
        assert_eq!(safe_id(" Clock "), Some("Clock"));
        assert!(safe_id("../evil").is_none());
        assert!(safe_id("a/b").is_none());
        assert!(safe_id("").is_none());
    }

    #[test]
    fn relative_paths_cannot_escape_the_pack() {
        let temp = TempDir::new("paths");
        let base = temp.path();
        fs::create_dir_all(base.join("icons")).unwrap();
        let file = base.join("icon.png");
        let nested = base.join("icons").join("icon.png");
        fs::write(&file, b"not-a-real-png").unwrap();
        fs::write(&nested, b"not-a-real-png").unwrap();
        assert_eq!(
            inside_dir(base, "icon.png"),
            Some(fs::canonicalize(&file).unwrap())
        );
        assert_eq!(
            inside_dir(base, "icons\\icon.png"),
            Some(fs::canonicalize(&nested).unwrap())
        );
        assert!(inside_dir(base, "../secret.png").is_none());
        assert!(inside_dir(base, "C:\\secret.png").is_none());
    }

    #[test]
    fn path_data_wins_over_file_mapping() {
        let temp = TempDir::new("manifest");
        let dir = temp.path();
        fs::create_dir_all(dir).unwrap();
        let value: Value = serde_json::from_str(
            r#"{"icons":{"widget:clock":"icons/clock.png"},"pathData":{"widget:clock":"M0 0 L10 10 Z"}}"#,
        )
        .unwrap();
        assert_eq!(
            icon_from_manifest(&value, "clock", dir),
            Some(WidgetIcon::PathData("M0 0 L10 10 Z".to_owned()))
        );
    }

    #[test]
    fn inline_override_supports_path_data_and_files() {
        assert!(matches!(
            icon_from_text("M0 0 L24 24 Z"),
            Some(WidgetIcon::PathData(_))
        ));
        assert!(icon_from_text("").is_none());
        assert!(icon_from_text("C:\\missing\\icon.png").is_none());
        // The custom-widget icon hint goes through the same trim/parse path.
        assert!(matches!(
            icon_from_text("  M0 0 L24 24 Z  "),
            Some(WidgetIcon::PathData(_))
        ));
    }

    #[test]
    fn decode_artwork_downscales_oversized_smtc_thumbnails() {
        let img = image::RgbaImage::from_pixel(640, 360, image::Rgba([0x40, 0x80, 0xc0, 0xff]));
        let mut png_bytes = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(
                &mut std::io::Cursor::new(&mut png_bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        let decoded = decode_artwork_bounded(&png_bytes).expect("artwork should decode");
        assert!(decoded.0 <= ARTWORK_MAX_EDGE);
        assert!(decoded.1 <= ARTWORK_MAX_EDGE);
        assert_eq!(decoded.2.len(), (decoded.0 * decoded.1 * 4) as usize);
    }

    #[test]
    fn load_bgra_rejects_oversized_icons_before_decoding() {
        let temp = TempDir::new("icon-bounds");
        let small = temp.path().join("small.png");
        image::RgbaImage::from_pixel(32, 32, image::Rgba([1, 2, 3, 255]))
            .write_to(
                &mut fs::File::create(&small).expect("create small png"),
                image::ImageFormat::Png,
            )
            .expect("write small png");
        let decoded = load_bgra(&small).expect("32px icon decodes");
        assert_eq!((decoded.0, decoded.1), (32, 32));
        assert_eq!(decoded.2.len(), 32 * 32 * 4);

        // One pixel over the cap: the dimension limits must reject it without materializing
        // `w * h * 4` bytes of RGBA first.
        let huge = temp.path().join("huge.png");
        image::RgbaImage::from_pixel(
            MAX_ICON_DIMENSION + 1,
            MAX_ICON_DIMENSION + 1,
            image::Rgba([0, 0, 0, 255]),
        )
        .write_to(
            &mut fs::File::create(&huge).expect("create huge png"),
            image::ImageFormat::Png,
        )
        .expect("write huge png");
        assert!(
            load_bgra(&huge).is_none(),
            "icons wider or taller than MAX_ICON_DIMENSION must be rejected"
        );
    }

    #[test]
    fn invalidate_drops_cached_resolutions() {
        ICON_CACHE.write().unwrap().insert(
            "probe".to_owned(),
            CachedIcon {
                fingerprint: "stale".to_owned(),
                icon: WidgetIcon::Glyph(1),
            },
        );
        assert!(ICON_CACHE.read().unwrap().contains_key("probe"));
        invalidate();
        assert!(ICON_CACHE.read().unwrap().is_empty());
    }
}
