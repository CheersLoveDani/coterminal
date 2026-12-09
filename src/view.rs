use crate::session::{Entry, Img, Session, ToolResult};
use egui::{Color32, CornerRadius, Frame, Margin, RichText, Sense, Ui, Vec2};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use serde_json::Value;
use std::path::Path;

pub const ACCENT: Color32 = Color32::from_rgb(0xD9, 0x77, 0x57);
pub const DIM: Color32 = Color32::from_gray(0x8a);
pub const GREEN: Color32 = Color32::from_rgb(0x4e, 0xba, 0x65);
pub const RED: Color32 = Color32::from_rgb(0xe0, 0x5a, 0x5a);
const USER_BG: Color32 = Color32::from_gray(0x2a);
const THUMB: Vec2 = Vec2::new(360.0, 260.0);

pub enum ImageRef {
    Bytes(Img),
}

pub fn transcript(ui: &mut Ui, session: &Session, md: &mut CommonMarkCache, lightbox: &mut Option<ImageRef>) {
    ui.spacing_mut().item_spacing.y = 8.0;
    for (i, entry) in session.entries.iter().enumerate() {
        ui.push_id(i, |ui| entry_ui(ui, entry, md, lightbox));
    }
    if !session.live_text.is_empty() {
        bullet_row(ui, Color32::WHITE, |ui| {
            CommonMarkViewer::new().show(ui, md, &session.live_text);
        });
    }
}

fn entry_ui(ui: &mut Ui, entry: &Entry, md: &mut CommonMarkCache, lightbox: &mut Option<ImageRef>) {
    match entry {
        Entry::User { text, images } => {
            Frame::new()
                .fill(USER_BG)
                .inner_margin(Margin::symmetric(8, 6))
                .corner_radius(CornerRadius::same(4))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    glyph_row(ui, "❯", |ui| {
                        if !images.is_empty() {
                            thumbs(ui, images, lightbox);
                        }
                        if !text.is_empty() {
                            ui.add(egui::Label::new(RichText::new(text).color(Color32::from_gray(0xe8))).wrap());
                        }
                    });
                });
        }
        Entry::Text { text, files } => {
            bullet_row(ui, Color32::WHITE, |ui| {
                CommonMarkViewer::new().show(ui, md, text);
                if !files.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for (path, img) in files {
                            file_thumb(ui, path, img, lightbox);
                        }
                    });
                }
            });
        }
        Entry::Thinking(t) => {
            egui::CollapsingHeader::new(RichText::new("✻ Thinking").italics().color(DIM))
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(RichText::new(t).italics().color(DIM));
                });
        }
        Entry::Tool { id, name, input, result } => tool_ui(ui, id, name, input, result.as_ref(), md, lightbox),
        Entry::Info(t) => {
            ui.label(RichText::new(t).color(DIM).small());
        }
        Entry::Error(t) => {
            ui.label(RichText::new(t).color(RED).monospace().small());
        }
        Entry::Done { duration_ms, cost, turns } => {
            let secs = *duration_ms as f64 / 1000.0;
            let time = if secs >= 60.0 {
                format!("{}m {:.0}s", (secs / 60.0) as u64, secs % 60.0)
            } else {
                format!("{secs:.1}s")
            };
            ui.label(RichText::new(format!("✻ Done in {time} · {turns} turns · ${cost:.3}")).color(DIM).small());
        }
    }
}

fn bullet_row(ui: &mut Ui, color: Color32, add: impl FnOnce(&mut Ui)) {
    gutter_row(ui, add, |p, top| {
        p.circle_filled(top + egui::vec2(6.0, 10.0), 3.5, color);
    });
}

fn glyph_row(ui: &mut Ui, glyph: &str, add: impl FnOnce(&mut Ui)) {
    let glyph = glyph.to_string();
    gutter_row(ui, add, move |p, top| {
        p.text(top + egui::vec2(2.0, 1.0), egui::Align2::LEFT_TOP, glyph, egui::FontId::monospace(13.0), DIM);
    });
}

fn gutter_row(ui: &mut Ui, add: impl FnOnce(&mut Ui), paint: impl FnOnce(&egui::Painter, egui::Pos2)) {
    let top = ui.cursor().min;
    Frame::new()
        .inner_margin(Margin { left: 18, right: 6, top: 0, bottom: 0 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            add(ui);
        });
    paint(ui.painter(), top);
}

fn tool_summary(name: &str, input: &Value) -> String {
    let key = match name {
        "Bash" | "PowerShell" => "command",
        "Read" | "Write" | "Edit" | "NotebookEdit" => "file_path",
        "Grep" | "Glob" => "pattern",
        "WebFetch" => "url",
        "WebSearch" => "query",
        "Task" | "Agent" => "description",
        "Skill" => "skill",
        _ => "",
    };
    let value = input
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| input.as_object()?.values().find_map(|v| v.as_str().map(str::to_string)))
        .unwrap_or_default();
    let first = value.lines().next().unwrap_or_default();
    let mut s: String = first.chars().take(120).collect();
    if s.len() < value.len() {
        s.push('…');
    }
    s
}

