# Privacy Policy - OpenTaskbar

Last updated: 2026-11-27

OpenTaskbar is an open-source desktop dock and taskbar utility for Windows, built entirely in Rust. Privacy-respecting defaults are the rule: nothing is collected, sold or transmitted to the developer.

## Local storage only

Preferences, pinned apps, widget settings, profiles, themes and diagnostics stay on your device in the shared folder `%LOCALAPPDATA%\OpenTaskbar\`:

- `settings.json` preferences and pins; unknown keys are preserved on save and unreadable files are backed up before defaults are restored.
- `log.txt` diagnostics (rotated to `log.old.txt`).
- `Themes\` theme packs, `rust-cache\icon-cache\` extracted icons, and local caches such as `country-city-cache.json` and `wireless-battery-cache.json`.
- `secrets\*.bin` encrypted provider credentials, protected with Windows DPAPI and app-specific entropy.

There is no analytics, telemetry, usage tracking, crash reporting or advertising identifier. No secret, API key, token or password is printed to the log, passed on a process command line, or included in a `.otbackup` archive (which contains only settings and pins, not theme packs).

## Optional network requests

OpenTaskbar only makes outbound HTTPS requests when a relevant feature is enabled or used:

- **Weather widget - Open-Meteo:** city-name geocoding and forecast data are fetched from the public `geocoding-api.open-meteo.com` / `api.open-meteo.com` services. No API key is used. Your configured city and chosen units are sent as query parameters.
- **Location lookup - Windows location service, BigDataCloud and countriesnow.space:** if you allow location access, Windows may provide coordinates (queried through a short-lived local PowerShell probe of the WinRT Geolocator); reverse geocoding can call the public `api.bigdatacloud.net` endpoint to turn those coordinates into a city name. Browsing the weather settings queries the public `countriesnow.space` API for the country list and city names (with a complete offline catalog fallback); when the settings window opens, the city list for your selected country is refreshed from it too. All country flags are bundled with the app, so no image service is contacted. These requests are used only for the weather picker and to pre-fill an empty weather city. Denying the Windows capability keeps the location probe off.
- **AI usage widgets - provider APIs:** only when you enable a provider does the app read its locally discovered credential (CLI config/credentials files, the `gh` CLI keyring for Copilot, or DPAPI-encrypted files in `secrets\`) and query that provider's own API from your machine to display your quota. Credentials are never sent to the developer, never logged and never copied into backups. Providers you have not configured are not queried; a missing token simply leaves the widget in its sign-in state.
- **Update checks - GitHub Releases API (portable builds only):** the portable build may query `api.github.com/repos/alztrk/opentaskbar/releases/latest` for version information and, when you install an update, downloads the matching architecture asset over HTTPS with digest verification. Disable updates in Settings to stop this check. The updater stages files under `%TEMP%\OpenTaskbar\update`. Microsoft Store builds rely exclusively on the Microsoft Store for updates.
- **Net Speed test (user-triggered only):** the speed-test button in the Net Speed widget opens parallel HTTP streams to `speed.cloudflare.com` to measure download throughput and connection latency. No account or credential is used; nothing is uploaded.
- **Custom widgets (optional):** if you add a custom widget, OpenTaskbar runs the program in that widget's folder as a separate process (sidecar), in a kill-on-close Job Object, only after you approve its manifest hash. Editing the manifest revokes that approval; re-approving the new hash restarts the sidecar so the updated code runs. Any network request it makes is defined by your own script, not by OpenTaskbar; the host never sends your widget data anywhere. A widget can only ask the host for DPAPI-encrypted secrets in its own `widget:<slug>:<key>` namespace and only for keys declared in its manifest; other names are refused, and secret values are never logged or sent to the developer. Sidecar stderr goes to the local log. Sidecars are not fully sandboxed, so only install widgets from sources you trust. See [docs/guides/custom-widgets.md](docs/guides/custom-widgets.md).

- **Local wireless-battery providers (loopback only):** when a supported gaming headset/controller utility is present, the dock reads its battery level from a local loopback endpoint (`127.0.0.1`) exposed by that utility on your machine. No data is sent off the device by OpenTaskbar for these providers.

No other network endpoints are contacted by the dock itself. A custom widget's sidecar is code you chose to install and is outside the dock's request policy.

## Permissions

OpenTaskbar runs as a full-trust desktop application (`runFullTrust`) to replace/hide the Explorer taskbar and reserve an AppBar work area, enumerate and activate windows, render a layered dock above them, support Start/Search/Control Center anchoring, and read local device state for widgets such as audio, media, battery, network speed and radios. Location access is opt-in through Windows. Radio toggles and Night Light use Windows APIs on your machine only.

## Contact

For questions or privacy requests, open an issue on the project repository:

https://github.com/alztrk/opentaskbar/issues
