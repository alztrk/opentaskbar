use super::*;

#[test]
fn glass_radius_preserves_square_corners_and_fits_surface() {
    for dpi in [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
        let width = (120.0_f32 * dpi).round();
        let height = (40.0_f32 * dpi).round();
        assert_eq!(glass_radius_px(0.0, width, height), 0.0);
        assert_eq!(glass_radius_px(dpi, width, height), dpi.round());
        assert_eq!(glass_radius_px(500.0, width, height), height * 0.5);
    }
}

#[test]
fn spatial_glass_is_enabled_only_in_glass_mode() {
    let s = DockSettings::default();
    assert!(
        SpatialGlassConfig::from_settings(&s, SurfaceBackground::Glass, 0.9, true, false).enabled
    );
    assert!(
        !SpatialGlassConfig::from_settings(&s, SurfaceBackground::Solid, 0.9, true, false).enabled
    );
    assert!(
        !SpatialGlassConfig::from_settings(&s, SurfaceBackground::None, 0.9, true, false).enabled
    );
    assert!(
        !SpatialGlassConfig::from_settings(&s, SurfaceBackground::TrueBlack, 0.9, true, false)
            .enabled
    );
    // The host decision follows the effective background: Glass at full (or
    // zero / non-finite) opacity is Solid / None, so the host must stay off.
    assert!(glass_host_enabled(SurfaceBackground::Glass, 0.5));
    assert!(!glass_host_enabled(SurfaceBackground::Glass, 1.0));
    assert!(!glass_host_enabled(SurfaceBackground::Glass, 2.0));
    assert!(!glass_host_enabled(SurfaceBackground::Glass, 0.0));
    assert!(!glass_host_enabled(SurfaceBackground::Glass, f64::NAN));
    assert!(
        !SpatialGlassConfig::from_settings(&s, SurfaceBackground::Glass, 1.0, true, false).enabled
    );
    assert!(
        !SpatialGlassConfig::default_glass(true, 1.0).enabled,
        "default glass must follow the same effective-background decision"
    );
}

#[test]
fn oled_glow_reduction_disables_rim_and_pointer_light() {
    let s = DockSettings {
        oled_reduce_glow_enabled: true,
        ..DockSettings::default()
    };
    let cfg = SpatialGlassConfig::from_settings(&s, SurfaceBackground::Glass, 0.9, true, false);
    assert!(cfg.enabled, "glow reduction must not turn glass off");
    assert_eq!(cfg.edge_glow, 0.0);
    assert!(!cfg.pointer_light);
    assert!(cfg.tint_alpha > 0.0, "the glass body tint stays intact");
}

#[test]
fn clear_crystal_defaults_and_clamping_match_verified_lab_values() {
    let s = DockSettings::default();
    let dark = SpatialGlassConfig::from_settings(&s, SurfaceBackground::Glass, 0.9, true, false);
    assert!((dark.blur_sigma - 9.0).abs() < 0.01);
    assert!((dark.saturation - 1.32).abs() < 0.01);
    assert!((dark.edge_glow - 0.88).abs() < 0.01);
    assert!((dark.tint_alpha - 0.1215).abs() < 0.01);
    assert!(dark.pointer_light);

    let light = SpatialGlassConfig::from_settings(&s, SurfaceBackground::Glass, 0.9, false, true);
    assert!((light.tint_alpha - 0.18).abs() < 0.01);
    assert!(light.top_flush);

    let extreme = DockSettings {
        glass_blur_sigma: 999.0,
        glass_saturation: -5.0,
        glass_edge_glow: f64::NAN,
        ..DockSettings::default()
    };
    let clamped =
        SpatialGlassConfig::from_settings(&extreme, SurfaceBackground::Glass, 2.0, true, false);
    assert_eq!(clamped.blur_sigma, 36.0);
    assert_eq!(clamped.saturation, 0.8);
    assert_eq!(clamped.edge_glow, 0.88);
}

