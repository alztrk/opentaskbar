//! GPU-accelerated atmospheric background effects and palettes for Dynamic Island's
//! Weather and Clock widgets.
//!
//! Renders subtle, bounded-frame-rate Direct2D particle & celestial layers (rain +
//! splashes, storm lightning, rotating crystal snow + frost, time-of-day sun/moon arc,
//! stars + shooting star, layered cumulus clouds) that sit behind the foreground UI
//! and respect Notch/Floating corner clipping, Glass/Solid/Light contrast, and
//! reduced-motion policies.

use std::f32::consts::TAU;
use std::time::Instant;

use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F,
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_GRADIENT_STOP,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
    D2D1_COLOR_SPACE_SRGB, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
    ID2D1DeviceContext, ID2D1GradientStopCollection1, ID2D1PathGeometry,
};
use windows::Win32::Graphics::DirectComposition::IDCompositionSurface;
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use crate::design::Rgb;
use crate::dock::dcomp::DcompEngine;
use crate::widgets::WeatherKind;
use crate::widgets::media_ambient::AmbientPalette;

/// Active atmospheric scene behind the Dynamic Island Weather or Clock page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtmosphereScene {
    Weather {
        kind: WeatherKind,
        minutes_of_day: u32,
    },
    Clock {
        minutes_of_day: u32,
    },
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_rgb(a: Rgb, b: Rgb, t: f32) -> Rgb {
    (
        lerp(f32::from(a.0), f32::from(b.0), t)
            .round()
            .clamp(0.0, 255.0) as u8,
        lerp(f32::from(a.1), f32::from(b.1), t)
            .round()
            .clamp(0.0, 255.0) as u8,
        lerp(f32::from(a.2), f32::from(b.2), t)
            .round()
            .clamp(0.0, 255.0) as u8,
    )
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: a.clamp(0.0, 1.0),
    }
}

/// Returns the 3-layer GPU mesh gradient palette for the Weather widget, adapting
/// Clear skies cleanly between daylight azure and clear-night indigo.
#[must_use]
pub fn weather_ambient_palette(kind: WeatherKind, minutes_of_day: u32) -> AmbientPalette {
    let hour = (minutes_of_day % 1440) as f32 / 60.0;
    let is_night = !(5.4..20.2).contains(&hour);
    match kind {
        WeatherKind::Clear if is_night => AmbientPalette {
            colors: [(0x16, 0x1b, 0x4c), (0x31, 0x2e, 0x81), (0x0f, 0x17, 0x2a)],
            accent: (0x81, 0x8c, 0xf8),
            is_monochrome: false,
        },
        WeatherKind::Clear => AmbientPalette {
            colors: [(0x1d, 0x63, 0xc6), (0x38, 0x98, 0xec), (0x0e, 0xa5, 0xe9)],
            accent: (0xfb, 0xbf, 0x24),
            is_monochrome: false,
        },
        WeatherKind::Cloudy => AmbientPalette {
            colors: [(0x33, 0x41, 0x55), (0x64, 0x74, 0x8b), (0x1e, 0x29, 0x3b)],
            accent: (0x94, 0xa3, 0xb8),
            is_monochrome: false,
        },
        WeatherKind::Rain => AmbientPalette {
            colors: [(0x1d, 0x4e, 0xd8), (0x02, 0x84, 0xc7), (0x1e, 0x29, 0x3b)],
            accent: (0x38, 0xbd, 0xf8),
            is_monochrome: false,
        },
        WeatherKind::Storm => AmbientPalette {
            colors: [(0x31, 0x2e, 0x81), (0x63, 0x66, 0xf1), (0x0f, 0x17, 0x2a)],
            accent: (0x81, 0x8c, 0xf8),
            is_monochrome: false,
        },
        WeatherKind::Snow => AmbientPalette {
            colors: [(0x3b, 0x69, 0x98), (0x7a, 0xa2, 0xc4), (0x1e, 0x2f, 0x44)],
            accent: (0xba, 0xe6, 0xfd),
            is_monochrome: false,
        },
    }
}

