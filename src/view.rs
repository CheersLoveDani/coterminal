use crate::session::{Entry, Img, Session, Status, SubStep, ToolResult};
use egui::{Color32, CornerRadius, Frame, Margin, RichText, Sense, Ui, Vec2};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use serde_json::Value;
use std::path::Path;

pub use crate::theme::{accent, bash, dim, gray, green, red};
const THUMB: Vec2 = Vec2::new(432.0, 312.0);

pub enum ImageRef {
    Bytes(Img),
}

pub struct Jump {
    pub entry: usize,
    pub at: std::time::Instant,
    pub scrolled: bool,
}

const JUMP_FLASH_SECS: f32 = 1.6;

#[derive(Default)]
pub struct HeightCache {
    width: f32,
    verbose: bool,
    rows: Vec<Option<(u64, f32)>>,
    layout: Vec<Row>,
    layout_len: usize,
    textured: std::collections::HashSet<usize>,
    seen_width: f32,
    anchor: Option<(usize, f32)>,
    pub at_bottom: bool,
}

thread_local! {
    static MEMO: std::cell::RefCell<std::collections::HashMap<(std::any::TypeId, u64), (std::rc::Rc<dyn std::any::Any>, u64)>> = Default::default();
}

/// `make()`, remembered for as long as the same `key` keeps being asked for. Rows on screen are
/// drawn every frame, so anything worked out from their text (links, tables, previews) goes
/// through here instead of being redone each time. `make` must not call `memo` itself.
fn memo<T: 'static>(ctx: &egui::Context, key: impl std::hash::Hash, make: impl FnOnce() -> T) -> std::rc::Rc<T> {
    use std::hash::Hasher;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    let key = (std::any::TypeId::of::<T>(), hasher.finish());
    let frame = ctx.cumulative_frame_nr();
    MEMO.with(|memo| {
        let mut memo = memo.borrow_mut();
        if memo.len() > 512 {
            memo.retain(|_, (_, used)| frame.saturating_sub(*used) < 300);
        }
        let slot = memo.entry(key).or_insert_with(|| (std::rc::Rc::new(make()), frame));
        slot.1 = frame;
        slot.0.clone().downcast::<T>().expect("the key carries the type")
    })
}

/// What a tool result shows, worked out once from its text.
struct ToolText {
    lines: usize,
    preview: String,
    full: String,
    urls: Vec<String>,
}

const OFFSCREEN_MARGIN: f32 = 400.0;
const TEXTURE_KEEP_MARGIN: f32 = 4000.0;

fn entry_images(entry: &Entry) -> Vec<&Img> {
    match entry {
        Entry::User { images, .. } => images.iter().collect(),
        Entry::Text { files, .. } => files.iter().map(|(_, img)| img).collect(),
        Entry::Tool { result: Some(r), .. } => r.images.iter().collect(),
        _ => Vec::new(),
    }
}

