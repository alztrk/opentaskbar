# Windows crate features

Each workspace crate declares only the `windows` (`0.62`) and `windows-sys` (`0.61`) features it uses. Root `Cargo.toml` pins the versions without a global feature list so standalone builds and tests of `opentaskbar-core` and `opentaskbar-shell` do not compile app-only bindings. In a full workspace or `opentaskbar-app` build, Cargo unifies features into a single `windows 0.62` unit and a single `windows-sys 0.61` target unit.

Keep feature lists minimal: every enabled feature expands generated Win32/WinRT bindings and increases compile time.

## Duplicate versions in `Cargo.lock`

- **`windows 0.61.3`**: Pulled in solely by `gpui 0.2.2`. The dock split planned in #270 (issue #252) will remove `windows 0.61.3` from the dock build when it lands.
- **`windows-sys 0.61.2` (target vs. host)**:
  - The target build unifies OpenTaskbar's 21 features with 30 additional features (`Wdk_*`, `Win32_Networking_WinSock`, `Win32_Security_Authentication_*`, `Win32_System_IO`, `Win32_System_Pipes`, etc.) pulled in by `gpui`'s async/networking stack (`async-io`, `polling`, `rustix`, `schannel`, `socket2`, `tokio`, `stacker`, `tempfile`) and `zip`.
  - A second, smaller `windows-sys 0.61.2` host unit (13 resolved features) is compiled for build scripts, proc-macros, and `opentaskbar-xtask` (`winapi-util`, `winreg`, `embed-resource`).
- **`windows-sys 0.52.0` / `0.59.0`**: Present in `Cargo.lock` only for non-active target edges (`cargo tree -i windows-sys@0.52.0` and `0.59.0` are empty on `x86_64-pc-windows-msvc`).

## Intentionally omitted `windows 0.62` features

- **`Devices_Radios`**: Radio toggles use raw WinRT activation in `crates/opentaskbar-app/src/platform/radio.rs`.
- **`Win32_System_Ole`**: Avoided (~930 KB module plus 1,100+ OLE-gated methods across `Shell`, `Accessibility`, `Com`, `StructuredStorage`, and `Variant`) by using a local ABI-checked `RawVariant` in `crates/opentaskbar-app/src/widgets/uia_raw.rs` for `IUIAutomation::CreatePropertyCondition`.
- **`Graphics`**: Implied transitively by `Graphics_Capture`, `Graphics_DirectX`, and `Graphics_Effects`; no crate imports directly from `windows::Graphics`.

## Enabled `windows 0.62` features

46 unique declared features across `opentaskbar-shell` (7) and `opentaskbar-app` (45), resolving to 62 features in `opentaskbar-app` (including parent namespaces plus `default` and `std`) and 12 features in standalone `opentaskbar-shell`.