/// Smooth 24-hour celestial sky palette for the Clock widget, interpolating cleanly
/// across Night -> Dawn -> Morning -> Noon -> Sunset -> Dusk -> Night.
#[must_use]
pub fn clock_sky_palette(minutes_of_day: u32) -> AmbientPalette {
    struct SkyKey {
        hour: f32,
        colors: [Rgb; 3],
        accent: Rgb,
    }
    const KEYS: [SkyKey; 8] = [
        SkyKey {
            hour: 0.0,
            colors: [(18, 24, 62), (39, 42, 108), (12, 18, 36)],
            accent: (0x81, 0x8c, 0xf8),
        },
        SkyKey {
            hour: 5.0,
            colors: [(28, 27, 70), (67, 56, 120), (23, 37, 84)],
            accent: (0xa5, 0xb4, 0xfc),
        },
        SkyKey {
            hour: 6.5,
            colors: [(212, 108, 88), (240, 148, 72), (64, 82, 138)],
            accent: (0xfb, 0x92, 0x3c),
        },
        SkyKey {
            hour: 9.5,
            colors: [(30, 98, 196), (56, 162, 238), (125, 211, 252)],
            accent: (0x38, 0xbd, 0xf8),
        },
        SkyKey {
            hour: 14.0,
            colors: [(29, 88, 206), (56, 168, 244), (96, 185, 250)],
            accent: (0x60, 0xa5, 0xfa),
        },
        SkyKey {
            hour: 18.5,
            colors: [(217, 84, 24), (245, 158, 11), (109, 40, 217)],
            accent: (0xf5, 0x9e, 0x0b),
        },
        SkyKey {
            hour: 21.0,
            colors: [(62, 28, 128), (29, 64, 168), (22, 24, 64)],
            accent: (0xa7, 0x8b, 0xfa),
        },
        SkyKey {
            hour: 24.0,
            colors: [(18, 24, 62), (39, 42, 108), (12, 18, 36)],
            accent: (0x81, 0x8c, 0xf8),
        },
    ];
    let h = (minutes_of_day % 1440) as f32 / 60.0;
    let mut pair = (&KEYS[0], &KEYS[1]);
    for w in KEYS.windows(2) {
        if h >= w[0].hour && h <= w[1].hour {
            pair = (&w[0], &w[1]);
            break;
        }
    }
    let span = (pair.1.hour - pair.0.hour).max(0.001);
    let t = ((h - pair.0.hour) / span).clamp(0.0, 1.0);
    AmbientPalette {
        colors: [
            lerp_rgb(pair.0.colors[0], pair.1.colors[0], t),
            lerp_rgb(pair.0.colors[1], pair.1.colors[1], t),
            lerp_rgb(pair.0.colors[2], pair.1.colors[2], t),
        ],
        accent: lerp_rgb(pair.0.accent, pair.1.accent, t),
        is_monochrome: false,
    }
}

#[derive(Clone, Copy)]
struct Particle {
    x: f32,
    y: f32,
    depth: f32,
    radius: f32,
    speed: f32,
    phase: f32,
    length: f32,
}

#[derive(Clone, Copy)]
struct Splash {
    x: f32,
    r: f32,
    max_r: f32,
    alpha: f32,
}

#[derive(Clone, Copy)]
struct Meteor {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    life: f32,
}

/// Lightweight deterministic particle & celestial simulator for Dynamic Island.
pub(crate) struct IslandAtmosphereState {
    rng: u64,
    elapsed_secs: f32,
    last_tick: Option<Instant>,
    size_dips: (f32, f32),
    surface: Option<(IDCompositionSurface, u32, u32)>,
    particles: Vec<Particle>,
    splashes: Vec<Splash>,
    meteor: Option<Meteor>,
    next_meteor_secs: f32,
    flash: f32,
    flash_stage: u8,
    next_flash_secs: f32,
}

impl Default for IslandAtmosphereState {
    fn default() -> Self {
        Self {
            rng: 0x5EED_CAFE_1234_9876,
            elapsed_secs: 0.0,
            last_tick: None,
            size_dips: (0.0, 0.0),
            surface: None,
            particles: Vec::new(),
            splashes: Vec::new(),
            meteor: None,
            next_meteor_secs: 4.5,
            flash: 0.0,
            flash_stage: 0,
            next_flash_secs: 3.5,
        }
    }
}

impl IslandAtmosphereState {
    fn next_f32(&mut self) -> f32 {
        // SplitMix64 step -> [0.0, 1.0).
        self.rng = self.rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        ((z >> 40) as f32) / ((1u32 << 24) as f32)
    }

    pub(crate) fn reset_clock(&mut self) {
        self.last_tick = None;
    }

    pub(crate) fn release_surface(&mut self) {
        self.surface = None;
        self.last_tick = None;
    }

    fn ensure_particles(&mut self, w: f32, h: f32) {
        if (self.size_dips.0 - w).abs() < 1.0
            && (self.size_dips.1 - h).abs() < 1.0
            && !self.particles.is_empty()
        {
            return;
        }
        self.size_dips = (w, h);
        self.splashes.clear();
        let count = if h < 80.0 { 22 } else { 42 };
        self.particles.clear();
        self.particles.reserve(count);
        for i in 0..count {
            let depth = if i % 3 == 0 {
                1.0
            } else if i % 2 == 0 {
                0.65
            } else {
                0.38
            };
            let x = self.next_f32() * w;
            let y = self.next_f32() * h;
            let speed = 0.55 + depth * 0.75 + self.next_f32() * 0.25;
            let phase = self.next_f32() * TAU;
            self.particles.push(Particle {
                x,
                y,
                depth,
                radius: 0.7 + depth * 1.5,
                speed,
                phase,
                length: 7.0 + depth * 10.0,
            });
        }
    }

