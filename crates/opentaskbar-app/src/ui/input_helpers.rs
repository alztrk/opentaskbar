//! Pure text-entry and list-navigation helpers shared by Win32 flyouts/menus and GPUI Settings.

/// Shared capacity for both in-app text entry engines (GPUI Settings and the C2 flyout).
pub const MAX_TEXT_CHARS: usize = 64;

/// Single source of truth for numeric character acceptance. A sign is only legal
/// at the start and a decimal separator only once, so `"--5"` / `"1.2.3"` can
/// never become an unparsable committed value.
#[must_use]
pub fn is_numeric_char(ch: char, buffer: &str) -> bool {
    match ch {
        '0'..='9' => true,
        '-' => buffer.is_empty(),
        '.' => !buffer.is_empty() && !buffer.ends_with('-') && !buffer.contains('.'),
        _ => false,
    }
}

/// Appends one printable character, enforcing the shared character limit.
/// Returns `true` when the buffer changed.
pub fn push_char(buffer: &mut String, ch: char, numeric: bool, max_chars: usize) -> bool {
    if ch.is_control() || buffer.chars().count() >= max_chars {
        return false;
    }
    if numeric && !is_numeric_char(ch, buffer) {
        return false;
    }
    buffer.push(ch);
    true
}

/// Clamps a numeric buffer to `min..=max`, normalizing integral values (`5.0` → `5`).
///
/// A reversed or non-finite bound is normalized instead of panicking: custom
/// widget manifests may contain `min > max`, and `f64::clamp` panics in that case.
pub fn normalize_numeric(buffer: &mut String, min: f64, max: f64) {
    let Ok(value) = buffer.parse::<f64>() else {
        return;
    };
    let value = if min.is_finite() && max.is_finite() {
        let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
        value.clamp(lo, hi)
    } else {
        value
    };
    *buffer = if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        format!("{value}")
    };
}

/// Applies a keystroke to a text buffer. Returns `true` when the buffer changed.
///
/// Only single printable characters are accepted; modifier-only and navigation keys are ignored.
pub fn apply_keystroke(
    buffer: &mut String,
    key: &str,
    key_char: Option<&str>,
    numeric: bool,
) -> bool {
    match key {
        "backspace" => return buffer.pop().is_some(),
        "delete" => {
            if buffer.is_empty() {
                return false;
            }
            buffer.clear();
            return true;
        }
        "escape" | "enter" | "tab" | "shift" | "control" | "alt" | "windows" | "capslock"
        | "up" | "down" | "left" | "right" | "home" | "end" | "pageup" | "pagedown" => {
            return false;
        }
        _ => {}
    }
    let ch = key_char
        .filter(|s| !s.is_empty())
        .unwrap_or(key)
        .chars()
        .next();
    let Some(ch) = ch else {
        return false;
    };
    push_char(buffer, ch, numeric, MAX_TEXT_CHARS)
}

/// Clamps a numeric buffer to `min..=max`, normalizing integral values (`5.0` → `5`).
pub fn clamp_numeric(buffer: &mut String, min: f64, max: f64) {
    normalize_numeric(buffer, min, max);
}

/// Navigation policy shared by the popup menu (wrap) and searchable dropdowns (clamp).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepMode {
    Wrap,
    Clamp,
}

/// Moves `current` by `delta` within `0..len`, wrapping or clamping per `mode`.
#[must_use]
pub fn step_index(current: usize, len: usize, delta: isize, mode: StepMode) -> usize {
    if len == 0 {
        return 0;
    }
    let next = (current.min(len - 1) as isize).saturating_add(delta);
    match mode {
        StepMode::Wrap => next.rem_euclid(len as isize) as usize,
        StepMode::Clamp => next.clamp(0, len as isize - 1) as usize,
    }
}