fn tool_ui(
    ui: &mut Ui,
    id: &str,
    name: &str,
    input: &Value,
    result: Option<&ToolResult>,
    md: &mut CommonMarkCache,
    lightbox: &mut Option<ImageRef>,
) {
    let color = match result {
        None => ACCENT,
        Some(r) if r.is_error => RED,
        Some(_) => GREEN,
    };
    let open_id = ui.make_persistent_id(("tool", id));
    let open = ui.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
    let arrow = if open { "▾" } else { "▸" };
    let header = RichText::new(format!("{name}({}) {arrow}", tool_summary(name, input))).strong().monospace();
    bullet_row(ui, color, |ui| {
        let r = ui.add(egui::Label::new(header).truncate().sense(Sense::click()));
        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            ui.data_mut(|d| d.insert_temp(open_id, !open));
        }
        if open {
            tool_input_ui(ui, name, input, md);
        }
        let Some(r) = result else { return };
        if !r.images.is_empty() {
            thumbs(ui, &r.images, lightbox);
        }
        if r.text.trim().is_empty() {
            return;
        }
        let lines: Vec<&str> = r.text.lines().collect();
        let preview: String = lines.iter().take(4).copied().collect::<Vec<_>>().join("\n");
        let color = if r.is_error { RED } else { DIM };
        glyph_row(ui, "⎿", |ui| {
            ui.add(egui::Label::new(RichText::new(clip(&preview, 600)).monospace().small().color(color)).wrap());
            if lines.len() > 4 || r.text.len() > 600 {
                egui::CollapsingHeader::new(RichText::new(format!("… {} lines", lines.len())).small().color(DIM))
                    .id_salt((id, "full"))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                            ui.add(egui::Label::new(RichText::new(clip(&r.text, 60_000)).monospace().small()).wrap());
                        });
                    });
            }
        });
    });
}

fn tool_input_ui(ui: &mut Ui, name: &str, input: &Value, md: &mut CommonMarkCache) {
    let s = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or_default();
    match name {
        "Bash" | "PowerShell" => code(ui, s("command"), md),
        "Edit" => {
            diff_block(ui, s("old_string"), RED, "-");
            diff_block(ui, s("new_string"), GREEN, "+");
        }
        "Write" => code(ui, s("content"), md),
        _ => code(ui, &serde_json::to_string_pretty(input).unwrap_or_default(), md),
    }
}

fn code(ui: &mut Ui, text: &str, md: &mut CommonMarkCache) {
    let text = clip(text, 20_000);
    CommonMarkViewer::new().show(ui, md, &format!("```\n{text}\n```"));
}

fn diff_block(ui: &mut Ui, text: &str, color: Color32, sign: &str) {
    if text.is_empty() {
        return;
    }
    let body: String = clip(text, 20_000).lines().map(|l| format!("{sign} {l}\n")).collect();
    Frame::new()
        .fill(color.gamma_multiply(0.12))
        .inner_margin(Margin::same(4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(body.trim_end()).monospace().small().color(color)).wrap());
        });
}

fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n…", &s[..end])
}

pub fn thumbs(ui: &mut Ui, images: &[Img], lightbox: &mut Option<ImageRef>) {
    ui.horizontal_wrapped(|ui| {
        for img in images {
            let r = ui.add(
                egui::Image::from_bytes(img.uri.clone(), img.bytes.clone())
                    .fit_to_original_size(1.0)
                    .max_size(THUMB)
                    .corner_radius(4)
                    .sense(Sense::click()),
            );
            if r.on_hover_cursor(egui::CursorIcon::ZoomIn).clicked() {
                *lightbox = Some(ImageRef::Bytes(img.clone()));
            }
        }
    });
}

fn file_thumb(ui: &mut Ui, path: &Path, img: &Img, lightbox: &mut Option<ImageRef>) {
    ui.vertical(|ui| {
        let r = ui.add(
            egui::Image::from_bytes(img.uri.clone(), img.bytes.clone())
                .fit_to_original_size(1.0)
                .max_size(THUMB)
                .corner_radius(4)
                .sense(Sense::click()),
        );
        if r.on_hover_text(path.display().to_string()).on_hover_cursor(egui::CursorIcon::ZoomIn).clicked() {
            *lightbox = Some(ImageRef::Bytes(img.clone()));
        }
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        ui.label(RichText::new(name).small().color(DIM));
    });
}

pub fn lightbox_ui(ctx: &egui::Context, lightbox: &mut Option<ImageRef>) {
    let Some(img) = lightbox.as_ref() else { return };
    let screen = ctx.content_rect().size() * 0.9;
    let image = match img {
        ImageRef::Bytes(i) => egui::Image::from_bytes(i.uri.clone(), i.bytes.clone()),
    };
    let resp = egui::Modal::new(egui::Id::unique("lightbox")).show(ctx, |ui| {
        ui.add(image.fit_to_original_size(1.0).max_size(screen - Vec2::splat(40.0)).sense(Sense::click())).clicked()
    });
    if resp.inner || resp.should_close() {
        *lightbox = None;
    }
}