    pub(crate) fn step(&mut self, scene: AtmosphereScene, w: f32, h: f32) {
        self.ensure_particles(w, h);
        let now = Instant::now();
        let dt = self
            .last_tick
            .map_or(1.0 / 30.0, |prev| now.duration_since(prev).as_secs_f32())
            .clamp(0.001, 0.05);
        self.last_tick = Some(now);
        self.elapsed_secs += dt;

        match scene {
            AtmosphereScene::Weather {
                kind: kind @ (WeatherKind::Rain | WeatherKind::Storm),
                ..
            } => {
                let is_storm = kind == WeatherKind::Storm;
                let compact_scale = if h < 80.0 { 0.55 } else { 1.0 };
                let base_speed = (if is_storm { 165.0 } else { 115.0 }) * compact_scale;
                let slant = if is_storm { 0.26 } else { 0.19 };
                for idx in 0..self.particles.len() {
                    let mut p = self.particles[idx];
                    p.x -= base_speed * slant * p.speed * dt;
                    p.y += base_speed * p.speed * dt;
                    if p.y > h {
                        if p.depth > 0.8 && self.splashes.len() < 12 && self.next_f32() < 0.38 {
                            let max_r = 4.5 + self.next_f32() * 4.5;
                            self.splashes.push(Splash {
                                x: p.x,
                                r: 1.0,
                                max_r,
                                alpha: 0.34,
                            });
                        }
                        p.y = -14.0;
                        p.x = self.next_f32() * (w + 56.0);
                    }
                    if p.x < -16.0 {
                        p.x = w + 14.0;
                    }
                    self.particles[idx] = p;
                }
                self.splashes.retain_mut(|s| {
                    s.r += 11.0 * dt;
                    s.alpha *= 0.14_f32.powf(dt);
                    s.alpha >= 0.02 && s.r <= s.max_r
                });
                if is_storm {
                    self.next_flash_secs -= dt;
                    if self.next_flash_secs <= 0.0 {
                        self.flash = 0.26;
                        self.flash_stage = 1;
                        self.next_flash_secs = 4.0 + self.next_f32() * 5.0;
                    }
                    if self.flash_stage == 1 && self.flash < 0.08 {
                        self.flash = 0.18;
                        self.flash_stage = 0;
                    }
                    if self.flash > 0.004 {
                        self.flash *= 0.015_f32.powf(dt);
                    } else {
                        self.flash = 0.0;
                    }
                } else {
                    self.flash = 0.0;
                }
            }
            AtmosphereScene::Weather {
                kind: WeatherKind::Snow,
                ..
            } => {
                let compact_scale = if h < 80.0 { 0.65 } else { 1.0 };
                for idx in 0..self.particles.len() {
                    let mut p = self.particles[idx];
                    p.phase += dt * (0.45 + p.depth * 0.35);
                    p.y += (7.0 + p.depth * 10.0) * compact_scale * dt;
                    p.x += (2.8 + p.phase.sin() * (4.5 + p.depth * 4.5)) * dt;
                    if p.y > h + 12.0 {
                        p.y = -12.0;
                        p.x = self.next_f32() * w;
                    }
                    if p.x > w + 12.0 {
                        p.x = -12.0;
                    }
                    self.particles[idx] = p;
                }
            }
            AtmosphereScene::Weather {
                kind: WeatherKind::Clear | WeatherKind::Cloudy,
                ..
            } => {
                for p in &mut self.particles {
                    p.phase += dt * (0.45 + p.speed * 0.30);
                }
            }
            AtmosphereScene::Clock { minutes_of_day } => {
                let hour = (minutes_of_day % 1440) as f32 / 60.0;
                let is_night = !(5.5..20.0).contains(&hour);
                for p in &mut self.particles {
                    p.phase += dt * (0.45 + p.speed * 0.35);
                    if !is_night {
                        p.x += 2.6 * p.speed * dt;
                        if p.x > w + 10.0 {
                            p.x = -10.0;
                        }
                    }
                }
                if is_night && h > 80.0 {
                    self.next_meteor_secs -= dt;
                    if self.meteor.is_none() && self.next_meteor_secs <= 0.0 {
                        let mx = w * (0.55 + self.next_f32() * 0.35);
                        let my = 12.0 + self.next_f32() * 38.0;
                        self.meteor = Some(Meteor {
                            x: mx,
                            y: my,
                            vx: -140.0,
                            vy: 54.0,
                            life: 0.75,
                        });
                        self.next_meteor_secs = 5.5 + self.next_f32() * 5.5;
                    }
                    if let Some(mut m) = self.meteor {
                        m.x += m.vx * dt;
                        m.y += m.vy * dt;
                        m.life -= dt;
                        self.meteor = (m.life > 0.0).then_some(m);
                    }
                } else {
                    self.meteor = None;
                }
            }
        }
    }

