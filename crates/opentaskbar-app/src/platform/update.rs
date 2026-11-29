//! GitHub release lookup and in-place updates (`UpdateChecker.cs` parity).
//!
//! Release metadata and the binary itself are fetched with WinHTTP. Installation is
//! gated on a GitHub `sha256:` asset digest, file size, and the PE `MZ` magic before a
//! native updater replaces the running executable.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::http::{self, Proxy};

pub const REPOSITORY: &str = "alztrk/opentaskbar";
pub const RELEASES_PAGE: &str = "https://github.com/alztrk/opentaskbar/releases/latest";
/// Single source of truth for the shipped version (e.g. `0.3.5-dev` or `0.3.5-stable`).
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// User-facing version label shown in Settings → About and update status text.
pub const DISPLAY_VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));
const MAX_METADATA_BYTES: usize = 512 * 1024;
const MAX_PAYLOAD_BYTES: usize = 128 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub tag: String,
    pub url: String,
    pub download_url: Option<String>,
    pub size: Option<u64>,
    pub sha256: Option<String>,
}

fn format_display_version(tag: &str) -> String {
    let trimmed = tag.trim();
    let stripped = trimmed.trim_start_matches(['v', 'V']);
    if stripped.is_empty() {
        trimmed.to_owned()
    } else {
        format!("v{stripped}")
    }
}

fn version_parts(text: &str) -> Option<[u64; 4]> {
    let clean = text.trim().trim_start_matches(['v', 'V']);
    let clean = clean.split(['-', '+']).next().unwrap_or(clean);
    // Match `Version::parse`: more than four components is not a valid release.
    if clean.split('.').count() > 4 {
        return None;
    }
    let mut parts = [0u64; 4];
    for (index, part) in clean.split('.').take(4).enumerate() {
        parts[index] = part.parse().ok()?;
    }
    Some(parts)
}

fn is_newer_for(candidate: &str, current: Version) -> bool {
    Version::parse(candidate).is_some_and(|version| version.is_update_for(current))
}

/// Streams a GET response into `sink` and returns the HTTP status code.
///
/// Release binaries are ~10+ MB, so send/receive keep the full five-minute
/// budget while resolve/connect stay short. The shared core owns the WinHTTP
/// handles; only the caller-specific policy is configured here.
fn http_get<F: FnMut(&[u8])>(
    host: &str,
    path: &str,
    headers: &[(&str, &str)],
    sink: F,
) -> Option<u32> {
    let mut cfg = http::HttpCfg::new(format!("OpenTaskbar/{CURRENT_VERSION}"));
    cfg.timeouts = [5_000, 5_000, 300_000, 300_000];
    cfg.headers = headers
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();
    http::request(&cfg, host, path, "GET", sink)
}

fn select_asset<'a>(assets: &'a [Value], architecture: &str) -> Option<&'a Value> {
    let suffix = format!("-{architecture}.exe");
    let marker = format!("-win-{architecture}.");
    let mut first_exe = None;
    let mut legacy = None;
    let mut matching = None;
    for asset in assets {
        let Some(name) = asset.get("name").and_then(Value::as_str) else {
            continue;
        };
        if name.eq_ignore_ascii_case("OpenTaskbar.exe") && legacy.is_none() {
            legacy = Some(asset);
        }
        if !name.to_ascii_lowercase().ends_with(".exe") {
            continue;
        }
        if first_exe.is_none() {
            first_exe = Some(asset);
        }
        if matching.is_none()
            && (name.to_ascii_lowercase().ends_with(&suffix)
                || name.to_ascii_lowercase().contains(&marker))
        {
            matching = Some(asset);
        }
    }
    matching.or(legacy).or(first_exe)
}

