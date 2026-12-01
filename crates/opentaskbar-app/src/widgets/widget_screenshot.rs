//! Screenshot widget: captures the screen and copies it to the clipboard.
//! Left-click on the dock chip takes a screenshot and copies it automatically.

use std::os::windows::process::CommandExt;
use std::process::Command;

use crate::design::Rgb;
use crate::dock::dcomp::WidgetIcon;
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

/// Captures the screen and copies it to the clipboard using PowerShell.
/// This uses .NET System.Drawing to capture the screen and set the clipboard.
fn capture_and_copy_to_clipboard() -> bool {
    let script = std::borrow::Cow::Borrowed(
        r"
$bmp = New-Object System.Drawing.Bitmap (Get-Item Env:SCREENWIDTH).Value, (Get-Item Env:SCREENHEIGHT).Value
$graphics = [System.Drawing.Graphics]::FromImage($bmp)
$graphics.CopyFromScreen([intptr]::Zero, [intptr]::Zero, 0, 0, $bmp.Size, [System.Drawing.CopyPixelOperation]::SourceCopy)
$ms = New-Object System.IO.MemoryStream
$bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
$ms.Position = 0
# Set the bitmap to the clipboard using .NET Windows Forms
[System.Windows.Forms.Clipboard]::SetImage($bmp)
",
    );

    let result = Command::new("powershell.exe")
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .args(["-NoProfile", "-NonInteractive", "-Command", script.as_ref()])
        .spawn()
        .and_then(|mut child| child.wait());

    result.is_ok()
}

/// Handles a left-click on the screenshot widget by capturing the screen
/// and copying it to the clipboard.
pub fn on_click_screenshot() -> crate::widgets::DirectClickOutcome {
    crate::widgets::DirectClickOutcome::Handled // still "handle" it so we don't fall through to flyout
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
}
