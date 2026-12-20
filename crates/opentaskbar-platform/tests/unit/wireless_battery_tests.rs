use super::*;

#[test]
fn probe_completion_wakes_on_exit_and_honours_deadline() {
    let completion = Arc::new(ProbeCompletion::default());
    assert!(completion.wait_all(Instant::now()), "nothing registered");

    completion.register();
    let done = ProbeDone(Arc::clone(&completion));
    let started = Instant::now();
    let handle = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(30));
        drop(done);
    });
    assert!(completion.wait_all(Instant::now() + Duration::from_secs(5)));
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "woken, not timed out"
    );
    handle.join().unwrap();

    completion.register();
    let _held = ProbeDone(Arc::clone(&completion));
    assert!(!completion.wait_all(Instant::now() + Duration::from_millis(20)));
}
#[test]
fn try_claim_source_prevents_duplicates_and_releases_on_drop() {
    let first = try_claim_source(BatterySource::SteelSeriesGg);
    assert!(first.is_some(), "initial claim must succeed");
    assert!(
        try_claim_source(BatterySource::SteelSeriesGg).is_none(),
        "duplicate concurrent claim for the same source must be rejected"
    );
    let other = try_claim_source(BatterySource::LogitechGHub);
    assert!(
        other.is_some(),
        "different sources must be claimable concurrently"
    );
    drop(first);
    let reclaimed = try_claim_source(BatterySource::SteelSeriesGg);
    assert!(
        reclaimed.is_some(),
        "slot must be released when guard is dropped"
    );
    drop(reclaimed);
    drop(other);
}

#[test]
fn live_polling_covers_every_probe_provider() {
    // The loopback providers used to exist only in `run_probe`, so they
    // could never appear in a live snapshot. Guard the complete list.
    for source in [
        BatterySource::XInput,
        BatterySource::LogitechHidPlusPlus,
        BatterySource::RazerHid,
        BatterySource::SteelSeriesHid,
        BatterySource::StandardHid,
        BatterySource::BluetoothGatt,
        BatterySource::AsusRogHid,
        BatterySource::CorsairHid,
        BatterySource::GamepadHid,
        BatterySource::HyperXHid,
        BatterySource::CompxAtkVxe,
        BatterySource::Keyboard24gHid,
        BatterySource::Bluetooth,
        BatterySource::LogitechGHub,
        BatterySource::SteelSeriesGg,
    ] {
        assert!(
            ALL_SOURCES.contains(&source),
            "{source:?} must be polled by read_all()"
        );
    }
}

#[test]
fn disk_cache_path_is_the_shared_reference_file() {
    let aggregator = WirelessBatteryAggregator::new(AggregatorSettings::default());
    assert_eq!(
        aggregator.cache_path.as_deref(),
        Some(
            opentaskbar_core::paths::shared_app_data_dir()
                .join("wireless-battery-cache.json")
                .as_path()
        )
    );
}

