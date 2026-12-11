use std::mem::ManuallyDrop;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use egui::epaint::text::{FontPriority, GlyphBitmap, GlyphRasterizer, GlyphRasterizerRequest, RasterizedGlyph};
use egui::{Color32, ColorImage, FontFamily};
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, HSTRING, Interface, w};

const GAMMA_RATIOS: [[f32; 4]; 13] = [
    [0.0000, 0.0000, 0.0000, 0.0000],
    [0.0166, -0.0807, 0.2227, -0.0751],
    [0.0350, -0.1760, 0.4325, -0.1370],
    [0.0543, -0.2821, 0.6302, -0.1876],
    [0.0739, -0.3963, 0.8167, -0.2287],
    [0.0933, -0.5161, 0.9926, -0.2616],
    [0.1121, -0.6395, 1.1588, -0.2877],
    [0.1300, -0.7649, 1.3159, -0.3080],
    [0.1469, -0.8911, 1.4644, -0.3234],
    [0.1627, -1.0170, 1.6051, -0.3347],
    [0.1773, -1.1420, 1.7385, -0.3426],
    [0.1908, -1.2652, 1.8650, -0.3476],
    [0.2031, -1.3864, 1.9851, -0.3501],
];

struct Face {
    face: IDWriteFontFace,
    units_per_em: f32,
}

impl Face {
    unsafe fn new(face: IDWriteFontFace) -> Self {
        let mut metrics = DWRITE_FONT_METRICS::default();
        unsafe { face.GetMetrics(&mut metrics) };
        Self { face, units_per_em: metrics.designUnitsPerEm as f32 }
    }
}

/// The current theme's own face, when it is not the default.
enum Custom {
    None,
    Faces(Face, Face),
    /// The theme's files would not load here; egui draws the text itself.
    Off,
}

static ENGINE: OnceLock<Arc<Mutex<Engine>>> = OnceLock::new();

/// Switch to a face loaded from font files (regular, bold), or back to the default with `None`.
pub fn set_faces(files: Option<(&Path, &Path)>) {
    let Some(engine) = ENGINE.get() else { return };
    let Ok(mut engine) = engine.lock() else { return };
    engine.custom = match files {
        None => Custom::None,
        Some((regular, bold)) => unsafe {
            match (engine.load(regular), engine.load(bold)) {
                (Ok(r), Ok(b)) => Custom::Faces(r, b),
                _ => Custom::Off,
            }
        },
    };
}

struct Engine {
    factory: IDWriteFactory2,
    regular: Face,
    bold: Face,
    custom: Custom,
    gamma: f32,
    contrast: f32,
}

unsafe impl Send for Engine {}

pub fn rasterizer() -> Option<GlyphRasterizer> {
    let engine = unsafe { Engine::new() }.ok()?;
    egui_wgpu::set_text_gamma(gamma_ratios(engine.gamma), engine.contrast);
    let engine = Arc::new(Mutex::new(engine));
    let _ = ENGINE.set(engine.clone());
    let rasterizer = GlyphRasterizer::new("claude_grid::dwrite", move |req: &GlyphRasterizerRequest<'_>| {
        let engine = engine.lock().ok()?;
        unsafe { engine.rasterize(req) }
    });
    Some(rasterizer.with_priority(FontPriority::Highest))
}

fn gamma_ratios(gamma: f32) -> [f32; 4] {
    let index = ((gamma * 10.0 + 0.5) as i32).clamp(10, 22) as usize - 10;
    let r = GAMMA_RATIOS[index];
    let norm13 = (0x10000 as f64 / (255.0 * 255.0) * 4.0) as f32;
    let norm24 = (0x100 as f64 / 255.0 * 4.0) as f32;
    [norm13 * r[0] / 4.0, norm24 * r[1] / 4.0, norm13 * r[2] / 4.0, norm24 * r[3] / 4.0]
}

impl Engine {
    unsafe fn new() -> windows::core::Result<Self> {
        unsafe {
            let factory: IDWriteFactory2 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut collection = None;
            factory.GetSystemFontCollection(&mut collection, false)?;
            let collection = collection.ok_or_else(windows::core::Error::empty)?;
            let mut index = 0u32;
            let mut exists = BOOL(0);
            collection.FindFamilyName(w!("Cascadia Mono"), &mut index, &mut exists)?;
            if !exists.as_bool() {
                return Err(windows::core::Error::empty());
            }
            let family = collection.GetFontFamily(index)?;
            let face = |weight| -> windows::core::Result<IDWriteFontFace> {
                family.GetFirstMatchingFont(weight, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL)?.CreateFontFace()
            };
            let regular = Face::new(face(DWRITE_FONT_WEIGHT_NORMAL)?);
            let bold = Face::new(face(DWRITE_FONT_WEIGHT_BOLD)?);

            let params = factory.CreateRenderingParams()?;
            let gamma = params.GetGamma();
            let contrast = params.cast::<IDWriteRenderingParams1>().map(|p| p.GetGrayscaleEnhancedContrast()).unwrap_or(1.0);

            Ok(Self { factory, regular, bold, custom: Custom::None, gamma, contrast })
        }
    }