#[test]
fn with_theme_tint_applies_only_in_glass_mode() {
    let s = DockSettings::default();
    let tint = Some((0x1E, 0x1E, 0x2E));
    let rim = Some((0xCB, 0xA6, 0xF7));

    let glass = SpatialGlassConfig::from_settings(&s, SurfaceBackground::Glass, 0.9, true, false)
        .with_theme_tint(tint, rim);
    assert!(glass.enabled);
    assert_eq!(glass.tint_rgb, tint);
    assert_eq!(glass.rim_rgb, rim);

    // Glass at full opacity is effectively Solid: no host, no theme tint.
    let full = SpatialGlassConfig::from_settings(&s, SurfaceBackground::Glass, 1.0, true, false)
        .with_theme_tint(tint, rim);
    assert!(!full.enabled);
    assert_eq!(full.tint_rgb, None);
    assert_eq!(full.rim_rgb, None);

    for mode in [
        SurfaceBackground::TrueBlack,
        SurfaceBackground::Solid,
        SurfaceBackground::None,
    ] {
        let disabled = SpatialGlassConfig::from_settings(&s, mode, 0.9, true, false)
            .with_theme_tint(tint, rim);
        assert!(!disabled.enabled, "{mode:?}");
        assert_eq!(disabled.tint_rgb, None, "{mode:?}");
        assert_eq!(disabled.rim_rgb, None, "{mode:?}");
    }
}

#[cfg(windows)]
#[test]
fn unsupported_frost_degrades_but_graphics_faults_reach_recovery() {
    use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, E_NOTIMPL, E_OUTOFMEMORY};
    use windows::Win32::Graphics::Dxgi::{
        DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_UNSUPPORTED,
    };

    assert_eq!(imp::optional_frost(Ok(7)).unwrap(), Some(7));
    for code in [DXGI_ERROR_UNSUPPORTED, E_NOTIMPL] {
        assert_eq!(imp::optional_frost::<()>(Err(code.into())).unwrap(), None);
    }
    for code in [
        DXGI_ERROR_DEVICE_REMOVED,
        DXGI_ERROR_DEVICE_RESET,
        D2DERR_RECREATE_TARGET,
        E_OUTOFMEMORY,
    ] {
        let error = imp::optional_frost::<()>(Err(code.into())).unwrap_err();
        assert_eq!(error.code(), code);
    }
}

#[cfg(windows)]
#[test]
fn generation_guard_bounds_refresh_attempts_without_ignoring_later_generations() {
    use imp::{GenerationGuard, SurfaceRetry};

    let mut guard = GenerationGuard::new(7);
    assert!(!guard.is_stale(7));
    assert!(!guard.needs_refresh(7), "same generation needs nothing");
    assert!(guard.needs_refresh(8), "a device replacement is detected");
    guard.mark_attempt(8);
    assert!(guard.is_stale(8));
    assert!(
        !guard.needs_refresh(8),
        "a failed refresh is not retried on every call"
    );
    guard.mark_recovered(8);
    assert!(!guard.is_stale(8));
    assert!(
        guard.needs_refresh(9),
        "a later generation is attempted again"
    );

    let mut retry = SurfaceRetry::new();
    assert!(retry.ready());
    retry.on_failure();
    for _ in 0..SurfaceRetry::BACKOFF_FRAMES {
        assert!(!retry.ready());
    }
    assert!(
        retry.ready(),
        "a failed rebuild is retried after the backoff, never permanently suppressed"
    );
    retry.on_failure();
    let mut waited = 0;
    while !retry.ready() && waited < 1000 {
        waited += 1;
    }
    assert!(
        waited > SurfaceRetry::BACKOFF_FRAMES as usize,
        "repeated failures back off further"
    );
    assert!(retry.ready());
    retry.on_success();
    assert!(retry.ready());
}

#[cfg(windows)]
#[test]
fn a_segment_reports_exhausted_retries_until_one_succeeds() {
    use imp::SurfaceRetry;

    let mut retry = SurfaceRetry::new();
    let mut failures = 0;
    while !retry.exhausted() {
        retry.on_failure();
        failures += 1;
        assert!(failures < 20, "the retries must be bounded");
    }
    assert!(failures > 1, "one failure must not give the glass up");
    retry.on_failure();
    assert!(retry.exhausted());
    retry.on_success();
    assert!(!retry.exhausted());
}