#[test]
fn reads_reference_bom_and_pascalcase_cache_fields() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "ot-wb-reference-cache-{}-{unique}",
        std::process::id()
    ));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("wireless-battery-cache.json");
    let sampled = unix_secs_to_rfc3339(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            - 30,
    );
    let document = format!(
        "\u{feff}{{\"reference-key\":{{\"Id\":\"hid:046D:C52B\",\"Name\":\"Mouse\",\"BatteryLevel\":72,\"IsCharging\":true,\"Source\":2,\"SampledAt\":\"{sampled}\"}}}}"
    );
    std::fs::write(&path, document).expect("reference-format cache fixture must be writable");
    let mut aggregator =
        WirelessBatteryAggregator::new(AggregatorSettings::default()).with_cache_path(path.clone());
    aggregator.ensure_loaded(Instant::now());
    let cached = aggregator
        .cache
        .get("hid:046d:c52b")
        .expect("BOM + PascalCase entry must load");
    assert_eq!(cached.name, "Mouse");
    assert_eq!(cached.level, 72);
    assert!(cached.charging);
    assert_eq!(cached.source, BatterySource::SteelSeriesHid);
    assert!(cached.stale);

    aggregator.save(Instant::now());
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(
        saved.starts_with('\u{feff}'),
        "reference writes a UTF-8 BOM"
    );
    assert!(saved.contains("\"BatteryLevel\":72"));
    assert!(saved.contains("\"SampledAt\":"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reference_timestamp_parser_handles_offsets() {
    assert_eq!(
        reference_timestamp_secs("2026-11-27T12:34:56+00:00"),
        reference_timestamp_secs("2026-11-27T12:34:56Z")
    );
    assert_eq!(
        reference_timestamp_secs("2026-11-27T12:34:56.1234567+03:00"),
        reference_timestamp_secs("2026-11-27T09:34:56Z")
    );
    assert_eq!(reference_timestamp_secs("bad"), None);
}

#[test]
fn xinput_coarse_levels_map_without_fake_percent() {
    assert_eq!(xinput_level_01(0), Some(0.05));
    assert_eq!(xinput_level_01(1), Some(0.20));
    assert_eq!(xinput_level_01(2), Some(0.60));
    assert_eq!(xinput_level_01(3), Some(1.00));
    assert_eq!(xinput_level_01(4), None);
    assert_eq!(coarse_level_text(BatterySource::XInput, 0.20), Some("Low"));
    assert_eq!(coarse_level_text(BatterySource::RazerHid, 0.5), None);
}

#[test]
fn device_id_normalizes_serial_and_falls_back_to_path_hash() {
    assert_eq!(
        build_device_id("hid", 0x046D, 0xC52B, "  SN#12345  ", r"\\?\hid#ignored"),
        "hid:046D:C52B:SN12345"
    );
    let first = build_device_id("hid", 0x046D, 0xC52B, "", r"\\?\hid#one");
    let second = build_device_id("hid", 0x046D, 0xC52B, "", r"\\?\hid#two");
    assert_ne!(first, second);
    assert_eq!(
        first,
        build_device_id("hid", 0x046D, 0xC52B, "", r"\\?\hid#one")
    );
    assert!(first.starts_with("hid:046D:C52B:"));
    assert_eq!(first.len(), "hid:046D:C52B:00000000".len());
}

#[test]
fn wired_device_name_filter() {
    assert!(is_ignored_wired_device(""));
    assert!(is_ignored_wired_device("  Wraith W75 Keyboard  "));
    assert!(is_ignored_wired_device("HyperX Cloud II Wired"));
    assert!(is_ignored_wired_device("Wraith W75 Wireless Headset"));
    assert!(!is_ignored_wired_device("Xbox Wireless Controller"));
    let wired = reading(
        "hid:2E3C:C368:1".into(),
        "Unknown".into(),
        0.5,
        true,
        false,
        BatterySource::StandardHid,
    );
    assert!(is_ignored_wired_reading(&wired));
}

#[test]
fn standard_hid_logical_range_scaling() {
    assert_eq!(normalize_logical_to_percent(50, 0, 100), 50);
    assert_eq!(normalize_logical_to_percent(5, 0, 10), 50);
    assert_eq!(normalize_logical_to_percent(3, 1, 4), 67);
    assert_eq!(normalize_logical_to_percent(101, 0, 100), -1);
    assert_eq!(normalize_logical_to_percent(200, 0, 1000), 20);
    assert_eq!(normalize_logical_to_percent(70, 0, 10), -1);
}

#[test]
fn razer_crc_checksum_validates_reply() {
    let request = razer_build_command(RAZER_CMD_BATTERY, 0x1F, false);
    assert_eq!(request.len(), RAZER_PAYLOAD_LEN);
    assert_eq!(request[88], razer_xor_crc(&request));
    let mut framed = vec![0u8; RAZER_BUFFER_LEN];
    framed[1..].copy_from_slice(&request);
    assert_eq!(razer_xor_crc(&framed), request[88]);
    let mut reply = vec![0u8; RAZER_BUFFER_LEN];
    reply[1] = RAZER_STATUS_SUCCESS;
    reply[7] = RAZER_COMMAND_CLASS_POWER;
    reply[8] = RAZER_CMD_BATTERY;
    reply[10] = 200;
    reply[89] = razer_xor_crc(&reply);
    assert_eq!(razer_parse_reply(&reply, RAZER_CMD_BATTERY), Some(200));
    reply[20] ^= 0x01;
    assert_eq!(razer_parse_reply(&reply, RAZER_CMD_BATTERY), None);
    assert!((razer_level_01(255) - 1.0).abs() < f32::EPSILON);
}

#[test]
fn logitech_unified_and_voltage_parsing() {
    let mut reply = [0u8; 7];
    reply[0] = HIDPP_LONG_REPORT;
    reply[1] = 0xFF;
    reply[2] = 0x03;
    reply[4] = 75;
    reply[5] = 0;
    reply[6] = 0x01;
    assert_eq!(hidpp_parse_unified(&reply, 0xFF, 3), Some((0.75, true)));
    assert_eq!(hidpp_parse_status(&reply, 0xFF, 3), Some((0.75, true)));
    reply[4] = 0;
    reply[5] = 0x02;
    assert_eq!(hidpp_parse_unified(&reply, 0xFF, 3), Some((0.20, true)));
    assert_eq!(estimate_percent_from_voltage_mv(3500), 0);
    assert_eq!(estimate_percent_from_voltage_mv(4180), 100);
    assert!((estimate_percent_from_voltage_mv(3700) - 20).abs() <= 1);
}

#[test]
fn steelseries_step_scaling_and_protocol_parsing() {
    assert!((ss_scale8(4) - 0.5).abs() < f32::EPSILON);
    assert!((ss_scale4(2) - 0.5).abs() < f32::EPSILON);
    assert_eq!(ss_protocol_for_pid(0x12E0), Some(SsProtocol::NovaPro));
    assert_eq!(ss_protocol_for_pid(0x2202), Some(SsProtocol::Nova7));
    assert_eq!(ss_protocol_for_pid(0x1858), Some(SsProtocol::Mouse));
    let mut reply = vec![0u8; 16];
    reply[0] = 0x06;
    reply[1] = 0xB0;
    reply[6] = 8;
    reply[7] = 4;
    reply[15] = 0x08;
    let parsed = ss_parse(SsProtocol::NovaPro, &reply).expect("valid nova pro reply");
    assert!((parsed.level - 1.0).abs() < f32::EPSILON);
    assert!(parsed.connected && !parsed.charging);
    assert_eq!(parsed.spare, Some(0.5));
}

fn nova_pro_collection(
    path: &str,
    usage_page: u16,
    usage: u16,
    feature_len: u16,
    input_len: u16,
    output_len: u16,
) -> HidDevice {
    HidDevice {
        path: path.to_owned(),
        vid: 0x1038,
        pid: 0x12E0,
        usage_page,
        usage,
        input_len,
        output_len,
        feature_len,
        product: "Arctis Nova Pro Wireless".to_owned(),
        serial: "NOVAPRO123".to_owned(),
        container: "11111111-2222-3333-4444-555555555555".to_owned(),
        battery_caps: Vec::new(),
    }
}

#[test]
fn steelseries_12e0_frames_boundaries_and_empty_vs_full_spare() {
    // Spec vector 1: online + spare (step 5 -> 62%, spare 7 -> 87%)
    let mut online = vec![0u8; 64];
    online[0] = 0x06;
    online[1] = 0xB0;
    online[6] = 5;
    online[7] = 7;
    online[15] = 0x08;
    let parsed = ss_parse(SsProtocol::NovaPro, &online).expect("online + spare");
    assert_eq!((parsed.level * 100.0).round() as i32, 62);
    assert_eq!(parsed.spare.map(|s| (s * 100.0).round() as i32), Some(87));
    assert!(parsed.connected && !parsed.charging);

    // Spec vector 2: offline + empty spare slot (0 => None, never 0%)
    let mut off_empty = vec![0u8; 64];
    off_empty[0] = 0x06;
    off_empty[1] = 0xB0;
    off_empty[6] = 0;
    off_empty[7] = 0;
    off_empty[15] = 0x01;
    let parsed = ss_parse(SsProtocol::NovaPro, &off_empty).expect("offline + empty bay");
    assert!(!parsed.connected && !parsed.charging);
    assert_eq!(parsed.spare, None, "empty spare slot must be None, not 0%");

    // Spec vector 3: offline + full spare (step 8 -> 100%)
    let mut off_full = off_empty.clone();
    off_full[7] = 8;
    let parsed = ss_parse(SsProtocol::NovaPro, &off_full).expect("offline + full spare");
    assert!(!parsed.connected && !parsed.charging);
    assert_eq!(parsed.spare, Some(1.0));

    // Charging (status 0x02) + boundary levels: headset 0% (critical) & 100%, spare 1 (12%) & 9 (ignored)
    let mut chg = online.clone();
    chg[0] = 0x07;
    chg[6] = 0;
    chg[7] = 1;
    chg[15] = 0x02;
    let parsed = ss_parse(SsProtocol::NovaPro, &chg).expect("charging at 0% + spare step 1");
    assert!(parsed.connected && parsed.charging);
    assert_eq!((parsed.level * 100.0).round() as i32, 0);
    assert_eq!(parsed.spare.map(|s| (s * 100.0).round() as i32), Some(12));

    chg[6] = 8;
    chg[7] = 9;
    let parsed =
        ss_parse(SsProtocol::NovaPro, &chg).expect("headset 100%, out-of-range spare ignored");
    assert_eq!((parsed.level * 100.0).round() as i32, 100);
    assert_eq!(parsed.spare, None);

    // Out-of-range headset step while connected is rejected.
    chg[6] = 9;
    assert!(ss_parse(SsProtocol::NovaPro, &chg).is_none());

    // Leading 0x00 Windows report-id framing still parses.
    let mut framed = vec![0u8; 65];
    framed[1..].copy_from_slice(&online);
    let parsed = ss_parse(SsProtocol::NovaPro, &framed).expect("65-byte framed reply");
    assert_eq!((parsed.level * 100.0).round() as i32, 62);

    // Wrong echo, bad status, and short frame are rejected.
    let mut bad_echo = online.clone();
    bad_echo[1] = 0xB1;
    assert!(ss_parse(SsProtocol::NovaPro, &bad_echo).is_none());
    let mut bad_id = online.clone();
    bad_id[0] = 0x05;
    assert!(ss_parse(SsProtocol::NovaPro, &bad_id).is_none());
    let mut bad_status = online.clone();
    bad_status[15] = 0x04;
    assert!(ss_parse(SsProtocol::NovaPro, &bad_status).is_none());
    assert!(ss_parse(SsProtocol::NovaPro, &online[..15]).is_none());
}

#[test]
fn steelseries_12e0_prefers_ffc0_in_both_enumeration_orders() {
    let ff00 = nova_pro_collection(
        r"\\?\hid#vid_1038&pid_12e0&mi_03&col01#1",
        0xFF00,
        0x0001,
        64,
        64,
        64,
    );
    let ffc0_feat1024 = nova_pro_collection(
        r"\\?\hid#vid_1038&pid_12e0&mi_04&col01#2",
        0xFFC0,
        0x0001,
        1024,
        64,
        64,
    );
    let ffc0_mi03 = nova_pro_collection(
        r"\\?\hid#vid_1038&pid_12e0&mi_03&col02#3",
        0xFFC0,
        0x0001,
        64,
        64,
        64,
    );

    // Both FF00-first and FFC0-first select only FFC0:0001.
    for pair in [
        vec![ff00.clone(), ffc0_feat1024.clone()],
        vec![ffc0_feat1024.clone(), ff00.clone()],
    ] {
        let selected = ss_select_candidates(&pair);
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].0.usage_page, 0xFFC0);
        assert_eq!(selected[0].0.feature_len, 1024);
    }

    // Multiple FFC0 collections always put interface 4 / feature 1024 ahead of interface 3.
    for pair in [
        vec![ffc0_mi03.clone(), ffc0_feat1024.clone()],
        vec![ffc0_feat1024.clone(), ffc0_mi03.clone()],
    ] {
        let selected = ss_select_candidates(&pair);
        assert_eq!(selected.len(), 2);
        assert_eq!(selected[0].0.feature_len, 1024);
        assert_eq!(hid_interface_number(&selected[0].0.path), Some(4));
        assert_eq!(hid_interface_number(&selected[1].0.path), Some(3));
    }
}

