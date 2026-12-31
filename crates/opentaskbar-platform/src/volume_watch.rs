//! Push notifications for the default output endpoint's master volume and mute.
//!
//! Core Audio calls these callbacks on its own worker threads for every level or mute change,
//! whatever caused it (hardware keys, keyboard volume knobs, the Windows mixer, other apps).
//! The callbacks only store the newest reading in atomics and post one coalesced message to
//! the owning dock window; all UI state stays on the dock thread. This replaces waiting for
//! the 2 s widget poll before the Dynamic Island volume HUD can react.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, EDataFlow, ERole, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, eMultimedia, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::{BOOL, Interface, PCWSTR, Result, implement};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Output volume as reported by Core Audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VolumeLevel {
    /// `0..=100`.
    pub pct: u8,
    pub muted: bool,
}

impl VolumeLevel {
    fn from_scalar(scalar: f32, muted: bool) -> Self {
        let scalar = if scalar.is_finite() {
            scalar.clamp(0.0, 1.0)
        } else {
            0.0
        };
        // The clamp above bounds the product to `0.0..=100.0`.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let pct = (scalar * 100.0).round() as u8;
        Self { pct, muted }
    }

    fn pack(self) -> u32 {
        u32::from(self.pct) | (u32::from(self.muted) << 8)
    }

    fn unpack(bits: u32) -> Self {
        Self {
            pct: (bits & 0xFF).min(100) as u8,
            muted: bits & 0x100 != 0,
        }
    }
}

/// State shared between the Core Audio callback threads and the dock UI thread.
struct Signal {
    hwnd: isize,
    level_msg: u32,
    endpoint_msg: u32,
    /// Upper 48 bits hold a monotonic publication generation; lower 16 bits hold
    /// `VolumeLevel::pack()`. Packing both into one atomic lets `rebind` seed the
    /// initial reading only when no callback has published since registration.
    latest: AtomicU64,
    /// Set while a level message is queued, so a spinning knob posts one message per UI turn.
    pending: AtomicBool,
}

impl Signal {
    fn pack_state(generation: u64, level: VolumeLevel) -> u64 {
        (generation << 16) | u64::from(level.pack())
    }

    fn unpack_level(state: u64) -> VolumeLevel {
        VolumeLevel::unpack(u32::try_from(state & 0xFFFF).unwrap_or(0))
    }

    fn snapshot_token(&self) -> u64 {
        self.latest.load(Ordering::Acquire)
    }

    /// Publishes a live Core Audio notification reading and advances the generation.
    fn publish_notify(&self, level: VolumeLevel) {
        let mut cur = self.latest.load(Ordering::Acquire);
        loop {
            let next_gen = (cur >> 16).wrapping_add(1);
            let next = Self::pack_state(next_gen, level);
            match self
                .latest
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => break,
                Err(actual) => cur = actual,
            }
        }
    }

    /// Seeds `level` only if no callback has published since `expected_token` was
    /// captured before registration. Returns the surviving reading.
    fn seed_if_unmodified(&self, expected_token: u64, level: VolumeLevel) -> VolumeLevel {
        let next_gen = (expected_token >> 16).wrapping_add(1);
        let candidate = Self::pack_state(next_gen, level);
        match self.latest.compare_exchange(
            expected_token,
            candidate,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => level,
            Err(actual) => Self::unpack_level(actual),
        }
    }

    fn take_level(&self) -> VolumeLevel {
        self.pending.store(false, Ordering::Release);
        Self::unpack_level(self.latest.load(Ordering::Acquire))
    }

    fn post(&self, msg: u32) {
        // SAFETY: `PostMessageW` is thread-safe; a destroyed window only makes it fail.
        unsafe {
            PostMessageW(self.hwnd as HWND, msg, 0, 0);
        }
    }
}

/// The COM object Core Audio calls back into.
mod notifier {
    // The `implement` expansion trips these pedantic lints in generated code.
    #![allow(clippy::inline_always, clippy::ref_as_ptr)]

    use super::{
        AUDIO_VOLUME_NOTIFICATION_DATA, Arc, DEVICE_STATE, EDataFlow, ERole,
        IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl, IMMNotificationClient,
        IMMNotificationClient_Impl, Ordering, PCWSTR, PROPERTYKEY, Result, Signal, VolumeLevel,
        eMultimedia, eRender, implement,
    };

    #[implement(IAudioEndpointVolumeCallback, IMMNotificationClient)]
    pub(super) struct Notifier {
        pub(super) signal: Arc<Signal>,
    }