/// Regression: a theme fade interpolates the rim colour on every frame, and each
/// step used to replace the mask, rim and glint surfaces and the glint effect.
#[test]
fn a_rim_colour_fade_never_replaces_the_glass_surfaces() {
    let faded = |step: u8| {
        SpatialGlassConfig::default_glass(true, 0.9)
            .with_theme_tint(Some((step, step, step)), Some((255 - step, step, 40)))
    };
    let key = (1200_u32, 64_u32);
    let mut previous = faded(0);
    for step in 1..=60 {
        let next = faded(step);
        assert_ne!(previous.rim_rgb, next.rim_rgb);
        assert!(!surfaces_changed(&previous, &next), "step {step}");
        for animating in [true, false] {
            assert_eq!(
                surface_work(Some(&key), &key, animating, true),
                SurfaceWork::Rim
            );
        }
        previous = next;
    }
    assert_eq!(
        surface_work(Some(&key), &key, false, false),
        SurfaceWork::Keep,
        "a settled fade owes nothing"
    );
}

#[test]
fn only_missing_or_settled_geometry_rebuilds_the_glass_surfaces() {
    let (drawn, wanted) = (1_u32, 2_u32);
    for rim_dirty in [false, true] {
        for animating in [false, true] {
            assert_eq!(
                surface_work(None, &wanted, animating, rim_dirty),
                SurfaceWork::Rebuild
            );
        }
        assert_eq!(
            surface_work(Some(&drawn), &wanted, true, rim_dirty),
            SurfaceWork::Keep
        );
        assert_eq!(
            surface_work(Some(&drawn), &wanted, false, rim_dirty),
            SurfaceWork::Rebuild
        );
    }
}

#[test]
fn every_other_drawn_input_still_replaces_the_glass_surfaces() {
    let base = SpatialGlassConfig::default_glass(true, 0.9);
    assert!(!surfaces_changed(&base, &base));
    let changes: [fn(&mut SpatialGlassConfig); 6] = [
        |config| config.top_flush = !config.top_flush,
        |config| config.is_dark = !config.is_dark,
        |config| config.rim_style = GlassRimStyle::None,
        |config| config.edge_glow += 0.1,
        |config| config.noise += 0.1,
        |config| config.pointer_light = !config.pointer_light,
    ];
    for (index, change) in changes.into_iter().enumerate() {
        let mut next = base;
        change(&mut next);
        assert_ne!(base, next, "change {index} must differ from the default");
        assert!(surfaces_changed(&base, &next), "change {index}");
    }
    let clear = base.with_dock_material(DockGlassMaterial::LensEdge);
    assert!(surfaces_changed(&base, &clear));
}

#[cfg(windows)]
#[test]
fn release_thread_resources_clears_dispatcher_queue_before_com_uninitialize() {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

    std::thread::spawn(|| {
        // SAFETY: dedicated STA thread tests DispatcherQueueController teardown before CoUninitialize.
        let com_ok = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        assert!(com_ok, "fresh STA thread must initialize COM");
        assert!(!imp::has_thread_dispatcher_for_test());
        assert!(
            imp::ensure_dispatcher_queue_for_test(),
            "DispatcherQueueController must initialize on STA thread"
        );
        assert!(imp::has_thread_dispatcher_for_test());

        release_thread_resources();
        assert!(
            !imp::has_thread_dispatcher_for_test(),
            "release_thread_resources must drop THREAD_DISPATCHER before CoUninitialize"
        );
        release_thread_resources();

        // SAFETY: paired with the successful CoInitializeEx above.
        unsafe {
            CoUninitialize();
        }
    })
    .join()
    .expect("DispatcherQueueController teardown must complete cleanly");
}

const CLEAR_MATERIALS: [DockGlassMaterial; 3] = [
    DockGlassMaterial::ThinClear,
    DockGlassMaterial::LensEdge,
    DockGlassMaterial::LightFrost,
];

#[test]
fn original_material_leaves_the_glass_configuration_untouched() {
    for dark in [true, false] {
        let config = SpatialGlassConfig::default_glass(dark, 0.3)
            .with_theme_tint(Some((10, 20, 30)), Some((40, 50, 60)));
        for material in [DockGlassMaterial::Original, DockGlassMaterial::Unknown] {
            assert_eq!(config.with_dock_material(material), config);
        }
        assert_eq!(config.without_live_backdrop(), config);
        assert!(config.optics.is_none());
        assert!(config.shadows_visible());
    }
}