fn parse_release_value(root: &Value, current: Version) -> Option<(Version, Release)> {
    if root.get("draft").and_then(Value::as_bool).unwrap_or(false) {
        return None;
    }
    let tag = root
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let parsed = Version::parse(&tag)?;
    if !parsed.is_update_for(current) {
        return None;
    }
    let url = root
        .get("html_url")
        .and_then(Value::as_str)
        .unwrap_or(RELEASES_PAGE)
        .to_owned();
    let architecture = if cfg!(target_arch = "x86_64") {
        "x64"
    } else {
        "x86"
    };
    let asset = root
        .get("assets")
        .and_then(Value::as_array)
        .and_then(|assets| select_asset(assets, architecture));
    Some((
        parsed,
        Release {
            version: format_display_version(&tag),
            tag,
            url,
            download_url: asset
                .and_then(|a| a.get("browser_download_url"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            size: asset.and_then(|a| a.get("size")).and_then(Value::as_u64),
            sha256: asset
                .and_then(|a| a.get("digest"))
                .and_then(Value::as_str)
                .map(str::to_owned),
        },
    ))
}

/// Parses a single GitHub release JSON document for a specific installed version.
pub fn parse_release_for(json: &str, current: Version) -> Option<Release> {
    let root: Value = serde_json::from_str(json).ok()?;
    parse_release_value(&root, current).map(|(_, release)| release)
}

/// Parses a GitHub `/releases` array and picks the highest eligible non-draft release.
pub fn parse_releases_list(json: &str, current: Version) -> Option<Release> {
    let items = serde_json::from_str::<Value>(json).ok()?;
    let array = items.as_array()?;
    array
        .iter()
        .filter_map(|item| parse_release_value(item, current))
        .max_by_key(|(version, _)| version.cmp_key())
        .map(|(_, release)| release)
}

/// Parses a GitHub release JSON document and returns it only when it is newer.
pub fn parse_release(json: &str) -> Option<Release> {
    parse_release_for(json, Version::current())
}

/// `Ok(None)` means up to date; `Err(())` means GitHub could not be reached.
///
/// Packaged/MSIX builds are intentionally short-circuited: their updates are
/// delivered by the Store, and `GetCurrentPackageFullName` reports success with
/// `ERROR_INSUFFICIENT_BUFFER (122)` on the length query.
pub fn find_newer() -> Result<Option<Release>, ()> {
    find_newer_packaged_guard()
}

/// Packaged-build guard used by `find_newer()`.
pub fn find_newer_packaged_guard() -> Result<Option<Release>, ()> {
    find_newer_with_packaged(!supports_in_app_updates())
}

/// Testable core of the packaged guard: a Store build always reports "no
/// update" without touching the network.
fn find_newer_with_packaged(packaged: bool) -> Result<Option<Release>, ()> {
    if packaged {
        return Ok(None);
    }
    find_newer_github()
}

fn find_newer_github() -> Result<Option<Release>, ()> {
    let current = Version::current();
    // Stable installs follow `/releases/latest` (prereleases excluded by GitHub).
    // Dev installs inspect recent releases so they receive both newer `-dev`
    // prereleases and graduation to `-stable`.
    let endpoint = if current.channel == ReleaseChannel::Stable {
        format!("/repos/{REPOSITORY}/releases/latest")
    } else {
        format!("/repos/{REPOSITORY}/releases?per_page=20")
    };
    let mut body = Vec::new();
    let status = http_get(
        "api.github.com",
        &endpoint,
        &[
            ("User-Agent", &format!("OpenTaskbar/{CURRENT_VERSION}")),
            ("Accept", "application/vnd.github+json"),
        ],
        |chunk| {
            if body.len() < MAX_METADATA_BYTES {
                let remaining = MAX_METADATA_BYTES - body.len();
                body.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
            }
        },
    )
    .ok_or(())?;
    if !(200..300).contains(&status) {
        return Err(());
    }
    let json = String::from_utf8(body).map_err(|_| ())?;
    if current.channel == ReleaseChannel::Stable {
        Ok(parse_release_for(&json, current))
    } else {
        Ok(parse_releases_list(&json, current))
    }
}

fn valid_digest(digest: Option<&str>) -> bool {
    is_valid_sha256_digest(digest)
}

fn escape_batch(value: &str) -> Result<String, &'static str> {
    escape_batch_value(value).map_err(|_| "ErrorUpdatePath")
}

/// Constant-time digest comparison: the number of compared bytes never depends
/// on where the first mismatch occurs.
pub fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut difference = 0u8;
    for (a, b) in left.iter().zip(right) {
        difference |= a ^ b;
    }
    difference == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_newer_release_and_selects_arch_asset() {
        let json = r#"{
          "tag_name":"v0.4.1-stable",
          "html_url":"https://github.com/alztrk/opentaskbar/releases/tag/v0.4.1-stable",
          "assets":[
            {"name":"OpenTaskbar-x86.exe","browser_download_url":"https://x/86.exe","size":123,"digest":"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
            {"name":"OpenTaskbar-x64.exe","browser_download_url":"https://x/64.exe","size":456,"digest":"sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}
          ]
        }"#;
        let release = parse_release(json).unwrap();
        assert_eq!(release.version, "v0.4.1-stable");
        assert_eq!(release.tag, "v0.4.1-stable");
        let expected = if cfg!(target_arch = "x86_64") {
            "https://x/64.exe"
        } else {
            "https://x/86.exe"
        };
        assert_eq!(release.download_url.as_deref(), Some(expected));
    }

    #[test]
    fn channel_upgrade_rules_and_legacy_compatibility() {
        let dev = Version::parse("v0.3.5-dev").unwrap();
        let dev2 = Version::parse("v0.3.5-dev.2").unwrap();
        let stable = Version::parse("v0.3.5-stable").unwrap();
        let legacy = Version::parse("v0.3.5").unwrap();
        let legacy_old = Version::parse("v0.3.4").unwrap();
        let next_dev = Version::parse("v0.3.6-dev").unwrap();
        let next_stable = Version::parse("v0.3.6-stable").unwrap();

        assert_eq!(stable, legacy);
        assert!(dev2.is_update_for(dev));
        assert!(stable.is_update_for(dev));
        assert!(stable.is_update_for(dev2));
        assert!(next_dev.is_update_for(dev));
        assert!(!legacy_old.is_update_for(dev));
        assert!(!dev.is_update_for(dev));

        // Stable installs never switch to dev prereleases, even for a higher base version.
        assert!(!dev.is_update_for(stable));
        assert!(!next_dev.is_update_for(stable));
        assert!(!legacy.is_update_for(stable));
        assert!(next_stable.is_update_for(stable));
        assert!(stable.is_update_for(legacy_old));
        assert!(is_newer_for("v0.3.5-stable", dev));
        assert!(!is_newer_for("v0.3.6-dev", stable));
    }

    #[test]
    fn dev_release_list_skips_drafts_and_picks_highest_candidate() {
        let current_dev = Version::parse("v0.3.5-dev").unwrap();
        let list = r#"[
          {"tag_name":"v0.3.7-dev","draft":true,"prerelease":true},
          {"tag_name":"v0.3.5-dev","draft":false,"prerelease":true},
          {"tag_name":"v0.3.5-stable","draft":false,"prerelease":false,"html_url":"https://example.com/stable"},
          {"tag_name":"v0.3.6-dev","draft":false,"prerelease":true,"html_url":"https://example.com/dev"}
        ]"#;
        let release = parse_releases_list(list, current_dev).unwrap();
        assert_eq!(release.version, "v0.3.6-dev");

        // Same list when only v0.3.5-stable is newer than v0.3.5-dev.
        let graduate = r#"[
          {"tag_name":"v0.3.5-stable","draft":false,"prerelease":false},
          {"tag_name":"v0.3.5-dev","draft":false,"prerelease":true}
        ]"#;
        let grad_release = parse_releases_list(graduate, current_dev).unwrap();
        assert_eq!(grad_release.version, "v0.3.5-stable");

        // Stable install ignores dev entries even if passed a list.
        let current_stable = Version::parse("v0.3.5-stable").unwrap();
        assert!(parse_releases_list(list, current_stable).is_none());
    }

    #[test]
    fn ignores_older_or_invalid_versions() {
        assert!(parse_release(r#"{"tag_name":"v0.1.0"}"#).is_none());
        assert!(parse_release(r#"{"tag_name":"v0.3.5-"}"#).is_none());
        assert!(parse_release(r#"{"tag_name":"nightly"}"#).is_none());
    }

    #[test]
    fn rejects_invalid_digests_and_batch_values() {
        assert!(!valid_digest(Some("sha256:abc")));
        assert!(!valid_digest(None));
        assert!(valid_digest(Some(
            "sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
        )));
        assert_eq!(
            escape_batch("C:\\path\\100%\\app.exe").unwrap(),
            "C:\\path\\100%%\\app.exe"
        );
        assert!(escape_batch("bad\"quote").is_err());
    }
}

// ---- reference update-checker parity (WS-F) ----

pub const USER_AGENT: &str = "OpenTaskbar";

/// GitHub releases page (WS-F helper; `RELEASES_PAGE` is the canonical constant).
pub fn releases_page() -> String {
    format!("https://github.com/{REPOSITORY}/releases/latest")
}

/// Release channel derived from the tag suffix (`-dev`, `-dev.N`, `-stable`, or legacy unsuffixed).
///
/// Ordering guarantees `Dev(0) < Dev(N) < Prerelease(_) < Stable` for identical numeric versions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum ReleaseChannel {
    /// Development channel (`-dev` or `-dev.N`).
    Dev(u32),
    /// Legacy prerelease suffixes such as `-beta.1` or `-rc.1`.
    Prerelease(u32),
    /// Stable channel (`-stable` or legacy unsuffixed tags such as `v0.3.4`).
    #[default]
    Stable,
}

impl ReleaseChannel {
    fn parse(suffix: Option<&str>) -> Option<Self> {
        let Some(raw) = suffix else {
            return Some(Self::Stable);
        };
        let clean = raw.split('+').next().unwrap_or(raw).trim();
        if clean.is_empty() {
            return None;
        }
        let lower = clean.to_ascii_lowercase();
        if lower == "stable" {
            return Some(Self::Stable);
        }
        if lower == "dev" {
            return Some(Self::Dev(0));
        }
        if let Some(rest) = lower.strip_prefix("dev.") {
            let seq = rest.parse::<u32>().ok()?;
            return Some(Self::Dev(seq));
        }
        let seq = lower
            .rsplit('.')
            .next()
            .and_then(|part| part.parse::<u32>().ok())
            .unwrap_or(0);
        Some(Self::Prerelease(seq))
    }
}

/// Semver-like version with channel awareness and legacy unsuffixed compatibility.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub build: u32,
    pub revision: u32,
    pub channel: ReleaseChannel,
}

impl Version {
    pub fn parse(tag: &str) -> Option<Self> {
        let trimmed = tag.trim().trim_start_matches(['v', 'V']);
        let without_meta = trimmed.split('+').next().unwrap_or(trimmed);
        let (numeric, suffix) = match without_meta.split_once('-') {
            Some((num, pre)) => (num, Some(pre)),
            None => (without_meta, None),
        };
        let channel = ReleaseChannel::parse(suffix)?;
        let parts: Vec<u32> = numeric
            .split('.')
            .map(|part| part.parse::<u32>().ok())
            .collect::<Option<Vec<_>>>()?;
        if parts.is_empty() || parts.len() > 4 {
            return None;
        }
        Some(Self {
            major: parts[0],
            minor: *parts.get(1).unwrap_or(&0),
            build: *parts.get(2).unwrap_or(&0),
            revision: *parts.get(3).unwrap_or(&0),
            channel,
        })
    }

    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).unwrap_or_default()
    }

    pub fn padded(self) -> (u32, u32, u32, u32) {
        (self.major, self.minor, self.build, self.revision)
    }

    pub fn cmp_key(self) -> (u32, u32, u32, u32, ReleaseChannel) {
        (
            self.major,
            self.minor,
            self.build,
            self.revision,
            self.channel,
        )
    }

    /// Returns `true` when `self` is a valid upgrade over `current`.
    /// Stable installs only accept stable releases; dev installs accept both newer dev and stable.
    pub fn is_update_for(self, current: Self) -> bool {
        if current.channel == ReleaseChannel::Stable && self.channel != ReleaseChannel::Stable {
            return false;
        }
        self.cmp_key() > current.cmp_key()
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.revision == 0 {
            write!(f, "{}.{}.{}", self.major, self.minor, self.build)?;
        } else {
            write!(
                f,
                "{}.{}.{}.{}",
                self.major, self.minor, self.build, self.revision
            )?;
        }
        match self.channel {
            ReleaseChannel::Dev(0) => f.write_str("-dev"),
            ReleaseChannel::Dev(n) => write!(f, "-dev.{n}"),
            ReleaseChannel::Prerelease(0) => f.write_str("-pre"),
            ReleaseChannel::Prerelease(n) => write!(f, "-pre.{n}"),
            ReleaseChannel::Stable => f.write_str("-stable"),
        }
    }
}

/// `Release` view: the same release with a parsed [`Version`] and an `i64` size.
///
/// The canonical [`Release`] keeps the String version consumed by the settings UI; use
/// `Release::from(detailed)` (or [`DetailedRelease`]) for the typed WS-F shape.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetailedRelease {
    pub version: Version,
    pub tag: String,
    pub url: String,
    pub download_url: Option<String>,
    pub size: Option<i64>,
    pub sha256: Option<String>,
}

