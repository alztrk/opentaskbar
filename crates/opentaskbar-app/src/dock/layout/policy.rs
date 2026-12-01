// Legacy lint debt in this module; new code must satisfy the workspace lints.
#![allow(
    clippy::case_sensitive_file_extension_comparisons,
    clippy::fn_params_excessive_bools
)]
use crate::dock::layout::*;

// ---------------------------------------------------------------------------
// Ordering (reference DockItemOrdering).
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContentItem {
    App(usize),
    Stack(usize),
    Widget(usize),
    Start,
}

#[derive(Clone, Debug)]
pub(crate) struct ContentCell {
    pub(crate) item: ContentItem,
    pub(crate) token: String,
    pub(crate) rect: crate::dock::DipRect,
}

impl ContentCell {
    pub(crate) fn center(&self) -> f32 {
        (self.rect.0 + self.rect.2) * 0.5
    }
}

pub(crate) fn content_token_matches(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
        || a.strip_prefix("widget:")
            .zip(b.strip_prefix("widget:"))
            .is_some_and(|(a, b)| widget_order_matches(a, b))
}

/// Reassign content cells to persisted order while retaining the original
/// spacing, total extent and the reserved Start position. The gap separating
/// split islands remains at the same boundary, not attached to a moving item.
pub(crate) fn ordered_content_cells(
    mut cells: Vec<ContentCell>,
    saved: &[String],
) -> Vec<ContentCell> {
    if cells.len() < 2 || saved.is_empty() {
        return cells;
    }
    let mut left = cells[0].rect.0;
    let gaps: Vec<f32> = cells
        .windows(2)
        .map(|pair| pair[1].rect.0 - pair[0].rect.2)
        .collect();
    let start = cells
        .iter()
        .position(|cell| cell.item == ContentItem::Start)
        .map(|index| (index, cells.remove(index)));
    cells.sort_by_key(|cell| {
        saved
            .iter()
            .position(|token| content_token_matches(token, &cell.token))
            .unwrap_or(usize::MAX)
    });
    if let Some((index, cell)) = start {
        cells.insert(index, cell);
    }
    for (index, cell) in cells.iter_mut().enumerate() {
        let width = cell.rect.2 - cell.rect.0;
        cell.rect.0 = left;
        cell.rect.2 = left + width;
        left = cell.rect.2 + gaps.get(index).copied().unwrap_or(0.0);
    }
    cells
}

pub const PINNED_LEAD_TOKENS: [&str; 3] = ["start", "search", "taskview"];
pub const PINNED_TRAIL_TOKENS: [&str; 2] = ["tray", "bin"];

pub fn is_pinned_token(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    PINNED_LEAD_TOKENS
        .iter()
        .chain(PINNED_TRAIL_TOKENS.iter())
        .any(|t| lower == *t)
}

/// Insertion index with hysteresis to stop a drag from flickering between slots.
pub fn insertion_index(
    slots: &[(f32, f32)],
    pointer: f32,
    current_index: isize,
    hysteresis: f32,
) -> usize {
    if current_index < 0 || current_index as usize > slots.len() {
        let mut index = 0;
        for &(start, size) in slots {
            if pointer > start + size / 2.0 {
                index += 1;
            } else {
                break;
            }
        }
        return index;
    }
    let mut index = current_index as usize;
    while index < slots.len() && pointer > slots[index].0 + slots[index].1 / 2.0 + hysteresis {
        index += 1;
    }
    while index > 0 && pointer <= slots[index - 1].0 + slots[index - 1].1 / 2.0 - hysteresis {
        index -= 1;
    }
    index
}

/// How far a non-dragged item slides aside to open the landing slot.
pub fn slide_for(item: usize, dragged: usize, insertion_index: usize, dragged_size: f32) -> f32 {
    if item == dragged {
        return 0.0;
    }
    let destination = if insertion_index > dragged {
        insertion_index - 1
    } else {
        insertion_index
    };
    if item > dragged && item <= destination {
        return -dragged_size;
    }
    if item < dragged && item >= destination {
        return dragged_size;
    }
    0.0
}

/// Resolves the persisted placement. Settings written before the typed field
/// used `extra["StartPlacement"]` as a string; unknown values fall back to the
/// typed field instead of silently disabling the button.
pub fn normalized_start_placement(settings: &DockSettings) -> StartButtonPlacement {
    if let Some(raw) = settings
        .extra
        .get("StartPlacement")
        .and_then(|v| v.as_str())
    {
        match raw.trim().to_ascii_lowercase().as_str() {
            "hidden" => return StartButtonPlacement::Hidden,
            "end" => return StartButtonPlacement::End,
            "inwidgets" => return StartButtonPlacement::InWidgets,
            "start" => return StartButtonPlacement::Start,
            _ => {}
        }
    }
    settings.start_placement
}

/// Resolves a shell-button toggle from its typed field (#184/#185): the typed
/// flag is authoritative when it turns the button OFF, while a legacy `extra`
/// key is still honoured when the typed value is left at its default `true`.
pub fn shell_button_enabled(settings: &DockSettings, typed: bool, legacy_key: &str) -> bool {
    if !typed {
        return false;
    }
    settings
        .extra
        .get(legacy_key)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(true)
}

