use crate::session::{Entry, Img, Session, Status, SubStep, ToolResult};
use egui::{Color32, CornerRadius, Frame, Margin, RichText, Sense, Ui, Vec2};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use serde_json::Value;
use std::path::Path;

pub const ACCENT: Color32 = Color32::from_rgb(0xD9, 0x77, 0x57);
pub const DIM: Color32 = Color32::from_gray(0x8a);
pub const GREEN: Color32 = Color32::from_rgb(0x4e, 0xba, 0x65);
pub const BASH: Color32 = Color32::from_rgb(0xfd, 0x5d, 0xb1);
pub const RED: Color32 = Color32::from_rgb(0xe0, 0x5a, 0x5a);
const USER_BG: Color32 = Color32::from_gray(0x2a);
const THUMB: Vec2 = Vec2::new(432.0, 312.0);

pub enum ImageRef {
    Bytes(Img),
}

pub fn transcript(ui: &mut Ui, session: &Session, md: &mut CommonMarkCache, lightbox: &mut Option<ImageRef>, verbose: bool) {
    ui.spacing_mut().item_spacing.y = 8.0;
    for (i, entry) in session.entries.iter().enumerate() {
        ui.push_id(i, |ui| entry_ui(ui, entry, md, lightbox, verbose, session));
    }
    if !session.live_text.is_empty() {
        bullet_row(ui, Color32::WHITE, |ui| {
            CommonMarkViewer::new().show(ui, md, &session.live_text);
        });
    }
}

