use super::*;

#[test]
fn concentric_rule_matches_reference() {
    assert_eq!(RadiusManager::derive_value(20, 20, 19), 19);
    assert_eq!(RadiusManager::derive_value(24, 20, 19), 23);
    assert_eq!(RadiusManager::derive_value(8, 20, 12), 0);
    let keys = RadiusManager::derive(24);
    assert_eq!(keys.dock_radius, 24);
    assert_eq!(keys.dock_inner_radius, 23);
    assert_eq!(keys.control_radius, 16);
    assert_eq!(keys.dock_widget_action_radius, 9);
    assert_eq!(keys.get("PopupRadius"), Some(16));
    assert_eq!(keys.get("Unknown"), None);
}

#[test]
fn derive_clamps_the_base_once_for_every_concentric_value() {
    let keys = RadiusManager::derive(100);
    assert_eq!(keys.dock_radius, 48);
    assert!(keys.dock_inner_radius <= keys.dock_radius);
    assert!(keys.widget_quick_action_radius <= keys.dock_radius);
    assert_eq!(reference_default("DockInnerRadius"), 19);
    assert_eq!(reference_default("Nope"), 0);
}

#[test]
fn pack_references_shift_the_hierarchy() {
    let refs = RadiusReferences::from([
        ("DockRadius".to_owned(), 18),
        ("ControlRadius".to_owned(), 10),
        ("DockSheenRadius".to_owned(), 17),
    ]);
    let manager = RadiusManager::with_references(refs);
    let keys = manager.derive_for(18);
    assert_eq!(keys.dock_radius, 18);
    assert_eq!(keys.control_radius, 10);
    assert_eq!(
        manager.dock_sheen_radius(18),
        CornerRadius {
            top_left: 17,
            top_right: 17,
            bottom_right: 0,
            bottom_left: 0,
        }
    );
    let map = manager.rebuild();
    assert_eq!(map.len(), 10);
}

#[test]
fn extreme_public_radius_references_are_bounded_before_derivation() {
    for dock_radius in [i32::MIN, i32::MAX] {
        for widget_radius in [i32::MIN, i32::MAX] {
            let manager = RadiusManager::with_references(RadiusReferences::from([
                ("DockRadius".to_owned(), dock_radius),
                ("WidgetRadius".to_owned(), widget_radius),
            ]));
            assert_eq!(
                manager.reference_dock_radius(),
                dock_radius.clamp(0, MAX_RADIUS_REFERENCE)
            );
            assert_eq!(
                manager.references.get("WidgetRadius"),
                Some(&widget_radius.clamp(0, MAX_RADIUS_REFERENCE))
            );
            assert!(
                manager
                    .value("WidgetRadius")
                    .is_some_and(|value| value >= 0)
            );
        }
    }
}

#[test]
fn direct_radius_derivation_widens_extreme_inputs() {
    assert_eq!(
        RadiusManager::derive_value(i32::MAX, i32::MIN, i32::MAX),
        i32::MAX
    );
    assert_eq!(RadiusManager::derive_value(i32::MIN, i32::MAX, i32::MIN), 0);
}
