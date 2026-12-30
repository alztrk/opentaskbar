//! Production-linked seam tests for the cross-workstream fixes that core can
//! reach only indirectly.
//!
//! Everything core can reach directly is exercised against the real
//! production API (`single_instance`). The remaining tests pin invariants
//! that have no in-crate behavioural counterpart: the radio write must never
//! block the UI thread or call `GetResults` on a void WinRT `Set` action,
//! and the Night Light CloudStore blob constants must keep their exact
//! Windows-compatible byte values (a self-consistent encode/decode round
//! trip in the widgets crate would not catch a constant drifted on both
//! sides). Behavioural coverage for the other seams lives in the owning
//! crates (platform radio, widgets Night Light, shell watchdog, app
//! monitor enumeration, app auto-hide and app updater) and is not
//! duplicated here.
// Integration tests exercise failure paths by design: `unwrap`/`expect`/`panic!`
// keep assertions terse, and `let _ = ...` is best-effort cleanup of temp files.
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::let_underscore_must_use,
        clippy::let_underscore_untyped
    )
)]

mod common;

// ---------------------------------------------------------------------------
// Single-instance mutex, real production API.
// ---------------------------------------------------------------------------

#[cfg(windows)]
#[test]
fn single_instance_mutex_allows_one_process_and_releases_on_drop() {
    use opentaskbar_core::single_instance::{
        MUTEX_NAME, SingleInstance, UNINSTALL_CLEANUP_MUTEX_NAME,
    };

    assert_eq!(
        MUTEX_NAME, r"Local\OpenTaskbar.SingleInstance",
        "mutex name is a cross-process contract"
    );
    assert_eq!(
        UNINSTALL_CLEANUP_MUTEX_NAME, r"Local\OpenTaskbar.UninstallCleanup",
        "uninstall cleanup exclusion is a cross-process contract"
    );
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let name = format!(r"Local\OpenTaskbar.Test.{}.{}", std::process::id(), nanos);
    let first = SingleInstance::acquire(&name).expect("first acquire must succeed");
    assert!(
        SingleInstance::acquire(&name).is_none(),
        "a second instance must exit instead of opening a second dock"
    );
    drop(first);
    let third = SingleInstance::acquire(&name).expect("drop must release the mutex");
    drop(third);
}

/// The test starts itself again: the child only holds the mutex named in the
/// environment until its stdin closes.
#[cfg(windows)]
#[test]
fn holders_reports_exactly_the_process_that_keeps_the_mutex() {
    use opentaskbar_core::single_instance::{SingleInstance, holders};
    use std::io::{BufRead, BufReader, Read};
    use std::process::{Command, Stdio};

    const CHILD_MUTEX: &str = "OPENTASKBAR_TEST_HOLD_MUTEX";
    if let Ok(name) = std::env::var(CHILD_MUTEX) {
        let _lock = SingleInstance::acquire(&name).unwrap();
        println!("\nheld");
        let _ = std::io::stdin().read(&mut [0]);
        return;
    }

    let name = format!(r"Local\OpenTaskbar.Test.Holders.{}", std::process::id());
    assert_eq!(
        holders(&name, |_| true),
        None,
        "an absent mutex has no holders"
    );
    let exe = std::env::current_exe().unwrap();
    let mut child = Command::new(&exe)
        .args([
            "--exact",
            "holders_reports_exactly_the_process_that_keeps_the_mutex",
            "--nocapture",
        ])
        .env(CHILD_MUTEX, &name)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap()).lines();
    let held = output.any(|line| line.unwrap() == "held");
    let own_name = exe.file_name().unwrap().to_string_lossy().into_owned();
    let found = holders(&name, |image| image.eq_ignore_ascii_case(&own_name));
    let filtered = holders(&name, |_| false);
    drop(child.stdin.take());
    child.wait().unwrap();
    drop(output);

    assert!(held);
    assert_eq!(found, Some(vec![child.id()]));
    assert_eq!(filtered, Some(Vec::new()));
}

#[cfg(windows)]
#[test]
fn process_command_line_reads_the_current_process() {
    let command_line = opentaskbar_core::single_instance::process_command_line(std::process::id())
        .expect("current process command line");
    assert_ne!(command_line, "");
}

#[cfg(not(windows))]
#[test]
fn single_instance_mutex_is_windows_only() {
    // `single_instance` is #[cfg(windows)]; nothing to acquire on other hosts.
    assert!(!cfg!(windows));
}

// ---------------------------------------------------------------------------
// Radio::set seam.
// ---------------------------------------------------------------------------

/// The radio module landed `set_blocking` for background callers: `set` (the UI-thread API)
/// now only spawns a detached worker and flips the cached state, while the real
/// WinRT write polls `IAsyncInfo::Status` instead of calling `GetResults` on the
/// void Set action. Check the shipped bodies, not a local copy of the old seam.
#[test]
fn production_radio_set_spawns_a_detached_worker_and_polls_completion() {
    let source = common::source("crates/opentaskbar-platform/src/radio.rs").replace("\r\n", "\n");
    let body_of = |marker: &str| -> &str {
        let at = source.find(marker).expect("production function must exist");
        let body = &source[at..];
        &body[..body.find("\n}\n").unwrap_or(body.len())]
    };

    let ui_set = body_of("pub fn set(kind: &str, on: bool) -> bool");
    assert!(
        ui_set.contains("std::thread::Builder::new()"),
        "the UI thread must hand the write to a worker"
    );
    assert!(
        !ui_set.contains("join()"),
        "UI thread must never block on a worker join"
    );
    assert!(
        ui_set.contains("begin_set_request(kind_value, Some(on))")
            && body_of("fn begin_set_request(").contains("cache_toggle(kind_value, on)"),
        "the chip must flip optimistically before the worker finishes"
    );
    assert!(
        ui_set.contains("set_in_apartment(") && ui_set.contains("refresh_async()"),
        "the worker must perform the write and refresh fire-and-forget"
    );
    assert!(
        !ui_set.contains("set_blocking("),
        "the blocking sibling must never be called from the UI thread"
    );

    let apartment = body_of("fn set_in_apartment(");
    assert!(
        apartment.contains("wait_async_enum(") && source.contains("fn wait_async_enum("),
        "poll IAsyncInfo::Status before reading the enum result"
    );
    assert!(
        !apartment.contains("get_results"),
        "GetResults on a void Set action is invalid"
    );

    let blocking = body_of("pub fn set_blocking(");
    assert!(
        blocking.contains("on_worker(") && blocking.contains("refresh_async()"),
        "set_blocking deliberately joins a COM worker for background callers"
    );
}