fn entry_signature(entry: &Entry) -> u64 {
    match entry {
        Entry::User { text, images } => text.len() as u64 ^ ((images.len() as u64) << 40),
        Entry::Text { text, files } => text.len() as u64 ^ ((files.len() as u64) << 40),
        Entry::Thinking(t) => t.len() as u64,
        Entry::Tool { result, children, .. } => {
            1 + result.as_ref().map_or(0, |r| 2 + r.text.len() as u64 + ((r.images.len() as u64) << 40)) + ((children.len() as u64) << 48)
        }
        Entry::Bash { output, .. } => output.len() as u64,
        Entry::Info(t) | Entry::Error(t) => t.len() as u64,
        Entry::Done { .. } => 0,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Lookup {
    Read,
    Search,
    List,
    Other,
    Edit,
    Web,
    Misc,
}

const STANDALONE_TOOLS: [&str; 8] = ["Agent", "Task", "AskUserQuestion", "ExitPlanMode", "EnterPlanMode", "TodoWrite", "SendUserFile", "PushNotification"];

const READ_CMDS: [&str; 9] = ["cat", "head", "tail", "type", "get-content", "gc", "less", "more", "bat"];
const SEARCH_CMDS: [&str; 8] = ["grep", "rg", "egrep", "find", "fd", "select-string", "sls", "findstr"];
const LIST_CMDS: [&str; 6] = ["ls", "dir", "tree", "get-childitem", "gci", "ll"];
const QUIET_CMDS: [&str; 22] = [
    "wc", "pwd", "which", "where", "file", "stat", "du", "sort", "uniq", "cut", "tr", "echo", "test-path", "get-item", "resolve-path",
    "split-path", "get-location", "measure-object", "select-object", "format-table", "where-object", "out-string",
];
const GIT_READ: [&str; 8] = ["status", "log", "diff", "show", "branch", "blame", "rev-parse", "ls-files"];

fn shell_lookup(command: &str) -> Option<Lookup> {
    let mut kind: Option<Lookup> = None;
    if command.contains('`') || command.contains("$(") {
        return None;
    }
    let mut rest = command.replace("2>/dev/null", "").replace("2>$null", "").replace("2>&1", "");
    if rest.contains('>') {
        return None;
    }
    for sep in ["&&", "||", ";", "\n"] {
        rest = rest.replace(sep, "|");
    }
    for segment in rest.split('|').map(str::trim).filter(|s| !s.is_empty()) {
        let mut words = segment.split_whitespace();
        let first = words.next().unwrap_or_default().to_ascii_lowercase();
        let first = first.rsplit(['/', '\\']).next().unwrap_or_default().trim_end_matches(".exe").to_string();
        let this = match first.as_str() {
            "cd" | "set-location" => continue,
            "sed" if segment.contains(" -n") && !segment.contains(" -i") => Lookup::Read,
            "git" => match words.find(|w| !w.starts_with('-')) {
                Some(sub) if GIT_READ.contains(&sub) => Lookup::Other,
                _ => return None,
            },
            c if READ_CMDS.contains(&c) => Lookup::Read,
            c if SEARCH_CMDS.contains(&c) => Lookup::Search,
            c if LIST_CMDS.contains(&c) => Lookup::List,
            c if QUIET_CMDS.contains(&c) => Lookup::Other,
            _ => return None,
        };
        if kind.is_none_or(|k| k == Lookup::Other) {
            kind = Some(this);
        }
    }
    kind
}

fn lookup_kind(entry: &Entry) -> Option<Lookup> {
    let Entry::Tool { name, input, .. } = entry else { return None };
    match name.as_str() {
        "Read" | "NotebookRead" => Some(Lookup::Read),
        "Grep" | "Glob" => Some(Lookup::Search),
        "LS" => Some(Lookup::List),
        "Bash" | "PowerShell" if input.get("run_in_background").and_then(Value::as_bool) != Some(true) => {
            Some(shell_lookup(input.get("command").and_then(Value::as_str).unwrap_or_default()).unwrap_or(Lookup::Other))
        }
        "Bash" | "PowerShell" => None,
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => Some(Lookup::Edit),
        "WebSearch" | "WebFetch" => Some(Lookup::Web),
        n if STANDALONE_TOOLS.contains(&n) || n.to_lowercase().contains("artifact") => None,
        _ => Some(Lookup::Misc),
    }
}

#[derive(Clone, Copy)]
struct Row {
    start: usize,
    end: usize,
    group: bool,
}

fn transcript_rows(entries: &[Entry], verbose: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut i = 0;
    while i < entries.len() {
        let mut end = i;
        let mut lookups = 0;
        while !verbose && end < entries.len() {
            match &entries[end] {
                e if lookup_kind(e).is_some() => lookups += 1,
                Entry::Thinking(_) if lookups > 0 => {}
                _ => break,
            }
            end += 1;
        }
        while end > i && matches!(entries[end - 1], Entry::Thinking(_)) {
            end -= 1;
        }
        if lookups >= 2 {
            rows.push(Row { start: i, end, group: true });
            i = end;
        } else {
            rows.push(Row { start: i, end: i + 1, group: false });
            i += 1;
        }
    }
    rows
}

fn group_summary(entries: &[Entry], running: bool) -> String {
    let mut counts = [0usize; 7];
    for e in entries {
        if let Some(k) = lookup_kind(e) {
            counts[k as usize] += 1;
        }
    }
    let plural = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
    let verbs: [(&str, &str, &str, &str); 7] = [
        ("Read", "Reading", "file", "files"),
        ("Searched for", "Searching for", "pattern", "patterns"),
        ("Listed", "Listing", "directory", "directories"),
        ("Ran", "Running", "command", "commands"),
        ("Made", "Making", "edit", "edits"),
        ("Made", "Making", "web request", "web requests"),
        ("Used", "Using", "other tool", "other tools"),
    ];
    let parts: Vec<String> = verbs
        .iter()
        .zip(counts)
        .filter(|(_, n)| *n > 0)
        .enumerate()
        .map(|(k, ((past, now, one, many), n))| {
            let verb = if running { now } else { past };
            let verb = if k == 0 { verb.to_string() } else { verb.to_lowercase() };
            format!("{verb} {}", plural(n, one, many))
        })
        .collect();
    let mut text = parts.join(", ");
    if running {
        text.push('…');
    }
    text
}

fn group_ui(ui: &mut Ui, start: usize, members: &[Entry], md: &mut CommonMarkCache, lightbox: &mut Option<ImageRef>, session: &Session) {
    let open_id = ui.make_persistent_id(("lookup_group", start));
    let open = ui.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
    let running = session.status == Status::Busy && members.iter().any(|e| matches!(e, Entry::Tool { result: None, .. }));
    let failed = members.iter().any(|e| matches!(e, Entry::Tool { result: Some(r), .. } if r.is_error));
    let color = if running {
        accent()
    } else if failed {
        red()
    } else {
        green()
    };
    let arrow = if open { "▾" } else { "▸" };
    let cli_summary = members.iter().rev().find_map(|e| match e {
        Entry::Tool { id, .. } => session.tool_summaries.get(id),
        _ => None,
    });
    let mut label = match cli_summary.filter(|_| !running) {
        Some(s) => format!("{s}  ({}) {arrow}", group_summary(members, false)),
        None => format!("{} {arrow}", group_summary(members, running)),
    };
    if running {
        let current = members.iter().rev().find_map(|e| match e {
            Entry::Tool { name, input, result: None, .. } => Some(tool_summary(name, input)),
            _ => None,
        });
        if let Some(c) = current {
            label.push_str(&format!("  {c}"));
        }
    }
    bullet_row(ui, color, |ui| {
        let r = ui.add(egui::Label::new(RichText::new(label).monospace().color(gray(0xcc))).truncate().sense(Sense::click()));
        if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Show each call (ctrl+o shows everything)").clicked() {
            ui.data_mut(|d| d.insert_temp(open_id, !open));
        }
    });
    if !open {
        let images: Vec<Img> = members
            .iter()
            .filter_map(|e| match e {
                Entry::Tool { result: Some(r), .. } => Some(r.images.iter().cloned()),
                _ => None,
            })
            .flatten()
            .collect();
        if !images.is_empty() {
            thumbs(ui, &images, lightbox);
        }
        return;
    }
    for (k, entry) in members.iter().enumerate() {
        ui.push_id(start + k, |ui| entry_ui(ui, entry, md, lightbox, false, session));
    }
}

pub fn transcript(
    ui: &mut Ui,
    session: &Session,
    md: &mut CommonMarkCache,
    lightbox: &mut Option<ImageRef>,
    verbose: bool,
    jump: &mut Option<Jump>,
    heights: &mut HeightCache,
) -> Option<usize> {
    ui.spacing_mut().item_spacing.y = 8.0;
    let viewport_top = ui.clip_rect().top();
    let mut prompt_above: Option<(usize, f32)> = None;
    let width = ui.available_width();
    let settled = heights.seen_width == width || heights.rows.is_empty();
    heights.seen_width = width;
    let mut restore: Option<(usize, f32)> = None;
    if heights.verbose != verbose || (heights.width != width && settled) {
        let textured = std::mem::take(&mut heights.textured);
        restore = heights.anchor.filter(|_| !heights.at_bottom && !heights.rows.is_empty());
        *heights = HeightCache { width, verbose, textured, seen_width: width, at_bottom: heights.at_bottom, ..Default::default() };
    } else if heights.width != width {
        ui.ctx().request_repaint();
    }
    let stable = heights.width == width && restore.is_none();
    let mut anchor: Option<(usize, f32)> = None;
    if heights.layout_len != session.entries.len() || heights.layout.is_empty() {
        heights.layout = transcript_rows(&session.entries, verbose);
        heights.layout_len = session.entries.len();
    }
    heights.rows.resize(session.entries.len(), None);
    let visible = ui.clip_rect().expand2(egui::vec2(0.0, OFFSCREEN_MARGIN));
    // Rows off screen are not given to the layout one by one: their heights add up here and
    // one empty block of that size goes in before the next row that is drawn.
    let spacing = ui.spacing().item_spacing.y;
    let left = ui.cursor().left();
    let mut skipped = 0.0f32;
    let flush = |ui: &mut Ui, skipped: &mut f32| {
        if *skipped > 0.0 {
            ui.allocate_space(egui::vec2(width, *skipped - spacing));
            *skipped = 0.0;
        }
    };
    for k in 0..heights.layout.len() {
        let row = heights.layout[k];
        let members = &session.entries[row.start..row.end];
        let mut sig = members.iter().fold(row.end as u64, |acc, e| acc.rotate_left(7) ^ entry_signature(e));
        if row.group {
            let open = ui.data(|d| d.get_temp::<bool>(ui.make_persistent_id(("lookup_group", row.start))).unwrap_or(false));
            sig ^= 0x9e37_79b9 * (1 + open as u64);
        }
        let cached = heights.rows[row.start].filter(|(s, _)| *s == sig).map(|(_, h)| h);
        let jumping = jump.as_ref().is_some_and(|j| (row.start..row.end).contains(&j.entry));
        let top = ui.cursor().top() + skipped;
        let rect = match cached {
            Some(h) if !jumping && (top > visible.bottom() || top + h < visible.top()) => {
                let far = top > visible.bottom() + TEXTURE_KEEP_MARGIN || top + h < visible.top() - TEXTURE_KEEP_MARGIN;
                if far && heights.textured.remove(&row.start) {
                    for img in members.iter().flat_map(entry_images) {
                        ui.ctx().forget_image(&img.uri);
                        forget_thumb(&img.uri);
                    }
                }
                skipped += h + spacing;
                egui::Rect::from_min_size(egui::pos2(left, top), egui::vec2(width, h))
            }
            _ => {
                flush(ui, &mut skipped);
                if members.iter().any(|e| !entry_images(e).is_empty()) {
                    heights.textured.insert(row.start);
                }
                let rect = if row.group {
                    ui.scope(|ui| group_ui(ui, row.start, members, md, lightbox, session)).response.rect
                } else {
                    ui.push_id(row.start, |ui| entry_ui(ui, &members[0], md, lightbox, verbose, session)).response.rect
                };
                heights.rows[row.start] = Some((sig, rect.height()));
                rect
            }
        };
        if anchor.is_none() && rect.bottom() > viewport_top {
            anchor = Some((row.start, rect.top() - viewport_top));
        }
        if let Some((_, offset)) = restore.filter(|(entry, _)| (row.start..row.end).contains(entry)) {
            let delta = viewport_top + offset - rect.top();
            ui.scroll_with_delta_animation(egui::vec2(0.0, delta), egui::style::ScrollAnimation::none());
            ui.ctx().request_repaint();
        }
        if matches!(members[0], Entry::User { .. }) && session.is_queued_entry(row.start) {
            ui.painter().text(
                rect.right_top() + egui::vec2(-8.0, 6.0),
                egui::Align2::RIGHT_TOP,
                "queued · esc sends it now",
                egui::FontId::monospace(11.0),
                accent(),
            );
        }
        if matches!(members[0], Entry::User { .. }) && rect.top() < viewport_top {
            prompt_above = Some((row.start, rect.bottom()));
        }
        let Some(j) = jump.as_mut().filter(|j| (row.start..row.end).contains(&j.entry)) else {
            continue;
        };
        if !j.scrolled {
            ui.scroll_to_rect(rect, Some(egui::Align::TOP));
            j.scrolled = true;
        }
        let fade = 1.0 - j.at.elapsed().as_secs_f32() / JUMP_FLASH_SECS;
        if fade > 0.0 {
            ui.painter().rect_stroke(rect.expand(3.0), 4, egui::Stroke::new(2.0, accent().gamma_multiply(fade)), egui::StrokeKind::Outside);
            ui.ctx().request_repaint();
        }
    }
    flush(ui, &mut skipped);
    if ui.cursor().top() < visible.top() {
        ui.ctx().request_repaint();
    }
    if stable {
        heights.anchor = anchor;
    }
    if jump.as_ref().is_some_and(|j| j.entry >= session.entries.len() || j.at.elapsed().as_secs_f32() > JUMP_FLASH_SECS) {
        *jump = None;
    }
    if !session.live_text.is_empty() {
        bullet_row(ui, Color32::WHITE, |ui| {
            live_ui(ui, md, &session.live_text, &session.cwd);
        });
    }
    prompt_above.filter(|&(_, bottom)| bottom < viewport_top).map(|(i, _)| i)
}

pub fn sticky_prompt(ui: &mut Ui, area: egui::Rect, session: &Session, entry: usize) -> bool {
    let Some(Entry::User { text, images }) = session.entries.get(entry) else { return false };
    let first = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    let label = match (first.is_empty(), images.len()) {
        (true, 0) => return false,
        (true, n) => format!("❯ [{n} image{}]", if n == 1 { "" } else { "s" }),
        _ => format!("❯ {first}"),
    };
    let rect = egui::Rect::from_min_size(area.min, egui::vec2(area.width() - 10.0, 24.0));
    let resp = ui.interact(rect, ui.scope_id().with("sticky_prompt"), Sense::click());
    let fill = if resp.hovered() { gray(0x33) } else { gray(0x2a) };
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, CornerRadius { nw: 0, ne: 0, sw: 4, se: 4 }, fill);
    let galley = painter.layout_no_wrap(label, egui::FontId::monospace(13.0), gray(0xe8));
    let text_rect = rect.shrink2(egui::vec2(8.0, 0.0));
    painter.with_clip_rect(text_rect).galley(egui::pos2(text_rect.left(), rect.center().y - galley.size().y / 2.0), galley, gray(0xe8));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Jump to this prompt").clicked()
}

