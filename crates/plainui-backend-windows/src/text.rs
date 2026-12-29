//! DirectWrite text measurement and drawing.
//!
//! One shared factory per `TextService`; formats are created per call site
//! (the dock will cache hot formats later, once a surface actually paints
//! through here). Measurement uses a no-wrap layout so a string's size is
//! well-defined regardless of the eventual drawing box.

use windows::Win32::Graphics::Direct2D::{ID2D1Brush, ID2D1RenderTarget};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory,
    IDWriteTextFormat,
};
use windows::core::{HSTRING, Result};

/// Font parameters for one text run. Sizes are in device-independent pixels
/// (the size passed to DirectWrite); callers scale by DPI themselves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontSpec<'a> {
    pub family: &'a str,
    /// OpenType weight (400 regular, 500 medium, 600 semibold, 700 bold).
    pub weight: u16,
    pub size_px: f32,
    /// BCP-47 locale for shaping, e.g. `"en-US"`.
    pub locale: &'a str,
}

/// Measured size of a single-line text run, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MeasuredSize {
    pub width: f32,
    pub height: f32,
}

/// DirectWrite-backed text service shared by every surface in a process.
pub struct TextService {
    factory: IDWriteFactory,
}

impl TextService {
    pub fn new() -> Result<Self> {
        // SAFETY: DWriteCreateFactory only writes a COM interface pointer
        // owned by the returned `IDWriteFactory`; no input pointers exist.
        let factory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        Ok(Self { factory })
    }

    fn format(&self, font: &FontSpec) -> Result<IDWriteTextFormat> {
        let family = HSTRING::from(font.family);
        let locale = HSTRING::from(font.locale);
        // SAFETY: the factory is a live COM object owned by this service;
        // the HSTRINGs outlive the call and CreateTextFormat copies what
        // it needs. The setters only mutate the freshly created format.
        let format = unsafe {
            let format = self.factory.CreateTextFormat(
                &family,
                None,
                DWRITE_FONT_WEIGHT(i32::from(font.weight)),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font.size_px,
                &locale,
            )?;
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format
        };
        Ok(format)
    }

    /// Measures `text` as a single unwrapped line. An empty string measures
    /// zero width with the font's line height, matching DirectWrite metrics.
    pub fn measure(&self, text: &str, font: &FontSpec) -> Result<MeasuredSize> {
        let format = self.format(font)?;
        let layout = self.layout(text, &format)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: `metrics` is a valid out-pointer; the layout object is
        // owned by this call.
        unsafe { layout.GetMetrics(std::ptr::addr_of_mut!(metrics))? };
        Ok(MeasuredSize {
            width: metrics.width,
            height: metrics.height,
        })
    }

    /// Draws `text` with its first glyph's origin at (`x_px`, `y_px`).
    pub fn draw(
        &self,
        target: &ID2D1RenderTarget,
        text: &str,
        font: &FontSpec,
        origin: (f32, f32),
        brush: &ID2D1Brush,
    ) -> Result<()> {
        let format = self.format(font)?;
        let layout = self.layout(text, &format)?;
        // SAFETY: target and brush are live COM objects owned by the caller
        // for the duration of the call; origin is plain data.
        unsafe {
            target.DrawTextLayout(
                windows_numerics::Vector2 {
                    X: origin.0,
                    Y: origin.1,
                },
                &layout,
                brush,
                windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }

    fn layout(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
    ) -> Result<windows::Win32::Graphics::DirectWrite::IDWriteTextLayout> {
        let wide: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: `wide` is a valid UTF-16 slice owned for the call;
        // CreateTextLayout copies what it needs into the layout object.
        // The oversized box with NO_WRAP makes metrics the natural line size.
        unsafe {
            self.factory
                .CreateTextLayout(&wide, format, 100_000.0, 100_000.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(size_px: f32) -> FontSpec<'static> {
        FontSpec {
            family: "Segoe UI",
            weight: 400,
            size_px,
            locale: "en-US",
        }
    }

    #[test]
    fn measures_nonempty_text_positive() -> Result<()> {
        let service = TextService::new()?;
        let size = service.measure("Merhaba", &spec(16.0))?;
        assert!(size.width > 0.0, "width={}", size.width);
        assert!(size.height > 0.0, "height={}", size.height);
        Ok(())
    }

    #[test]
    fn measure_grows_with_font_size() -> Result<()> {
        let service = TextService::new()?;
        let small = service.measure("Merhaba", &spec(12.0))?;
        let large = service.measure("Merhaba", &spec(24.0))?;
        assert!(large.width > small.width);
        assert!(large.height > small.height);
        Ok(())
    }

    #[test]
    fn draws_text_into_hwnd_target() -> Result<()> {
        use windows::Win32::Graphics::Direct2D::{
            D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES,
            D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1CreateFactory,
            ID2D1Factory,
        };
        use windows::core::Interface;

        let window = crate::window::NativeWindow::new("backend-text-draw", 320, 120)?;
        let service = TextService::new()?;
        // SAFETY: factory creation writes a COM interface pointer and takes
        // no input pointers; the window outlives the render target.
        let factory =
            unsafe { D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: windows::Win32::Graphics::Direct2D::Common::D2D1_PIXEL_FORMAT {
                format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: windows::Win32::Graphics::Direct2D::Common::D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 0.0,
            dpiY: 0.0,
            usage: windows::Win32::Graphics::Direct2D::D2D1_RENDER_TARGET_USAGE::default(),
            minLevel: windows::Win32::Graphics::Direct2D::D2D1_FEATURE_LEVEL::default(),
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd: window.hwnd(),
            pixelSize: windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                width: 320,
                height: 120,
            },
            presentOptions: windows::Win32::Graphics::Direct2D::D2D1_PRESENT_OPTIONS::default(),
        };
        // SAFETY: window and properties are live for the whole draw.
        let target = unsafe {
            factory
                .CreateHwndRenderTarget(std::ptr::addr_of!(props), std::ptr::addr_of!(hwnd_props))?
        };
        let brush =
            // SAFETY: the target is live; the colour is plain data.
            unsafe {
                target.CreateSolidColorBrush(
                    &windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: 1.0,
                    },
                    None,
                )?
            };
        // SAFETY: BeginDraw/EndDraw bracket the draw on a live target.
        unsafe { target.BeginDraw() };
        let drawn = target.cast::<ID2D1RenderTarget>();
        let result =
            drawn.and_then(|rt| service.draw(&rt, "Merhaba", &spec(20.0), (10.0, 10.0), &brush));
        // SAFETY: EndDraw always runs, even when the draw failed, so the
        // target is never left in drawing state.
        drop(unsafe { target.EndDraw(None, None) });
        result
    }

    #[test]
    fn wider_text_measures_wider() -> Result<()> {
        let service = TextService::new()?;
        let one = service.measure("i", &spec(16.0))?;
        let many = service.measure("WWWW", &spec(16.0))?;
        assert!(many.width > one.width);
        Ok(())
    }
}
