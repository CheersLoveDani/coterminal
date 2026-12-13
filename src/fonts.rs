//! Font loading. Each theme picks its own monospace face; window furniture stays on Segoe UI.
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Font {
    /// Cascadia Mono, the app's original face.
    Cascadia,
    Consolas,
    /// DejaVu Sans Mono (the face Menlo was drawn from); Consolas when it is not installed.
    DejaVu,
    /// JetBrains Mono, bundled.
    JetBrains,
}

static INSTALLED: Mutex<Option<Font>> = Mutex::new(None);

/// Folders the system keeps fonts in.
#[cfg(not(target_os = "macos"))]
fn font_dirs() -> Vec<PathBuf> {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let mut places = vec![PathBuf::from(windir).join("Fonts")];
    if let Some(local) = dirs::data_local_dir() {
        places.push(local.join("Microsoft").join("Windows").join("Fonts"));
    }
    places
}

#[cfg(target_os = "macos")]
fn font_dirs() -> Vec<PathBuf> {
    let mut places = vec![PathBuf::from("/System/Library/Fonts"), PathBuf::from("/System/Library/Fonts/Supplemental"), PathBuf::from("/Library/Fonts")];
    if let Some(home) = dirs::home_dir() {
        places.push(home.join("Library/Fonts"));
    }
    places
}

/// The file that stands in for a Windows font file on this system.
#[cfg(not(target_os = "macos"))]
fn platform_file(file: &str) -> &str {
    file
}

/// The file that stands in for a Windows font file on this system: Menlo for Consolas,
/// San Francisco for Segoe UI.
#[cfg(target_os = "macos")]
fn platform_file(file: &str) -> &str {
    match file {
        "consola.ttf" | "consolab.ttf" => "Menlo.ttc",
        "segoeui.ttf" | "seguisb.ttf" => "SFNS.ttf",
        "seguisym.ttf" => "Apple Symbols.ttf",
        other => other,
    }
}

/// Which face of `path` holds the font asked for as `file`. Collections keep regular first and
/// bold second; `file` is bold when its name says so.
fn face_index(file: &str, path: &std::path::Path) -> u32 {
    let collection = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ttc"));
    let bold = file.eq_ignore_ascii_case("consolab.ttf") || file.to_ascii_lowercase().contains("bold");
    u32::from(collection && bold)
}

/// A system face loaded for use, picking the right face out of a collection.
fn face(file: &str, path: &std::path::Path, bytes: Vec<u8>) -> egui::FontData {
    let mut data = egui::FontData::from_owned(bytes);
    data.index = face_index(file, path);
    // San Francisco is one variable file; the semibold is a point on its weight axis.
    if cfg!(target_os = "macos") && file == "seguisb.ttf" {
        data.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", 600.0)]);
    }
    data
}

fn system(file: &str) -> Option<PathBuf> {
    let file = platform_file(file);
    font_dirs().into_iter().map(|d| d.join(file)).find(|p| p.is_file())
}

/// DirectWrite wants a file, so bundled faces are unpacked once into the cache folder.
fn bundled(name: &str, bytes: &[u8]) -> Option<PathBuf> {
    let dir = dirs::cache_dir()?.join("coterminal").join("fonts");
    let path = dir.join(name);
    if std::fs::metadata(&path).map(|m| m.len() != bytes.len() as u64).unwrap_or(true) {
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(&path, bytes).ok()?;
    }
    Some(path)
}

/// Regular and bold files for a face. `None` means the built-in Cascadia Mono setup.
fn files(font: Font) -> Option<(PathBuf, PathBuf)> {
    match font {
        Font::Cascadia => None,
        Font::Consolas => Some((system("consola.ttf")?, system("consolab.ttf")?)),
        Font::DejaVu => system("DejaVuSansMono.ttf").zip(system("DejaVuSansMono-Bold.ttf")).or_else(|| files(Font::Consolas)),
        Font::JetBrains => Some((
            bundled("JetBrainsMono-Regular.ttf", include_bytes!("../assets/JetBrainsMono-Regular.ttf"))?,
            bundled("JetBrainsMono-Bold.ttf", include_bytes!("../assets/JetBrainsMono-Bold.ttf"))?,
        )),
    }
}

fn put(fonts: &mut egui::FontDefinitions, name: &str, data: egui::FontData) {
    let coords = data.tweak.coords.clone();
    fonts.font_data.insert(name.into(), Arc::new(data.tweak(egui::FontTweak { coords, ..light_hinting() })));
}

fn put_system(fonts: &mut egui::FontDefinitions, name: &str, file: &str) -> bool {
    match system(file).and_then(|p| Some((std::fs::read(&p).ok()?, p))) {
        Some((bytes, path)) => {
            put(fonts, name, face(file, &path, bytes));
            true
        }
        None => false,
    }
}

/// Windows ships Cascadia Mono; elsewhere the regular face comes with the app.
#[cfg(windows)]
fn bundled_regular(_fonts: &mut egui::FontDefinitions) -> bool {
    false
}

#[cfg(not(windows))]
fn bundled_regular(fonts: &mut egui::FontDefinitions) -> bool {
    put(fonts, "mono", egui::FontData::from_static(include_bytes!("../assets/CascadiaMono-Regular.ttf")));
    true
}

