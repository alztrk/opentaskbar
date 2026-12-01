use super::*;

#[test]
fn wip_parse_api_still_works() {
    assert_eq!(parse("AltSpace").unwrap().display, "Alt+Space");
    assert_eq!(parse("CtrlAltD").unwrap().display, "Ctrl+Alt+D");
    assert_eq!(parse("Disabled"), None);
    assert_eq!(parse("WinAltD"), None);

    let binding = parse("Ctrl+Shift+L").unwrap();
    assert_eq!(binding.modifiers, MOD_CONTROL | MOD_SHIFT);
    assert_eq!(binding.virtual_key, 0x4C);
    assert_eq!(binding.display, "Ctrl+Shift+L");
    assert_eq!(binding.display, binding.display_text);

    assert!(parse("Win+D").is_none());
    assert!(parse("Shift+F5").is_none());
    assert!(parse("Ctrl+A+B").is_none());
    assert!(parse("Ctrl+Ctrl+K").is_none());
    assert!(parse("K").is_none());
    assert!(parse("Ctrl+Escape").is_none());
    assert!(parse("Backspace").is_none());
}

#[test]
fn parses_wide_token_set() {
    for (text, vk) in [
        ("Ctrl+,", 0xBC),
        ("Ctrl+.", 0xBE),
        ("Ctrl+/", 0xBF),
        ("Ctrl+;", 0xBA),
        ("Ctrl+'", 0xDE),
        ("Ctrl+[", 0xDB),
        ("Ctrl+]", 0xDD),
        ("Ctrl+\\", 0xDC),
        ("Ctrl+`", 0xC0),
        ("Alt+PageUp", 0x21),
        ("Alt+Prior", 0x21),
        ("Ctrl+Back", 0x08),
        ("Ctrl+Backspace", 0x08),
        ("Ctrl++", 0xBB),
        ("Ctrl+-", 0xBD),
        ("Ctrl+F5", 0x74),
        ("Ctrl+NumPad3", 0x63),
    ] {
        let parsed = HotkeyBinding::try_parse(text).unwrap_or_else(|| panic!("{text}"));
        assert_eq!(parsed.virtual_key, vk, "{text}");
    }
}

#[test]
fn rejects_invalid_combinations() {
    assert!(HotkeyBinding::try_parse("A").is_none());
    assert!(HotkeyBinding::try_parse("Win+Alt+A").is_none());
    assert!(HotkeyBinding::try_parse("Ctrl+Escape").is_none());
    assert!(HotkeyBinding::try_parse("Ctrl+PrintScreen").is_none());
    assert!(HotkeyBinding::try_parse("Ctrl+A+B").is_none());
    assert!(HotkeyBinding::try_parse("Ctrl+123").is_none());
    assert!(HotkeyBinding::try_parse("Disabled").is_none());
    assert!(HotkeyBinding::try_parse("Ctrl+").is_none());
}

#[test]
fn key_event_and_resolution_match_reference() {
    let event = KeyEvent {
        modifiers: Modifiers::CONTROL.union(Modifiers::ALT),
        virtual_key: 0x44,
    };
    let parsed = HotkeyBinding::try_from(event).unwrap();
    assert_eq!(parsed.display_text, "Ctrl+Alt+D");
    assert_eq!(
        HotkeyBinding::try_from_key_event(Modifiers::WIN, 0x41).unwrap_err(),
        HotkeyError::WinNotAllowed
    );
    assert_eq!(
        HotkeyBinding::try_from_key_event(Modifiers::default(), 0x41).unwrap_err(),
        HotkeyError::ModifierRequired
    );

    let resolver = HotkeyBinding::resolve(HotkeyChoice::AltSpace, Some("Ctrl+Alt+D"));
    assert_eq!(resolver.as_ref(), Some(&parsed));
    assert!(HotkeyBinding::resolve(HotkeyChoice::AltSpace, Some("Disabled")).is_none());
    assert!(HotkeyBinding::is_valid_custom_string(None));
    assert!(HotkeyBinding::is_valid_custom_string(Some("Disabled")));
    assert!(!HotkeyBinding::is_valid_custom_string(Some("Ctrl")));
    assert!(HotkeyBinding::equals_binding(
        resolver.as_ref(),
        HotkeyBinding::from_choice(HotkeyChoice::CtrlAltD).as_ref()
    ));
}

