//! On-demand descriptor diagnostics. No sessions, report buffers or active probes.
use super::poll::enumerate_collection_metadata;
use super::*;
use crate::wireless_vendors_ext::{
    HP_HYPERX_VID, KINGSTON_HYPERX_VID, NUPHY_VID, compx_default_model_name, is_glorious_keyboard,
    is_keychron_keyboard,
};

/// Schedule one best-effort HID dump. UI callers should poll with `try_recv`.
/// Matches describe collection eligibility only, independent of settings, device
/// deduplication, probe ordering and runtime responses.
pub fn request_hid_collection_dump() -> std::io::Result<mpsc::Receiver<String>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name("hid-collection-dump".into())
        .spawn(move || {
            let dump = format_dump(&enumerate_collection_metadata());
            drop(sender.send(dump));
        })?;
    Ok(receiver)
}

// Product descriptors can be user-editable. Only return literals, never any
// substring of a device-provided value, even when it looks like a model name.
fn safe_product(device: &HidDevice) -> &'static str {
    let product = device.product.trim();
    if product.is_empty() {
        return "";
    }
    let known = [
        compx_default_model_name(device.vid, device.pid),
        "WLMouse 8K Receiver",
        "WLMouse Wireless Receiver",
        "USB Receiver",
        "2.4G Receiver",
        "Wireless Receiver",
        "USB Keyboard",
        "USB Mouse",
        "Gaming Mouse",
    ];
    known
        .into_iter()
        .find(|name| product.eq_ignore_ascii_case(name))
        .unwrap_or("[redacted]")
}

fn format_dump(devices: &[HidDevice]) -> String {
    let mut rows: Vec<_> = devices.iter().map(format_collection).collect();
    rows.sort_unstable();
    let mut text = format!("HID collections: {} (descriptor filters only)", rows.len());
    for row in rows {
        text.push('\n');
        text.push_str(&row);
    }
    text
}

