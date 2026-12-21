#![allow(clippy::borrow_as_ptr, clippy::undocumented_unsafe_blocks)]
use crate::telemetry::*;

#[derive(Clone, Copy)]
pub enum MediaCommand {
    TogglePlayback,
    Previous,
    Next,
}

// --- Network Speed ---

/// One adapter's cumulative octet counters, keyed by its stable `InterfaceLuid`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetInterfaceCounters {
    pub luid: u64,
    pub rx: u64,
    pub tx: u64,
}

/// A single `GetIfTable2` pass: the counted interfaces and the busiest adapter's alias.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetCountersReading {
    pub interfaces: Vec<NetInterfaceCounters>,
    pub adapter: String,
}

impl NetCountersReading {
    /// Single-interface reading (LUID 0), handy for tests and simple callers.
    #[must_use]
    pub fn single(rx: u64, tx: u64, adapter: impl Into<String>) -> Self {
        Self {
            interfaces: vec![NetInterfaceCounters { luid: 0, rx, tx }],
            adapter: adapter.into(),
        }
    }
}

#[derive(Default)]
pub struct NetSpeedSampler {
    /// Previous counters per interface; a speed is the sum of per-LUID deltas, so an
    /// adapter appearing, disappearing or resetting never injects its lifetime total.
    pub(crate) prev: Vec<NetInterfaceCounters>,
    pub(crate) prev_at: Option<Instant>,
    /// Last time a real adapter read was attempted (shared-cache throttle).
    last_attempt: Option<Instant>,
    pub rx_bps: Option<u64>,
    pub tx_bps: Option<u64>,
    pub session_rx: Option<u64>,
    pub session_tx: Option<u64>,
    pub adapter_name: String,
    pub(crate) session_incomplete: bool,
    /// Bumped on every real adapter read, so readers can tell a fresh sample from a
    /// throttled (cached) one and record history once per measurement.
    pub sample_generation: u64,
}

/// Absorbs timer jitter: a tick arriving a few milliseconds before the interval
/// boundary still reads the adapter instead of skipping a whole interval. Rates
/// always divide by the real elapsed time, so this never skews the reading.
const SAMPLE_INTERVAL_SLACK: Duration = Duration::from_millis(150);

impl NetSpeedSampler {
    pub fn sample(&mut self) -> Option<(u64, u64)> {
        self.apply_sample(read_net_counters(), Instant::now())
    }

    /// Samples at most once per `min_interval`; repeated calls in between reuse the
    /// last readings. Two dock runtimes sharing one sampler therefore read the
    /// adapter once per interval instead of once per dock tick.
    pub fn sample_shared(&mut self, min_interval: Duration) -> Option<(u64, u64)> {
        self.sample_throttled(min_interval, Instant::now(), read_net_counters)
    }

    pub(crate) fn sample_throttled(
        &mut self,
        min_interval: Duration,
        now: Instant,
        read: impl FnOnce() -> Option<NetCountersReading>,
    ) -> Option<(u64, u64)> {
        if self.last_attempt.is_some_and(|at| {
            now.saturating_duration_since(at) + SAMPLE_INTERVAL_SLACK < min_interval
        }) {
            return self.rx_bps.zip(self.tx_bps);
        }
        self.last_attempt = Some(now);
        self.apply_sample(read(), now)
    }

    /// Samples at most once per `min_interval`, reusing cached readings between intervals.
    pub fn sample_with_interval(&mut self, min_interval: Duration) -> Option<(u64, u64)> {
        self.sample_shared(min_interval)
    }

    pub(crate) fn apply_sample(
        &mut self,
        sample: Option<NetCountersReading>,
        now: Instant,
    ) -> Option<(u64, u64)> {
        self.sample_generation = self.sample_generation.wrapping_add(1);
        let Some(NetCountersReading {
            interfaces,
            adapter,
        }) = sample
        else {
            // Keep the per-LUID baseline: the next real read measures across the gap.
            self.rx_bps = None;
            self.tx_bps = None;
            self.adapter_name.clear();
            return None;
        };
        self.adapter_name = adapter;
        let result = self.prev_at.and_then(|prev_at| {
            // Only interfaces seen last time with non-decreasing counters contribute.
            // New interfaces start a baseline; reset ones re-baseline without a delta.
            let mut drx = 0u64;
            let mut dtx = 0u64;
            let mut matched = false;
            let mut counter_reset = false;
            for cur in &interfaces {
                if let Some(old) = self.prev.iter().find(|old| old.luid == cur.luid) {
                    if cur.rx >= old.rx && cur.tx >= old.tx {
                        matched = true;
                        drx = drx.saturating_add(cur.rx - old.rx);
                        dtx = dtx.saturating_add(cur.tx - old.tx);
                    } else {
                        counter_reset = true;
                    }
                }
            }
            if counter_reset {
                self.session_incomplete = true;
                self.session_rx = None;
                self.session_tx = None;
            }
            matched.then(|| {
                let dt = now.duration_since(prev_at).as_secs_f64().max(0.2);
                if !self.session_incomplete {
                    self.session_rx = Some(self.session_rx.unwrap_or(0).saturating_add(drx));
                    self.session_tx = Some(self.session_tx.unwrap_or(0).saturating_add(dtx));
                }
                ((drx as f64 / dt) as u64, (dtx as f64 / dt) as u64)
            })
        });
        self.prev = interfaces;
        self.prev_at = Some(now);
        (self.rx_bps, self.tx_bps) = result.map_or((None, None), |(rx, tx)| (Some(rx), Some(tx)));
        result
    }
}