    unsafe fn load(&self, path: &Path) -> windows::core::Result<Face> {
        unsafe {
            let file = self.factory.CreateFontFileReference(&HSTRING::from(path.as_os_str()), None)?;
            let face = self.factory.CreateFontFace(DWRITE_FONT_FACE_TYPE_TRUETYPE, &[Some(file)], 0, DWRITE_FONT_SIMULATIONS_NONE)?;
            Ok(Face::new(face))
        }
    }

    unsafe fn rasterize(&self, req: &GlyphRasterizerRequest<'_>) -> Option<RasterizedGlyph> {
        let (regular, bold) = match &self.custom {
            Custom::None => (&self.regular, &self.bold),
            Custom::Faces(r, b) => (r, b),
            Custom::Off => return None,
        };
        let chosen = match req.family {
            FontFamily::Monospace | FontFamily::Proportional => regular,
            FontFamily::Name(name) if &**name == "bold" => bold,
            _ => return None,
        };
        let face = &chosen.face;
        let mut chars = req.cluster.chars();
        let ch = chars.next()?;
        if chars.next().is_some() || ch.is_whitespace() || ch.is_control() {
            return None;
        }
        unsafe {
            let codepoint = ch as u32;
            let mut glyph = 0u16;
            face.GetGlyphIndices(&codepoint, 1, &mut glyph).ok()?;
            if glyph == 0 {
                return None;
            }
            let mut gm = DWRITE_GLYPH_METRICS::default();
            face.GetDesignGlyphMetrics(&glyph, 1, &mut gm, false).ok()?;
            let advance_px = gm.advanceWidth as f32 * req.font_size_px / chosen.units_per_em;

            let zero_advance = 0.0f32;
            let offset = DWRITE_GLYPH_OFFSET::default();
            let run = DWRITE_GLYPH_RUN {
                fontFace: ManuallyDrop::new(Some(face.clone())),
                fontEmSize: req.font_size_px,
                glyphCount: 1,
                glyphIndices: &glyph,
                glyphAdvances: &zero_advance,
                glyphOffsets: &offset,
                isSideways: BOOL(0),
                bidiLevel: 0,
            };
            let analysis = self.factory.CreateGlyphRunAnalysis(
                &run,
                None,
                DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                DWRITE_MEASURING_MODE_NATURAL,
                DWRITE_GRID_FIT_MODE_DEFAULT,
                DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE,
                req.subpixel_offset_px,
                0.0,
            );
            drop(ManuallyDrop::into_inner(run.fontFace));
            let analysis = analysis.ok()?;
            let bounds = analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1).ok()?;
            let width = (bounds.right - bounds.left).max(0) as usize;
            let height = (bounds.bottom - bounds.top).max(0) as usize;
            if width == 0 || height == 0 {
                return None;
            }
            let mut alpha = vec![0u8; width * height];
            analysis.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &bounds, &mut alpha).ok()?;
            let pixels = alpha.iter().map(|&a| Color32::from_white_alpha(a)).collect();
            Some(RasterizedGlyph {
                bitmap: GlyphBitmap {
                    image: ColorImage::new([width, height], pixels),
                    offset_px: egui::vec2(bounds.left as f32, bounds.top as f32),
                    is_color: false,
                },
                advance_px,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore]
    fn rasterizes_ascii() {
        let r = super::rasterizer().expect("engine");
        let fam = egui::FontFamily::Monospace;
        for c in ["a", "M", "g", "─"] {
            let req = egui::epaint::text::GlyphRasterizerRequest { cluster: c, family: &fam, font_size_px: 16.0, subpixel_offset_px: 0.0 };
            match (r.rasterize)(&req) {
                Some(g) => {
                    let img = &g.bitmap.image;
                    println!("{c}: {}x{} offset {:?} advance {}", img.size()[0], img.size()[1], g.bitmap.offset_px, g.advance_px);
                    for y in 0..img.size()[1] {
                        let row: String = (0..img.size()[0]).map(|x| { let a = img.pixels()[y * img.size()[0] + x].a(); if a > 170 { '#' } else if a > 60 { '+' } else if a > 0 { '.' } else { ' ' } }).collect();
                        println!("  |{row}|");
                    }
                }
                None => println!("{c}: None"),
            }
        }
    }
}