#[test]
fn steelseries_12e0_offline_headset_keeps_live_spare_and_skips_second_probe() {
    let ffc0_mi04 = nova_pro_collection(
        r"\\?\hid#vid_1038&pid_12e0&mi_04&col01#1",
        0xFFC0,
        0x0001,
        1024,
        64,
        64,
    );
    let ffc0_mi03 = nova_pro_collection(
        r"\\?\hid#vid_1038&pid_12e0&mi_03&col01#2",
        0xFFC0,
        0x0001,
        64,
        64,
        64,
    );
    let devices = [ffc0_mi03, ffc0_mi04];
    let candidates = ss_select_candidates(&devices);
    assert_eq!(candidates.len(), 2);

    // Headset switched off with live spare at 87%: emits live spare reading, probes only once.
    let mut probe_calls = 0usize;
    let readings = ss_probe_candidates(&candidates, |dev, protocol, _| {
        probe_calls += 1;
        assert_eq!(protocol, SsProtocol::NovaPro);
        assert_eq!(dev.feature_len, 1024);
        Some(SsParsed {
            level: 0.0,
            charging: false,
            connected: false,
            spare: Some(0.87),
        })
    });
    assert_eq!(
        probe_calls, 1,
        "switched-off reply must not trigger a second probe"
    );
    assert_eq!(readings.len(), 1);
    assert!(!readings[0].is_connected);
    assert!(!readings[0].stale);
    assert_eq!(readings[0].level_percent_opt(), None);
    assert_eq!(readings[0].secondary_level, Some(0.87));

    // Headset switched off with empty bay: emits nothing, still probes only once.
    probe_calls = 0;
    let empty_readings = ss_probe_candidates(&candidates, |_, _, _| {
        probe_calls += 1;
        Some(SsParsed {
            level: 0.0,
            charging: false,
            connected: false,
            spare: None,
        })
    });
    assert_eq!(
        probe_calls, 1,
        "offline empty-bay reply must not trigger a second probe"
    );
    assert_eq!(empty_readings.len(), 0);

    // Aggregator keeps the live spare battery fresh across polls even past 30 minutes while
    // the headset remains switched off.
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let cache_path = std::env::temp_dir().join(format!(
        "ot-wb-12e0-spare-{}-{unique}.json",
        std::process::id()
    ));
    let now = Instant::now();
    let wall0 = wall_clock_secs();
    let mut online = BatteryReading::new(
        &readings[0].id,
        &readings[0].name,
        62,
        false,
        BatterySource::SteelSeriesHid,
    );
    online.secondary_level = Some(50);
    online.sampled_unix = Some(wall0);
    let mut agg = WirelessBatteryAggregator::new(AggregatorSettings::default())
        .with_cache_path(cache_path.clone());
    let first = agg.merge_at(vec![online], now, wall0);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].secondary_level, Some(50));

    let mut off_spare = to_battery_reading(&readings[0]);
    off_spare.sampled_unix = Some(wall0 + 35 * 60);
    let mut agg2 = WirelessBatteryAggregator::new(AggregatorSettings::default())
        .with_cache_path(cache_path.clone());
    let second = agg2.merge_at(vec![off_spare], now, wall0 + 35 * 60);
    assert_eq!(second.len(), 1);
    assert!(!second[0].connected);
    assert!(!second[0].stale, "live dock spare must stay non-stale");
    assert_eq!(second[0].level, -1, "off headset must stay unknown, not 0%");
    assert_eq!(second[0].secondary_level, Some(87));
    let _ = std::fs::remove_file(cache_path);
}

