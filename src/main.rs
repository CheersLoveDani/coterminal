#![windows_subsystem = "windows"]

mod app;
mod cli;
mod crash;
#[cfg(windows)]
mod dwrite;
mod feed;
#[cfg(unix)]
mod finder;
mod fonts;
mod gpu;
mod footer;
mod home;
mod repo;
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
    if crash::run_watcher() {
        return Ok(());
    }
    // Restarted into a new build: the old window still holds the lock until it has closed.
    let taking_over = update::restarted() || crash::recovered();
    let (config, claimed) = instance::open_state(taking_over);
    app::use_config(config.clone());
    // Already running: hand over the folder, or bring that window to the front, and leave. Two
    // windows on one state file would save over each other.
    if !claimed && !taking_over {
        let handed = match instance::folder_arg() {
            Some(folder) => instance::send(&config, &folder),
            None => instance::show(&config),
        };
        if handed {
            return Ok(());
        }
    }
    crash::install(&config);
    if claimed {
        crash::start_watcher(&config);
    }
    os::raise_gpu_priority();
    #[cfg(target_os = "macos")]
    shellenv::adopt();
    #[cfg(unix)]
    session::stop_children_on_signal();
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Coterminal")
            .with_inner_size([1600.0, 1000.0])
            .with_min_inner_size([800.0, 500.0])
            .with_drag_and_drop(true)
            .with_decorations(false)
            .with_resizable(true),
        ..Default::default()
    };
    gpu::configure(&mut options.wgpu_options);
    let state = config.clone();
    let ended = eframe::run_native(
        "Coterminal",
        options,
        Box::new(move |cc| {
            if let Some(gpu) = &cc.wgpu_render_state {
                let card = gpu::describe(&gpu.adapter);
                if cfg!(debug_assertions) {
                    eprintln!("drawing with {card}");
                }
                crash::survive_graphics_errors(&gpu.device, card, &state);
            }
            egui_extras::install_image_loaders(&cc.egui_ctx);
            setup_style(&cc.egui_ctx);
            Ok(Box::new(app::App::new(&cc.egui_ctx)))
        }),
    );
    if let Err(e) = &ended {
        crash::note(&crash::log_path(&config), &format!("the window stopped with an error: {e}"));
        // The exit code of a crash, so that the app is started again.
        std::process::exit(101);
    }
    ended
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
