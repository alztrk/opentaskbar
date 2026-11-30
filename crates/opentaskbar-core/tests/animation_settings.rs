// Tests exercise failure paths by design.
#![allow(clippy::expect_used)]
use opentaskbar_core::settings::{
    DockSettings, EventAnimation, IconAnimationSettings, IconEffect, animation_limits,
};

#[test]
fn settings_without_animations_load_the_stock_ones() {
    let loaded: DockSettings = serde_json::from_str("{}").expect("empty settings");
    assert_eq!(loaded.icon_animations, IconAnimationSettings::default());
    let partial: DockSettings =
        serde_json::from_str(r#"{"IconAnimations":{"PressDepth":0}}"#).expect("partial");
    assert_eq!(partial.icon_animations.press_depth, 0);
    assert_eq!(partial.icon_animations.launch.effect, IconEffect::Bounce);
}

#[test]
fn out_of_range_values_are_clamped_not_rejected() {
    let mut settings = DockSettings::default();
    settings.icon_animations.magnify_size = Some(5000);
    settings.icon_animations.press_depth = -4;
    settings.icon_animations.launch.duration_ms = 0;
    settings.icon_animations.launch.repeat = 99;
    assert!(settings.validate().is_empty(), "{:?}", settings.validate());
    let clean = settings.icon_animations.sanitized();
    assert_eq!(clean.magnify_size, Some(animation_limits::MAGNIFY_SIZE.1));
    assert_eq!(clean.press_depth, 0);
    assert_eq!(
        clean.launch.duration_ms,
        animation_limits::EVENT_DURATION_MS.0
    );
    assert_eq!(clean.launch.repeat, animation_limits::REPEAT.1);
}

#[test]
fn changing_effect_keeps_strength_in_its_range() {
    let mut event = EventAnimation::new(IconEffect::Hop, 600, 1);
    event.strength = 55;
    event.set_effect(IconEffect::Spin);
    assert_eq!(event.strength, 100);
    event.strength = 300;
    event.set_effect(IconEffect::Pulse);
    assert_eq!(event.strength, 200);
}
