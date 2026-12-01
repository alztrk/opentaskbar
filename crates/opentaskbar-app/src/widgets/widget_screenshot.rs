//! Screenshot widget: captures the screen and copies it to the clipboard.
//! Left-click on the dock chip takes a screenshot and copies it automatically.

use crate::design::Rgb;
use crate::dock::dcomp::WidgetIcon;
use crate::platform::privacy_dots::launch_windows_snipping;
use crate::widgets::WidgetDescriptor;

/// Widget ID for the screenshot chip.
pub const SCREENSHOT_WIDGET_ID: &str = "screenshot";

/// Widget descriptor for the screenshot widget.
///
/// Placed in the `Productivity` category with a reasonable chip width.
pub const SCREENSHOT_WIDGET_DESC: WidgetDescriptor = {
    use crate::widgets::registry::{HardwareNeed, ShrinkPriority, WidgetDescriptor};

    WidgetDescriptor {
        id: SCREENSHOT_WIDGET_ID,
        name: "Screenshot",
        name_key: "WidgetScreenshot",
        category: "Productivity",
        width_dips: 84.0,
        catalog: true,
        dock_descriptor: true,
        virtual_widget: false,
        live_preview: true,
        has_flyout: false,
        has_settings: false,
        shrink_priority: ShrinkPriority::Normal,
        hardware: HardwareNeed::None,
    }
};

/// Handles a left-click on the screenshot widget by capturing the screen
/// and copying it to the clipboard.
pub fn on_click_screenshot() -> crate::widgets::DirectClickOutcome {
    let launched = launch_windows_snipping();
    if !launched {
        opentaskbar_core::log::error("Could not launch the Windows screen snipping overlay.");
    }
    screenshot_outcome(launched)
}

fn screenshot_outcome(invoked: bool) -> crate::widgets::DirectClickOutcome {
    if invoked {
        crate::widgets::DirectClickOutcome::Handled
    } else {
        crate::widgets::DirectClickOutcome::Failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshot_widget_descriptor_has_correct_category() {
        assert_eq!(SCREENSHOT_WIDGET_DESC.category, "Productivity");
    }

    #[test]
    fn screenshot_widget_descriptor_id() {
        assert_eq!(SCREENSHOT_WIDGET_DESC.id, "screenshot");
    }

    #[test]
    fn failed_screenshot_invocation_is_not_reported_as_handled() {
        assert!(matches!(
            screenshot_outcome(false),
            crate::widgets::DirectClickOutcome::Failed
        ));
        assert!(matches!(
            screenshot_outcome(true),
            crate::widgets::DirectClickOutcome::Handled
        ));
    }
}