fn entry_ui(ui: &mut Ui, entry: &Entry, md: &mut CommonMarkCache, lightbox: &mut Option<ImageRef>, verbose: bool, session: &Session) {
    let cwd = session.cwd.as_path();
    match entry {
        Entry::User { text, images } => {
            Frame::new()
                .fill(gray(0x2a))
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
                            ui.add(egui::Label::new(RichText::new(text).color(gray(0xe8)).extra_letter_spacing(adj).line_height(Some(19.0))).wrap());
                        }
                    });
                });
        }
        Entry::Text { text, files } => {
            bullet_row(ui, Color32::WHITE, |ui| {
                let prepared = memo(ui.ctx(), (text, cwd), || prepare(text, cwd));
                prepared_ui(ui, md, &prepared);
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
            egui::CollapsingHeader::new(RichText::new("✻ Thinking").italics().color(dim()))
                .open(if verbose { Some(true) } else { None })
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(RichText::new(t).italics().color(dim()));
                });
        }
        Entry::Tool { id, name, input, result, children } => {
            tool_ui(ui, id, name, input, result.as_ref(), children, md, lightbox, verbose, session)
        }
        Entry::Bash { command, output } => {
            gutter_row(
                ui,
                |ui| {
                    let open_id = ui.make_persistent_id("bang");
                    let open = verbose || ui.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
                    let arrow = if output.is_empty() { "" } else if open { " ▾" } else { " ▸" };
                    let first = command.lines().next().unwrap_or_default();
                    let r = ui.add(egui::Label::new(RichText::new(format!("! {first}{arrow}")).monospace().color(bash())).truncate().sense(Sense::click()));
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        ui.data_mut(|d| d.insert_temp(open_id, !open));
                    }
                    if open && !output.is_empty() {
                        ui.add(egui::Label::new(RichText::new(clip(output, 20_000)).monospace().small().color(dim())).wrap());
                    }
                },
                |_, _| {},
            );
        }
        Entry::Info(t) => {
            ui.label(RichText::new(t).italics().color(dim()).small());
        }
        Entry::Error(t) => {
            ui.label(RichText::new(t).color(red()).monospace().small());
        }
        Entry::Done { duration_ms, cost, turns } => {
            let secs = *duration_ms as f64 / 1000.0;
            let time = if secs >= 60.0 {
                format!("{}m {:.0}s", (secs / 60.0) as u64, secs % 60.0)
            } else {
                format!("{secs:.1}s")
            };
            ui.label(RichText::new(format!("✻ Done in {time} · {turns} turns · ${cost:.3}")).color(dim()).small());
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
        p.text(top + egui::vec2(2.0, 1.0), egui::Align2::LEFT_TOP, glyph, egui::FontId::monospace(13.0), dim());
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
        None => accent(),
        Some(r) if r.is_error => red(),
        Some(_) => green(),
    };
    let open_id = ui.make_persistent_id(("tool", id));
    let open = verbose || ui.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
    if name == "TodoWrite" {
        return todo_ui(ui, input, color);
    }
    let shell = matches!(name, "Bash" | "PowerShell");
    let arrow = if open { "▾" } else { "▸" };
    let mut header = egui::text::LayoutJob::default();
    let size = ui.style().text_styles[&egui::TextStyle::Monospace].size;
    let adj = cell_adjust(ui);
    let fmt = |font: egui::FontId, color: Color32| egui::TextFormat { extra_letter_spacing: adj, ..egui::TextFormat::simple(font, color) };
    header.append(name, 0.0, fmt(egui::FontId::new(size, egui::FontFamily::Name("bold".into())), Color32::WHITE));
    header.append(&format!("({}) {arrow}", tool_summary(name, input)), 0.0, fmt(egui::FontId::monospace(size), gray(0xcc)));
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
        if let Some((tool, secs)) = session.subagent_progress.get(id) {
            line.push_str(&format!(" · now {tool} {}", fmt_secs(*secs)));
        }
        header.append(&line, 0.0, egui::TextFormat::simple(small, accent()));
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
    } else if let Some(d) = session.tool_took.get(id).filter(|d| d.as_secs_f32() >= 1.0) {
        let mut line = format!("  {}", fmt_secs(d.as_secs()));
        if !children.is_empty() {
            line.push_str(&format!(" · {} tool uses", children.len()));
        }
        header.append(&line, 0.0, egui::TextFormat::simple(small, dim()));
    }
    bullet_row(ui, color, |ui| {
        let file = input.get("file_path").or_else(|| input.get("notebook_path")).and_then(Value::as_str);
        let r = ui.add(egui::Label::new(header).truncate().sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
        let r = match file {
            Some(_) => r.on_hover_text("Click to expand · ctrl+click to view the file"),
            None => r,
        };
        if r.clicked() {
            match file.filter(|_| ui.input(|i| i.modifiers.ctrl)) {
                Some(path) => {
                    let line = input.get("offset").and_then(Value::as_u64).unwrap_or(1);
                    request_open_file(ui.ctx(), &format!("file:///{}#L{line}", path.replace('\\', "/")));
                }
                None => {
                    ui.data_mut(|d| d.insert_temp(open_id, !open));
                }
            }
        }
        if open {
            tool_input_ui(ui, name, input, md);
        }
        if !children.is_empty() {
            glyph_row(ui, "⎿", |ui| {
                let shown = if verbose { children.len() } else { 3.min(children.len()) };
                let skipped = children.len() - shown;
                if skipped > 0 {
                    ui.label(RichText::new(format!("+{skipped} more tool uses")).small().color(dim()));
                }
                for c in &children[children.len() - shown..] {
                    ui.add(egui::Label::new(RichText::new(format!("{}({})", c.name, tool_summary(&c.name, &c.input))).monospace().small().color(dim())).truncate());
                }
                if result.is_none() {
                    ui.label(RichText::new(format!("{} tool uses…", children.len())).small().color(accent()));
                }
            });
        }
        let Some(r) = result else { return };
        if !r.images.is_empty() {
            thumbs(ui, &r.images, lightbox);
        }
        if r.text.trim().is_empty() || (shell && !open) {
            return;
        }
        let full = verbose || shell;
        let shown = memo(ui.ctx(), &r.text, || ToolText {
            lines: r.text.lines().count(),
            preview: clip(&r.text.lines().take(4).collect::<Vec<_>>().join("\n"), 600),
            full: clip(&r.text, 60_000),
            urls: find_urls(&r.text).into_iter().take(4).collect(),
        });
        let color = if r.is_error { red() } else { dim() };
        glyph_row(ui, "⎿", |ui| {
            let body = if full { shown.full.as_str() } else { shown.preview.as_str() };
            ui.add(egui::Label::new(RichText::new(body).monospace().small().color(color)).wrap());
            for url in &shown.urls {
                ctrl_link(ui, url, url);
            }
            if !full && (shown.lines > 4 || r.text.len() > 600) {
                egui::CollapsingHeader::new(RichText::new(format!("… {} lines", shown.lines)).small().color(dim()))
                    .id_salt((id, "full"))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                            ui.add(egui::Label::new(RichText::new(shown.full.as_str()).monospace().small()).wrap());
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
                    Some("completed") => ("☒", RichText::new(content).strikethrough().color(dim())),
                    Some("in_progress") => ("☐", RichText::new(content).strong().color(crate::theme::cur().info)),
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
    let mut line: Option<String> = None;
    for _ in 0..2 {
        if let Some((head, tail)) = p.rsplit_once(':') {
            if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit() || c == '-') {
                p = head;
                line = tail.split('-').next().filter(|n| !n.is_empty()).map(str::to_string);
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
    Some(match line {
        Some(n) if path.is_file() => format!("file:///{full}#L{n}"),
        _ => format!("file:///{full}"),
    })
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
            diff_block(ui, s("old_string"), red(), "-");
            diff_block(ui, s("new_string"), green(), "+");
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

/// The most pixels a thumbnail's texture keeps: twice the largest size one is drawn at.
const THUMB_PIXELS: (u32, u32) = (864, 624);

enum Thumb {
    Loading,
    Ready(egui::TextureHandle),
    /// Not something to shrink (an animation, or a format that would not decode): drawn the plain way.
    Plain,
}

/// Small textures for the pictures in a conversation, by image uri, with each picture's real size.
static THUMBS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, (Vec2, Thumb)>>> = std::sync::LazyLock::new(Default::default);

fn forget_thumb(uri: &str) {
    THUMBS.lock().unwrap().remove(uri);
}

/// Shrink a picture on another thread and hand the result to the graphics card.
fn load_thumb(img: &Img, ctx: &egui::Context) {
    let (uri, bytes, ctx) = (img.uri.clone(), img.bytes.clone(), ctx.clone());
    std::thread::spawn(move || {
        let made = image::load_from_memory(&bytes).ok().map(|full| {
            let small = if full.width() > THUMB_PIXELS.0 || full.height() > THUMB_PIXELS.1 { full.thumbnail(THUMB_PIXELS.0, THUMB_PIXELS.1) } else { full };
            let rgba = small.to_rgba8();
            let pixels = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
            ctx.load_texture(uri.clone(), pixels, egui::TextureOptions::LINEAR)
        });
        // Scrolled far away while this was loading: the entry is gone and the texture is not wanted.
        if let Some(slot) = THUMBS.lock().unwrap().get_mut(&uri) {
            slot.1 = made.map_or(Thumb::Plain, Thumb::Ready);
        }
        ctx.request_repaint();
    });
}

/// Draw a picture at up to `scale` times its own size, inside `max`. A screenshot is far bigger
/// than it is shown, so what goes to the graphics card is a shrunken copy made in the background;
/// the full picture is only decoded when it is opened.
pub fn thumb(ui: &mut Ui, img: &Img, scale: f32, max: Vec2, radius: u8, sense: Sense) -> egui::Response {
    let plain = |ui: &mut Ui| {
        let image = egui::Image::from_bytes(img.uri.clone(), img.bytes.clone()).max_size(max).corner_radius(radius).sense(sense);
        ui.add(if scale.is_finite() { image.fit_to_original_size(scale) } else { image })
    };
    let (full, texture) = {
        let mut thumbs = THUMBS.lock().unwrap();
        let slot = thumbs.entry(img.uri.clone()).or_insert_with(|| {
            let animated = img.bytes.starts_with(b"GIF8");
            let size = image::ImageReader::new(std::io::Cursor::new(&img.bytes[..])).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok());
            match size.filter(|(w, h)| !animated && *w > 0 && *h > 0) {
                Some((w, h)) => {
                    load_thumb(img, ui.ctx());
                    (Vec2::new(w as f32, h as f32), Thumb::Loading)
                }
                None => (Vec2::ZERO, Thumb::Plain),
            }
        });
        match &slot.1 {
            Thumb::Plain => return plain(ui),
            Thumb::Loading => (slot.0, None),
            Thumb::Ready(texture) => (slot.0, Some(texture.clone())),
        }
    };
    let size = full * scale.min(max.x / full.x).min(max.y / full.y);
    match texture {
        Some(texture) => ui.add(egui::Image::new(egui::load::SizedTexture::new(texture.id(), size)).fit_to_exact_size(size).corner_radius(radius).sense(sense)),
        None => {
            let (rect, response) = ui.allocate_exact_size(size, sense);
            ui.painter().rect_filled(rect, radius, gray(0x1c));
            response
        }
    }
}

pub fn thumbs(ui: &mut Ui, images: &[Img], lightbox: &mut Option<ImageRef>) {
    ui.horizontal_wrapped(|ui| {
        for img in images {
            let r = thumb(ui, img, 1.2, THUMB, 4, Sense::click());
            if r.on_hover_cursor(egui::CursorIcon::ZoomIn).clicked() {
                *lightbox = Some(ImageRef::Bytes(img.clone()));
            }
        }
    });
}

fn file_thumb(ui: &mut Ui, path: &Path, img: &Img, lightbox: &mut Option<ImageRef>) {
    ui.vertical(|ui| {
        let r = thumb(ui, img, 1.2, THUMB, 4, Sense::click());
        if r.on_hover_text(path.display().to_string()).on_hover_cursor(egui::CursorIcon::ZoomIn).clicked() {
            *lightbox = Some(ImageRef::Bytes(img.clone()));
        }
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        ui.label(RichText::new(name).small().color(dim()));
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
        Some(_) => request_open_file(ctx, target),
        None => ctx.open_url(egui::OpenUrl::new_tab(target)),
    }
}

const OPEN_FILE_KEY: &str = "coterminal-open-file";
const VIEWER_MAX_BYTES: u64 = 8 * 1024 * 1024;

pub fn request_open_file(ctx: &egui::Context, target: &str) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::NULL.with(OPEN_FILE_KEY), target.to_string()));
}

pub struct FileView {
    path: std::path::PathBuf,
    line: Option<usize>,
    lines: Vec<String>,
    scrolled: bool,
}

pub fn take_open_file(ctx: &egui::Context) -> Option<FileView> {
    let target: String = ctx.data_mut(|d| d.remove_temp(egui::Id::NULL.with(OPEN_FILE_KEY)))?;
    let rest = target.strip_prefix("file:///")?;
    let (path, line) = match rest.rsplit_once("#L") {
        Some((p, n)) => (p, n.parse::<usize>().ok()),
        None => (rest, None),
    };
    let path = std::path::PathBuf::from(path.replace('/', "\\"));
    let open_outside = |p: &std::path::Path| {
        let _ = std::process::Command::new("explorer.exe").arg(p).spawn();
    };
    let meta = std::fs::metadata(&path).ok()?;
    if meta.is_dir() || meta.len() > VIEWER_MAX_BYTES {
        open_outside(&path);
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    if bytes.iter().take(8192).any(|&b| b == 0) {
        open_outside(&path);
        return None;
    }
    let lines = String::from_utf8_lossy(&bytes).lines().map(|l| l.replace('\t', "    ")).collect();
    Some(FileView { path, line, lines, scrolled: false })
}

pub fn file_viewer_ui(ctx: &egui::Context, view: &mut Option<FileView>) {
    let Some(v) = view.as_mut() else { return };
    let mut open = true;
    let title = v.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    egui::Window::new(title)
        .id(egui::Id::NULL.with("file_viewer"))
        .open(&mut open)
        .default_size([960.0, 680.0])
        .collapsible(false)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.small_button("Open").on_hover_text("Open with the default app").clicked() {
                    let _ = std::process::Command::new("explorer.exe").arg(&v.path).spawn();
                }
                if ui.small_button("Show in folder").clicked() {
                    let _ = std::process::Command::new("explorer.exe").arg(format!("/select,{}", v.path.display())).spawn();
                }
                ui.add(egui::Label::new(RichText::new(v.path.display().to_string()).small().color(dim())).truncate());
            });
            let font = egui::FontId::monospace(13.0);
            let row_h = ui.fonts_mut(|f| f.row_height(&font));
            let gutter = format!("{}", v.lines.len()).len();
            let mut area = egui::ScrollArea::both().auto_shrink([false, false]);
            if !v.scrolled {
                v.scrolled = true;
                if let Some(n) = v.line {
                    area = area.vertical_scroll_offset((n.saturating_sub(6)) as f32 * row_h);
                }
            }
            area.show_rows(ui, row_h, v.lines.len(), |ui, rows| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for k in rows {
                    let target = v.line == Some(k + 1);
                    let mut job = egui::text::LayoutJob::default();
                    job.append(&format!("{:>gutter$}  ", k + 1), 0.0, egui::TextFormat::simple(font.clone(), gray(0x5a)));
                    let color = if target { Color32::WHITE } else { gray(0xd0) };
                    let mut format = egui::TextFormat::simple(font.clone(), color);
                    if target {
                        format.background = crate::theme::cur().selection;
                    }
                    job.append(&v.lines[k], 0.0, format);
                    job.wrap.max_width = f32::INFINITY;
                    ui.add(egui::Label::new(job).extend());
                }
            });
        });
    if !open {
        *view = None;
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
    let line_color = gray(0x6a);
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
                let color = if ri == 0 { Color32::WHITE } else { gray(0xcc) };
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

/// Markdown cut into runs of whole top-level blocks, each at least `MD_CHUNK` bytes where the
/// text allows. A long answer is then drawn (and parsed) only where it is on screen.
const MD_CHUNK: usize = 1200;

fn md_chunks(text: &str) -> Vec<String> {
    if text.len() < MD_CHUNK * 2 {
        return vec![text.to_string()];
    }
    let mut chunks = Vec::new();
    let mut start = 0;
    for cut in clean_cuts(text) {
        if cut - start >= MD_CHUNK {
            chunks.push(text[start..cut].to_string());
            start = cut;
        }
    }
    chunks.push(text[start..].to_string());
    chunks
}

/// Where markdown can be cut in two and still be drawn the same: the start of each top-level
/// block that follows another, when the viewer puts exactly one blank row between the two.
fn clean_cuts(text: &str) -> Vec<usize> {
    use pulldown_cmark::{Event, Options, Parser, Tag};
    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Plain,
        List,
        Other,
    }
    // Reference links and footnotes are defined in one block and used in another: keep those whole.
    let cross_block = text.lines().any(|l| {
        let l = l.trim_start();
        l.starts_with('[') && l.contains("]:")
    });
    if cross_block {
        return Vec::new();
    }
    let options = Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_FOOTNOTES | Options::ENABLE_DEFINITION_LIST | Options::ENABLE_GFM;
    let mut cuts = Vec::new();
    let (mut depth, mut end) = (0usize, 0usize);
    let (mut before, mut current) = (Kind::Other, Kind::Other);
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                if depth == 0 {
                    current = match tag {
                        Tag::Paragraph | Tag::CodeBlock(_) | Tag::BlockQuote(_) => Kind::Plain,
                        Tag::List(_) => Kind::List,
                        _ => Kind::Other,
                    };
                    let clean = before != Kind::Other && current != Kind::Other && !(before == Kind::List && current == Kind::List);
                    if clean && range.start >= end {
                        cuts.push(range.start);
                    }
                }
                depth += 1;
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    end = end.max(range.end);
                    before = current;
                }
            }
            _ if depth == 0 => {
                end = end.max(range.end);
                before = Kind::Other;
            }
            _ => {}
        }
    }
    cuts
}