pub fn show_search_button(settings: &DockSettings) -> bool {
    shell_button_enabled(settings, settings.show_search_button, "ShowSearchButton")
}

pub fn show_task_view_button(settings: &DockSettings) -> bool {
    shell_button_enabled(
        settings,
        settings.show_task_view_button,
        "ShowTaskViewButton",
    )
}

/// Rewrites the persisted order so pinned shell groups lead and trail the strip.
/// `End` / `InWidgets` move the Start token into the trailing (widget/tray)
/// group instead of leaving the setting ineffective at the head of the strip.
pub fn apply_pinned_groups(order: &[String], settings: &DockSettings) -> Vec<String> {
    let placement = normalized_start_placement(settings);
    let mut lead = Vec::new();
    if placement == StartButtonPlacement::Start {
        lead.push("start".to_owned());
    }
    if show_search_button(settings) {
        lead.push("search".to_owned());
    }
    if show_task_view_button(settings) {
        lead.push("taskview".to_owned());
    }

    let mut result = lead;
    result.extend(
        order
            .iter()
            .filter(|token| !is_pinned_token(token))
            .cloned(),
    );
    if placement == StartButtonPlacement::End {
        result.push("start".to_owned());
    }
    if settings.show_tray_button {
        result.push("tray".to_owned());
    }
    if settings.show_recycle_bin {
        result.push("bin".to_owned());
    }
    if placement == StartButtonPlacement::InWidgets {
        result.push("start".to_owned());
    }
    result
}

/// Applies a visible drag result to the saved order, keeping hidden items in place.
pub fn move_visible_item(
    saved_order: &[String],
    visible_order: &[String],
    moved_token: &str,
    insertion: usize,
) -> Vec<String> {
    let eq = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let mut visible: Vec<String> = Vec::new();
    for token in visible_order {
        if !visible.iter().any(|v| eq(v, token)) {
            visible.push(token.clone());
        }
    }
    let Some(from) = visible.iter().position(|v| eq(v, moved_token)) else {
        return saved_order.to_vec();
    };
    let mut destination = insertion.min(visible.len());
    if from < destination {
        destination -= 1;
    }
    let moved = visible.remove(from);
    visible.insert(destination, moved);

    let visible_set: Vec<String> = visible_order.to_vec();
    let mut result = Vec::with_capacity(saved_order.len() + visible.len());
    let mut seen: Vec<String> = Vec::new();
    let mut next_visible = 0;
    for token in saved_order {
        if seen.iter().any(|v| eq(v, token)) {
            continue;
        }
        seen.push(token.clone());
        if visible_set.iter().any(|v| eq(v, token)) {
            if next_visible < visible.len() {
                result.push(visible[next_visible].clone());
                next_visible += 1;
            }
        } else {
            result.push(token.clone());
        }
    }
    while next_visible < visible.len() {
        result.push(visible[next_visible].clone());
        next_visible += 1;
    }
    result
}

// ---------------------------------------------------------------------------
// Drag & drop / stacks / tray identity.
// ---------------------------------------------------------------------------