#[test]
fn every_named_virtual_key_round_trips_through_its_display_name() {
    for vk in 1u32..=0xFE {
        let name = format_key_name(vk);
        if name.starts_with("Vk") {
            assert!(!is_recordable_virtual_key(vk), "{vk:#x}");
            continue;
        }
        if !is_valid_virtual_key(vk) {
            continue;
        }
        assert_eq!(parse_key_token(&name), Some(vk), "{vk:#x} -> {name}");
        assert!(is_recordable_virtual_key(vk), "{vk:#x}");
        let binding = HotkeyBinding::try_from_key_event(Modifiers::CONTROL, vk as u16)
            .unwrap_or_else(|e| panic!("{vk:#x}: {e}"));
        let reparsed = HotkeyBinding::try_parse(&binding.display_text)
            .unwrap_or_else(|| panic!("{vk:#x}: {}", binding.display_text));
        assert_eq!(reparsed.virtual_key, vk, "{}", binding.display_text);
    }
    for (vk, name) in [
        (0x6A, "Multiply"),
        (0x6B, "Add"),
        (0x6D, "Subtract"),
        (0x6E, "Decimal"),
        (0x6F, "Divide"),
        (0x14, "CapsLock"),
        (0x13, "Pause"),
    ] {
        assert_eq!(format_key_name(vk), name);
        assert!(is_recordable_virtual_key(vk), "{name}");
    }
}

#[test]
fn unnamed_keys_are_rejected_instead_of_persisting_vk_strings() {
    // VK_APPS has no parseable name; it must not become an unparseable "Ctrl+Vk93".
    let err = HotkeyBinding::try_from_key_event(Modifiers::CONTROL, 0x5D).unwrap_err();
    assert_eq!(err, HotkeyError::InvalidVirtualKey);
    assert_eq!(err.error_key(), "HotkeyDisallowedKey");
    assert_eq!(
        HotkeyError::DisallowedKey.error_key(),
        HotkeyError::InvalidVirtualKey.error_key()
    );
    assert_eq!(
        HotkeyBinding::try_from_key_event(Modifiers::CONTROL, 0x1B).unwrap_err(),
        HotkeyError::DisallowedKey
    );
    assert!(!is_recordable_virtual_key(0x1B));
    assert!(!is_recordable_virtual_key(0x10));
}

#[test]
fn keycap_labels_follow_modifier_order_and_keep_the_plus_key() {
    assert_eq!(
        keycap_labels(MOD_CONTROL | MOD_SHIFT, Some(0x4F)),
        vec!["Ctrl", "Shift", "O"]
    );
    assert_eq!(
        keycap_labels(MOD_SHIFT | MOD_ALT | MOD_CONTROL, Some(0xBB)),
        vec!["Ctrl", "Alt", "Shift", "+"]
    );
    assert_eq!(keycap_labels(MOD_CONTROL, Some(0xBB)), vec!["Ctrl", "+"]);
    assert_eq!(keycap_labels(0x8 | MOD_ALT, None), vec!["Alt", "Win"]);
    assert_eq!(keycap_labels(0, None), [] as [std::string::String; 0]);
    assert_eq!(keycap_labels(0, Some(0x6B)), vec!["Add"]);
}

#[test]
fn every_disabled_spelling_validates_and_resolves_to_no_binding() {
    for text in ["Esc", "escape", "BACKSPACE", "Disabled", "", "  "] {
        assert!(is_disabled_hotkey(text), "{text:?}");
        assert!(
            HotkeyBinding::is_valid_custom_string(Some(text)),
            "{text:?}"
        );
        assert!(
            HotkeyBinding::resolve(HotkeyChoice::AltSpace, Some(text)).is_none(),
            "{text:?} must not fall back to the preset"
        );
        assert!(HotkeyBinding::try_parse(text).is_none(), "{text:?}");
    }
    assert!(HotkeyBinding::is_valid_custom_string(Some("Ctrl+Alt+D")));
    assert!(!HotkeyBinding::is_valid_custom_string(Some("Ctrl+Escape")));
    assert!(!HotkeyBinding::equals_binding(None, None));
    let binding = HotkeyBinding::from_choice(HotkeyChoice::CtrlAltD);
    assert!(HotkeyBinding::equals_binding(
        binding.as_ref(),
        HotkeyBinding::from_choice(HotkeyChoice::CtrlAltD).as_ref()
    ));
}