/// Text that is still arriving. Only its last block can change, so everything before that is
/// prepared once (and skipped when off screen) and just the tail is parsed again each frame.
fn live_ui(ui: &mut Ui, md: &mut CommonMarkCache, text: &str, cwd: &Path) {
    // A block is only known to be over once a blank line follows it, so the settled part is
    // looked for again each time the text gains one, not on every token.
    let settled = text.rfind("\n\n").map_or("", |blank| &text[..blank + 2]);
    let cut = *memo(ui.ctx(), ("live", settled), || clean_cuts(settled).last().copied().unwrap_or(0));
    let (done, tail) = text.split_at(cut);
    if !done.is_empty() {
        let prepared = memo(ui.ctx(), (done, cwd), || prepare(done, cwd));
        ui.push_id("done", |ui| prepared_ui(ui, md, &prepared));
        let gap = seam_gap(ui, md) - ui.spacing().item_spacing.y;
        ui.add_space(gap.max(0.0));
    }
    ui.push_id("tail", |ui| CommonMarkViewer::new().show(ui, md, tail));
}

/// The blank space the viewer leaves between two blocks, measured rather than assumed so it
/// follows the font and whatever the viewer does. Measured once per text size.
fn seam_gap(ui: &mut Ui, md: &mut CommonMarkCache) -> f32 {
    thread_local! {
        static GAP: std::cell::Cell<Option<(u32, u32, f32)>> = const { std::cell::Cell::new(None) };
    }
    let body = ui.text_style_height(&egui::TextStyle::Body).to_bits();
    let scale = ui.ctx().pixels_per_point().to_bits();
    if let Some((b, s, gap)) = GAP.get() {
        if (b, s) == (body, scale) {
            return gap;
        }
    }
    let rect = ui.max_rect();
    let mut measure = |text: &str| {
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("seam", text.len())).max_rect(rect).invisible());
        CommonMarkViewer::new().show(&mut child, md, text);
        child.min_rect().height()
    };
    let gap = (measure("x\n\ny") - measure("x") - measure("yy")).max(0.0);
    GAP.set(Some((body, scale, gap)));
    gap
}