/// Windows `CommandLineToArgvW`-compatible quoting (`BuildQuotedArguments`).
pub fn build_quoted_arguments(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if arg.is_empty() {
                "\"\"".to_owned()
            } else if !arg.contains([' ', '\t', '"']) {
                arg.clone()
            } else {
                let mut out = String::with_capacity(arg.len() + 2);
                out.push('"');
                let mut backslashes = 0usize;
                for ch in arg.chars() {
                    if ch == '\\' {
                        backslashes += 1;
                    } else if ch == '"' {
                        out.push_str(&"\\".repeat(backslashes * 2 + 1));
                        out.push('"');
                        backslashes = 0;
                    } else {
                        out.push_str(&"\\".repeat(backslashes));
                        out.push(ch);
                        backslashes = 0;
                    }
                }
                out.push_str(&"\\".repeat(backslashes * 2));
                out.push('"');
                out
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayPinKeyKind {
    Guid,
    Uid,
    Path,
    Wildcard,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayPinKey {
    pub kind: TrayPinKeyKind,
    pub value: String,
}

/// Parses the `TrayPinIdentity` string form (`guid:{...}`, `uid:42|{GUID}`,
/// `path:C:\...`, `path:*TrayIcon*`).
pub fn parse_tray_pin_key(raw: &str) -> TrayPinKey {
    let raw = raw.trim();
    if let Some(rest) = raw.strip_prefix("guid:") {
        return TrayPinKey {
            kind: TrayPinKeyKind::Guid,
            value: rest.trim().to_ascii_lowercase(),
        };
    }
    if let Some(rest) = raw.strip_prefix("uid:") {
        return TrayPinKey {
            kind: TrayPinKeyKind::Uid,
            value: rest.trim().to_owned(),
        };
    }
    if let Some(rest) = raw.strip_prefix("path:") {
        let value = rest.trim();
        return TrayPinKey {
            kind: if value.contains('*') {
                TrayPinKeyKind::Wildcard
            } else {
                TrayPinKeyKind::Path
            },
            value: value.to_ascii_lowercase(),
        };
    }
    TrayPinKey {
        kind: TrayPinKeyKind::Path,
        value: raw.to_ascii_lowercase(),
    }
}

/// Wildcard pin keys (`|*...*|` in reference) compare by glob segment.
pub fn tray_pin_matches(key: &TrayPinKey, guid: &str, uid: u32, path: &str) -> bool {
    match key.kind {
        TrayPinKeyKind::Guid => key.value == guid.to_ascii_lowercase(),
        TrayPinKeyKind::Uid => key.value.split('|').any(|part| part == uid.to_string()),
        TrayPinKeyKind::Path => path.to_ascii_lowercase() == key.value,
        TrayPinKeyKind::Wildcard => {
            let pattern = key.value.trim_matches('*').to_ascii_lowercase();
            !pattern.is_empty() && path.to_ascii_lowercase().contains(&pattern)
        }
    }
}

/// Dropping files onto the Recycle Bin icon deletes them; other drops are ignored.
pub fn drop_targets_recycle_bin(hit_bin: bool, paths: &[String]) -> bool {
    hit_bin && !paths.is_empty() && paths.iter().all(|p| !p.trim().is_empty())
}

/// Positions of the first `count` files in a `DockStack` 4-column / 2-row preview.
pub fn folder_stack_preview_cells(count: usize) -> Vec<(usize, usize)> {
    (0..count.min(8)).map(|i| (i % 4, i / 4)).collect()
}

pub fn stack_badge_text(new_items: usize) -> String {
    if new_items == 0 {
        String::new()
    } else {
        format!("+{new_items}")
    }
}

/// `MainWindow.Groups`: live member count shown on a group icon.
pub fn group_live_count(members: &[String], running_executables: &[String]) -> usize {
    members
        .iter()
        .filter(|member| {
            running_executables
                .iter()
                .any(|exe| exe.eq_ignore_ascii_case(member))
        })
        .count()
}

pub fn group_flyout_title(name: &str, live_count: usize, total: usize) -> String {
    if live_count == 0 {
        name.to_owned()
    } else {
        format!("{name} ({live_count}/{total})")
    }
}

pub fn group_reorder(order: &[String], from: usize, to: usize) -> Vec<String> {
    let mut order = order.to_vec();
    if from >= order.len() || to >= order.len() {
        return order;
    }
    let item = order.remove(from);
    order.insert(to, item);
    order
}

/// Partial/incomplete downloads must not appear in folder stacks.
pub fn is_stack_visible_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !(lower.ends_with(".crdownload") || lower.ends_with(".part") || lower.starts_with('~'))
}

// ---------------------------------------------------------------------------
// Auto-hide / hover / keyboard policy helpers.
// ---------------------------------------------------------------------------

/// `CubicEase.EaseOut` / `EaseInOut` as plain functions.
/// `t` is clamped to `0..=1`; NaN counts as the start of the animation.
pub fn cubic_ease_out(t: f32) -> f32 {
    let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
    1.0 - (1.0 - t).powi(3)
}

pub fn cubic_ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// `RevealedGuardTimer` decision core (`DockAutoHideController.ShouldHide`).
pub fn revealed_guard_should_hide(
    mode: AutoHideMode,
    pointer_over_dock: bool,
    pointer_at_edge: bool,
    overlap: bool,
    shell_menu_open: bool,
    interaction_locked: bool,
    win_key_grace_active: bool,
) -> bool {
    if mode == AutoHideMode::Disabled
        || pointer_over_dock
        || pointer_at_edge
        || shell_menu_open
        || interaction_locked
        || win_key_grace_active
    {
        return false;
    }
    match mode {
        AutoHideMode::Always => true,
        AutoHideMode::Smart => overlap,
        AutoHideMode::Disabled => false,
    }
}

pub fn keyboard_next_index(current: Option<usize>, len: usize, reverse: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    match current {
        None => Some(if reverse { len - 1 } else { 0 }),
        Some(i) if reverse && i > 0 => Some(i - 1),
        Some(i) if !reverse && i + 1 < len => Some(i + 1),
        Some(_) => None,
    }
}

pub fn escape_closes_transient(flyout_open: bool, stack_open: bool, island_expanded: bool) -> bool {
    flyout_open || stack_open || island_expanded
}

/// Where focus goes after a flyout/stack closes (reference focus-return handling).
pub fn focus_return_target(flyout_open: bool, dock_item: Option<usize>) -> Option<usize> {
    if flyout_open { dock_item } else { None }
}

/// A slider capture keeps the hover panel open even when the pointer leaves briefly.
pub fn hover_panel_stays_open(
    intent_elapsed_ms: u64,
    pointer_valid: bool,
    slider_captured: bool,
    suppressed: bool,
) -> bool {
    if suppressed || intent_elapsed_ms < HOVER_INTENT_MS {
        return false;
    }
    pointer_valid || slider_captured
}

pub fn themed_full_width_active(settings: &DockSettings) -> bool {
    settings.full_width
        || settings.dock_shell_style == opentaskbar_core::settings::DockShellStyle::FullWidthBar
}