#[test]
fn clear_materials_add_no_body_color_and_keep_the_edge_light_setting() {
    let base = SpatialGlassConfig {
        noise: 0.4,
        edge_glow: 0.5,
        ..SpatialGlassConfig::default_glass(true, 0.3)
            .with_theme_tint(Some((10, 20, 30)), Some((40, 50, 60)))
    };
    for (material, sigma) in CLEAR_MATERIALS.into_iter().zip([0.0, 0.0, 1.8]) {
        let clear = base.with_dock_material(material);
        assert!(clear.enabled && clear.optics.is_some());
        assert_eq!(clear.blur_sigma, sigma);
        assert_eq!(clear.saturation, 1.0);
        assert_eq!((clear.tint_rgb, clear.rim_rgb), (None, None));
        assert_eq!(
            (clear.tint_alpha, clear.noise, clear.readability),
            (0.0, 0.0, 0.0)
        );
        assert!(!clear.pointer_light);
        assert!(!clear.shadows_visible(), "no shadow under a clear body");
        assert_eq!(clear.edge_glow, base.edge_glow);
        assert_ne!(effect_graph_key(base, true), effect_graph_key(clear, true));
        // A disabled or bezel-attached surface never becomes clear.
        assert_eq!(
            SpatialGlassConfig::disabled(true).with_dock_material(material),
            SpatialGlassConfig::disabled(true)
        );
        let flush = SpatialGlassConfig {
            top_flush: true,
            ..base
        };
        assert_eq!(flush.with_dock_material(material), flush);
    }
}

#[test]
fn clear_glass_without_a_live_backdrop_samples_nothing_and_keeps_its_rim() {
    let base = SpatialGlassConfig::default_glass(true, 0.9);
    for material in CLEAR_MATERIALS {
        let live = base.with_dock_material(material);
        let still = live.without_live_backdrop();
        let optics = still.optics.expect("clear look");
        assert!(still.enabled && !optics.refracts());
        assert_eq!((still.blur_sigma, still.tint_alpha), (0.0, 0.0));
        assert_eq!(still.edge_glow, live.edge_glow);
        assert_eq!(optics::rim_profile(optics, 24.0, 1.0), [] as [f32; 0]);
        assert_eq!(optics.frost_sigma(), None);
        assert_eq!(
            effect_graph_key(live, true) != effect_graph_key(still, true),
            material == DockGlassMaterial::LightFrost,
            "only the frosted centre changes its brush"
        );
        let pixels = optics::rim_light_bgra((400, 56), 24.0, 1.0, optics, still.edge_glow);
        assert!(pixels.iter().any(|value| *value > 100), "visible rim");
        let middle = (28 * 400 + 200) * 4;
        assert_eq!(pixels[middle..middle + 4], [0; 4]);
    }
}

#[test]
fn clear_rims_keep_their_designed_optical_profiles() {
    for (material, expected) in CLEAR_MATERIALS.into_iter().zip([4.0, 20.0, 9.0]) {
        let optics = ClearOptics::for_material(material).expect("clear look");
        let peak = (0..1000)
            .map(|i| optics::edge_shift(i as f32 / 1000.0, optics.bezel, optics.depth))
            .fold(0.0, f32::max);
        assert!((peak - expected).abs() < 1.0, "{material:?}: {peak}");
        assert_eq!(optics::edge_shift(1.0, optics.bezel, optics.depth), 0.0);
    }
}

#[test]
fn baked_rim_profile_fits_the_segment_at_every_scale() {
    for material in CLEAR_MATERIALS {
        let optics = ClearOptics::for_material(material).expect("clear look");
        for dpi in [1.0, 1.25, 1.5, 2.0, 3.0] {
            for radius in [6.0_f32, 12.0, 24.0, 28.0] {
                let radius_px = (radius * dpi).round();
                let profile = optics::rim_profile(optics, radius_px, dpi);
                assert_eq!(
                    profile.len(),
                    (optics.bezel * dpi).min(radius_px).ceil() as usize
                );
                assert!(profile.iter().all(|s| (0.0..=1.0).contains(s)));
                assert!(profile[0] > profile[profile.len() - 1]);
            }
            assert_eq!(optics::rim_profile(optics, 0.0, dpi), [] as [f32; 0]);
        }
    }
}