/// Reads per-LUID cumulative octet counters in a single `GetIfTable2` call.
pub fn read_net_counters() -> Option<NetCountersReading> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    unsafe {
        if GetIfTable2(&mut table) != 0 || table.is_null() {
            return None;
        }
        // GetIfTable2 returns a variable-length allocation, not a one-row Rust array.
        // Derive the row pointer from the allocation base to preserve its provenance.
        type Row = windows_sys::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2;
        let count = std::ptr::addr_of!((*table).NumEntries).read() as usize;
        let offset = std::mem::offset_of!(MIB_IF_TABLE2, Table);
        if count > (isize::MAX as usize - offset) / std::mem::size_of::<Row>() {
            FreeMibTable(table.cast());
            return None;
        }
        let row_ptr = table.cast::<u8>().add(offset).cast::<Row>();
        let rows = std::slice::from_raw_parts(row_ptr, count);
        let alias_of = |r: &windows_sys::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2| {
            let end = r
                .Alias
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(r.Alias.len());
            String::from_utf16_lossy(&r.Alias[..end]).trim().to_owned()
        };
        // Prefer physical hardware, non-filter interfaces so WFP/NDIS filter layers do not
        // double-count every packet. Fall back to non-filter non-loopback interfaces when a
        // VM/VPN-only host has no hardware NIC marked `HardwareInterface`.
        let mut hw_ifaces = Vec::new();
        let mut hw_best_traffic = 0u64;
        let mut hw_best_name = String::new();

        let mut fb_ifaces = Vec::new();
        let mut fb_best_traffic = 0u64;
        let mut fb_best_name = String::new();

        for r in rows {
            if r.OperStatus != IfOperStatusUp || r.Type == 24 || r.Type == 131 {
                continue;
            }
            let flags = r.InterfaceAndOperStatusFlags._bitfield;
            let is_hardware = (flags & 0x01) != 0;
            let is_filter = (flags & 0x02) != 0;
            if is_filter {
                continue;
            }
            let entry = NetInterfaceCounters {
                luid: r.InterfaceLuid.Value,
                rx: r.InOctets,
                tx: r.OutOctets,
            };
            let total = r.InOctets.saturating_add(r.OutOctets);
            if is_hardware {
                hw_ifaces.push(entry);
                if total >= hw_best_traffic {
                    hw_best_traffic = total;
                    let alias = alias_of(r);
                    if !alias.is_empty() {
                        hw_best_name = alias;
                    }
                }
            } else {
                fb_ifaces.push(entry);
                if total >= fb_best_traffic {
                    fb_best_traffic = total;
                    let alias = alias_of(r);
                    if !alias.is_empty() {
                        fb_best_name = alias;
                    }
                }
            }
        }
        FreeMibTable(table.cast());
        if !hw_ifaces.is_empty() {
            Some(NetCountersReading {
                interfaces: hw_ifaces,
                adapter: hw_best_name,
            })
        } else if !fb_ifaces.is_empty() {
            Some(NetCountersReading {
                interfaces: fb_ifaces,
                adapter: fb_best_name,
            })
        } else {
            None
        }
    }
}

/// Sums the counted interfaces' totals (kept for callers that only need aggregate bytes).
pub fn read_total_net_bytes() -> Option<(u64, u64, String)> {
    let reading = read_net_counters()?;
    let (rx, tx) = reading.interfaces.iter().fold((0u64, 0u64), |(rx, tx), i| {
        (rx.saturating_add(i.rx), tx.saturating_add(i.tx))
    });
    Some((rx, tx, reading.adapter))
}

pub fn format_speed(bps: u64) -> String {
    format_speed_with(bps, false, true)
}

/// Formats a byte-per-second throughput reading using either bytes (`B/s`, `KB/s`, `MB/s`)
/// or bits (`bps`, `Kbps`, `Mbps`), optionally showing a decimal digit for megabyte/megabit values.
pub fn format_speed_with(bps: u64, bits: bool, decimals: bool) -> String {
    if bits {
        let bits_per_sec = bps.saturating_mul(8);
        if bits_per_sec >= 1_000_000 {
            let mbps = bits_per_sec as f64 / 1_000_000.0;
            if decimals {
                format!("{mbps:.1} Mbps")
            } else {
                format!("{} Mbps", mbps.round() as u64)
            }
        } else if bits_per_sec >= 1_000 {
            format!("{} Kbps", bits_per_sec / 1_000)
        } else {
            format!("{bits_per_sec} bps")
        }
    } else if bps >= 1_048_576 {
        let mb_per_sec = bps as f64 / 1_048_576.0;
        if decimals {
            format!("{mb_per_sec:.1} MB/s")
        } else {
            format!("{} MB/s", mb_per_sec.round() as u64)
        }
    } else if bps >= 1024 {
        format!("{} KB/s", bps / 1024)
    } else {
        format!("{bps} B/s")
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const GB: f64 = 1_073_741_824.0;
    const MB: f64 = 1_048_576.0;
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{} GB", culture_number(b / GB, 2))
    } else if b >= MB {
        format!("{} MB", culture_number(b / MB, 1))
    } else if b >= KB {
        format!("{} KB", culture_number(b / KB, 0))
    } else {
        format!("{bytes} B")
    }
}

// --- System & Bluetooth Battery ---