/// Builds the typed release shape from the canonical release used by the UI.
impl From<&Release> for DetailedRelease {
    fn from(release: &Release) -> Self {
        Self {
            version: Version::parse(&release.version).unwrap_or_default(),
            tag: release.tag.clone(),
            url: release.url.clone(),
            download_url: release.download_url.clone(),
            size: release.size.map(|value| value as i64),
            sha256: release.sha256.clone(),
        }
    }
}

impl Release {
    /// Typed view of the canonical String version.
    pub fn version_struct(&self) -> Option<Version> {
        Version::parse(&self.version)
    }

    /// WS-F comparison against a parsed current version.
    pub fn is_newer_than(&self, current: Version) -> bool {
        self.version_struct()
            .is_some_and(|version| version.is_update_for(current))
    }
}

impl DetailedRelease {
    pub fn is_newer_than(&self, current: Version) -> bool {
        self.version.is_update_for(current)
    }
}

impl From<DetailedRelease> for Release {
    fn from(value: DetailedRelease) -> Self {
        Self {
            version: format_display_version(&value.tag),
            tag: value.tag,
            url: value.url,
            download_url: value.download_url,
            size: value.size.map(|size| size.max(0) as u64),
            sha256: value.sha256,
        }
    }
}

/// `GetCurrentPackageFullName` status codes used by the packaged guard.
pub const ERROR_SUCCESS_I32: i32 = 0;
/// Returned with a null buffer when the caller *is* packaged: the buffer is too
/// small, but the length query itself succeeded. Treating this as "unpackaged"
/// was the original bug that let Store builds run the GitHub updater.
pub const ERROR_INSUFFICIENT_BUFFER_I32: i32 = 122;
/// `APPMODEL_ERROR_NO_PACKAGE`: the caller is a portable build.
pub const APPMODEL_ERROR_NO_PACKAGE_I32: i32 = 15700;