#[test]
fn rim_light_is_directional_and_leaves_the_middle_transparent() {
    for material in CLEAR_MATERIALS {
        let optics = ClearOptics::for_material(material).expect("clear look");
        for dpi in [1.0_f32, 1.5, 2.0] {
            let (w, h) = ((400.0 * dpi) as u32, (56.0 * dpi) as u32);
            let pixels = optics::rim_light_bgra((w, h), 24.0 * dpi, dpi, optics, 1.0);
            let at = |x: u32, y: u32| {
                let start = ((y * w + x) * 4) as usize;
                [pixels[start], pixels[start + 3]]
            };
            assert_eq!(at(w / 2, h / 2), [0, 0], "no body fill");
            assert_eq!(at(0, 0), [0, 0], "rounded corner stays empty");
            assert!(at(w / 4, 0)[0] > at(w / 4, h - 1)[0], "lit from above");
            assert!(
                pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|p| { p[0] == p[1] && p[1] == p[2] && p[2] <= p[3] })
            );
            let dark = optics::rim_light_bgra((w, h), 24.0 * dpi, dpi, optics, 0.0);
            assert!(dark.iter().all(|value| *value == 0));
        }
    }
}

/// On a black desktop the rim is all there is to see, so its brightness is the outline.
#[test]
fn the_thin_look_has_a_faint_outline_at_every_scale() {
    let optics = ClearOptics::for_material(DockGlassMaterial::ThinClear).expect("clear look");
    for dpi in [1.0_f32, 1.25, 1.5, 2.0] {
        let (w, h) = ((700.0 * dpi) as u32, (48.0 * dpi) as u32);
        let pixels = optics::rim_light_bgra((w, h), 24.0 * dpi, dpi, optics, 1.0);
        let at = |x: u32, y: u32| pixels[((y * w + x) * 4) as usize];
        let peak = (0..w).map(|x| at(x, 0)).max().expect("top row");
        assert!((70..=115).contains(&peak), "peak {peak} @{dpi}");
        assert!(at(w / 2, h - 1) >= 12, "the lower edge stays readable");
        // Gone within two DIPs: a soft line, not a band.
        let inside = (2.0 * dpi).ceil() as u32;
        assert!(at(w / 4, inside) * 6 < peak, "soft falloff @{dpi}");
    }
}

#[test]
fn switching_clear_materials_only_uses_a_backdrop_for_light_frost() {
    let base = SpatialGlassConfig::default_glass(true, 0.9);
    let thin = base.with_dock_material(DockGlassMaterial::ThinClear);
    let lens = base.with_dock_material(DockGlassMaterial::LensEdge);
    let frost = base.with_dock_material(DockGlassMaterial::LightFrost);
    assert_eq!(effect_graph_key(thin, true), effect_graph_key(lens, true));
    assert_ne!(effect_graph_key(lens, true), effect_graph_key(frost, true));
    for config in [thin, lens, frost, thin] {
        let optics = config.optics.expect("clear material");
        assert_eq!(optics.frost_sigma(), (config == frost).then_some(1.8));
        assert!(!config.shadows_visible());
        assert!(!config.pointer_light);
    }
}

#[test]
fn changing_the_lens_redraws_the_rim_without_filling_the_middle() {
    for size in [(692, 56), (900, 56), (56, 692), (84, 84)] {
        let render = |material| {
            let optics = ClearOptics::for_material(material).expect("clear material");
            optics::rim_light_bgra(size, 24.0, 1.5, optics, 0.88)
        };
        let thin = render(DockGlassMaterial::ThinClear);
        let lens = render(DockGlassMaterial::LensEdge);
        let (w, h) = size;
        let centre = ((h / 2 * w + w / 2) * 4) as usize;
        assert_eq!(thin.len(), (w * h * 4) as usize);
        assert_ne!(thin, lens);
        assert_eq!(thin[centre..centre + 4], [0; 4]);
        assert_eq!(lens[centre..centre + 4], [0; 4]);
    }
}