| Feature | Crates | Primary source modules & reason |
|---|---|---|
| `ApplicationModel` | `app` | `platform/app_identity.rs` (`StartupTask`, `StartupTaskState`) |
| `Data_Xml_Dom` | `app` | `platform/toast.rs` (`XmlDocument`) |
| `Devices_Bluetooth` | `app` | `platform/wireless_battery/vendors/bluetooth.rs` (`BluetoothDevice`, `BluetoothLEDevice`) |
| `Devices_Bluetooth_GenericAttributeProfile` | `app` | `platform/wireless_battery/vendors/bluetooth.rs` (BLE GATT battery reads) |
| `Devices_Enumeration` | `app` | `platform/wireless_battery/vendors/bluetooth.rs` (`DeviceInformation`) |
| `Foundation` | `app` | `design/spatial_glass.rs`, `widgets/telemetry/smtc.rs` (`PropertyValue`, `Size`, `TypedEventHandler`) |
| `Graphics_Capture` | `app` | `dock/genie.rs`, `dock/genie/gpu.rs` (`GraphicsCaptureSession`, `Direct3D11CaptureFramePool`, `GraphicsCaptureItem`) |
| `Graphics_DirectX` | `app` | `design/spatial_glass.rs`, `dock/genie/gpu.rs` (`DirectXAlphaMode`, `DirectXPixelFormat`) |
| `Graphics_DirectX_Direct3D11` | `app` | `dock/genie/gpu.rs` (`IDirect3DDevice`) |
| `Graphics_Effects` | `app` | `design/spatial_glass.rs` (`IGraphicsEffectSource`, effect graph interfaces) |
| `Media_Control` | `app` | `widgets/media_ext.rs`, `widgets/telemetry/audio.rs`, `widgets/telemetry/smtc.rs` (SMTC sessions) |
| `Storage_Streams` | `app` | `platform/wireless_battery/vendors/bluetooth.rs`, `widgets/telemetry/smtc.rs` (`DataReader`) |
| `System` | `app` | `design/spatial_glass.rs` (`DispatcherQueueController`) |
| `UI` | `app` | `design/spatial_glass.rs` (`Color`) |
| `UI_Composition` | `app` | `design/spatial_glass.rs` (`Compositor`, visual/brush tree) |
| `UI_Composition_Desktop` | `app` | `design/spatial_glass.rs` (`DesktopWindowTarget`) |
| `UI_Composition_Effects` | `app` | `design/spatial_glass.rs` (`SceneLightingEffect` / composition backdrop effects) |
| `UI_Notifications` | `app` | `platform/notification_listener.rs`, `platform/toast.rs` (`ToastNotification`, `UserNotification`) |
| `UI_Notifications_Management` | `app` | `platform/notification_listener.rs` (`UserNotificationListener`) |
| `Win32_Devices_Display` | `app` | `platform/win32.rs` (`DisplayConfigGetDeviceInfo`, `QueryDisplayConfig`) |
| `Win32_Foundation` | `shell`, `app` | `shell/tracker.rs`, `shell/flyout_reposition/workers.rs`, `app/design/*`, `app/dock/*`, `app/platform/*` (`HWND`, `RECT`, `PROPERTYKEY`, `HRESULT` constants) |
| `Win32_Graphics_Direct2D` | `app` | `design/brand_paths.rs`, `design/d2d.rs`, `design/spatial_glass.rs`, `dock/dcomp.rs`, `dock/preview.rs`, `ui/*` |
| `Win32_Graphics_Direct2D_Common` | `app` | `design/brand_paths.rs`, `design/d2d.rs`, `design/spatial_glass.rs`, `dock/dcomp.rs`, `ui/*` |
| `Win32_Graphics_Direct3D` | `app` | `design/spatial_glass.rs`, `dock/genie/gpu.rs` (`D3D_DRIVER_TYPE_*`, `ID3DBlob`) |
| `Win32_Graphics_Direct3D11` | `app` | `design/spatial_glass.rs`, `dock/dcomp.rs`, `dock/genie/gpu.rs` |
| `Win32_Graphics_Direct3D_Fxc` | `app` | `dock/genie/gpu.rs` (`D3DCompile`) |
| `Win32_Graphics_DirectComposition` | `app` | `design/spatial_glass.rs`, `dock/dcomp.rs`, `dock/dynamic_island.rs`, `dock/genie/gpu.rs`, `dock/mod.rs`, `dock/state.rs` |
| `Win32_Graphics_DirectWrite` | `app` | `design/d2d.rs`, `design/fonts.rs`, `dock/dcomp.rs`, `dock/preview.rs`, `ui/*` |
| `Win32_Graphics_Dxgi` | `app` | `design/d2d.rs`, `design/spatial_glass.rs`, `dock/dcomp.rs`, `dock/genie.rs`, `dock/genie/gpu.rs` |
| `Win32_Graphics_Dxgi_Common` | `app` | `design/d2d.rs`, `design/spatial_glass.rs`, `dock/dcomp.rs`, `dock/dynamic_island/atmosphere.rs`, `dock/genie/gpu.rs` |
| `Win32_Graphics_Gdi` | `app` | `design/d2d.rs` (`HDC` for `ID2D1DCRenderTarget::BindDC`), `platform/icon_cache.rs` (`HBITMAP`, `HGDIOBJ`, `DeleteObject`) |
| `Win32_Media_Audio` | `app` | `platform/core_audio.rs`, `widgets/diagnostics.rs`, `widgets/media_ext.rs`, `widgets/telemetry.rs` |
| `Win32_Media_Audio_Endpoints` | `app` | `widgets/media_ext.rs`, `widgets/telemetry.rs` (`IAudioMeterInformation`, `IAudioEndpointVolume`) |
| `Win32_Storage_FileSystem` | `app` | Required by `windows 0.62` method feature gate on `IShellLinkW::GetPath` (`*mut WIN32_FIND_DATAW`) in `platform/pins.rs` and `platform/startup_registration.rs` |
| `Win32_System_Com` | `shell`, `app` | `shell/taskbar.rs`, `shell/tracker.rs`, `shell/flyout_reposition/workers.rs`, `app/platform/*`, `app/widgets/*` |
| `Win32_System_Com_StructuredStorage` | `shell`, `app` | `shell/tracker.rs`, `app/platform/pins.rs` (`PropVariantClear`, `PropVariantToStringAlloc`) |
| `Win32_System_Variant` | `shell`, `app` | Required by `windows 0.62` gates on `PROPVARIANT`, `PropVariantClear`, `PropVariantToStringAlloc`, and `IPropertyStore::GetValue` in `shell/tracker.rs` and `app/platform/pins.rs` |
| `Win32_System_WinRT` | `app` | `design/spatial_glass.rs`, `dock/genie/gpu.rs` (`CreateDispatcherQueueController`, interop helpers) |
| `Win32_System_WinRT_Composition` | `app` | `design/spatial_glass.rs` (`ICompositorDesktopInterop`, `ICompositorInterop`) |
| `Win32_System_WinRT_Direct3D11` | `app` | `dock/genie/gpu.rs` (`CreateDirect3D11DeviceFromDXGIDevice`, `IDirect3DDxgiInterfaceAccess`) |
| `Win32_System_WinRT_Graphics_Capture` | `app` | `dock/genie/gpu.rs` (`IGraphicsCaptureItemInterop`) |
| `Win32_System_WinRT_Graphics_Direct2D` | `app` | `design/spatial_glass.rs` (`IGraphicsEffectD2D1Interop`) |
| `Win32_UI_Accessibility` | `shell` | `shell/flyout_reposition/workers.rs` (`CUIAutomation`, `IUIAutomation`, UIA control type IDs) |
| `Win32_UI_Shell` | `shell`, `app` | `shell/tracker.rs` (`IVirtualDesktopManager`), `app/platform/{icon_cache,pins,startup_registration,tray_host}.rs`, `app/ui/prompt.rs`, `app/tests/unit/platform/tray_host_tests.rs` |
| `Win32_UI_Shell_Common` | `app` | `platform/icon_cache.rs`, `ui/prompt.rs` (`ITEMIDLIST`, `COMDLG_FILTERSPEC`) |
| `Win32_UI_Shell_PropertiesSystem` | `shell`, `app` | `shell/tracker.rs`, `app/platform/pins.rs`, `app/platform/pins/launch.rs`, `app/widgets/media_ext.rs` (`IPropertyStore`, `SHGetPropertyStoreForWindow`) |