/// Pure classifier for the `GetCurrentPackageFullName` status code.
pub fn status_means_packaged(status: i32) -> bool {
    status == ERROR_SUCCESS_I32 || status == ERROR_INSUFFICIENT_BUFFER_I32
}

/// Detects an MSIX/Store install via `GetCurrentPackageFullName` (kernel32, dynamically loaded).
pub fn is_packaged() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        let kernel = "kernel32.dll\0".encode_utf16().collect::<Vec<_>>();
        let function = b"GetCurrentPackageFullName\0";
        // SAFETY: kernel32 is loaded for the lifetime of the process; the
        // function pointer signature matches GetCurrentPackageFullName(UINT32*, PWSTR).
        unsafe {
            let module = GetModuleHandleW(kernel.as_ptr());
            if module.is_null() {
                return false;
            }
            let Some(address) = GetProcAddress(module, function.as_ptr().cast()) else {
                return false;
            };
            let get: unsafe extern "system" fn(*mut u32, *mut u16) -> i32 =
                std::mem::transmute(address);
            let mut length: u32 = 0;
            // With a null buffer a packaged process gets 122 (ERROR_INSUFFICIENT_BUFFER),
            // while a portable process gets 15700 (APPMODEL_ERROR_NO_PACKAGE).
            status_means_packaged(get(&mut length, std::ptr::null_mut()))
        }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Store-managed installs have no in-app updater.
pub fn supports_in_app_updates() -> bool {
    !is_packaged()
}

fn architecture() -> &'static str {
    if cfg!(target_pointer_width = "64") {
        "x64"
    } else {
        "x86"
    }
}

/// Parses a GitHub `releases/latest` response; returns `None` when not newer.
pub fn parse_release_detailed(
    json: &str,
    current: Version,
    arch: Option<&str>,
) -> Option<DetailedRelease> {
    let root: Value = serde_json::from_str(json).ok()?;
    let tag = root
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let version = Version::parse(&tag)?;
    let url = root
        .get("html_url")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(releases_page);
    let (download_url, size, sha256) = root
        .get("assets")
        .and_then(Value::as_array)
        .and_then(|assets| select_asset(assets, arch.unwrap_or(architecture())))
        .map(|asset| {
            (
                asset
                    .get("browser_download_url")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                asset.get("size").and_then(Value::as_i64),
                asset
                    .get("digest")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            )
        })
        .unwrap_or((None, None, None));
    let release = DetailedRelease {
        version,
        tag,
        url,
        download_url,
        size,
        sha256,
    };
    release.is_newer_than(current).then_some(release)
}

/// Running executable path, with a fallback to the current process module path.
pub fn get_executable_path() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .filter(|path| path.is_file())
        .or_else(|| {
            #[cfg(windows)]
            {
                use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
                let mut buffer = [0u16; 32768];
                // SAFETY: the buffer is large enough for any Windows path; null handle means self.
                let len = unsafe {
                    GetModuleFileNameW(
                        std::ptr::null_mut(),
                        buffer.as_mut_ptr(),
                        buffer.len() as u32,
                    )
                } as usize;
                if len > 0 && len < buffer.len() {
                    let path = PathBuf::from(String::from_utf16_lossy(&buffer[..len]));
                    path.is_file().then_some(path)
                } else {
                    None
                }
            }
            #[cfg(not(windows))]
            {
                None
            }
        })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateOutcome {
    pub success: bool,
    pub error_key: Option<&'static str>,
    pub http_status: Option<i32>,
}

impl UpdateOutcome {
    fn failure(error_key: &'static str, http_status: Option<i32>) -> Self {
        Self {
            success: false,
            error_key: Some(error_key),
            http_status,
        }
    }
}

/// Downloads, verifies, and applies an update using the embedded native `OpenTaskbarUpdater.exe`.
///
/// Elevates via UAC only when the target folder is not writable by the current user.
pub fn apply_in_place(release: &DetailedRelease) -> UpdateOutcome {
    apply_update(release, false, false)
}

/// Downloads and applies an update, forcing elevation via `ShellExecuteW("runas")`.
pub fn apply_with_elevation(release: &DetailedRelease) -> UpdateOutcome {
    apply_update(release, true, false)
}