fn frosted(surface: FrostedSurface, dark: bool, opacity: f64, live: bool) -> SpatialGlassConfig {
    SpatialGlassConfig::default_glass(dark, opacity).with_frosted_body(surface, opacity, live)
}

#[test]
fn frosted_surfaces_are_colourless_and_blur_settings_more_than_menus() {
    for dark in [true, false] {
        let menu = frosted(FrostedSurface::Menu, dark, 0.9, true);
        let window = frosted(FrostedSurface::Window, dark, 0.9, true);
        assert!(menu.blur_sigma >= 16.0 && window.blur_sigma >= 30.0);
        for config in [menu, window] {
            let body = config.frosted.expect("frosted body");
            assert!(body.live && config.optics.is_none());
            assert_eq!((config.tint_rgb, config.rim_rgb), (None, None));
            assert!(!config.pointer_light && !config.shadows_visible());
            let (r, g, b) = FrostedBody::layer_rgb(dark);
            assert!(r.abs_diff(g) <= 2 && g.abs_diff(b) <= 2, "neutral layer");
        }
        assert!(menu.frosted.unwrap().scrim < window.frosted.unwrap().scrim);
    }
    let off = SpatialGlassConfig::disabled(true);
    assert_eq!(
        off.with_frosted_body(FrostedSurface::Menu, 0.9, true),
        off,
        "a solid surface never becomes glass"
    );
}

/// The backdrop has to stay visible: the layer must not turn into a solid fill.
#[test]
fn frosted_bodies_keep_the_backdrop_visible_but_bounded() {
    for dark in [true, false] {
        for (surface, live, least) in [
            (FrostedSurface::Menu, true, 50.0),
            (FrostedSurface::Window, true, 40.0),
            (FrostedSurface::Menu, false, 28.0),
            (FrostedSurface::Window, false, 16.0),
        ] {
            let body = frosted(surface, dark, 0.9, live).frosted.unwrap();
            let layer = f32::from(FrostedBody::layer_rgb(dark).0) / 255.0;
            let level = |x| body.channel_over(x, layer, dark) * 255.0;
            let range = level(1.0) - level(0.0);
            assert!(range >= least, "{surface:?} live={live}: {range}");
            assert!(range <= 110.0, "{surface:?} live={live}: {range}");
            let mut previous = level(0.0);
            for step in 1..=20 {
                let next = level(step as f32 / 20.0);
                assert!(next > previous, "the backdrop keeps its shapes");
                previous = next;
            }
        }
    }
}

#[test]
fn frosted_layer_follows_the_opacity_setting() {
    for surface in [FrostedSurface::Menu, FrostedSurface::Window] {
        let strength = |opacity| {
            let body = frosted(surface, true, opacity, true).frosted.unwrap();
            (body.scrim, body.plain)
        };
        let mut previous = strength(0.05);
        for percent in 6..100 {
            let next = strength(f64::from(percent) / 100.0);
            assert!(next.0 > previous.0 && next.1 > previous.1);
            previous = next;
        }
        assert!(previous.0 < 0.95);
    }
}

#[test]
fn losing_the_live_backdrop_rebuilds_the_frosted_brush() {
    let live = frosted(FrostedSurface::Window, true, 0.9, true);
    let plain = frosted(FrostedSurface::Window, true, 0.9, false);
    assert_ne!(effect_graph_key(live, true), effect_graph_key(plain, true));
    assert_eq!(live.frosted_opacity(false), 1.0);
    assert!(live.frosted_opacity(true) < 1.0);
    assert_eq!(
        plain.frosted_opacity(true),
        1.0,
        "already lets the desktop through"
    );
}

/// The compositor checks the whole effect graph here, without showing a window.
#[cfg(windows)]
#[test]
fn compositor_accepts_the_frosted_body() {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

    std::thread::spawn(|| {
        // SAFETY: a dedicated STA thread owns every composition object of the test.
        assert!(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok());
        keep_com_loaded();
        for dark in [true, false] {
            for surface in [FrostedSurface::Menu, FrostedSurface::Window] {
                for dpi in [1.0, 1.5, 3.0] {
                    imp::build_frosted_for_test(frosted(surface, dark, 0.9, true), dpi)
                        .expect("frosted effect");
                }
            }
        }
        release_thread_resources();
        // SAFETY: paired with the successful CoInitializeEx above.
        unsafe { CoUninitialize() };
    })
    .join()
    .expect("frosted effect must build and close cleanly");
}

