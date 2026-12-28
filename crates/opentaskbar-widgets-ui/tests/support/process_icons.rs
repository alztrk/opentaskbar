use opentaskbar_platform::icon_cache::RawIcon;
use opentaskbar_ui::flyout::FlyoutIcon;

/// Collects up to `count` distinct executable icons from `paths`, extracting
/// each path through `extract`. `extract` is never called for a zero count.
pub fn collect_review_icons(
    count: usize,
    paths: impl IntoIterator<Item = String>,
    mut extract: impl FnMut(&str) -> Option<RawIcon>,
) -> Vec<FlyoutIcon> {
    if count == 0 {
        return Vec::new();
    }
    let mut icons = Vec::new();
    for path in paths {
        let Some(raw) = extract(&path) else {
            continue;
        };
        if icons
            .iter()
            .any(|icon: &FlyoutIcon| icon.bgra.as_ref() == raw.pixels.as_ref())
        {
            continue;
        }
        icons.push(FlyoutIcon {
            width: raw.width,
            height: raw.height,
            bgra: raw.pixels.clone(),
        });
        if icons.len() == count {
            break;
        }
    }
    icons
}

/// Exercise real executable artwork in requested dumps without recording process names or paths.
pub fn review_icons(count: usize) -> impl Iterator<Item = FlyoutIcon> {
    review_icons_with(count, || {
        opentaskbar_widgets::telemetry::sample_processes()
            .into_iter()
            .filter_map(|process| process.exe_path)
            .collect()
    })
}

pub fn review_icons_with(
    count: usize,
    sample_paths: impl FnOnce() -> Vec<String>,
) -> std::vec::IntoIter<FlyoutIcon> {
    if count == 0 {
        return Vec::new().into_iter();
    }
    collect_review_icons(
        count,
        sample_paths(),
        opentaskbar_platform::icon_cache::extract_process_icon_cached,
    )
    .into_iter()
}