/// Starts the lightweight background update watcher thread (0% idle CPU).
///
/// Checks shortly after startup and every 4 hours thereafter while `CheckUpdates` is enabled.
/// When a newer release is found:
/// - if `AutoUpdate` is enabled: downloads, verifies SHA-256 + PE header, and hands off to
///   `OpenTaskbarUpdater.exe` which gracefully closes the app, swaps the binary with `.bak`
///   rollback protection, and launches the new version;
/// - otherwise: displays a single deduplicated Action Center toast notification.
pub fn start_background_watcher() {
    if !supports_in_app_updates() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("opentaskbar-updater".into())
        .spawn(|| {
            use std::time::Duration;
            // Let the dock settle on startup before hitting the network.
            std::thread::sleep(Duration::from_secs(15));
            let mut last_notified_tag: Option<String> = None;
            loop {
                let settings = opentaskbar_core::settings::try_load_from(
                    &opentaskbar_core::paths::settings_path(),
                )
                .ok();
                let check_updates = settings.as_ref().is_none_or(|s| s.check_updates);
                if check_updates && let Ok(Some(release)) = find_newer() {
                    if settings.is_some_and(|settings| settings.auto_update) {
                        opentaskbar_core::log::info(format!(
                            "Auto-update found {}, downloading and verifying...",
                            release.version
                        ));
                        let outcome = apply_update(&DetailedRelease::from(&release), false, true);
                        if outcome.success {
                            opentaskbar_core::log::info(format!(
                                "Native updater launched for {}; waiting for clean shutdown.",
                                release.version
                            ));
                            std::thread::sleep(Duration::from_secs(4 * 60 * 60));
                            continue;
                        }
                        opentaskbar_core::log::warn(format!(
                            "Auto-update for {} failed ({:?}); will notify user.",
                            release.version, outcome.error_key
                        ));
                    }
                    if last_notified_tag.as_deref() != Some(release.tag.as_str()) {
                        let title = opentaskbar_core::i18n::t("UpdateAvailableTitle");
                        let body =
                            opentaskbar_core::i18n::t_fmt("UpdateToastBody", &[&release.version]);
                        let action =
                            opentaskbar_core::i18n::t_fmt("UpdateDownload", &[&release.version]);
                        super::toast::show_update_toast(&title, &body, &action, &release.url);
                        last_notified_tag = Some(release.tag);
                    }
                }
                std::thread::sleep(Duration::from_secs(4 * 60 * 60));
            }
        });
}

fn apply_update(
    release: &DetailedRelease,
    force_elevation: bool,
    automatic: bool,
) -> UpdateOutcome {
    if !supports_in_app_updates() {
        return UpdateOutcome::failure("UpdateFailed", None);
    }
    let Some(target) = get_executable_path() else {
        return UpdateOutcome::failure("ErrorUpdatePath", None);
    };
    let Some(url) = release.download_url.as_deref() else {
        #[cfg(windows)]
        if !automatic {
            let page = super::win32_helpers::wide(RELEASES_PAGE);
            // SAFETY: the URL is a NUL-terminated HTTPS constant. The shell opens it as a URL.
            unsafe {
                windows_sys::Win32::UI::Shell::ShellExecuteW(
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    page.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    1, // SW_SHOWNORMAL
                );
            }
        }
        return UpdateOutcome::failure("ErrorUpdateBinaryMissing", None);
    };
    if !is_valid_sha256_digest(release.sha256.as_deref()) {
        return UpdateOutcome::failure("ErrorUpdateExecutableInvalid", None);
    }

    let (status, bytes) = match http_get_detailed(url, release.size) {
        Ok(result) => result,
        Err(_) => return UpdateOutcome::failure("ErrorUpdateFailed", None),
    };
    if !(200..300).contains(&status) {
        return UpdateOutcome::failure("ErrorUpdateHttp", Some(i32::from(status)));
    }
    if bytes.len() < 1_000_000 {
        return UpdateOutcome::failure("ErrorUpdateSizeInvalid", None);
    }
    if release
        .size
        .is_some_and(|expected| expected > 0 && bytes.len() as i64 != expected)
    {
        return UpdateOutcome::failure("ErrorUpdateSizeMismatch", None);
    }
    if bytes.len() < 2 || bytes[0] != b'M' || bytes[1] != b'Z' {
        return UpdateOutcome::failure("ErrorUpdateExecutableInvalid", None);
    }
    let Some(expected) = release.sha256.as_deref().and_then(|value| value.get(7..)) else {
        return UpdateOutcome::failure("ErrorUpdateExecutableInvalid", None);
    };
    let expected_bytes = (0..expected.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&expected[i..i + 2], 16))
        .collect::<Result<Vec<_>, _>>();
    if expected_bytes
        .map(|expected| !constant_time_eq(&sha256(&bytes), &expected))
        .unwrap_or(true)
    {
        return UpdateOutcome::failure("ErrorUpdateExecutableInvalid", None);
    }

    // Opting out while the download was in progress must also cancel the install.
    if automatic
        && !opentaskbar_core::settings::try_load_from(&opentaskbar_core::paths::settings_path())
            .is_ok_and(|settings| settings.check_updates && settings.auto_update)
    {
        return UpdateOutcome::failure("ErrorUpdateFailed", None);
    }
    if !stage_and_launch_updater(&bytes, expected, &target, force_elevation) {
        return UpdateOutcome::failure("ErrorUpdateFailed", None);
    }
    UpdateOutcome {
        success: true,
        error_key: None,
        http_status: None,
    }
}

pub fn is_valid_sha256_digest(digest: Option<&str>) -> bool {
    match digest {
        Some(value) => {
            value.len() == 71
                && value
                    .get(..7)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("sha256:"))
                && value
                    .get(7..)
                    .is_some_and(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
        }
        None => false,
    }
}

/// Rejects control characters, quotes and newlines in batch paths (`EscapeBatchValue`).
pub fn escape_batch_value(value: &str) -> Result<String, &'static str> {
    if value.trim().is_empty() {
        return Err("Updater path must not be empty.");
    }
    if value
        .chars()
        .any(|c| c.is_control() || matches!(c, '\r' | '\n' | '"' | '\0'))
    {
        return Err("Updater path contains unsupported control or quote characters.");
    }
    Ok(value.replace('%', "%%"))
}