pub fn install(ctx: &egui::Context, font: Font) {
    if let Ok(mut last) = INSTALLED.lock() {
        if *last == Some(font) {
            return;
        }
        *last = Some(font);
    }
    let custom = files(font).and_then(|(r, b)| Some((std::fs::read(&r).ok()?, std::fs::read(&b).ok()?, r, b)));
    let mut fonts = egui::FontDefinitions::default();
    let ui_font = put_system(&mut fonts, "ui", "segoeui.ttf");
    let sym = put_system(&mut fonts, "sym", "seguisym.ttf");
    let emoji = put_system(&mut fonts, "emoji", "seguiemj.ttf");
    let semibold = put_system(&mut fonts, "uisb", "seguisb.ttf");
    let mono = match custom {
        Some((regular, bold, regular_path, bold_path)) => {
            put(&mut fonts, "mono", face("regular", &regular_path, regular));
            put(&mut fonts, "bold", face("bold", &bold_path, bold));
            #[cfg(windows)]
            crate::dwrite::set_faces(Some((&regular_path, &bold_path)));
            #[cfg(not(windows))]
            let _ = (&regular_path, &bold_path);
            true
        }
        None => {
            put(&mut fonts, "bold", egui::FontData::from_static(include_bytes!("../assets/CascadiaMono-Bold.ttf")));
            #[cfg(windows)]
            crate::dwrite::set_faces(None);
            put_system(&mut fonts, "mono", "CascadiaMono.ttf") || bundled_regular(&mut fonts) || put_system(&mut fonts, "mono", "consola.ttf")
        }
    };

    let prop = fonts.families.entry(egui::FontFamily::Proportional).or_default();
    if ui_font {
        prop.insert(0, "ui".into());
    }
    if mono {
        prop.insert(0, "mono".into());
    }
    if sym {
        prop.push("sym".into());
    }
    if emoji {
        prop.push("emoji".into());
    }
    let monos = fonts.families.entry(egui::FontFamily::Monospace).or_default();
    if mono {
        monos.insert(0, "mono".into());
    }
    if sym {
        monos.push("sym".into());
    }
    if emoji {
        monos.push("emoji".into());
    }
    let mut bold = vec!["bold".to_string()];
    if sym {
        bold.push("sym".into());
    }
    if emoji {
        bold.push("emoji".into());
    }
    fonts.families.insert(egui::FontFamily::Name("bold".into()), bold.clone());
    // Proportional faces for window chrome; they fall back to the mono faces when Segoe UI is missing.
    let tail = |first: Option<&str>, fallback: &[String]| -> Vec<String> {
        let mut v: Vec<String> = first.map(|f| vec![f.to_string()]).unwrap_or_default();
        v.extend(fallback.iter().filter(|f| !v.contains(f)).cloned().collect::<Vec<_>>());
        v
    };
    let mono_chain: Vec<String> = if mono { vec!["mono".into()] } else { Vec::new() }.into_iter().chain(bold.iter().skip(1).cloned()).collect();
    let ui_chain = tail(ui_font.then_some("ui"), &mono_chain);
    let uib_chain = tail(semibold.then_some("uisb"), &bold);
    fonts.families.insert(egui::FontFamily::Name("ui".into()), if ui_chain.is_empty() { bold.clone() } else { ui_chain });
    fonts.families.insert(egui::FontFamily::Name("uib".into()), uib_chain);
    ctx.set_fonts(fonts);
}

fn light_hinting() -> egui::FontTweak {
    egui::FontTweak {
        hinting: Some(true),
        hinting_target: egui::epaint::text::HintingTarget::Smooth(egui::epaint::text::SmoothHinting {
            light: true,
            symmetric_rendering: true,
            preserve_linear_metrics: true,
        }),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn system_dirs_macos_cover_supplemental() {
        let dirs = font_dirs();
        for want in ["/System/Library/Fonts", "/System/Library/Fonts/Supplemental", "/Library/Fonts"] {
            assert!(dirs.contains(&PathBuf::from(want)), "{want} missing from {dirs:?}");
        }
        assert!(dirs.contains(&dirs::home_dir().unwrap().join("Library/Fonts")));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_name_maps_windows_faces() {
        assert_eq!(platform_file("consola.ttf"), "Menlo.ttc");
        assert_eq!(platform_file("consolab.ttf"), "Menlo.ttc");
        assert_eq!(platform_file("segoeui.ttf"), "SFNS.ttf");
        assert_eq!(platform_file("seguisb.ttf"), "SFNS.ttf");
        assert_eq!(platform_file("seguisym.ttf"), "Apple Symbols.ttf");
        assert_eq!(platform_file("DejaVuSansMono.ttf"), "DejaVuSansMono.ttf");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_finds_the_faces_themes_ask_for() {
        for file in ["consola.ttf", "consolab.ttf", "segoeui.ttf", "seguisym.ttf"] {
            assert!(system(file).is_some(), "{file} not found");
        }
    }

    #[test]
    fn collection_bold_is_the_second_face() {
        assert_eq!(face_index("consolab.ttf", std::path::Path::new("/System/Library/Fonts/Menlo.ttc")), 1);
        assert_eq!(face_index("consola.ttf", std::path::Path::new("/System/Library/Fonts/Menlo.ttc")), 0);
        assert_eq!(face_index("consolab.ttf", std::path::Path::new("C:\\Windows\\Fonts\\consolab.ttf")), 0);
    }
}