    impl IAudioEndpointVolumeCallback_Impl for Notifier_Impl {
        fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
            // SAFETY: Core Audio passes a valid notification for the duration of the call; null is
            // tolerated defensively.
            let Some(data) = (unsafe { data.as_ref() }) else {
                return Ok(());
            };
            let level = VolumeLevel::from_scalar(data.fMasterVolume, data.bMuted.as_bool());
            self.signal.publish_notify(level);
            if !self.signal.pending.swap(true, Ordering::AcqRel) {
                self.signal.post(self.signal.level_msg);
            }
            Ok(())
        }
    }

    impl IMMNotificationClient_Impl for Notifier_Impl {
        fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
            Ok(())
        }

        fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
            Ok(())
        }

        fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
            Ok(())
        }

        fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
            // Matches the endpoint `bind_default` follows; re-binding must not happen on this
            // thread (Core Audio forbids unregistering from inside a callback).
            if flow == eRender && role == eMultimedia {
                self.signal.post(self.signal.endpoint_msg);
            }
            Ok(())
        }

        fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
            Ok(())
        }
    }
}

use notifier::Notifier;

/// Owns the Core Audio registrations; create, use and drop it on one COM STA thread.
pub struct VolumeWatcher {
    enumerator: IMMDeviceEnumerator,
    client: IMMNotificationClient,
    callback: IAudioEndpointVolumeCallback,
    endpoint: Option<IAudioEndpointVolume>,
    signal: Arc<Signal>,
}

impl VolumeWatcher {
    /// Starts watching the default output endpoint. Volume changes post `level_msg` and default
    /// output device changes post `endpoint_msg` to `hwnd`; answer them with
    /// [`Self::take_level`] and [`Self::rebind`].
    pub fn start(hwnd: isize, level_msg: u32, endpoint_msg: u32) -> Result<Self> {
        let signal = Arc::new(Signal {
            hwnd,
            level_msg,
            endpoint_msg,
            latest: AtomicU64::new(0),
            pending: AtomicBool::new(false),
        });
        let callback: IAudioEndpointVolumeCallback = Notifier {
            signal: Arc::clone(&signal),
        }
        .into();
        let client: IMMNotificationClient = callback.cast()?;
        // SAFETY: plain COM activation and registration on the caller's initialized apartment;
        // `Drop` unregisters `client` before the enumerator is released.
        let enumerator: IMMDeviceEnumerator = unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            enumerator.RegisterEndpointNotificationCallback(&client)?;
            enumerator
        };
        let mut watcher = Self {
            enumerator,
            client,
            callback,
            endpoint: None,
            signal,
        };
        watcher.rebind();
        Ok(watcher)
    }

    /// Follows the current default output device and returns its level, or `None` when no
    /// output device is available.
    pub fn rebind(&mut self) -> Option<VolumeLevel> {
        self.unbind();
        // SAFETY: COM calls on the apartment that created `self`; the callback registered here
        // is unregistered in `unbind` before `endpoint` is released.
        let (endpoint, read_level, before_register) = unsafe {
            let device = self
                .enumerator
                .GetDefaultAudioEndpoint(eRender, eMultimedia)
                .ok()?;
            let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
            // Capture the generation token immediately before callback registration so
            // any notification published during or after registration wins over the read.
            let before_register = self.signal.snapshot_token();
            if let Err(err) = endpoint.RegisterControlChangeNotify(&self.callback) {
                opentaskbar_core::log::warn(format!("Volume change notifications failed: {err}"));
                return None;
            }
            let level = VolumeLevel::from_scalar(
                endpoint.GetMasterVolumeLevelScalar().unwrap_or(0.0),
                endpoint.GetMute().is_ok_and(BOOL::as_bool),
            );
            (endpoint, level, before_register)
        };
        let surviving = self.signal.seed_if_unmodified(before_register, read_level);
        self.endpoint = Some(endpoint);
        Some(surviving)
    }

    /// Newest reading for a queued level message; re-arms the next post.
    pub fn take_level(&self) -> VolumeLevel {
        self.signal.take_level()
    }

    fn unbind(&mut self) {
        if let Some(endpoint) = self.endpoint.take() {
            // SAFETY: unregisters the callback registered on this endpoint in `rebind`.
            let _ = unsafe { endpoint.UnregisterControlChangeNotify(&self.callback) };
        }
    }
}

impl Drop for VolumeWatcher {
    fn drop(&mut self) {
        self.unbind();
        // SAFETY: balances the registration in `start`.
        let _ = unsafe {
            self.enumerator
                .UnregisterEndpointNotificationCallback(&self.client)
        };
    }
}

#[cfg(test)]
mod tests;