/// `GenerateUpdaterScript`: no BOM (a BOM corrupts `@echo off` on line 1).
pub fn generate_updater_script(temp_exe: &Path, target_exe: &Path) -> Result<String, &'static str> {
    let src = escape_batch_value(temp_exe.to_string_lossy().as_ref())?;
    let dst = escape_batch_value(target_exe.to_string_lossy().as_ref())?;
    Ok([
        "@echo off",
        "chcp 65001 >nul",
        &format!("set \"SRC={src}\""),
        &format!("set \"DST={dst}\""),
        "set ATTEMPTS=0",
        ":wait_loop",
        "timeout /t 1 /nobreak >nul",
        "copy /y \"%SRC%\" \"%DST%\" >nul 2>&1",
        "if not errorlevel 1 if exist \"%DST%\" goto launch",
        "set /a ATTEMPTS+=1",
        "if %ATTEMPTS% lss 30 goto wait_loop",
        "goto cleanup",
        "",
        ":launch",
        "del /f /q \"%SRC%\" >nul 2>&1",
        "start \"\" \"%DST%\"",
        "",
        ":cleanup",
        "del /f /q \"%~f0\" >nul 2>&1",
        "",
    ]
    .join("\r\n"))
}

/// Writes the batch script as plain UTF-8 bytes (no BOM: a BOM breaks `@echo off` on line 1).
pub fn write_updater_script(
    path: &Path,
    temp_exe: &Path,
    target_exe: &Path,
) -> Result<(), &'static str> {
    let script = generate_updater_script(temp_exe, target_exe)?;
    fs::write(path, script).map_err(|_| "ErrorUpdateFailed")
}

#[cfg(windows)]
fn is_directory_writable(dir: &Path, nonce: &str) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;

    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(dir.join(format!(".opentaskbar-update-{nonce}.tmp")))
        .is_ok()
}

#[cfg(windows)]
const UPDATER_BYTES: &[u8] = include_bytes!(env!("OT_UPDATER_EXE"));

#[cfg(windows)]
fn create_update_dir() -> std::io::Result<PathBuf> {
    // SAFETY: CoCreateGuid has no preconditions and does not require a COM apartment.
    let nonce =
        unsafe { windows::Win32::System::Com::CoCreateGuid() }.map_err(std::io::Error::other)?;
    let dir = std::env::temp_dir().join(format!("OpenTaskbar-update-{nonce:?}"));
    fs::create_dir(&dir)?;
    Ok(dir)
}

#[cfg(windows)]
fn write_new_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;

    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(windows)]
fn stage_and_launch_updater(
    bytes: &[u8],
    digest: &str,
    target: &Path,
    force_elevation: bool,
) -> bool {
    let Ok(dir) = create_update_dir() else {
        return false;
    };
    let updater_exe = dir.join("OpenTaskbarUpdater.exe");
    let payload = dir.join("payload.exe");
    let spawned = write_new_file(&payload, bytes).is_ok()
        && write_new_file(&updater_exe, UPDATER_BYTES).is_ok()
        && launch_updater(&updater_exe, &payload, target, digest, force_elevation);
    if !spawned {
        let _ = fs::remove_file(updater_exe);
        let _ = fs::remove_file(payload);
        let _ = fs::remove_dir(dir);
    }
    spawned
}

#[cfg(not(windows))]
fn stage_and_launch_updater(_: &[u8], _: &str, _: &Path, _: bool) -> bool {
    false
}

/// Discovers the running dock process PID (via its `OpenTaskBarDock` top-level window) so an
/// update triggered from `--settings` still closes the dock cleanly before replacing the binary.
#[cfg(windows)]
fn find_dock_pid() -> u32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
    let class: Vec<u16> = "OpenTaskBarDock\0".encode_utf16().collect();
    // SAFETY: null-terminated UTF-16 class name; null window title matches any title.
    let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
    if hwnd.is_null() {
        return std::process::id();
    }
    let mut pid: u32 = 0;
    // SAFETY: valid HWND returned by FindWindowW.
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid != 0 { pid } else { std::process::id() }
}

/// Builds the command-line arguments consumed by `tools/updater/updater.c`.
pub fn build_updater_args(
    dock_pid: u32,
    settings_pid: Option<u32>,
    temp_exe: &Path,
    target_exe: &Path,
    digest: &str,
) -> Vec<OsString> {
    let mut args = Vec::with_capacity(5);
    args.push(format!("--pid={dock_pid}").into());
    if let Some(spid) = settings_pid
        && spid != 0
        && spid != dock_pid
    {
        args.push(format!("--settings-pid={spid}").into());
    }
    let mut src = OsString::from("--src=");
    src.push(temp_exe);
    args.push(src);
    let mut dst = OsString::from("--dst=");
    dst.push(target_exe);
    args.push(dst);
    args.push(format!("--sha256={digest}").into());
    args
}

#[cfg(windows)]
fn updater_parameters(args: &[OsString]) -> Option<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;

    let mut params = Vec::new();
    for arg in args {
        // Every argument ends in a PID, digest digit or executable filename.
        // Reject invalid path characters before quoting for CommandLineToArgvW.
        if arg.encode_wide().any(|unit| matches!(unit, 0 | 34))
            || arg.encode_wide().last() == Some(u16::from(b'\\'))
        {
            return None;
        }
        params.push(u16::from(b'"'));
        params.extend(arg.encode_wide());
        params.extend([u16::from(b'"'), u16::from(b' ')]);
    }
    params.pop();
    params.push(0);
    Some(params)
}