    /// Renders the current atmospheric frame onto a reused DirectComposition surface
    /// (preserving DirectComposition's atlas `offset` in the DPI transform so frames
    /// never disappear into off-tile atlas coordinates).
    pub(crate) fn render_surface(
        &mut self,
        dcomp: &DcompEngine,
        scene: AtmosphereScene,
        width_dips: f32,
        height_dips: f32,
        dpi: f32,
        is_dark: bool,
    ) -> Result<IDCompositionSurface> {
        let w = width_dips.max(1.0);
        let h = height_dips.max(1.0);
        self.ensure_particles(w, h);
        let dpi = dpi.max(0.5);
        let w_px = (w * dpi).ceil().max(1.0) as u32;
        let h_px = (h * dpi).ceil().max(1.0) as u32;
        let surface = match &self.surface {
            Some((existing, sw, sh)) if *sw == w_px && *sh == h_px => existing.clone(),
            _ => {
                // SAFETY: `dcomp.dcomp_device` is live on the owning UI thread.
                let created = unsafe {
                    dcomp.dcomp_device.CreateSurface(
                        w_px,
                        h_px,
                        windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                        windows::Win32::Graphics::Dxgi::Common::DXGI_ALPHA_MODE_PREMULTIPLIED,
                    )?
                };
                self.surface = Some((created.clone(), w_px, h_px));
                created
            }
        };

        let elapsed = self.elapsed_secs;
        let particles = &self.particles;
        let splashes = &self.splashes;
        let meteor = self.meteor;
        let flash = self.flash;

        // SAFETY: `surface` is a valid DComp surface created by `dcomp.dcomp_device`.
        let mut offset = windows::Win32::Foundation::POINT::default();
        let dc: ID2D1DeviceContext = unsafe { surface.BeginDraw(None, &raw mut offset)? };
        let draw_res = unsafe {
            dc.SetDpi(96.0, 96.0);
            dc.SetTransform(&Matrix3x2 {
                M11: dpi,
                M12: 0.0,
                M21: 0.0,
                M22: dpi,
                M31: offset.x as f32,
                M32: offset.y as f32,
            });
            dc.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));

            match scene {
                AtmosphereScene::Weather {
                    kind: kind @ (WeatherKind::Rain | WeatherKind::Storm),
                    ..
                } => draw_rain(
                    dcomp,
                    &dc,
                    w,
                    h,
                    is_dark,
                    kind == WeatherKind::Storm,
                    particles,
                    splashes,
                    flash,
                ),
                AtmosphereScene::Weather {
                    kind: WeatherKind::Snow,
                    ..
                } => draw_snow(&dc, w, h, is_dark, particles),
                AtmosphereScene::Weather {
                    kind: WeatherKind::Clear,
                    minutes_of_day,
                } => draw_clear_weather(
                    dcomp,
                    &dc,
                    w,
                    h,
                    is_dark,
                    minutes_of_day,
                    elapsed,
                    particles,
                ),
                AtmosphereScene::Weather {
                    kind: WeatherKind::Cloudy,
                    minutes_of_day,
                } => draw_clouds(dcomp, &dc, w, h, is_dark, minutes_of_day, elapsed),
                AtmosphereScene::Clock { minutes_of_day } => {
                    draw_clock_sky(dcomp, &dc, w, h, is_dark, minutes_of_day, particles, meteor)
                }
            }
        };
        let end_res = unsafe { surface.EndDraw() };
        draw_res?;
        end_res?;
        Ok(surface)
    }
}

unsafe fn make_stops(
    dc: &ID2D1DeviceContext,
    stops: &[D2D1_GRADIENT_STOP],
) -> Result<ID2D1GradientStopCollection1> {
    unsafe {
        dc.CreateGradientStopCollection(
            stops,
            D2D1_COLOR_SPACE_SRGB,
            D2D1_COLOR_SPACE_SRGB,
            D2D1_BUFFER_PRECISION_8BPC_UNORM,
            D2D1_EXTEND_MODE_CLAMP,
            D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
        )
    }
}

unsafe fn draw_radial_glow(
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    radius: f32,
    stops: &[D2D1_GRADIENT_STOP],
) -> Result<()> {
    unsafe {
        let col = make_stops(dc, stops)?;
        let brush = dc.CreateRadialGradientBrush(
            &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: Vector2 { X: cx, Y: cy },
                gradientOriginOffset: Vector2 { X: 0.0, Y: 0.0 },
                radiusX: radius,
                radiusY: radius,
            },
            None,
            &col,
        )?;
        dc.FillEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 { X: cx, Y: cy },
                radiusX: radius,
                radiusY: radius,
            },
            &brush,
        );
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_rain(
    dcomp: &DcompEngine,
    dc: &ID2D1DeviceContext,
    w: f32,
    h: f32,
    is_dark: bool,
    is_storm: bool,
    particles: &[Particle],
    splashes: &[Splash],
    flash: f32,
) -> Result<()> {
    unsafe {
        let slant = if is_storm { 0.28 } else { 0.20 };
        let _ = dcomp;
        let drop_rgb = if is_dark {
            (0xba, 0xe6, 0xfd)
        } else {
            (0x25, 0x63, 0xeb)
        };
        for p in particles {
            let alpha = (if is_dark { 0.16 } else { 0.14 }) + p.depth * 0.18;
            let brush =
                dc.CreateSolidColorBrush(&rgba(drop_rgb.0, drop_rgb.1, drop_rgb.2, alpha), None)?;
            dc.DrawLine(
                Vector2 { X: p.x, Y: p.y },
                Vector2 {
                    X: p.x - p.length * slant,
                    Y: p.y + p.length,
                },
                &brush,
                0.75 + p.depth * 0.65,
                None,
            );
        }
        for s in splashes {
            let brush =
                dc.CreateSolidColorBrush(&rgba(drop_rgb.0, drop_rgb.1, drop_rgb.2, s.alpha), None)?;
            dc.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 { X: s.x, Y: h - 2.0 },
                    radiusX: s.r,
                    radiusY: s.r * 0.32,
                },
                &brush,
                0.9,
                None,
            );
        }
        if is_storm && flash > 0.005 {
            draw_radial_glow(
                dc,
                w * 0.72,
                0.0,
                w * 0.72,
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: rgba(0xe0, 0xe7, 0xff, flash),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: rgba(0xe0, 0xe7, 0xff, 0.0),
                    },
                ],
            )?;
        }
        Ok(())
    }
}