/// Cached activation factories outlive the COM apartment of a test thread. The process
/// keeps COM loaded, as the app does, so that the next compositor test can use them.
#[cfg(windows)]
fn keep_com_loaded() {
    // SAFETY: only adds a process-wide reference that is held until the process ends.
    unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() }.expect("COM stays loaded");
}

fn adaptive(dark: bool, opacity: f64) -> SpatialGlassConfig {
    SpatialGlassConfig {
        adaptive: true,
        ..SpatialGlassConfig::default_glass(dark, opacity)
    }
}

#[test]
fn smart_glass_is_opt_in_and_only_adapts_the_original_glass() {
    let config = |smart_glass, background| {
        let settings = DockSettings {
            smart_glass,
            ..DockSettings::default()
        };
        SpatialGlassConfig::from_settings(&settings, background, 0.9, true, false)
    };
    let off = config(false, SurfaceBackground::Glass);
    let on = config(true, SurfaceBackground::Glass);
    assert!(!off.adaptive && on.adaptive);
    assert_eq!(on.adaptive_when(false), off, "high contrast fallback");
    assert_eq!(off.adaptive_when(true), off);
    for solid in [SurfaceBackground::Solid, SurfaceBackground::TrueBlack] {
        assert!(!config(true, solid).adaptive);
    }

    assert_ne!(effect_graph_key(off, true), effect_graph_key(on, true));
    assert_eq!(
        effect_graph_key(off, false),
        effect_graph_key(on, false),
        "without transparency effects the original graph is used"
    );
    for material in CLEAR_MATERIALS {
        assert_eq!(
            on.with_dock_material(material),
            off.with_dock_material(material)
        );
    }
    for surface in [FrostedSurface::Menu, FrostedSurface::Window] {
        assert_eq!(
            on.with_frosted_body(surface, 0.9, true),
            off.with_frosted_body(surface, 0.9, true)
        );
    }
}

/// Checks a dense colour grid, not only the corners the solver looks at.
#[test]
fn adaptive_glass_keeps_primary_text_readable_over_any_backdrop() {
    for dark in [true, false] {
        let (r, g, b) = if dark {
            crate::DARK.text_primary
        } else {
            crate::LIGHT.text_primary
        };
        let ink = crate::tokens::Rgba::from_rgb(r, g, b);
        for opacity in [0.05, 0.3, 0.6, 0.9, 0.98] {
            for saturation in [0.8, 1.32, 2.0] {
                let config = SpatialGlassConfig {
                    saturation,
                    ..adaptive(dark, opacity)
                };
                let body = adaptive::adaptive_body(config, true).expect("adaptive body");
                assert!((0.0..=0.5).contains(&body.limit) && body.tint <= 0.85);
                for index in 0..1000_u16 {
                    let backdrop = [index % 10, index / 10 % 10, index / 100]
                        .map(|channel| f32::from(channel) / 9.0);
                    let contrast = body.color_over(config, backdrop).contrast_ratio(ink);
                    assert!(
                        contrast >= 4.4,
                        "dark={dark} opacity={opacity} saturation={saturation} \
                         backdrop={backdrop:?}: {contrast:.2}"
                    );
                }
            }
        }
    }
}

#[test]
fn adaptive_glass_leaves_calm_backdrops_alone() {
    for (dark, calm, harsh) in [(true, 0.1, 1.0), (false, 0.9, 0.0)] {
        let body = adaptive::adaptive_body(adaptive(dark, 0.3), true).expect("adaptive body");
        assert!(body.limit > 0.0, "a clear glass needs the limit");
        let (c1, c2, c3, c4) = body.limiter(dark);
        let limited = |x: f32| c1 * x * x + (c2 + c3) * x + c4;
        assert!((limited(calm) - calm).abs() < 0.01);
        assert!((limited(harsh) - harsh).abs() > 0.2);
        for step in 0..20_u8 {
            let x = f32::from(step) / 20.0;
            assert!(limited(x + 0.05) > limited(x), "tones keep their order");
        }
        // The grey input has no alpha, so the result has to stay opaque without it.
        assert!((c2 + c4 - 1.0).abs() < 1e-6);
    }
    // A tint in the text colour cannot be fixed; it must not turn into a solid fill.
    let hopeless = adaptive(true, 0.3).with_theme_tint(Some((244, 244, 245)), None);
    let body = adaptive::adaptive_body(hopeless, true).expect("adaptive body");
    assert_eq!(body.tint, glass_body_weights(hopeless, true).1);
}