#[test]
fn read_until_valid_skips_unrelated_packets_within_bounds() {
    let cancel = AtomicBool::new(false);
    let mut buf = [0u8; 64];
    let mut count = 0usize;
    let found = read_until_valid(
        &mut buf,
        500,
        64,
        |dst, _| {
            count += 1;
            dst.fill(0);
            if count < 20 {
                // Unrelated OLED / GG traffic.
                dst[0] = 0x06;
                dst[1] = 0x99;
            } else {
                dst[0] = 0x06;
                dst[1] = 0xB0;
                dst[6] = 6;
                dst[7] = 5;
                dst[15] = 0x08;
            }
            Some(64)
        },
        |pkt| ss_valid_packet(SsProtocol::NovaPro, pkt),
        &cancel,
    );
    assert_eq!(found, Some(64));
    assert_eq!(count, 20);

    // Respects max_reads when only noise arrives.
    let mut noise_reads = 0usize;
    let missed = read_until_valid(
        &mut buf,
        500,
        8,
        |dst, _| {
            noise_reads += 1;
            dst[0] = 0x06;
            dst[1] = 0x99;
            Some(64)
        },
        |pkt| ss_valid_packet(SsProtocol::NovaPro, pkt),
        &cancel,
    );
    assert_eq!(missed, None);
    assert_eq!(noise_reads, 8);

    // Stops immediately when cancelled.
    cancel.store(true, Ordering::Relaxed);
    let mut cancelled_reads = 0usize;
    assert_eq!(
        read_until_valid(
            &mut buf,
            500,
            64,
            |_, _| {
                cancelled_reads += 1;
                Some(64)
            },
            |_| true,
            &cancel,
        ),
        None
    );
    assert_eq!(cancelled_reads, 0);
}