unsafe fn draw_snow(
    dc: &ID2D1DeviceContext,
    w: f32,
    h: f32,
    is_dark: bool,
    particles: &[Particle],
) -> Result<()> {
    unsafe {
        // Soft frosted bottom snow-mist glow.
        let frost_stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: rgba(0xe0, 0xf2, 0xfe, 0.0),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: if is_dark {
                    rgba(0xe0, 0xf2, 0xfe, 0.14)
                } else {
                    rgba(0xba, 0xe6, 0xfd, 0.24)
                },
            },
        ];
        let stop_col = make_stops(dc, &frost_stops)?;
        let frost_brush = dc.CreateLinearGradientBrush(
            &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 {
                    X: 0.0,
                    Y: h * 0.55,
                },
                endPoint: Vector2 { X: 0.0, Y: h },
            },
            None,
            &stop_col,
        )?;
        dc.FillRectangle(
            &D2D_RECT_F {
                left: 0.0,
                top: h * 0.55,
                right: w,
                bottom: h,
            },
            &frost_brush,
        );

        let crystal_count = if h < 80.0 { 4 } else { 9 };
        let base_rgb = if is_dark {
            (0xf0, 0xf9, 0xff)
        } else {
            (0x3b, 0x82, 0xf6)
        };
        for (i, p) in particles.iter().enumerate() {
            if i < crystal_count {
                let half = (if h < 80.0 { 4.2 } else { 5.8 }) + p.depth * 2.5;
                let alpha = if is_dark { 0.22 + p.depth * 0.34 } else { 0.40 };
                let brush = dc.CreateSolidColorBrush(
                    &rgba(base_rgb.0, base_rgb.1, base_rgb.2, alpha),
                    None,
                )?;
                let angle = p.phase * 0.45;
                // 3 crossed axes (60° apart) with small crystalline tips.
                for axis in 0..3 {
                    let theta = angle + (axis as f32) * (std::f32::consts::PI / 3.0);
                    let dx = theta.cos() * half;
                    let dy = theta.sin() * half;
                    dc.DrawLine(
                        Vector2 {
                            X: p.x - dx,
                            Y: p.y - dy,
                        },
                        Vector2 {
                            X: p.x + dx,
                            Y: p.y + dy,
                        },
                        &brush,
                        0.95,
                        None,
                    );
                    // Short chevron barbs near both tips.
                    let bx = theta.cos() * (half * 0.65);
                    let by = theta.sin() * (half * 0.65);
                    let b_len = half * 0.34;
                    for sign in [-1.0_f32, 1.0_f32] {
                        let px = p.x + bx * sign;
                        let py = p.y + by * sign;
                        for side in [-0.65_f32, 0.65_f32] {
                            let bt = theta + side;
                            dc.DrawLine(
                                Vector2 { X: px, Y: py },
                                Vector2 {
                                    X: px + bt.cos() * b_len * sign,
                                    Y: py + bt.sin() * b_len * sign,
                                },
                                &brush,
                                0.75,
                                None,
                            );
                        }
                    }
                }
            } else {
                let alpha = (if is_dark { 0.18 } else { 0.22 }) + p.depth * 0.36;
                let brush = dc.CreateSolidColorBrush(
                    &rgba(base_rgb.0, base_rgb.1, base_rgb.2, alpha),
                    None,
                )?;
                let r = 0.7 + p.depth * 1.4;
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 { X: p.x, Y: p.y },
                        radiusX: r,
                        radiusY: r,
                    },
                    &brush,
                );
            }
        }
        Ok(())
    }
}