/// The compositor checks the whole effect graph here, without showing a window.
#[cfg(windows)]
#[test]
fn compositor_accepts_the_adaptive_body() {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

    std::thread::spawn(|| {
        // SAFETY: a dedicated STA thread owns every composition object of the test.
        assert!(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok());
        keep_com_loaded();
        for dark in [true, false] {
            for opacity in [0.3, 0.98] {
                imp::build_adaptive_for_test(adaptive(dark, opacity)).expect("adaptive effect");
            }
        }
        release_thread_resources();
        // SAFETY: paired with the successful CoInitializeEx above.
        unsafe { CoUninitialize() };
    })
    .join()
    .expect("adaptive effect must build and close cleanly");
}

#[test]
fn losing_the_live_backdrop_changes_the_original_graph() {
    for dark in [true, false] {
        // The same settings: only the system took the backdrop away.
        let config = SpatialGlassConfig::default_glass(dark, 0.14);
        assert_ne!(
            effect_graph_key(config, true),
            effect_graph_key(config, false)
        );
    }
}

#[test]
fn glass_without_a_live_backdrop_keeps_its_text_readable() {
    use crate::tokens::Rgba;

    for dark in [true, false] {
        for opacity in [0.0, 0.14, 0.5, 0.9, 0.98] {
            let config = SpatialGlassConfig::default_glass(dark, opacity);
            let (_, tint) = glass_body_weights(config, false);
            // The backdrop is solid black, so only the tint adds light.
            let (r, g, b) = body_tint_rgb(config);
            let body = [r, g, b].map(|channel| (f32::from(channel) * tint).round() as u8);
            let (r, g, b) = if dark {
                crate::DARK.text_primary
            } else {
                crate::LIGHT.text_primary
            };
            let contrast =
                Rgba::from_rgb(body[0], body[1], body[2]).contrast_ratio(Rgba::from_rgb(r, g, b));
            assert!(
                contrast >= 7.0,
                "dark {dark}, opacity {opacity}: {contrast}"
            );
        }
    }
}

#[test]
fn a_dragged_glass_slider_builds_graphs_at_a_bounded_rate() {
    use std::time::{Duration, Instant};

    let start = Instant::now();
    assert_eq!(graph_wait(None, start), None, "the first graph never waits");
    let mut built = None;
    let mut graphs = 0;
    // One second of slider input, one new look every 33 ms.
    for step in 0..30 {
        let now = start + Duration::from_millis(33 * step);
        if graph_wait(built, now).is_none() {
            built = Some(now);
            graphs += 1;
        }
    }
    assert!((2..=7).contains(&graphs), "{graphs} graphs in one second");
    // The last look is always drawn once the wait is over.
    let last = built.expect("a graph was built");
    let wait = graph_wait(built, last + Duration::from_millis(1)).expect("still waiting");
    assert_eq!(
        graph_wait(built, last + Duration::from_millis(1) + wait),
        None
    );
}

/// The compositor checks the whole effect graph here, without showing a window.
#[cfg(windows)]
#[test]
fn compositor_accepts_the_original_body() {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

    std::thread::spawn(|| {
        // SAFETY: a dedicated STA thread owns every composition object of the test.
        assert!(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok());
        keep_com_loaded();
        for dark in [true, false] {
            for readability in [0.0, 0.5, 1.0] {
                for live in [true, false] {
                    let mut config = SpatialGlassConfig::default_glass(dark, 0.9);
                    config.readability = readability;
                    imp::build_original_for_test(config, live).expect("original effect");
                }
            }
        }
        release_thread_resources();
        // SAFETY: paired with the successful CoInitializeEx above.
        unsafe { CoUninitialize() };
    })
    .join()
    .expect("original effect must build and close cleanly");
}
