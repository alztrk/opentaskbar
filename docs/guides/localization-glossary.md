# OpenTaskbar Localization Glossary

Shared terminology decisions across all 25 catalogs so concepts stay consistent
and product/brand names are preserved intentionally.

> Note: Catalog translations produced or updated with automated assistance have
> **not** been certified by professional native-speaker reviewers. Use this
> glossary as the reference during native review.

## Keep Untranslated (Product, Brand, Protocol, Technical Tokens)

- `OpenTaskbar`, `OpenTaskBar` (product name)
- `Dynamic Island` (feature brand name where established; localized only where idiomatic)
- `Windows`, `Microsoft Store`, `GitHub`, `Git`, `Cursor`, `Linear`, `Resend`, `Supabase`, `YouTube`, `Twitch`, `Kick`, `Plausible`, `DataFast`, `Dub`, `NASDAQ`
- `Wi-Fi`, `Bluetooth`, `USB`, `HDMI`, `GPU`, `CPU`, `RAM`, `SSD`, `HDD`, `AC`, `HUD`, `API`, `URL`, `URI`, `JSON`, `UTC`, `GMT`, `MSIX`, `MSI`
- Keyboard shortcuts (`Ctrl+C`, `Win+...`, `Alt+Tab`), units (`px`, `ms`, `s`, `Hz`, `FPS`, `KB`, `MB`, `GB`, `%`)

## Core Product Concepts

| English Term | Semantic Meaning | Consistency Rule |
| :--- | :--- | :--- |
| Dock | Main floating launcher/taskbar strip | Use the same noun across Settings, Dock, Menu, and Installer (`tr`: dock, `de`: Dock, `fr`: dock, `ru`: dock/док, `ja`: ドック, `ko`: 독, `zh-CN`: 程序坞, `zh-TW`/`yue`: Dock). |
| Taskbar | Windows native taskbar or replacement mode | Match Windows OS terminology for the target locale. |
| Widget | Compact live module on the dock or island | Match Windows 11 Widgets terminology consistently. |
| Profile | Saved dock configuration/layout | Distinguish clearly from user account. |
| Task View | Windows Task View surface | Match Windows OS label. |
| Spotlight / Launcher | Application search/launcher | Do not call it Apple "Spotlight" unless referring explicitly to compatibility. |
| Flyout | Anchored popup detail panel | Keep distinct from modal dialogs and context menus. |
| System tray | Windows notification area | Match Windows OS terminology. |
| Window preview | Hover thumbnail popup for open windows | Keep concise so it fits thumbnail headers. |
| Application group | Grouped/stacked apps on the dock | Distinguish from single pinned app or folder stack. |
| Pin / Unpin | Keep or remove an item on the dock | Use verb pairs consistently across menus and tooltips. |
| Auto-hide | Automatically hide the dock when idle | Keep consistent across Dock, Displays, and Settings search. |
| Monitor / Display | Physical screen | Never mirror physical screen placement under RTL. |
| Workspace | Virtual desktop or project area | Distinguish from monitor/display. |
| Keyboard focus to dock (`dock.DockHotkey`) | Move keyboard focus onto the dock | Never translate as show/hide or generic hotkey. |
| 5-hour window (AI usage quota) | Rolling 5-hour time span | Never translate as a GUI window. |

## Register & Tone Rules

- `de-DE`: Formal `Sie` consistently (never mix `du`).
- `nl-NL`: Formal `u`/`uw` consistently (never mix `je`/`jouw`).
- `fr-FR`, `es-ES`, `it-IT`, `pt-BR`: Keep concise UI imperatives consistent with Windows conventions.
- `sr-Cyrl-RS` / `sr-Latn-RS`: Maintain 1:1 transliteration equivalence between Cyrillic and Latin catalogs.
- `yue-Hant-HK` / `zh-TW`: Keep Cantonese register distinct from Taiwan Traditional Mandarin.