unsafe fn draw_crescent_moon(
    dcomp: &DcompEngine,
    dc: &ID2D1DeviceContext,
    cx: f32,
    cy: f32,
    radius: f32,
    alpha: f32,
) -> Result<()> {
    unsafe {
        // Outer luminous circle clipped by an offset circle using D2D CombineWithGeometry(EXCLUDE).
        let outer = dcomp.d2d_factory.CreateEllipseGeometry(&D2D1_ELLIPSE {
            point: Vector2 { X: cx, Y: cy },
            radiusX: radius,
            radiusY: radius,
        })?;
        let cutout = dcomp.d2d_factory.CreateEllipseGeometry(&D2D1_ELLIPSE {
            point: Vector2 {
                X: cx + radius * 0.44,
                Y: cy - radius * 0.24,
            },
            radiusX: radius * 0.86,
            radiusY: radius * 0.86,
        })?;
        let crescent: ID2D1PathGeometry = dcomp.d2d_factory.CreatePathGeometry()?.into();
        let sink = crescent.Open()?;
        outer.CombineWithGeometry(
            &cutout,
            windows::Win32::Graphics::Direct2D::D2D1_COMBINE_MODE_EXCLUDE,
            None,
            0.25,
            &sink,
        )?;
        sink.Close()?;
        let brush = dc.CreateSolidColorBrush(&rgba(0xe8, 0xf0, 0xff, alpha), None)?;
        dc.FillGeometry(&crescent, &brush, None);
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_clear_weather(
    dcomp: &DcompEngine,
    dc: &ID2D1DeviceContext,
    w: f32,
    h: f32,
    is_dark: bool,
    minutes_of_day: u32,
    elapsed: f32,
    particles: &[Particle],
) -> Result<()> {
    unsafe {
        let hour = (minutes_of_day % 1440) as f32 / 60.0;
        let is_night = !(5.4..20.2).contains(&hour);
        if is_night {
            let night_t = if hour >= 20.2 {
                (hour - 20.2) / 9.2
            } else {
                (hour + 3.8) / 9.2
            }
            .clamp(0.0, 1.0);
            let mx = w * (0.15 + night_t * 0.70);
            let my = if h < 80.0 {
                12.0
            } else {
                h * (0.62 - (night_t * std::f32::consts::PI).sin() * 0.44)
            };
            draw_radial_glow(
                dc,
                mx,
                my,
                if h < 80.0 { 44.0 } else { 82.0 },
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: rgba(0xe2, 0xe8, 0xf0, 0.34),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.45,
                        color: rgba(0x94, 0xa3, 0xb8, 0.11),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: rgba(0x94, 0xa3, 0xb8, 0.0),
                    },
                ],
            )?;
            draw_crescent_moon(dcomp, dc, mx, my, if h < 80.0 { 6.5 } else { 11.0 }, 0.74)?;
            let count = if h < 80.0 { 14 } else { 28 };
            for p in particles.iter().take(count) {
                let a = 0.12 + 0.32 * (0.5 + 0.5 * p.phase.sin());
                let brush = dc.CreateSolidColorBrush(&rgba(0xe0, 0xe7, 0xff, a), None)?;
                let r = p.radius * 0.58;
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 { X: p.x, Y: p.y },
                        radiusX: r,
                        radiusY: r,
                    },
                    &brush,
                );
            }
            return Ok(());
        }

        // Daytime sun arc following local time.
        let day_t = ((hour - 5.4) / 14.8).clamp(0.0, 1.0);
        let arc_sin = (day_t * std::f32::consts::PI).sin();
        let sx = w * (0.10 + day_t * 0.80);
        let sy = if h < 80.0 {
            18.0 - arc_sin * 16.0
        } else {
            h * (0.78 - arc_sin * 0.68)
        };
        let low_sun = 1.0 - arc_sin;
        let breathe = 0.5 + 0.5 * (elapsed * 0.9).sin();
        let outer_r = (if h < 80.0 { 95.0 } else { 170.0 }) + breathe * 10.0;
        let mid_col: Rgb = if low_sun > 0.55 {
            (0xfb, 0x92, 0x3c)
        } else {
            (0xfd, 0xe0, 0x47)
        };
        draw_radial_glow(
            dc,
            sx,
            sy,
            outer_r,
            &[
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: rgba(0xff, 0xfb, 0xe8, if is_dark { 0.54 } else { 0.72 }),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.22,
                    color: rgba(
                        mid_col.0,
                        mid_col.1,
                        mid_col.2,
                        if is_dark { 0.28 } else { 0.34 },
                    ),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.58,
                    color: rgba(mid_col.0, mid_col.1, mid_col.2, 0.08 + low_sun * 0.07),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: rgba(mid_col.0, mid_col.1, mid_col.2, 0.0),
                },
            ],
        )?;
        let disc_r = if h < 80.0 { 15.0 } else { 26.0 };
        draw_radial_glow(
            dc,
            sx,
            sy,
            disc_r,
            &[
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: rgba(0xff, 0xff, 0xf8, 0.84),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.55,
                    color: rgba(mid_col.0, mid_col.1, mid_col.2, 0.32),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: rgba(mid_col.0, mid_col.1, mid_col.2, 0.0),
                },
            ],
        )?;
        if h > 80.0 {
            let tx = w - sx;
            let ty = h * 0.92;
            for (t, r, a) in [
                (0.28_f32, 20.0_f32, 0.06_f32),
                (0.48, 11.0, 0.05),
                (0.68, 26.0, 0.036),
            ] {
                let fx = sx + (tx - sx) * t;
                let fy = sy + (ty - sy) * t;
                draw_radial_glow(
                    dc,
                    fx,
                    fy,
                    r,
                    &[
                        D2D1_GRADIENT_STOP {
                            position: 0.0,
                            color: rgba(0xff, 0xfb, 0xeb, a),
                        },
                        D2D1_GRADIENT_STOP {
                            position: 1.0,
                            color: rgba(0xff, 0xfb, 0xeb, 0.0),
                        },
                    ],
                )?;
            }
        }
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_cumulus_cloud(
    dcomp: &DcompEngine,
    dc: &ID2D1DeviceContext,
    x: f32,
    y: f32,
    scale_x: f32,
    scale_y: f32,
    alpha: f32,
    is_dark: bool,
) -> Result<()> {
    unsafe {
        // Normalized 220x96 organic cumulus silhouette translated to (x, y).
        let pt = |px: f32, py: f32| Vector2 {
            X: x + px * scale_x,
            Y: y + py * scale_y,
        };
        let geo: ID2D1PathGeometry = dcomp.d2d_factory.CreatePathGeometry()?.into();
        let sink = geo.Open()?;
        sink.BeginFigure(pt(36.0, 78.0), D2D1_FIGURE_BEGIN_FILLED);
        let segs = [
            (18.0, 78.0, 10.0, 66.0, 14.0, 55.0),
            (17.0, 46.0, 26.0, 42.0, 35.0, 43.0),
            (38.0, 27.0, 54.0, 16.0, 72.0, 19.0),
            (83.0, 9.0, 102.0, 8.0, 115.0, 17.0),
            (127.0, 12.0, 145.0, 17.0, 151.0, 30.0),
            (166.0, 29.0, 180.0, 39.0, 182.0, 52.0),
            (194.0, 54.0, 202.0, 64.0, 198.0, 73.0),
            (195.0, 79.0, 186.0, 80.0, 176.0, 80.0),
        ];
        for (c1x, c1y, c2x, c2y, ex, ey) in segs {
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: pt(c1x, c1y),
                point2: pt(c2x, c2y),
                point3: pt(ex, ey),
            });
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;

        let top_col = if is_dark {
            (0xf1, 0xf5, 0xf9)
        } else {
            (0xff, 0xff, 0xff)
        };
        let mid_col = if is_dark {
            (0xcb, 0xd5, 0xe1)
        } else {
            (0xdb, 0xea, 0xfe)
        };
        let bot_col = (0x64, 0x74, 0x8b);
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: rgba(top_col.0, top_col.1, top_col.2, alpha),
            },
            D2D1_GRADIENT_STOP {
                position: 0.58,
                color: rgba(mid_col.0, mid_col.1, mid_col.2, alpha * 0.62),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: rgba(bot_col.0, bot_col.1, bot_col.2, alpha * 0.06),
            },
        ];
        let stop_col = make_stops(dc, &stops)?;
        let brush = dc.CreateLinearGradientBrush(
            &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: Vector2 {
                    X: x,
                    Y: y + 8.0 * scale_y,
                },
                endPoint: Vector2 {
                    X: x,
                    Y: y + 82.0 * scale_y,
                },
            },
            None,
            &stop_col,
        )?;
        // Soft outer feather + main top-lit cloud fill.
        let feather =
            dc.CreateSolidColorBrush(&rgba(top_col.0, top_col.1, top_col.2, alpha * 0.28), None)?;
        dc.DrawGeometry(&geo, &feather, 5.0, None);
        dc.FillGeometry(&geo, &brush, None);
        Ok(())
    }
}

