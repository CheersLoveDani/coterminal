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

fn system(file: &str) -> Option<PathBuf> {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let mut places = vec![PathBuf::from(windir).join("Fonts")];
    if let Some(local) = dirs::data_local_dir() {
        places.push(local.join("Microsoft").join("Windows").join("Fonts"));
    }
    places.into_iter().map(|d| d.join(file)).find(|p| p.is_file())
}

/// DirectWrite wants a file, so bundled faces are unpacked once into the cache folder.
fn bundled(name: &str, bytes: &[u8]) -> Option<PathBuf> {
    let dir = dirs::cache_dir()?.join("claude-grid").join("fonts");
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
    fonts.font_data.insert(name.into(), Arc::new(data.tweak(light_hinting())));
}

fn put_system(fonts: &mut egui::FontDefinitions, name: &str, file: &str) -> bool {
    match system(file).and_then(|p| std::fs::read(p).ok()) {
        Some(bytes) => {
            put(fonts, name, egui::FontData::from_owned(bytes));
            true
        }
        None => false,
    }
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
            put(&mut fonts, "mono", egui::FontData::from_owned(regular));
            put(&mut fonts, "bold", egui::FontData::from_owned(bold));
            crate::dwrite::set_faces(Some((&regular_path, &bold_path)));
            true
        }
        None => {
            put(&mut fonts, "bold", egui::FontData::from_static(include_bytes!("../assets/CascadiaMono-Bold.ttf")));
            crate::dwrite::set_faces(None);
            put_system(&mut fonts, "mono", "CascadiaMono.ttf") || put_system(&mut fonts, "mono", "consola.ttf")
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