fn format_collection(d: &HidDevice) -> String {
    let mut row = format!(
        "VID=0x{:04X} PID=0x{:04X} usage_page=0x{:04X} usage=0x{:04X} \
         feature_report_byte_length={} input_report_byte_length={} output_report_byte_length={} \
         product_string=\"{}\"",
        d.vid,
        d.pid,
        d.usage_page,
        d.usage,
        d.feature_len,
        d.input_len,
        d.output_len,
        safe_product(d)
    );
    let mut probe = |name: &str, result: Result<&str, &str>| {
        row.push(' ');
        row.push_str(name);
        let reason = match result {
            Ok(reason) => {
                row.push_str("=match(");
                reason
            }
            Err(reason) => {
                row.push_str("=skip(");
                reason
            }
        };
        row.push_str(reason);
        row.push(')');
    };
    let wired = is_ignored_wired_product(&d.product);
    let ignored = wired || is_ignored_wired(d.vid, d.pid, &d.product);
    let profile = is_verified_keyboard_24g_profile(d.vid, d.pid);
    let glorious_keyboard = is_glorious_keyboard(d.vid, d.pid, &d.product);
    let keyboard = profile.is_some()
        || is_keychron_keyboard(d.vid, d.pid, &d.product, d.usage_page)
        || glorious_keyboard
        || d.vid == NUPHY_VID;
    let mouse = if ignored {
        Err("wired")
    } else if keyboard {
        Err("keyboard")
    } else {
        Ok(())
    };
    probe(
        "WLMouse",
        mouse
            .and(wlmouse_shape(d))
            .map(|()| "vendor_page+feature=64/65"),
    );
    probe(
        "Compx",
        mouse.and(compx_shape(d)).map(|shape| match shape {
            CompxShape::Compx17 => "compx17",

            CompxShape::Nordic64 => "nordic64",
        }),
    );

    if let Ok(p) = mouse.and(mice::profile(d).ok_or("shape")) {
        probe("Mouse", Ok(p.label()));
    }
    // Other families are listed only for their vendor or product candidates.
    let page = d.usage_page;
    let io64 = matches!(d.input_len, 64 | 65) && matches!(d.output_len, 64 | 65);
    let check = |page_ok: bool, lengths_ok: bool| {
        if !page_ok {
            Err("usage_page_or_usage")
        } else if !lengths_ok {
            Err("report_length")
        } else {
            Ok("usage+length")
        }
    };
    let wireless = (!wired).then_some(()).ok_or("wired");
    match d.vid {
        0x046D => probe(
            "HID++",
            hidpp_matches(d)
                .then_some("vendor_page+length")
                .ok_or("usage_page_or_length"),
        ),
        0x1532 => {
            if is_razer_audio_pid(d.pid) {
                probe(
                    "RazerAudio",
                    razer_audio_collection_match(d).map(|_| "usage+length"),
                );
            } else {
                probe(
                    "Razer",
                    (d.feature_len >= 90)
                        .then_some("feature>=90")
                        .ok_or("feature_len<90"),
                );
            }
        }
        ASUS_VID => probe(
            "ASUS",
            wireless
                .and(check(matches!(page, 0xFF00 | 0xFF01), io64))
                .and_then(|reason| {
                    asus_rog_query(d.pid, &d.path)
                        .map(|_| reason)
                        .ok_or("pid_or_interface")
                }),
        ),
        CORSAIR_VID => probe("Corsair", wireless.and(corsair_collection_match(d))),
        HP_HYPERX_VID | KINGSTON_HYPERX_VID => probe(
            "HyperX",
            wireless.and(
                crate::wireless_vendors_ext::hyperx_collection_match(
                    d.vid,
                    d.pid,
                    d.usage_page,
                    d.usage,
                    d.input_len,
                    d.output_len,
                    d.feature_len,
                )
                .map(|_| "usage+length"),
            ),
        ),
        0x1038 => {
            probe(
                "SteelSeries",
                ss_collection_match(d).map(|_| "usage+length"),
            );
        }
        NUPHY_VID => probe(
            "NuPhy",
            (!ignored)
                .then_some(())
                .ok_or("wired")
                .and(check(matches!(page, 0xFF00..=0xFF60 | 1), io64)),
        ),
        _ => {}
    }
    if glorious_keyboard {
        probe(
            "Glorious",
            (!ignored)
                .then_some(())
                .ok_or("wired")
                .and(check(matches!(page, 0xFF00..=0xFF02), d.feature_len >= 64)),
        );
    }
    if let Some((required, length)) = profile {
        let lengths = if length == COMPX_REPORT_LEN {
            usize::from(d.input_len) == length && usize::from(d.output_len) == length
        } else {
            io64
        };
        probe(
            "Keyboard24g",
            (!ignored)
                .then_some(())
                .ok_or("wired")
                .and(check(page == required, lengths)),
        );
    }
    if is_supported_gamepad_pid(d.vid, d.pid) {
        let matched = if is_nintendo_pid(d.vid, d.pid) {
            if !is_nintendo_bluetooth(d) {
                Err("usb_nintendo_skipped")
            } else {
                check(page == 1 && matches!(d.usage, 4 | 5), d.input_len >= 3)
            }
        } else {
            check(page == 1 && matches!(d.usage, 4 | 5), d.input_len >= 16)
        };
        probe("Gamepad", matched);
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receiver(page: u16, feature: u16, input: u16, output: u16) -> HidDevice {
        HidDevice {
            path: r"\\?\HID#PRIVATE-PC#INSTANCE".into(),
            serial: "SECRET-SERIAL".into(),
            container: "PRIVATE-CONTAINER".into(),
            vid: 0x36A7,
            pid: 0xA884,
            usage_page: page,
            usage: 2,
            feature_len: feature,
            input_len: input,
            output_len: output,
            product: "  WLMouse 8K Receiver  ".into(),
            battery_caps: Vec::new(),
        }
    }

    #[test]
    fn exact_metadata_and_repeated_collections() {
        let expected = "VID=0x36A7 PID=0xA884 usage_page=0xFF02 usage=0x0002 \
            feature_report_byte_length=64 input_report_byte_length=17 output_report_byte_length=17 \
            product_string=\"WLMouse 8K Receiver\" WLMouse=match(vendor_page+feature=64/65) Compx=match(compx17)";
        let device = || receiver(0xFF02, 64, 17, 17);
        assert_eq!(format_collection(&device()), expected);
        assert_eq!(
            format_dump(&[device(), device()]),
            format!("HID collections: 2 (descriptor filters only)\n{expected}\n{expected}")
        );
        assert_eq!(
            format_dump(&[]),
            "HID collections: 0 (descriptor filters only)"
        );
    }

    #[test]
    fn beast_x_v2_collections() {
        for (page, usage, feature, input, expected) in [
            (0xFFFF, 0, 65, 0, true),
            (0xFFFF, 1, 513, 0, false),
            (0xFFFF, 1, 0, 9, false),
            (0xFFA0, 1, 0, 9, false),
        ] {
            let mut d = receiver(page, feature, input, 0);
            d.pid = 0xA856;
            d.usage = usage;
            assert_eq!(wlmouse_shape(&d).is_ok(), expected);
            assert_eq!(format_collection(&d).contains("WLMouse=match"), expected);
        }
    }

    #[test]
    fn receiver_pages_and_report_boundaries() {
        for (page, feature, input, output, wl, compx) in [
            (
                0xFFFF,
                65,
                0,
                0,
                "match(vendor_page+feature=64/65)",
                "skip(usage_page)",
            ),
            (
                0xFF01,
                64,
                65,
                65,
                "match(vendor_page+feature=64/65)",
                "skip(usage_page)",
            ),
            (0xFF00, 63, 64, 65, "skip(feature_len)", "match(nordic64)"),
            (0xFF02, 0, 65, 64, "skip(feature_len)", "match(nordic64)"),
            (
                0xFF02,
                0,
                17,
                16,
                "skip(feature_len)",
                "skip(input_or_output_len)",
            ),
            (
                0xFF00,
                0,
                17,
                17,
                "skip(feature_len)",
                "skip(input_or_output_len)",
            ),
            (0xFF03, 65, 17, 17, "skip(usage_page)", "skip(usage_page)"),
            (1, 0, 8, 0, "skip(usage_page)", "skip(usage_page)"),
        ] {
            let row = format_collection(&receiver(page, feature, input, output));
            assert!(
                row.ends_with(&format!("WLMouse={wl} Compx={compx}")),
                "{row}"
            );
        }
    }

    #[test]
    fn vendor_and_keyboard_routing() {
        let mut d = receiver(0xFF10, 9, 11, 0);
        d.usage = 1;
        d.vid = 0x373B;
        d.pid = 0x10F0;
        assert!(format_collection(&d).contains("Mouse=match(Nano)"));
        d.input_len = 9;
        assert!(format_collection(&d).contains("Compx=skip(profile)"));
        d.vid = 0x3554;
        d.pid = 0xFA09;
        d.usage = 2;
        d.usage_page = 0xFF02;
        d.input_len = 17;
        d.output_len = 17;
        let row = format_collection(&d);
        assert!(row.contains("Compx=skip(keyboard)"));
        assert!(row.contains("Keyboard24g=match(usage+length)"));
        d.vid = 0x046D;
        d.usage_page = 0xFF00;
        d.input_len = 20;
        assert!(format_collection(&d).contains("Compx=skip(vid) HID++=match(vendor_page+length)"));
        d.product = "Wired mouse".into();
        assert!(format_collection(&d).contains("Compx=skip(wired)"));
    }

    #[test]
    fn untrusted_descriptors_cannot_inject_identifiers_or_payloads() {
        let mut d = receiver(1, 0, 8, 0);
        d.product.clear();
        let empty = format_collection(&d);
        assert!(empty.contains("product_string=\"\""));
        let redacted = empty.replace("product_string=\"\"", "product_string=\"[redacted]\"");
        for text in [
            "Alice",
            "Alice@example.com",
            "WLMouse 8K Receiver SN123456789",
            "AA:BB:CC:DD:EE:FF",
            "AABBCCDDEEFF",
            r"\\?\HID#VID_36A7#SECRET-SERIAL",
            "USB Mouse\r\nreport=DE AD BE EF",
            "USB Mouse\0private",
            "USB Mouse\u{202e}hidden",
        ] {
            d.product = text.into();
            assert_eq!(format_collection(&d), redacted);
        }
        d.product = " wlmouse beast x 8k ".into();
        assert!(format_collection(&d).contains("product_string=\"WLMouse Beast X 8K\""));
    }

    #[test]
    fn playstation_pids_match_gamepad_collection() {
        for pid in [0x05C4, 0x05C5, 0x09CC, 0x0BA0, 0x0CE6, 0x0DF2] {
            let mut d = receiver(0x0001, 64, 64, 64);
            d.vid = 0x054C;
            d.pid = pid;
            d.usage = 0x0005;
            d.product = "DualSense".into();
            let row = format_collection(&d);
            assert!(row.contains("Gamepad=match(usage+length)"), "{row}");
            assert!(row.contains("product_string=\"[redacted]\""), "{row}");
        }
    }

    #[test]
    fn steelseries_12e0_diagnostics_matches_ffc0_and_skips_ff00() {
        let mut d = receiver(0xFF00, 64, 64, 64);
        d.vid = 0x1038;
        d.pid = 0x12E0;
        d.usage = 0x0001;
        d.product = "Arctis Nova Pro Wireless".into();
        let ff00_row = format_collection(&d);
        assert!(
            ff00_row.contains("SteelSeries=skip(usage_page_or_usage)"),
            "{ff00_row}"
        );
        assert!(
            ff00_row.contains("product_string=\"[redacted]\""),
            "{ff00_row}"
        );

        d.usage_page = 0xFFC0;
        d.feature_len = 1024;
        let ffc0_row = format_collection(&d);
        assert!(
            ffc0_row.contains("SteelSeries=match(usage+length)"),
            "{ffc0_row}"
        );
    }

    #[test]
    fn hyperx_diagnostics_matches_per_profile_collections() {
        // Cloud III S (03F0:06BE): matches 01C0:0001, skips FF00:0001.
        let mut d = receiver(0x01C0, 0, 64, 64);
        d.vid = HP_HYPERX_VID;
        d.pid = 0x06BE;
        d.usage = 0x0001;
        assert!(format_collection(&d).contains("HyperX=match(usage+length)"));
        d.usage_page = 0xFF00;
        assert!(format_collection(&d).contains("HyperX=skip(usage_page_or_usage)"));

        // Cloud Alpha (03F0:098D): matches FF43:0202.
        d.pid = 0x098D;
        d.usage_page = 0xFF43;
        d.usage = 0x0202;
        d.input_len = 32;
        d.output_len = 32;
        assert!(format_collection(&d).contains("HyperX=match(usage+length)"));

        // Cloud Flight (0951:16C4): matches FF53.
        d.vid = KINGSTON_HYPERX_VID;
        d.pid = 0x16C4;
        d.usage_page = 0xFF53;
        d.usage = 0x0001;
        d.input_len = 20;
        d.output_len = 20;
        assert!(format_collection(&d).contains("HyperX=match(usage+length)"));

        // Deferred Cloud Mini (03F0:089B): skipped by PID.
        d.vid = HP_HYPERX_VID;
        d.pid = 0x089B;
        d.usage_page = 0xFF00;
        d.input_len = 64;
        d.output_len = 64;
        assert!(format_collection(&d).contains("HyperX=skip(pid)"));
    }

    #[test]
    fn corsair_diagnostics_matches_ffc5_legacy_and_bragi_headset_interfaces() {
        let mut d = receiver(0xFFC5, 0, 5, 2);
        d.vid = CORSAIR_VID;
        d.pid = 0x0A55;
        d.usage = 0x0001;
        assert!(format_collection(&d).contains("Corsair=match(ffc5+length)"));
        d.usage_page = 0xFFC2;
        assert!(format_collection(&d).contains("Corsair=skip(usage_page_or_usage)"));

        d.pid = 0x0A97;
        d.usage_page = 0xFF42;
        d.usage = 0x0001;
        d.input_len = 64;
        d.output_len = 64;
        d.path = r"\\?\hid#vid_1b1c&pid_0a97&mi_03#1".into();
        assert!(format_collection(&d).contains("Corsair=skip(interface)"));
        d.path = r"\\?\hid#vid_1b1c&pid_0a97&mi_04#1".into();
        assert!(format_collection(&d).contains("Corsair=match(bragi_headset+length)"));
    }

    #[test]
    fn logitech_hidpp_headset_diagnostics_matches_ff43_and_g535_iface3() {
        let mut d = receiver(0xFF43, 0, 20, 20);
        d.vid = 0x046D;
        d.pid = 0x0A87;
        d.usage = 0x0202;
        assert!(format_collection(&d).contains("HID++=match(vendor_page+length)"));

        d.pid = 0x0AC4;
        d.usage_page = 0x000C;
        d.usage = 0x0001;
        d.path = r"\\?\hid#vid_046d&pid_0ac4&mi_03#1".into();
        assert!(format_collection(&d).contains("HID++=match(vendor_page+length)"));
        d.path = r"\\?\hid#vid_046d&pid_0ac4&mi_02#1".into();
        assert!(format_collection(&d).contains("HID++=skip(usage_page_or_length)"));
    }

    #[test]
    fn razer_audio_diagnostics_matches_listed_collections_and_redacts_product() {
        let mut d = receiver(0xFF14, 0, 64, 64);
        d.vid = RAZER_AUDIO_VID;
        d.pid = 0x0565;
        d.usage = 0x0001;
        d.product = "Razer BlackShark V2 HyperSpeed".into();
        let mtk_row = format_collection(&d);
        assert!(
            mtk_row.contains("RazerAudio=match(usage+length)"),
            "{mtk_row}"
        );
        assert!(
            mtk_row.contains("product_string=\"[redacted]\""),
            "{mtk_row}"
        );

        // Feature Report 0x07 (057D) matches iface 0 FF82:0001, skips wrong interface.
        d.pid = 0x057D;
        d.usage_page = 0xFF82;
        d.input_len = 0;
        d.output_len = 0;
        d.feature_len = 64;
        d.path = r"\\?\hid#vid_1532&pid_057d&mi_00#1".into();
        assert!(format_collection(&d).contains("RazerAudio=match(usage+length)"));
        d.path = r"\\?\hid#vid_1532&pid_057d&mi_01#1".into();
        assert!(format_collection(&d).contains("RazerAudio=skip(interface)"));

        // Deferred PID (0552) is not matched by RazerAudio.
        d.pid = 0x0552;
        assert!(!format_collection(&d).contains("RazerAudio="));

        // Listed Razer audio PID with feature_len >= 90 is routed exclusively to RazerAudio.
        d.pid = 0x0565;
        d.usage_page = 0xFF14;
        d.usage = 0x0001;
        d.input_len = 64;
        d.output_len = 64;
        d.feature_len = 91;
        let row = format_collection(&d);
        assert!(row.contains("RazerAudio=match(usage+length)"), "{row}");
        assert!(!row.contains("Razer="), "{row}");
    }

    #[test]
    fn corsair_catalog_mouse_is_not_claimed_by_corsair_headset_probe() {
        let mut d = receiver(0xFF02, 0, 17, 17);
        d.vid = CORSAIR_VID;
        d.pid = 0x2B2A;
        d.usage = 2;
        let row = format_collection(&d);
        assert!(row.contains("Mouse=match(C17)"), "{row}");
        assert!(row.contains("Corsair=skip(mouse_profile)"), "{row}");

        // Even a 0xFF42 64-byte collection on the same mouse PID stays reserved for Mouse.
        d.usage_page = 0xFF42;
        d.usage = 1;
        d.input_len = 64;
        d.output_len = 64;
        let bragi_row = format_collection(&d);
        assert!(
            bragi_row.contains("Corsair=skip(mouse_profile)"),
            "{bragi_row}"
        );
    }

    #[test]
    fn nintendo_bt_pids_match_and_usb_skips() {
        for pid in [0x2006, 0x2007, 0x2009] {
            let mut bt = receiver(0x0001, 0, 49, 49);
            bt.vid = 0x057E;
            bt.pid = pid;
            bt.usage = 0x0005;
            bt.path = format!(
                r"\\?\hid#{{00001124-0000-1000-8000-00805f9b34fb}}_vid&0002057e_pid&{pid:04x}#8&1"
            );
            assert!(format_collection(&bt).contains("Gamepad=match(usage+length)"));
            let mut usb = bt.clone();
            usb.path = format!(r"\\?\hid#vid_057e&pid_{pid:04x}#7&1");
            assert!(format_collection(&usb).contains("Gamepad=skip(usb_nintendo_skipped)"));
        }
    }
}