unsafe fn draw_clouds(
    dcomp: &DcompEngine,
    dc: &ID2D1DeviceContext,
    w: f32,
    h: f32,
    is_dark: bool,
    minutes_of_day: u32,
    elapsed: f32,
) -> Result<()> {
    unsafe {
        let hour = (minutes_of_day % 1440) as f32 / 60.0;
        if (5.4..20.2).contains(&hour) {
            let day_t = ((hour - 5.4) / 14.8).clamp(0.0, 1.0);
            let sx = w * (0.12 + day_t * 0.76);
            let sy = if h < 80.0 {
                10.0
            } else {
                h * (0.68 - (day_t * std::f32::consts::PI).sin() * 0.56)
            };
            draw_radial_glow(
                dc,
                sx,
                sy,
                if h < 80.0 { 64.0 } else { 115.0 },
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: rgba(0xff, 0xf8, 0xdc, 0.26),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.45,
                        color: rgba(0xfd, 0xe0, 0x47, 0.09),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: rgba(0xfd, 0xe0, 0x47, 0.0),
                    },
                ],
            )?;
        }

        let compact = h < 80.0;
        let specs: &[(f32, f32, f32, f32, f32)] = if compact {
            &[
                (0.10, -0.18, 122.0, 2.8, 0.24),
                (0.54, 0.02, 98.0, 4.2, 0.28),
                (0.86, -0.10, 130.0, 3.4, 0.22),
            ]
        } else {
            &[
                (0.04, -0.02, 210.0, 2.2, 0.24),
                (0.46, 0.08, 195.0, 3.4, 0.28),
                (0.80, 0.26, 170.0, 4.6, 0.22),
                (0.24, 0.42, 200.0, 5.2, 0.20),
            ]
        };
        for &(x0, y_frac, cw, speed, base_a) in specs {
            let wrap_w = w + cw + 36.0;
            let x = ((x0 * wrap_w + elapsed * speed) % wrap_w) - cw - 18.0;
            let sx = cw / 220.0;
            let sy = (cw * (96.0 / 220.0)) / 96.0;
            let alpha = if is_dark {
                base_a
            } else {
                (base_a * 1.45).min(0.55)
            };
            draw_cumulus_cloud(dcomp, dc, x, y_frac * h, sx, sy, alpha, is_dark)?;
        }
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_clock_sky(
    dcomp: &DcompEngine,
    dc: &ID2D1DeviceContext,
    w: f32,
    h: f32,
    is_dark: bool,
    minutes_of_day: u32,
    particles: &[Particle],
    meteor: Option<Meteor>,
) -> Result<()> {
    unsafe {
        let hour = (minutes_of_day % 1440) as f32 / 60.0;
        let is_day = (5.5..20.0).contains(&hour);
        let is_dawn_dusk = (5.2..8.0).contains(&hour) || (17.0..20.3).contains(&hour);

        if is_day {
            let day_t = ((hour - 5.5) / 14.5).clamp(0.0, 1.0);
            let arc_sin = (day_t * std::f32::consts::PI).sin();
            let sx = w * (0.12 + day_t * 0.76);
            let sy = if h < 80.0 {
                20.0 - arc_sin * 14.0
            } else {
                h * (0.76 - arc_sin * 0.60)
            };
            let halo_r = if h < 80.0 { 56.0 } else { 108.0 };
            let col: Rgb = if is_dawn_dusk {
                (0xfb, 0x92, 0x3c)
            } else {
                (0xfd, 0xe0, 0x47)
            };
            draw_radial_glow(
                dc,
                sx,
                sy,
                halo_r,
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: rgba(0xff, 0xfb, 0xeb, if is_dark { 0.42 } else { 0.56 }),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.25,
                        color: rgba(col.0, col.1, col.2, if is_dark { 0.22 } else { 0.28 }),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.62,
                        color: rgba(col.0, col.1, col.2, 0.06),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: rgba(col.0, col.1, col.2, 0.0),
                    },
                ],
            )?;
            let disc_r = if h < 80.0 { 7.5 } else { 13.5 };
            draw_radial_glow(
                dc,
                sx,
                sy,
                disc_r,
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: rgba(0xff, 0xff, 0xf8, 0.90),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.65,
                        color: rgba(col.0, col.1, col.2, 0.52),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: rgba(col.0, col.1, col.2, 0.0),
                    },
                ],
            )?;
            let mote_col: Rgb = if is_dark {
                (0xff, 0xff, 0xff)
            } else {
                (0x25, 0x63, 0xeb)
            };
            for p in particles.iter().take(12) {
                let a = 0.06 + 0.10 * (0.5 + 0.5 * p.phase.sin());
                let brush =
                    dc.CreateSolidColorBrush(&rgba(mote_col.0, mote_col.1, mote_col.2, a), None)?;
                let r = p.radius * 0.78;
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 { X: p.x, Y: p.y },
                        radiusX: r,
                        radiusY: r,
                    },
                    &brush,
                );
            }
            return Ok(());
        }

        // Nighttime: silver moon aura + Crescent Moon + twinkling stars + occasional shooting star.
        let star_strength = if hour < 5.5 {
            1.0
        } else {
            ((hour - 20.0) / 1.2).clamp(0.0, 1.0)
        };
        let night_t = if hour >= 20.0 {
            (hour - 20.0) / 9.5
        } else {
            (hour + 4.0) / 9.5
        }
        .clamp(0.0, 1.0);
        let mx = w * (0.16 + night_t * 0.68);
        let my = if h < 80.0 {
            18.0 - (night_t * std::f32::consts::PI).sin() * 10.0
        } else {
            h * (0.64 - (night_t * std::f32::consts::PI).sin() * 0.46)
        };
        draw_radial_glow(
            dc,
            mx,
            my,
            if h < 80.0 { 38.0 } else { 68.0 },
            &[
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: rgba(0xe0, 0xe7, 0xff, 0.24 * star_strength),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.52,
                    color: rgba(0x93, 0xc5, 0xfd, 0.08 * star_strength),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: rgba(0x93, 0xc5, 0xfd, 0.0),
                },
            ],
        )?;
        draw_crescent_moon(
            dcomp,
            dc,
            mx,
            my,
            if h < 80.0 { 6.5 } else { 11.5 },
            (if is_dark { 0.76 } else { 0.52 }) * star_strength,
        )?;
        let count = if h < 80.0 { 16 } else { 32 };
        for p in particles.iter().take(count) {
            let a = star_strength * (0.10 + 0.34 * (0.5 + 0.5 * p.phase.sin()));
            let brush = if is_dark {
                dc.CreateSolidColorBrush(&rgba(0xe0, 0xe7, 0xff, a), None)?
            } else {
                dc.CreateSolidColorBrush(&rgba(0x4f, 0x46, 0xe5, a * 0.45), None)?
            };
            let r = p.radius * 0.62;
            dc.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2 { X: p.x, Y: p.y },
                    radiusX: r,
                    radiusY: r,
                },
                &brush,
            );
        }
        if let Some(m) = meteor {
            let alpha = (m.life * 2.2).min(1.0) * if is_dark { 0.55 } else { 0.35 };
            let tail_x = m.x - m.vx * 0.18;
            let tail_y = m.y - m.vy * 0.18;
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: rgba(0xe0, 0xe7, 0xff, alpha),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: rgba(0xe0, 0xe7, 0xff, 0.0),
                },
            ];
            let stop_col = make_stops(dc, &stops)?;
            let brush = dc.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 { X: m.x, Y: m.y },
                    endPoint: Vector2 {
                        X: tail_x,
                        Y: tail_y,
                    },
                },
                None,
                &stop_col,
            )?;
            dc.DrawLine(
                Vector2 { X: m.x, Y: m.y },
                Vector2 {
                    X: tail_x,
                    Y: tail_y,
                },
                &brush,
                1.3,
                None,
            );
        }
        let _ = D2D1_ALPHA_MODE_PREMULTIPLIED;
        Ok(())
    }
}