## Enabled `windows-sys 0.61` features

Per-crate declared counts: `opentaskbar-core` (5 -> 9 resolved), `opentaskbar-shell` (10 -> 20 resolved including `opentaskbar-core`), `opentaskbar-app` (21 -> 51 resolved including `gpui` transitive dependencies).

| Feature | Crates | Primary source modules & reason |
|---|---|---|
| `Win32_Foundation` | `core`, `shell`, `app` | `HANDLE`, `HWND`, `RECT`, `CloseHandle`, `GetLastError`, error codes |
| `Win32_Globalization` | `core`, `app` | `core/i18n.rs` (`GetUserDefaultUILanguage`), `app/platform/hud_monitor.rs`, `app/widgets/telemetry.rs` |
| `Win32_Graphics_Dwm` | `shell`, `app` | `shell/{flyout_writer,tracker,flyout_reposition/discovery}.rs`, `app/design/spatial_glass.rs`, `app/dock/*` |
| `Win32_Graphics_Gdi` | `shell`, `app` | `shell/flyout_reposition/discovery.rs`, `app/design/{d2d,fonts}.rs`, `app/dock/*`, `app/platform/*` |
| `Win32_NetworkManagement_IpHelper` | `app` | `platform/hud_monitor.rs`, `widgets/telemetry.rs`, `widgets/telemetry/network.rs` |
| `Win32_NetworkManagement_Ndis` | `app` | `widgets/telemetry.rs` (`IfOperStatusUp`) |
| `Win32_Networking_WinHttp` | `app` | `platform/http.rs` |
| `Win32_Security` | `core` | Required by `windows-sys` gate on `CreateMutexW` (`SECURITY_ATTRIBUTES`) in `core/single_instance.rs` (implied in `app` by `Win32_Security_Cryptography`) |
| `Win32_Security_Cryptography` | `app` | `platform/cursor_auth.rs`, `widgets/telemetry.rs` (DPAPI `CryptUnprotectData`) |
| `Win32_Storage_FileSystem` | `core`, `app` | `core/settings/schema.rs`, `app/platform/{icon_cache,shell_files,update}.rs`, `app/widgets/{telemetry,widget_snapshot}.rs` |
| `Win32_System_LibraryLoader` | `app` | `design/windows_palette.rs`, `dock/*`, `platform/*` (`GetModuleHandleW`, `LoadLibraryW`, `GetProcAddress`) |
| `Win32_System_Power` | `app` | `dock/mod.rs`, `platform/hud_monitor.rs`, `widgets/telemetry.rs` |
| `Win32_System_ProcessStatus` | `shell`, `app` | `shell/flyout_reposition/discovery.rs`, `app/platform/win32.rs`, `app/widgets/{media_ext,telemetry}.rs` |
| `Win32_System_Registry` | `shell`, `app` | Required by `windows-sys` gate on `SHELLEXECUTEINFOW`/`ShellExecuteExW` in `shell/taskbar.rs`; registry queries in `app/platform/*`, `app/design/windows_palette.rs` |
| `Win32_System_SystemInformation` | `app` | `dock/metrics.rs` (`GetTickCount`), `widgets/telemetry.rs` |
| `Win32_System_Threading` | `core`, `shell`, `app` | `core/single_instance.rs` (`CreateMutexW`), `shell/{flyout_writer,session,tracker}.rs`, `app/*` |
| `Win32_UI_Accessibility` | `app` | `platform/win32.rs` (`HCF_HIGHCONTRASTON`, `HIGHCONTRASTW`) |
| `Win32_UI_Controls` | `app` | `design/spatial_glass.rs`, `platform/win32.rs`, `ui/prompt.rs`, `ui/settings/window_chrome.rs` |
| `Win32_UI_HiDpi` | `shell`, `app` | `shell/{taskbar,flyout_reposition/workers}.rs`, `app/{main,platform/win32}.rs` |
| `Win32_UI_Input_KeyboardAndMouse` | `shell`, `app` | `shell/{flyout_reposition*,taskbar,tracker}.rs`, `app/*` |
| `Win32_UI_Shell` | `shell`, `app` | `shell/{appbar,session,taskbar}.rs`, `app/dock/*`, `app/platform/*` |
| `Win32_UI_WindowsAndMessaging` | `shell`, `app` | `shell/*`, `app/*` |