/// A message's text, cut up once: tables apart from markdown, long markdown into chunks, paths
/// turned into links. `seam` marks a chunk that carries on from the one before it.
struct Prepared {
    pieces: Vec<(Segment, bool)>,
    /// The width the heights were measured at, and each piece's height once it has been drawn.
    heights: std::cell::RefCell<(f32, Vec<Option<f32>>)>,
}

fn prepare(text: &str, cwd: &Path) -> Prepared {
    let mut pieces = Vec::new();
    for seg in split_tables(text) {
        match seg {
            // Linking paths asks the disk whether each one exists: once per text, not once per frame.
            Segment::Md(m) => pieces.extend(md_chunks(&linkify(&m, cwd)).into_iter().enumerate().map(|(k, c)| (Segment::Md(c), k > 0))),
            table => pieces.push((table, false)),
        }
    }
    Prepared { pieces, heights: Default::default() }
}

/// Draw the pieces, skipping (but leaving room for) the ones that are off screen.
fn prepared_ui(ui: &mut Ui, md: &mut CommonMarkCache, prepared: &Prepared) {
    let width = ui.available_width();
    let mut heights = prepared.heights.borrow_mut();
    if heights.0 != width || heights.1.len() != prepared.pieces.len() {
        *heights = (width, vec![None; prepared.pieces.len()]);
    }
    let visible = ui.clip_rect().expand2(egui::vec2(0.0, OFFSCREEN_MARGIN));
    for (k, (piece, seam)) in prepared.pieces.iter().enumerate() {
        if *seam {
            let gap = seam_gap(ui, md) - ui.spacing().item_spacing.y;
            ui.add_space(gap.max(0.0));
        }
        let top = ui.cursor().top();
        match heights.1[k] {
            Some(h) if top > visible.bottom() || top + h < visible.top() => {
                ui.allocate_space(egui::vec2(width, h));
            }
            _ => {
                let drawn = ui.push_id(k, |ui| match piece {
                    Segment::Md(m) => {
                        CommonMarkViewer::new().show(ui, md, m);
                    }
                    Segment::Table(rows) => table_ui(ui, rows),
                });
                heights.1[k] = Some(drawn.response.rect.height());
            }
        }
    }
}