// ---------------------------------------------------------------------------
// Night Light registry payloads .
// ---------------------------------------------------------------------------

fn read_varint(data: &[u8]) -> Option<(u64, &[u8])> {
    let mut value = 0u64;
    for (i, &byte) in data.iter().take(10).enumerate() {
        if i == 9 && byte > 1 {
            return None;
        }
        value |= u64::from(byte & 0x7f) << (i * 7);
        if byte & 0x80 == 0 {
            return Some((value, &data[i + 1..]));
        }
    }
    None
}

fn write_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(((value as u8) & 0x7f) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

/// Decode the CloudStore `Data` blob the same way the production helper does.
fn decode_night_light(data: &[u8], envelope: &[u8], payload: &[u8], bond: &[u8]) -> Option<bool> {
    const EMPTY_ENVELOPE: [u8; 13] = [0x43, 0x42, 1, 0, 0x0A, 2, 1, 0, 0x2A, 0x2A, 0, 0, 0];
    let header = usize::from(data.len() >= 16 && data.starts_with(&[2, 0, 0, 0])) * 16;
    let mut rest = &data[header..];
    if rest == EMPTY_ENVELOPE {
        return Some(false);
    }
    rest = rest.strip_prefix(envelope)?;
    let (_, rest) = read_varint(rest)?;
    let rest = rest.strip_prefix(payload)?;
    let (length, rest) = read_varint(rest)?;
    if rest.len() < 3 || !rest.ends_with(&[0, 0, 0]) {
        return None;
    }
    let body = &rest[..rest.len() - 3];
    if length != body.len() as u64 {
        return None;
    }
    let flags = body.strip_prefix(bond)?;
    Some(flags.starts_with(&[0x10, 0]))
}

fn night_light_blob(envelope: &[u8], payload: &[u8], bond: &[u8], on: bool) -> Vec<u8> {
    // Production strips a 16-byte CloudStore header when the blob starts with
    // `[2,0,0,0]`; fill it with zeros so the envelope starts at the right offset.
    let mut blob = vec![0u8; 16];
    blob[..4].copy_from_slice(&[2, 0, 0, 0]);
    blob.extend_from_slice(envelope);
    blob.push(0x01); // varint modified timestamp
    blob.extend_from_slice(payload);
    let mut body = Vec::new();
    body.extend_from_slice(bond);
    body.extend_from_slice(if on { &[0x10, 0][..] } else { &[0x11, 0][..] });
    body.push(0); // Bond struct stop byte
    write_varint(&mut blob, body.len() as u64);
    blob.extend_from_slice(&body);
    blob.extend_from_slice(&[0, 0, 0]);
    blob
}

#[test]
fn night_light_payload_vectors_use_the_production_constants() {
    const TELEMETRY: &str = "crates/opentaskbar-widgets/src/telemetry/night_light.rs";
    let source = common::source(TELEMETRY);
    let envelope = common::byte_array_const(&source, "ENVELOPE_PREFIX")
        .expect("ENVELOPE_PREFIX must be a byte array");
    let payload = common::byte_array_const(&source, "PAYLOAD_PREFIX")
        .expect("PAYLOAD_PREFIX must be a byte array");
    let bond =
        common::byte_array_const(&source, "BOND_HEADER").expect("BOND_HEADER must be a byte array");
    let empty = common::byte_array_const(&source, "EMPTY_ENVELOPE")
        .expect("EMPTY_ENVELOPE must be a byte array");
    assert_eq!(envelope, vec![0x43, 0x42, 1, 0, 0x0A, 2, 1, 0, 0x2A, 6]);
    assert_eq!(payload, vec![0x2A, 0x2B, 0x0E]);
    assert_eq!(bond, vec![0x43, 0x42, 1, 0]);

    assert_eq!(
        decode_night_light(&empty, &envelope, &payload, &bond),
        Some(false)
    );
    assert_eq!(
        decode_night_light(
            &night_light_blob(&envelope, &payload, &bond, true),
            &envelope,
            &payload,
            &bond
        ),
        Some(true)
    );
    assert_eq!(
        decode_night_light(
            &night_light_blob(&envelope, &payload, &bond, false),
            &envelope,
            &payload,
            &bond
        ),
        Some(false)
    );
    assert_eq!(decode_night_light(&[], &envelope, &payload, &bond), None);
    assert_eq!(
        decode_night_light(b"not a CloudStore blob", &envelope, &payload, &bond),
        None
    );

    common::assert_source_has(
        TELEMETRY,
        &[
            "fn decode_night_light_on(",
            "fn encode_night_light_toggle(",
            "pub fn read_night_light() -> Option<bool>",
            "pub fn toggle_night_light() -> bool",
        ],
    );
}