fn entry_ui(ui: &mut Ui, entry: &Entry, md: &mut CommonMarkCache, lightbox: &mut Option<ImageRef>, verbose: bool, session: &Session) {
    let cwd = session.cwd.as_path();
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
                            let adj = cell_adjust(ui);
                            ui.add(egui::Label::new(RichText::new(text).color(Color32::from_gray(0xe8)).extra_letter_spacing(adj).line_height(Some(19.0))).wrap());
                        }
                    });
                });
        }
        Entry::Text { text, files } => {
            bullet_row(ui, Color32::WHITE, |ui| {
                for (k, seg) in split_tables(text).into_iter().enumerate() {
                    ui.push_id(k, |ui| match seg {
                        Segment::Md(m) => {
                            CommonMarkViewer::new().show(ui, md, &linkify(&m, cwd));
                        }
                        Segment::Table(rows) => table_ui(ui, &rows),
                    });
                }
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
                .open(if verbose { Some(true) } else { None })
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(RichText::new(t).italics().color(DIM));
                });
        }
        Entry::Tool { id, name, input, result, children } => {
            tool_ui(ui, id, name, input, result.as_ref(), children, md, lightbox, verbose, session)
        }
        Entry::Bash { command, output } => {
            gutter_row(
                ui,
                |ui| {
                    ui.label(RichText::new(format!("! {command}")).monospace().color(BASH));
                    if !output.is_empty() {
                        ui.add(egui::Label::new(RichText::new(clip(output, 20_000)).monospace().small().color(DIM)).wrap());
                    }
                },
                |_, _| {},
            );
        }
        Entry::Info(t) => {
            ui.label(RichText::new(t).italics().color(DIM).small());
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

pub fn tool_summary(name: &str, input: &Value) -> String {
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
    if name == "AskUserQuestion" {
        return input.pointer("/questions/0/question").and_then(Value::as_str).unwrap_or_default().to_string();
    }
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
    children: &[SubStep],
    md: &mut CommonMarkCache,
    lightbox: &mut Option<ImageRef>,
    verbose: bool,
    session: &Session,
) {
    let started = session.tool_started.get(id).filter(|_| result.is_none() && session.status == Status::Busy);
    let waiting = started.is_some() && session.pending.iter().any(|p| p.tool_use_id.as_deref() == Some(id));
    let color = match result {
        None => ACCENT,
        Some(r) if r.is_error => RED,
        Some(_) => GREEN,
    };
    let open_id = ui.make_persistent_id(("tool", id));
    let open = verbose || ui.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
    if name == "TodoWrite" {
        return todo_ui(ui, input, color);
    }
    let arrow = if open { "▾" } else { "▸" };
    let mut header = egui::text::LayoutJob::default();
    let size = ui.style().text_styles[&egui::TextStyle::Monospace].size;
    let adj = cell_adjust(ui);
    let fmt = |font: egui::FontId, color: Color32| egui::TextFormat { extra_letter_spacing: adj, ..egui::TextFormat::simple(font, color) };
    header.append(name, 0.0, fmt(egui::FontId::new(size, egui::FontFamily::Name("bold".into())), Color32::WHITE));
    header.append(&format!("({}) {arrow}", tool_summary(name, input)), 0.0, fmt(egui::FontId::monospace(size), Color32::from_gray(0xcc)));
    let small = egui::FontId::monospace(size * 0.85);
    let mut extras: Vec<String> = Vec::new();
    if input.get("run_in_background").and_then(Value::as_bool) == Some(true) {
        extras.push("in background".into());
    }
    if let Some(ms) = input.get("timeout").and_then(Value::as_u64) {
        extras.push(format!("timeout {}", fmt_secs(ms / 1000)));
    }
    if let Some(t) = started {
        let state = if waiting { "waiting for permission" } else { "running" };
        let mut line = format!("  {state} {}", fmt_secs(t.elapsed().as_secs()));
        for e in &extras {
            line.push_str(" · ");
            line.push_str(e);
        }
        if !children.is_empty() {
            line.push_str(&format!(" · {} tool uses", children.len()));
        }
        header.append(&line, 0.0, egui::TextFormat::simple(small, ACCENT));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
    } else if let Some(d) = session.tool_took.get(id).filter(|d| d.as_secs_f32() >= 1.0) {
        let mut line = format!("  {}", fmt_secs(d.as_secs()));
        if !children.is_empty() {
            line.push_str(&format!(" · {} tool uses", children.len()));
        }
        header.append(&line, 0.0, egui::TextFormat::simple(small, DIM));
    }
    bullet_row(ui, color, |ui| {
        let r = ui.add(egui::Label::new(header).truncate().sense(Sense::click()));
        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            ui.data_mut(|d| d.insert_temp(open_id, !open));
        }
        if open {
            tool_input_ui(ui, name, input, md);
        } else if matches!(name, "Bash" | "PowerShell") {
            let cmd = input.get("command").and_then(Value::as_str).unwrap_or_default().trim();
            let fits = (ui.available_width() / 8.6) as usize;
            if cmd.lines().count() > 1 || cmd.chars().count() + name.len() + 4 > fits {
                let lines: Vec<&str> = cmd.lines().collect();
                let mut shown = lines.iter().take(8).copied().collect::<Vec<_>>().join("\n");
                if lines.len() > 8 {
                    shown.push_str(&format!("\n… +{} lines", lines.len() - 8));
                }
                glyph_row(ui, "⎿", |ui| {
                    ui.add(egui::Label::new(RichText::new(format!("$ {shown}")).monospace().color(Color32::from_gray(0xb0))).wrap());
                });
            }
        }
        if !children.is_empty() {
            glyph_row(ui, "⎿", |ui| {
                let shown = if verbose { children.len() } else { 3.min(children.len()) };
                let skipped = children.len() - shown;
                if skipped > 0 {
                    ui.label(RichText::new(format!("+{skipped} more tool uses")).small().color(DIM));
                }
                for c in &children[children.len() - shown..] {
                    ui.add(egui::Label::new(RichText::new(format!("{}({})", c.name, tool_summary(&c.name, &c.input))).monospace().small().color(DIM)).truncate());
                }
                if result.is_none() {
                    ui.label(RichText::new(format!("{} tool uses…", children.len())).small().color(ACCENT));
                }
            });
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
            let body = if verbose { clip(&r.text, 60_000) } else { clip(&preview, 600) };
            ui.add(egui::Label::new(RichText::new(body).monospace().small().color(color)).wrap());
            for url in find_urls(&r.text).into_iter().take(4) {
                ctrl_link(ui, &url, &url);
            }
            if !verbose && (lines.len() > 4 || r.text.len() > 600) {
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

fn todo_ui(ui: &mut Ui, input: &Value, color: Color32) {
    bullet_row(ui, color, |ui| {
        ui.label(RichText::new("Update Todos").strong().monospace());
        let Some(todos) = input.get("todos").and_then(Value::as_array) else { return };
        glyph_row(ui, "⎿", |ui| {
            for t in todos {
                let content = t.get("content").and_then(Value::as_str).unwrap_or_default();
                let (mark, rich) = match t.get("status").and_then(Value::as_str) {
                    Some("completed") => ("☒", RichText::new(content).strikethrough().color(DIM)),
                    Some("in_progress") => ("☐", RichText::new(content).strong().color(Color32::from_rgb(0x8f, 0xb8, 0xff))),
                    _ => ("☐", RichText::new(content)),
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(mark).monospace());
                    ui.label(rich.monospace().small());
                });
            }
        });
    });
}

pub fn find_urls(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for token in text.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '(' | ')' | '[' | ']' | '`')) {
        if !(token.starts_with("https://") || token.starts_with("http://")) {
            continue;
        }
        let url = token.trim_end_matches(['.', ',', ';', ':', '!', '?']).to_string();
        if !out.contains(&url) {
            out.push(url);
        }
    }
    out
}

pub fn ctrl_link(ui: &mut Ui, text: &str, target: &str) {
    let color = ui.visuals().hyperlink_color;
    let ctrl = ui.input(|i| i.modifiers.ctrl);
    let r = ui
        .add(egui::Label::new(RichText::new(text).color(color).underline()).sense(Sense::click()))
        .on_hover_cursor(if ctrl { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default })
        .on_hover_text(format!("{}\nCtrl+click to open", target.strip_prefix("file:///").unwrap_or(target)));
    if r.clicked() && ctrl {
        open_target(ui.ctx(), target);
    }
}

fn resolve_target(s: &str, cwd: &std::path::Path) -> Option<String> {
    let s = s.trim();
    if s.starts_with("https://") || s.starts_with("http://") {
        return (!s.contains(char::is_whitespace)).then(|| s.to_string());
    }
    if s.is_empty() || s.contains('\n') || s.contains('*') || s.len() > 400 {
        return None;
    }
    let mut p = s;
    for _ in 0..2 {
        if let Some((head, tail)) = p.rsplit_once(':') {
            if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit() || c == '-') {
                p = head;
            }
        }
    }
    let b = p.as_bytes();
    let absolute = b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/');
    let relative = !absolute && (p.contains('/') || p.contains('\\') || p.rsplit_once('.').is_some_and(|(n, e)| !n.is_empty() && (1..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric())));
    if !absolute && !relative {
        return None;
    }
    let path = if absolute { std::path::PathBuf::from(p) } else { cwd.join(p) };
    if !path.exists() {
        return None;
    }
    let full = path.to_string_lossy().replace('\\', "/");
    if full.contains(['<', '>']) {
        return None;
    }
    Some(format!("file:///{full}"))
}

