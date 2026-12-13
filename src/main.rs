#![windows_subsystem = "windows"]

mod app;
#[cfg(windows)]
mod dwrite;
mod feed;
#[cfg(unix)]
mod finder;
mod fonts;
mod footer;
mod icons;
mod instance;
mod keys;
mod layout;
mod os;
mod paths;
mod session;
#[cfg(unix)]
mod shellenv;
mod theme;
mod update;
mod view;
mod widgets;

fn main() -> eframe::Result {
    // Opened on a folder while already running: hand the folder to that window and leave.
    let config = app::config_path();
    let mut claimed = instance::claim(&config);
    // Restarted into a new build: the old window still holds the lock until it has closed.
    let waited = std::time::Instant::now();
    while !claimed && update::restarted() && waited.elapsed().as_secs() < 15 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        claimed = instance::claim(&config);
    }
    if !claimed {
        if let Some(folder) = instance::folder_arg() {
            if instance::send(&config, &folder) {
                return Ok(());
            }
        }
    }
    os::raise_gpu_priority();
    #[cfg(target_os = "macos")]
    shellenv::adopt();
    #[cfg(unix)]
    session::stop_children_on_signal();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Coterminal")
            .with_inner_size([1600.0, 1000.0])
            .with_min_inner_size([800.0, 500.0])
            .with_drag_and_drop(true)
            .with_decorations(false)
            .with_resizable(true),
        ..Default::default()
    };
    eframe::run_native(
        "Coterminal",
        options,
        Box::new(|cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            setup_style(&cc.egui_ctx);
            Ok(Box::new(app::App::new(&cc.egui_ctx)))
        }),
    )
}

fn setup_style(ctx: &egui::Context) {
    fonts::install(ctx, fonts::Font::Cascadia);
    let native = std::env::var_os("COTERMINAL_EGUI_TEXT").is_none() && std::env::var_os("CLAUDE_GRID_EGUI_TEXT").is_none();
    #[cfg(windows)]
    let rasterizer = if native { dwrite::rasterizer() } else { None };
    #[cfg(not(windows))]
    let rasterizer: Option<egui::epaint::text::GlyphRasterizer> = None.filter(|_| native);

    let mut visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(egui::Color32::from_rgb(0xcc, 0xcc, 0xcc));
    visuals.panel_fill = egui::Color32::from_rgb(0x0c, 0x0c, 0x0c);
    visuals.window_fill = egui::Color32::from_gray(0x14);
    visuals.extreme_bg_color = egui::Color32::from_gray(0x12);
    visuals.hyperlink_color = egui::Color32::from_rgb(0x3b, 0x8e, 0xea);
    visuals.selection.bg_fill = egui::Color32::from_rgb(0x26, 0x4f, 0x78);
    visuals.text_options.color_transfer_function = if rasterizer.is_some() {
        egui::epaint::FontColorTransferFunction::Off
    } else {
        egui::epaint::FontColorTransferFunction::Gamma(0.72)
    };
    if let Some(r) = rasterizer {
        ctx.add_glyph_rasterizer(r);
    }
    visuals.text_options.subpixel_binning = false;
    visuals.text_options.font_hinting = false;
    ctx.set_visuals(visuals);
    ctx.global_style_mut(|style| {
        use egui::{FontFamily, FontId, TextStyle};
        let body = 16.0;
        style.text_styles.insert(TextStyle::Body, FontId::new(body, FontFamily::Proportional));
        style.text_styles.insert(TextStyle::Monospace, FontId::new(body, FontFamily::Monospace));
        style.text_styles.insert(TextStyle::Small, FontId::new(12.5, FontFamily::Proportional));
        style.text_styles.insert(TextStyle::Button, FontId::new(13.5, FontFamily::Proportional));
        style.text_styles.insert(TextStyle::Heading, FontId::new(17.0, FontFamily::Proportional));
        style.spacing.scroll.floating = true;
        style.scroll_animation = egui::style::ScrollAnimation::none();
    });
}