#[cfg(windows)]
fn launch_updater(
    updater_exe: &Path,
    temp_exe: &Path,
    target: &Path,
    digest: &str,
    force_elevation: bool,
) -> bool {
    use std::io::Read;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

    let Some(parent) = target.parent() else {
        return false;
    };
    let Some(nonce) = temp_exe
        .parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
    else {
        return false;
    };
    // Keep the verified helper open without write or delete sharing until the process is created.
    let Ok(helper) = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(updater_exe)
    else {
        return false;
    };
    let mut embedded = Vec::with_capacity(UPDATER_BYTES.len());
    if (&helper)
        .take(UPDATER_BYTES.len() as u64 + 1)
        .read_to_end(&mut embedded)
        .is_err()
        || embedded != UPDATER_BYTES
    {
        return false;
    }

    let self_pid = std::process::id();
    let dock_pid = find_dock_pid();
    let settings_pid = (self_pid != dock_pid).then_some(self_pid);
    let args = build_updater_args(dock_pid, settings_pid, temp_exe, target, digest);
    if force_elevation || !is_directory_writable(parent, nonce) {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        let verb = super::win32_helpers::wide("runas");
        let file: Vec<u16> = updater_exe
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        let Some(params) = updater_parameters(&args) else {
            return false;
        };
        // SAFETY: all UTF-16 buffers are null-terminated and live for the duration of the call.
        unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                params.as_ptr(),
                std::ptr::null(),
                0, // SW_HIDE
            ) as isize
                > 32
        }
    } else {
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        std::process::Command::new(updater_exe)
            .args(&args)
            .creation_flags(DETACHED_PROCESS)
            .spawn()
            .is_ok()
    }
}

/// Minimal synchronous HTTPS GET via the shared WinHTTP core (status + body).
fn http_get_detailed(
    url: &str,
    expected_size: Option<i64>,
) -> Result<(u16, Vec<u8>), &'static str> {
    let (host, port, true, path) = http::parse_url(url).ok_or("Invalid update URL")? else {
        return Err("Update URL requires HTTPS");
    };
    let limit = expected_size
        .filter(|&size| size > 0)
        .map_or(MAX_PAYLOAD_BYTES, |size| {
            size.min(MAX_PAYLOAD_BYTES as i64) as usize
        });
    let mut cfg = http::HttpCfg::new(format!("{USER_AGENT}/{}", Version::current()));
    cfg.proxy = Proxy::Default;
    cfg.port = port;
    let mut body = Vec::new();
    let mut exceeded = false;
    let (status, _) = http::request_with_meta(&cfg, &host, &path, "GET", false, |chunk| {
        exceeded = chunk.len() > limit - body.len() || body.try_reserve(chunk.len()).is_err();
        if !exceeded {
            body.extend_from_slice(chunk);
        }
        !exceeded
    })
    .ok_or("WinHTTP request failed")?;
    if exceeded && (200..300).contains(&status) {
        return Err("Update response exceeded the download limit");
    }
    Ok((status as u16, body))
}

/// SHA-256 of release bytes, used to verify GitHub asset digests.
pub fn sha256(data: &[u8]) -> Vec<u8> {
    Sha256::digest(data).to_vec()
}

#[cfg(test)]
mod parity_tests {
    use super::*;

    #[test]
    fn packaged_guard_accepts_insufficient_buffer() {
        assert!(status_means_packaged(ERROR_SUCCESS_I32));
        // A null-buffer length query succeeds with 122 for packaged processes.
        assert!(status_means_packaged(ERROR_INSUFFICIENT_BUFFER_I32));
        assert!(!status_means_packaged(APPMODEL_ERROR_NO_PACKAGE_I32));
        assert!(!status_means_packaged(5));
        assert_eq!(find_newer_with_packaged(true), Ok(None));
    }

    #[test]
    fn digest_comparison_is_exact_and_constant_time() {
        let expected = [0xAAu8, 0xBB, 0xCC, 0xDD];
        assert!(constant_time_eq(&expected, &[0xAA, 0xBB, 0xCC, 0xDD]));
        assert!(!constant_time_eq(&expected, &[0xAA, 0xBB, 0xCC, 0xDE]));
        assert!(!constant_time_eq(&expected, &[0xAA, 0xBB, 0xCC]));
        assert!(!constant_time_eq(&expected, &[]));
    }

    #[test]
    fn version_parsing_and_comparison() {
        assert_eq!(
            Version::parse("v1.2.3-beta.1"),
            Some(Version {
                major: 1,
                minor: 2,
                build: 3,
                revision: 0,
                channel: ReleaseChannel::Prerelease(1),
            })
        );
        assert_eq!(
            Version::parse("v0.3.5-dev"),
            Some(Version {
                major: 0,
                minor: 3,
                build: 5,
                revision: 0,
                channel: ReleaseChannel::Dev(0),
            })
        );
        assert_eq!(
            Version::parse("v0.3.5-stable"),
            Some(Version {
                major: 0,
                minor: 3,
                build: 5,
                revision: 0,
                channel: ReleaseChannel::Stable,
            })
        );
        assert_eq!(
            Version::parse("2.0"),
            Some(Version {
                major: 2,
                minor: 0,
                build: 0,
                revision: 0,
                channel: ReleaseChannel::Stable,
            })
        );
        assert_eq!(Version::parse("nope"), None);
        // Both comparators must agree that a five-component tag is invalid.
        assert_eq!(version_parts("1.2.3.4.5"), None);
        assert_eq!(Version::parse("1.2.3.4.5"), None);
        assert_eq!(version_parts("v1.3"), Some([1, 3, 0, 0]));
        assert!(Version::parse("1.3.0").unwrap() > Version::parse("1.2.9").unwrap());
    }