fn linkify(text: &str, cwd: &std::path::Path) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    let mut fenced = false;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if fenced {
            out.push_str(line);
            continue;
        }
        let bytes = line.as_bytes();
        let mut i = 0;
        let mut prev = ' ';
        let mut bracket = 0i32;
        while i < line.len() {
            let c = line[i..].chars().next().unwrap();
            if c == '[' {
                bracket += 1;
            } else if c == ']' {
                bracket = (bracket - 1).max(0);
            }
            if c == '`' && bracket == 0 && prev != ']' {
                let ticks = line[i..].chars().take_while(|&t| t == '`').count();
                let fence = "`".repeat(ticks);
                if let Some(close) = line[i + ticks..].find(&fence) {
                    let inner = &line[i + ticks..i + ticks + close];
                    let span = &line[i..i + ticks + close + ticks];
                    match resolve_target(inner, cwd) {
                        Some(url) => {
                            out.push('[');
                            out.push_str(span);
                            out.push_str("](<");
                            out.push_str(&url);
                            out.push_str(">)");
                        }
                        None => out.push_str(span),
                    }
                    i += span.len();
                    prev = '`';
                    continue;
                }
            }
            let at_word = matches!(prev, ' ' | '\t' | '\n' | '*' | '_') || i == 0;
            let is_url = line[i..].starts_with("https://") || line[i..].starts_with("http://");
            let is_path = bytes.len() > i + 2 && bytes[i].is_ascii_alphabetic() && bytes[i + 1] == b':' && matches!(bytes[i + 2], b'\\' | b'/');
            if bracket == 0 && at_word && (is_url || is_path) {
                let mut end = i;
                while end < line.len() && !bytes[end].is_ascii_whitespace() && !matches!(bytes[end], b')' | b'>' | b'`' | b'"' | b']' | b'\'' | b',' | b'*') {
                    end += 1;
                }
                let raw = line[i..end].trim_end_matches(['.', ';', '!', '?', ':']);
                if let Some(url) = resolve_target(raw, cwd) {
                    let label = raw.replace('\\', "\\\\").replace('_', "\\_");
                    out.push('[');
                    out.push_str(&label);
                    out.push_str("](<");
                    out.push_str(&url);
                    out.push_str(">)");
                    i += raw.len();
                    prev = 'x';
                    continue;
                }
            }
            out.push(c);
            prev = c;
            i += c.len_utf8();
        }
    }
    out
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
                    .fit_to_original_size(1.2)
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
                .fit_to_original_size(1.2)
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

