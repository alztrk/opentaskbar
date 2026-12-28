//! Shared track and thumb geometry for native on/off switches.

/// Geometry needed to paint a pill switch without coupling its surface colors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToggleSwitchGeometry {
    pub track_radius: f32,
    pub thumb_radius: f32,
    pub thumb_center_x: f32,
    pub thumb_center_y: f32,
}

/// Computes the pill radius and thumb center for a switch track.
///
/// `thumb_edge_gap` is the space between the thumb and the track's inline
/// edges. `on` moves the thumb to the right; callers remain responsible for
/// mapping their localized/semantic state and painting the switch.
pub fn toggle_switch_geometry(
    track: (f32, f32, f32, f32),
    on: bool,
    thumb_edge_gap: f32,
) -> Option<ToggleSwitchGeometry> {
    let (left, top, right, bottom) = track;
    let width = right - left;
    let height = bottom - top;
    if ![left, top, right, bottom, width, height, thumb_edge_gap]
        .into_iter()
        .all(f32::is_finite)
        || width <= 0.0
        || height <= 0.0
        || thumb_edge_gap < 0.0
    {
        return None;
    }

    let track_radius = (height * 0.5).min(width * 0.5);
    let thumb_radius = track_radius - thumb_edge_gap;
    if thumb_radius <= 0.0 {
        return None;
    }

    Some(ToggleSwitchGeometry {
        track_radius,
        thumb_radius,
        thumb_center_x: if on {
            right - track_radius
        } else {
            left + track_radius
        },
        thumb_center_y: top + height * 0.5,
    })
}

#[cfg(test)]
mod tests {
    use super::{ToggleSwitchGeometry, toggle_switch_geometry};

    #[test]
    fn switch_geometry_matches_island_and_flyout_track_dimensions() {
        assert_eq!(
            toggle_switch_geometry((4.0, 5.0, 28.0, 19.0), false, 2.0),
            Some(ToggleSwitchGeometry {
                track_radius: 7.0,
                thumb_radius: 5.0,
                thumb_center_x: 11.0,
                thumb_center_y: 12.0,
            })
        );
        assert_eq!(
            toggle_switch_geometry((4.0, 5.0, 28.0, 19.0), true, 2.0),
            Some(ToggleSwitchGeometry {
                track_radius: 7.0,
                thumb_radius: 5.0,
                thumb_center_x: 21.0,
                thumb_center_y: 12.0,
            })
        );
        // The taller Keep Awake chip uses a 26×16-DIP switch.
        assert_eq!(
            toggle_switch_geometry((4.0, 5.0, 30.0, 21.0), true, 2.0),
            Some(ToggleSwitchGeometry {
                track_radius: 8.0,
                thumb_radius: 6.0,
                thumb_center_x: 22.0,
                thumb_center_y: 13.0,
            })
        );

        // The flyout uses a 44×23-DIP track, with a 4-DIP thumb edge gap.
        assert_eq!(
            toggle_switch_geometry((100.0, 40.0, 144.0, 63.0), false, 4.0),
            Some(ToggleSwitchGeometry {
                track_radius: 11.5,
                thumb_radius: 7.5,
                thumb_center_x: 111.5,
                thumb_center_y: 51.5,
            })
        );
        assert_eq!(
            toggle_switch_geometry((100.0, 40.0, 144.0, 63.0), true, 4.0),
            Some(ToggleSwitchGeometry {
                track_radius: 11.5,
                thumb_radius: 7.5,
                thumb_center_x: 132.5,
                thumb_center_y: 51.5,
            })
        );
    }

    #[test]
    fn switch_geometry_rejects_degenerate_tracks_and_thumb_insets() {
        assert_eq!(
            toggle_switch_geometry((0.0, 0.0, 0.0, 12.0), false, 2.0),
            None
        );
        assert_eq!(
            toggle_switch_geometry((0.0, 12.0, 24.0, 12.0), true, 2.0),
            None
        );
        assert_eq!(
            toggle_switch_geometry((0.0, 0.0, 24.0, 12.0), false, 6.0),
            None
        );
        assert_eq!(
            toggle_switch_geometry((0.0, 0.0, 24.0, 12.0), false, f32::NAN),
            None
        );
    }
}