    #[test]
    fn parses_release_and_selects_arch_asset() {
        let json = r#"{
            "tag_name":"v9.8.7","html_url":"https://example.com/release",
            "assets":[
                {"name":"OpenTaskbar.exe","browser_download_url":"https://e/legacy","size":1000},
                {"name":"OpenTaskbar-x64.exe","browser_download_url":"https://e/x64","size":2000000,"digest":"sha256:0000000000000000000000000000000000000000000000000000000000000000"}
            ]
        }"#;
        let release = parse_release_detailed(json, Version::current(), Some("x64")).unwrap();
        assert_eq!(release.download_url.as_deref(), Some("https://e/x64"));
        assert_eq!(
            release.version,
            Version {
                major: 9,
                minor: 8,
                build: 7,
                revision: 0,
                channel: ReleaseChannel::Stable,
            }
        );
        assert!(
            parse_release_detailed(
                json,
                Version {
                    major: 99,
                    ..Version::default()
                },
                None
            )
            .is_none()
        );
    }

    #[test]
    fn batch_script_is_safe_and_bom_free() {
        assert!(escape_batch_value("C:\\a\"b").is_err());
        assert_eq!(escape_batch_value("C:\\100%.exe").unwrap(), "C:\\100%%.exe");
        let script = generate_updater_script(
            Path::new("C:\\temp\\new.exe"),
            Path::new("C:\\app\\OpenTaskbar.exe"),
        )
        .unwrap();
        assert!(script.starts_with("@echo off\r\n"));
        assert!(script.contains("set \"SRC=C:\\temp\\new.exe\""));
        assert!(script.contains("goto launch"));
        assert!(is_valid_sha256_digest(Some(
            "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        )));
        assert!(!is_valid_sha256_digest(Some("md5:abc")));
    }

    #[test]
    fn sha256_matches_known_vector() {
        let digest = sha256(b"abc");
        assert_eq!(
            digest
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn digest_validation_never_panics_on_multibyte_input() {
        // 71 bytes total, but byte 7 lands inside a 4-byte character: get(..7) must return None.
        let split_character = format!("😀{}", "a".repeat(67));
        assert!(!is_valid_sha256_digest(Some(&split_character)));
        assert!(!valid_digest(Some(&split_character)));
        // ASCII prefix, but the 64-byte tail is multi-byte UTF-8, not hex digits.
        let multibyte_tail = format!("sha256:{}", "ç".repeat(32));
        assert_eq!(multibyte_tail.len(), 71);
        assert!(!is_valid_sha256_digest(Some(&multibyte_tail)));
        assert!(!valid_digest(Some(&multibyte_tail)));
        assert!(is_valid_sha256_digest(Some(
            "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        )));
    }

    #[test]
    fn write_updater_script_handles_unicode_spaces_and_percent() {
        let dir =
            std::env::temp_dir().join(format!("opentaskbar-update-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let script_path = dir.join("apply-update.cmd");
        let temp_exe =
            Path::new(r"C:\Users\agnes\AppData\Local\Temp\Yeni Güncelleme %1\OpenTaskbar.exe");
        let target_exe = Path::new(r"C:\Program Files\OpenTaskbar %D\OpenTaskbar.exe");
        write_updater_script(&script_path, temp_exe, target_exe).unwrap();
        let bytes = fs::read(&script_path).unwrap();
        let _ = fs::remove_file(&script_path);
        let _ = fs::remove_dir(&dir);
        assert!(
            !bytes.starts_with(&[0xEF, 0xBB, 0xBF]),
            "the .cmd file must not start with a UTF-8 BOM"
        );
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.starts_with("@echo off\r\n"));
        assert!(text.contains("chcp 65001 >nul"));
        assert!(text.contains(
            r#"set "SRC=C:\Users\agnes\AppData\Local\Temp\Yeni Güncelleme %%1\OpenTaskbar.exe""#
        ));
        assert!(text.contains(r#"set "DST=C:\Program Files\OpenTaskbar %%D\OpenTaskbar.exe""#));
        assert!(text.contains("goto launch"));
    }

    #[cfg(windows)]
    #[test]
    fn embedded_updater_is_staged_exclusively_in_separate_directories() {
        assert!(UPDATER_BYTES.len() > 2048);
        assert_eq!(&UPDATER_BYTES[..2], b"MZ");
        let first = create_update_dir().unwrap();
        let second = create_update_dir().unwrap();
        assert_ne!(first, second);
        let helper = first.join("OpenTaskbarUpdater.exe");
        write_new_file(&helper, UPDATER_BYTES).unwrap();
        assert_eq!(
            write_new_file(&helper, b"replacement").unwrap_err().kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&helper).unwrap(), UPDATER_BYTES);
        fs::remove_file(helper).unwrap();
        fs::remove_dir(first).unwrap();
        fs::remove_dir(second).unwrap();
    }

    #[test]
    fn build_updater_args_formats_pids_and_paths() {
        let args = build_updater_args(
            4200,
            Some(4300),
            Path::new(r"C:\Temp\new.exe"),
            Path::new(r"C:\App Dir\OpenTaskBar.exe"),
            "deadbeef",
        );
        assert_eq!(
            args,
            [
                "--pid=4200",
                "--settings-pid=4300",
                r"--src=C:\Temp\new.exe",
                r"--dst=C:\App Dir\OpenTaskBar.exe",
                "--sha256=deadbeef",
            ]
            .map(OsString::from)
        );
        // Duplicate PID (dock triggering its own update) omits --settings-pid.
        let same = build_updater_args(
            4200,
            Some(4200),
            Path::new(r"C:\Temp\new.exe"),
            Path::new(r"C:\App\OpenTaskBar.exe"),
            "deadbeef",
        );
        assert_eq!(same.len(), 4);
    }

    #[cfg(windows)]
    #[test]
    fn updater_parameters_preserve_unicode_spaced_paths() {
        let args = [
            OsString::from("--pid=4200"),
            OsString::from(r"--dst=C:\Görev Çubuğu\OpenTaskBar.exe"),
        ];
        let encoded = updater_parameters(&args).unwrap();
        assert_eq!(encoded.last(), Some(&0));
        assert_eq!(
            String::from_utf16(&encoded[..encoded.len() - 1]).unwrap(),
            r#""--pid=4200" "--dst=C:\Görev Çubuğu\OpenTaskBar.exe""#
        );
        assert!(updater_parameters(&[OsString::from("bad\"argument")]).is_none());
    }
}