pub fn open_target(ctx: &egui::Context, target: &str) {
    match target.strip_prefix("file:///") {
        Some(path) => {
            let _ = std::process::Command::new("explorer.exe").arg(path.replace('/', "\\")).spawn();
        }
        None => ctx.open_url(egui::OpenUrl::new_tab(target)),
    }
}

pub fn fmt_secs(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs}s"),
        60..=3599 => format!("{}m {}s", secs / 60, secs % 60),
        _ => format!("{}h {}m", secs / 3600, (secs % 3600) / 60),
    }
}

pub fn cell_adjust(ui: &Ui) -> f32 {
    let size = ui.style().text_styles[&egui::TextStyle::Monospace].size;
    let font = egui::FontId::monospace(size);
    let advance = ui.fonts_mut(|f| f.glyph_width(&font, 'M'));
    if advance <= 0.0 { 0.0 } else { advance.floor() - advance }
}

enum Segment {
    Md(String),
    Table(Vec<Vec<String>>),
}

fn table_cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut chars = t.chars().peekable();
    let mut in_code = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                cur.push('|');
                chars.next();
            }
            '`' => {
                in_code = !in_code;
                cur.push(c);
            }
            '|' if !in_code => cells.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    cells.push(cur);
    cells.into_iter().map(|c| c.trim().to_string()).collect()
}

fn is_separator(line: &str) -> bool {
    let t = line.trim();
    t.contains('-') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
}

fn split_tables(text: &str) -> Vec<Segment> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out = Vec::new();
    let mut md = String::new();
    let mut fenced = false;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        let starts = !fenced && line.trim_start().starts_with('|') && lines.get(i + 1).is_some_and(|n| is_separator(n));
        if !starts {
            md.push_str(line);
            i += 1;
            continue;
        }
        if !md.trim().is_empty() {
            out.push(Segment::Md(std::mem::take(&mut md)));
        }
        md.clear();
        let mut rows = vec![table_cells(line)];
        i += 2;
        while i < lines.len() && lines[i].trim_start().starts_with('|') {
            rows.push(table_cells(lines[i]));
            i += 1;
        }
        out.push(Segment::Table(rows));
    }
    if !md.trim().is_empty() {
        out.push(Segment::Md(md));
    }
    out
}