#[cfg(test)]
mod md_tests {
    use super::*;

    fn long_answer() -> String {
        let para = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. ".repeat(4);
        let mut text = String::new();
        for k in 0..12 {
            text.push_str(&format!("## Section {k}\n\n{para}\n\n- one `x.rs`\n- two\n  - nested\n\n{para}\n\n```rust\nfn main() {{\n    println!(\"{k}\");\n}}\n```\n\n> quoted {k}\n\n1. first\n2. second\n\n---\n\n{para}\n\n"));
        }
        text
    }

    #[test]
    fn chunks_cover_the_text_and_cut_between_blocks() {
        let text = long_answer();
        let chunks = md_chunks(&text);
        assert!(chunks.len() > 4, "a long answer is cut up, got {}", chunks.len());
        assert_eq!(chunks.concat(), text);
        for chunk in &chunks[1..] {
            assert!(!chunk.starts_with("##") && !chunk.starts_with("---"), "no cut next to a heading or rule: {:?}", &chunk[..20]);
        }
        assert_eq!(md_chunks("short").len(), 1);
        let refs = format!("{text}\n[a]: https://example.com\n");
        assert_eq!(md_chunks(&refs).len(), 1);
    }

    #[test]
    fn chunked_text_is_as_tall_as_whole_text() {
        for size in [12.5f32, 16.0, 21.0] {
            let ctx = egui::Context::default();
            ctx.global_style_mut(|s| {
                s.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(size));
                s.text_styles.insert(egui::TextStyle::Monospace, egui::FontId::monospace(size));
            });
            let mut md = CommonMarkCache::default();
            let text = long_answer();
            let prepared = prepare(&text, Path::new("."));
            let seams = prepared.pieces.iter().filter(|(_, seam)| *seam).count();
            assert!(seams > 3);
            let (mut whole, mut chunked) = (0.0, 0.0);
            for _ in 0..3 {
                let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 60000.0))), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    whole = ui.push_id("whole", |ui| CommonMarkViewer::new().show(ui, &mut md, &text)).response.rect.height();
                    chunked = ui.push_id("chunked", |ui| prepared_ui(ui, &mut md, &prepared)).response.rect.height();
                });
                out.textures_delta.clear();
            }
            assert!((whole - chunked).abs() <= 0.5 * seams as f32, "size {size}: whole {whole} vs chunked {chunked} over {seams} seams");
        }
    }

    /// The transcript must be exactly as long whether everything is drawn or only what is on
    /// screen: rows and chunks that are skipped have to leave the room they would have taken.
    #[test]
    fn skipping_off_screen_rows_keeps_the_length() {
        let ctx = egui::Context::default();
        ctx.global_style_mut(|s| s.spacing.scroll.floating = true);
        let mut session = Session::blank(Path::new("."), None, &ctx);
        for k in 0..6 {
            session.entries.push(Entry::User { text: format!("prompt {k}\nsecond line"), images: Vec::new() });
            session.entries.push(Entry::Thinking("hm".into()));
            session.entries.push(Entry::Tool {
                id: format!("t{k}"),
                name: "Bash".into(),
                input: serde_json::json!({"command": "cargo build"}),
                result: Some(ToolResult { text: "line\n".repeat(30), images: Vec::new(), is_error: false }),
                children: Vec::new(),
            });
            session.entries.push(Entry::Tool {
                id: format!("r{k}"),
                name: "Read".into(),
                input: serde_json::json!({"file_path": "src/main.rs"}),
                result: Some(ToolResult { text: "fn main() {}\n".repeat(12), images: Vec::new(), is_error: false }),
                children: Vec::new(),
            });
            session.entries.push(Entry::Tool { id: format!("g{k}"), name: "Grep".into(), input: serde_json::json!({"pattern": "x"}), result: Some(ToolResult { text: "a\nb".into(), images: Vec::new(), is_error: false }), children: Vec::new() });
            session.entries.push(Entry::Text { text: format!("{}\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nAfter the table {k}.", long_answer()), files: Vec::new() });
            session.entries.push(Entry::Info("note".into()));
            session.entries.push(Entry::Done { duration_ms: 1200, cost: 0.1, turns: 3 });
        }
        let mut md = CommonMarkCache::default();
        let mut heights = HeightCache::default();
        let mut length = |screen: f32, offset: f32| {
            let mut out = 0.0;
            for _ in 0..3 {
                let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, screen))), ..Default::default() };
                let mut full = ctx.run_ui(input, |ui| {
                    let area = egui::ScrollArea::vertical().vertical_scroll_offset(offset).auto_shrink([false, false]).show(ui, |ui| {
                        transcript(ui, &session, &mut md, &mut None, false, &mut None, &mut heights);
                    });
                    out = area.content_size.y;
                });
                full.textures_delta.clear();
            }
            out
        };
        let all = length(400_000.0, 0.0);
        assert!(all > 20_000.0, "the test conversation is long: {all}");
        for offset in [0.0, all * 0.2, all * 0.5, all * 0.77, all - 700.0] {
            let seen = length(700.0, offset);
            assert!((seen - all).abs() < 2.0, "at offset {offset}: {seen} vs {all}");
        }
    }

    /// Text drawn while it streams (settled part and tail apart) is as tall as the same text
    /// drawn in one go, wherever the stream happens to have got to.
    #[test]
    fn streaming_text_is_as_tall_as_whole_text() {
        let ctx = egui::Context::default();
        let mut md = CommonMarkCache::default();
        let text = long_answer();
        let mut split = 0;
        for upto in (300..text.len()).step_by(733) {
            let so_far = &text[..upto];
            let (mut whole, mut live) = (0.0, 0.0);
            for _ in 0..3 {
                let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 60000.0))), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    whole = ui.push_id("whole", |ui| CommonMarkViewer::new().show(ui, &mut md, so_far)).response.rect.height();
                    live = ui.push_id("live", |ui| live_ui(ui, &mut md, so_far, Path::new("."))).response.rect.height();
                });
                out.textures_delta.clear();
            }
            let settled = so_far.rfind("\n\n").map_or("", |blank| &so_far[..blank + 2]);
            let cut = clean_cuts(settled).last().copied().unwrap_or(0);
            split += (cut > 0) as usize;
            let seams = 1 + md_chunks(&so_far[..cut]).len();
            assert!((whole - live).abs() <= 0.5 * seams as f32, "at {upto} (cut {cut}): whole {whole} vs live {live}");
        }
        assert!(split > 5, "most stream positions have a settled part: {split}");
    }
}