fn plain_cell(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find('[') {
        let Some(mid) = rest[start..].find("](") else { break };
        let Some(end) = rest[start + mid..].find(')') else { break };
        out.push_str(&rest[..start]);
        out.push_str(&rest[start + 1..start + mid]);
        rest = &rest[start + mid + end + 1..];
    }
    out.push_str(rest);
    out.replace("**", "").replace("__", "").replace('`', "").replace("<br>", " ").replace("<br/>", " ")
}

fn wrap_cell(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let mut word = word.to_string();
        while word.chars().count() > width {
            if !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
            }
            let head: String = word.chars().take(width).collect();
            word = word.chars().skip(width).collect();
            lines.push(head);
        }
        let need = if cur.is_empty() { word.chars().count() } else { cur.chars().count() + 1 + word.chars().count() };
        if need > width && !cur.is_empty() {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(&word);
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
}

fn table_ui(ui: &mut Ui, rows: &[Vec<String>]) {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 {
        return;
    }
    let cells: Vec<Vec<String>> = rows
        .iter()
        .map(|r| (0..cols).map(|c| plain_cell(r.get(c).map(String::as_str).unwrap_or(""))).collect())
        .collect();
    let mut widths: Vec<usize> = (0..cols).map(|c| cells.iter().map(|r| r[c].chars().count()).max().unwrap_or(0).max(1)).collect();
    let cell_px = 9.0;
    let avail = ((ui.available_width() - 4.0) / cell_px).floor() as usize;
    let chrome = cols * 3 + 1;
    let budget = avail.saturating_sub(chrome).max(cols * 4);
    while widths.iter().sum::<usize>() > budget {
        let (k, &w) = widths.iter().enumerate().max_by_key(|(_, w)| **w).unwrap();
        if w <= 4 {
            break;
        }
        widths[k] = w - 1;
    }
    let border = |l: char, m: char, r: char| -> String {
        let mut s = String::new();
        s.push(l);
        for (k, w) in widths.iter().enumerate() {
            s.push_str(&"─".repeat(w + 2));
            s.push(if k + 1 == cols { r } else { m });
        }
        s.push('\n');
        s
    };
    let size = ui.style().text_styles[&egui::TextStyle::Monospace].size;
    let adj = cell_adjust(ui);
    let fmt = |family: egui::FontFamily, color: Color32| egui::TextFormat {
        extra_letter_spacing: adj,
        line_height: Some(19.0),
        ..egui::TextFormat::simple(egui::FontId::new(size, family), color)
    };
    let line_color = Color32::from_gray(0x6a);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    job.append(&border('┌', '┬', '┐'), 0.0, fmt(egui::FontFamily::Monospace, line_color));
    for (ri, row) in cells.iter().enumerate() {
        let wrapped: Vec<Vec<String>> = row.iter().zip(&widths).map(|(c, w)| wrap_cell(c, *w)).collect();
        let height = wrapped.iter().map(Vec::len).max().unwrap_or(1);
        for li in 0..height {
            job.append("│", 0.0, fmt(egui::FontFamily::Monospace, line_color));
            for (ci, w) in widths.iter().enumerate() {
                let text = wrapped[ci].get(li).cloned().unwrap_or_default();
                let pad = w.saturating_sub(text.chars().count());
                let family = if ri == 0 { egui::FontFamily::Name("bold".into()) } else { egui::FontFamily::Monospace };
                let color = if ri == 0 { Color32::WHITE } else { Color32::from_gray(0xcc) };
                job.append(&format!(" {text}{} ", " ".repeat(pad)), 0.0, fmt(family, color));
                job.append("│", 0.0, fmt(egui::FontFamily::Monospace, line_color));
            }
            job.append("\n", 0.0, fmt(egui::FontFamily::Monospace, line_color));
        }
        if ri + 1 < cells.len() {
            job.append(&border('├', '┼', '┤'), 0.0, fmt(egui::FontFamily::Monospace, line_color));
        }
    }
    let bottom = border('└', '┴', '┘');
    job.append(bottom.trim_end(), 0.0, fmt(egui::FontFamily::Monospace, line_color));
    ui.add(egui::Label::new(job).extend());
}
