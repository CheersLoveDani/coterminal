use crate::session::{Entry, Img, Session, Status, SubStep, ToolResult};
use egui::{Color32, CornerRadius, Frame, Margin, RichText, Sense, Ui, Vec2};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use serde_json::Value;
use std::path::Path;

pub use crate::theme::{accent, bash, dim, gray, green, red};
const THUMB: Vec2 = Vec2::new(432.0, 312.0);

/// The picture open at full size, and the set it can be stepped through with: every picture
/// in the same turn of the conversation.
pub struct ImageRef {
    images: Vec<Img>,
    index: usize,
    /// Points per pixel of the picture; `None` fits it to the window.
    zoom: Option<f32>,
    /// From the middle of the window to the middle of the picture.
    pan: Vec2,
    /// The zoom and pan on screen, on their way to the ones above.
    shown: Option<(f32, Vec2)>,
    opened: std::time::Instant,
    /// A picture on its way to the clipboard.
    copying: Option<std::sync::mpsc::Receiver<Option<egui::ColorImage>>>,
    note: Option<(&'static str, std::time::Instant)>,
}

impl ImageRef {
    fn one(img: &Img) -> Self {
        Self::new(vec![img.clone()], 0)
    }

    fn new(images: Vec<Img>, index: usize) -> Self {
        Self { images, index, zoom: None, pan: Vec2::ZERO, shown: None, opened: std::time::Instant::now(), copying: None, note: None }
    }
}

/// Give a picture that was just opened its set: the pictures from the prompt before it up to
/// the next prompt, in order.
fn gather_turn(opened: &mut ImageRef, entries: &[Entry]) {
    let uri = opened.images[opened.index].uri.clone();
    let Some(at) = entries.iter().position(|e| entry_images(e).iter().any(|i| i.uri == uri)) else { return };
    let start = entries[..=at].iter().rposition(|e| matches!(e, Entry::User { .. })).unwrap_or(0);
    let end = entries[at + 1..].iter().position(|e| matches!(e, Entry::User { .. })).map_or(entries.len(), |k| at + 1 + k);
    let mut images: Vec<Img> = Vec::new();
    for img in entries[start..end].iter().flat_map(entry_images) {
        if !images.iter().any(|i| i.uri == img.uri) {
            images.push(img.clone());
        }
    }
    if let Some(index) = images.iter().position(|i| i.uri == uri) {
        *opened = ImageRef::new(images, index);
    }
}

pub struct Jump {
    pub entry: usize,
    pub at: std::time::Instant,
    pub scrolled: bool,
}

const JUMP_FLASH_SECS: f32 = 1.6;

/// How tall a row was when it was last laid out, and what it was laid out from. When any of that
/// has changed the height is still a good guess, and is used as one until the row is done again.
#[derive(Clone, Copy)]
struct Measured {
    sig: u64,
    width: f32,
    height: f32,
}

#[derive(Default)]
pub struct HeightCache {
    width: f32,
    /// The frame in which the width last changed.
    resized_at: u64,
    verbose: bool,
    rows: Vec<Option<Measured>>,
    layout: Vec<Row>,
    layout_len: usize,
    textured: std::collections::HashSet<usize>,
    anchor: Option<(usize, f32)>,
    pub at_bottom: bool,
    shift: Shift,
    /// Rows still to be laid out again.
    waiting: usize,
}

/// How much longer the content got out of sight, after it was drawn: above the view, and in all.
#[derive(Default, Clone, Copy)]
pub struct Shift {
    above: f32,
    all: f32,
}

impl HeightCache {
    pub fn take_shift(&mut self) -> Shift {
        std::mem::take(&mut self.shift)
    }
}

/// Time to spend in each frame on rows that are out of sight, between all the panes.
const MEASURE_BUDGET: std::time::Duration = std::time::Duration::from_millis(5);

thread_local! {
    static MEASURED: std::cell::Cell<(u64, std::time::Duration)> = const { std::cell::Cell::new((0, std::time::Duration::ZERO)) };
}

/// A guess at the height of a row that has never been laid out.
fn guess_height(members: &[Entry], group: bool, width: f32) -> f32 {
    if group {
        return 24.0;
    }
    let text = |t: &str| (t.len() as f32 * 8.5 / width.max(100.0) + t.bytes().filter(|b| *b == b'\n').count() as f32 + 1.0) * 21.0;
    let words = match &members[0] {
        Entry::User { text: t, .. } => text(t) + 12.0,
        Entry::Text { text: t, .. } => text(t),
        Entry::Tool { .. } => 60.0,
        Entry::Bash { .. } => 60.0,
        _ => 21.0,
    };
    let images = entry_images(&members[0]).len() as f32;
    let across = (width / (THUMB.x + 8.0)).floor().max(1.0);
    words + (images / across).ceil() * THUMB.y
}

thread_local! {
    /// The frame `MEMO` was last cleared out on.
    static SWEPT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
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
        // Not on every call: with a few busy panes everything in it can be in use.
        if memo.len() > 512 && frame.saturating_sub(SWEPT.get()) > 60 {
            SWEPT.set(frame);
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
        Entry::SignIn => 1,
        Entry::TerminalOnly(t) => t.len() as u64,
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
        if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(crate::os::label("Show each call (ctrl+o shows everything)")).clicked() {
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

fn row_ui(ui: &mut Ui, row: Row, members: &[Entry], md: &mut CommonMarkCache, lightbox: &mut Option<ImageRef>, verbose: bool, session: &Session) -> egui::Rect {
    if row.group {
        ui.scope(|ui| group_ui(ui, row.start, members, md, lightbox, session)).response.rect
    } else {
        ui.push_id(row.start, |ui| entry_ui(ui, &members[0], md, lightbox, verbose, session)).response.rect
    }
}

/// Lay out rows that are out of sight, nearest first, for as long as this frame's share of time
/// lasts. A long conversation takes half a second to lay out, so it is never done in one go.
fn measure_rows(ui: &mut Ui, session: &Session, md: &mut CommonMarkCache, verbose: bool, heights: &mut HeightCache, above: &[(usize, u64, f32, bool)], below: &[(usize, u64, f32, bool)]) {
    let (frame, width) = (ui.ctx().cumulative_frame_nr(), heights.width);
    let (at, spent) = MEASURED.get();
    let spent = if at == frame { spent } else { Default::default() };
    let started = std::time::Instant::now();
    // The same scope as the real rows, so that what is folded open there counts as open here.
    let place = egui::Rect::from_min_size(egui::pos2(ui.max_rect().left(), ui.clip_rect().top() - 1.0e6), egui::vec2(width, 1.0e5));
    let mut aside = ui.new_child(egui::UiBuilder::new().scope_id(ui.scope_id()).max_rect(place).layout(egui::Layout::top_down(egui::Align::Min)).invisible());
    let (mut above, mut below) = (above.iter().rev(), below.iter());
    loop {
        let mut more = false;
        for (is_above, next) in [(true, above.next()), (false, below.next())] {
            let Some(&(k, sig, guess, near)) = next else { continue };
            // Rows about to come into view are done whatever the time.
            if !near && spent + started.elapsed() >= MEASURE_BUDGET {
                continue;
            }
            more = true;
            let row = heights.layout[k];
            let height = row_ui(&mut aside, row, &session.entries[row.start..row.end], md, &mut None, verbose, session).height();
            heights.rows[row.start] = Some(Measured { sig, width, height });
            heights.waiting -= 1;
            heights.shift.all += height - guess;
            if is_above {
                heights.shift.above += height - guess;
            }
        }
        if !more {
            break;
        }
    }
    MEASURED.set((frame, spent + started.elapsed()));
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
    let had_lightbox = lightbox.is_some();
    let viewport_top = ui.clip_rect().top();
    let mut prompt_above: Option<(usize, f32)> = None;
    let width = ui.available_width();
    let frame = ui.ctx().cumulative_frame_nr();
    if heights.width != width {
        heights.width = width;
        heights.resized_at = frame;
    }
    let mut restore: Option<(usize, f32)> = None;
    if heights.verbose != verbose {
        heights.verbose = verbose;
        heights.layout.clear();
        restore = heights.anchor.filter(|_| !heights.at_bottom && !heights.rows.is_empty());
    }
    let restoring = restore.is_some();
    let mut jumped = false;
    // Rows out of sight that have to be laid out again, as places in `layout`.
    let (mut above, mut below): (Vec<(usize, u64, f32, bool)>, Vec<(usize, u64, f32, bool)>) = Default::default();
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
        sig ^= (verbose as u64) << 63;
        let known = heights.rows[row.start];
        let fresh = known.is_some_and(|m| m.sig == sig && m.width == width);
        let height = known.map_or_else(|| guess_height(members, row.group, width), |m| m.height);
        let jumping = jump.as_ref().is_some_and(|j| (row.start..row.end).contains(&j.entry));
        let top = ui.cursor().top() + skipped;
        let near = top <= visible.bottom() && top + height >= visible.top();
        // Drawing a row above the view at a new height would push what is in view down: those are
        // measured apart, below, and the view moved along.
        let draw = jumping || (near && (fresh || top + height >= viewport_top));
        let rect = match draw {
            false => {
                if !fresh {
                    if top < viewport_top { &mut above } else { &mut below }.push((k, sig, height, near));
                }
                let h = height;
                // Animations take far more room than still pictures.
                let keep = if heights.textured.contains(&row.start) && members.iter().flat_map(entry_images).any(|i| i.uri.ends_with(".gif")) { OFFSCREEN_MARGIN } else { TEXTURE_KEEP_MARGIN };
                let far = top > visible.bottom() + keep || top + h < visible.top() - keep;
                if far && heights.textured.remove(&row.start) {
                    for img in members.iter().flat_map(entry_images) {
                        ui.ctx().forget_image(&img.uri);
                        forget_thumb(&img.uri);
                    }
                }
                skipped += h + spacing;
                egui::Rect::from_min_size(egui::pos2(left, top), egui::vec2(width, h))
            }
            true => {
                flush(ui, &mut skipped);
                if members.iter().any(|e| !entry_images(e).is_empty()) {
                    heights.textured.insert(row.start);
                }
                let rect = row_ui(ui, row, members, md, lightbox, verbose, session);
                heights.rows[row.start] = Some(Measured { sig, width, height: rect.height() });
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
            jumped = true;
        }
        let fade = 1.0 - j.at.elapsed().as_secs_f32() / JUMP_FLASH_SECS;
        if fade > 0.0 {
            ui.painter().rect_stroke(rect.expand(3.0), 4, egui::Stroke::new(2.0, accent().gamma_multiply(fade)), egui::StrokeKind::Outside);
            ui.ctx().request_repaint();
        }
    }
    flush(ui, &mut skipped);
    if let Some(opened) = lightbox.as_mut().filter(|_| !had_lightbox) {
        gather_turn(opened, &session.entries);
    }
    if ui.cursor().top() < visible.top() {
        ui.ctx().request_repaint();
    }
    if !restoring {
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
    heights.waiting = above.len() + below.len();
    if heights.waiting > 0 {
        if ui.input(|i| i.pointer.any_down()) {
            // A drag of the scroll bar or a selection holds on to where things are.
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        } else {
            // While the width is still changing anything measured now would be thrown away.
            if heights.resized_at != frame && !restoring && !jumped {
                measure_rows(ui, session, md, verbose, heights, &above, &below);
            }
            ui.ctx().request_repaint();
        }
    }
    prompt_above.filter(|&(_, bottom)| bottom < viewport_top).map(|(i, _)| i)
}

/// Whether a transcript keeps itself at the newest text. egui's own version lets go unless the
/// view is at the end to the exact pixel, and does not redraw after moving.
pub struct Follow {
    pub on: bool,
    offset: f32,
    /// How much is below the view.
    below: f32,
    /// Where to put the view next frame.
    to: Option<f32>,
    width: f32,
}

impl Default for Follow {
    fn default() -> Self {
        Self { on: true, offset: 0.0, below: 0.0, to: None, width: 0.0 }
    }
}

impl Follow {
    /// Scrolling down to within this of the end is as good as reaching it.
    const NEAR: f32 = 40.0;

    /// Take in where the view ended up this frame, and work out where it should be instead.
    fn update(&mut self, offset: f32, end: f32, shift: Shift) {
        let end = end.max(0.0);
        let (moved, below) = (offset - self.offset, end - offset);
        if below <= 0.5 || (moved > 0.5 && below <= Self::NEAR) {
            self.on = true;
        } else if moved < -0.5 {
            self.on = false;
        }
        let (grown_end, moved_to) = ((end + shift.all).max(0.0), (offset + shift.above).max(0.0));
        self.to = if self.on { (below + shift.all).abs().gt(&0.5).then_some(grown_end).filter(|_| below > -0.5) } else { (shift.above != 0.0).then_some(moved_to) };
        let end = grown_end;
        self.offset = self.to.unwrap_or(offset);
        self.below = end - self.offset;
    }
}

/// Show `area`, keeping it at the end for as long as `follow` is on.
pub fn follow_scroll<R>(ui: &mut Ui, follow: &mut Follow, area: egui::ScrollArea, add: impl FnOnce(&mut Ui) -> (R, Shift)) -> egui::scroll_area::ScrollAreaOutput<R> {
    let bounce = ui.spacing().scroll.kinetic.rubber_band;
    let area = match follow.to.take() {
        Some(to) => {
            // egui still has last frame's length in mind, and would take a place past that for
            // an overscroll to spring back from.
            ui.spacing_mut().scroll.kinetic.rubber_band = false;
            area.vertical_scroll_offset(to)
        }
        None => area,
    };
    let out = area.show(ui, add);
    ui.spacing_mut().scroll.kinetic.rubber_band = bounce;
    let egui::scroll_area::ScrollAreaOutput { inner: (inner, shift), id, state, content_size, inner_rect } = out;
    let offset = state.unclamped_offset().y;
    follow.update(offset, content_size.y - inner_rect.height(), shift);
    let resized = follow.width != inner_rect.width();
    follow.width = inner_rect.width();
    if let Some(to) = follow.to {
        ui.ctx().request_repaint();
        // Far enough off that this frame would be seen to jump: draw it again before it is shown.
        if resized || (to - offset - shift.above).abs() > inner_rect.height() {
            ui.ctx().request_discard("the view moved");
        }
    }
    egui::scroll_area::ScrollAreaOutput { inner, id, state, content_size, inner_rect }
}

/// The button over the bottom of a transcript that has been scrolled up.
pub fn jump_to_latest(ui: &mut Ui, area: egui::Rect, follow: &mut Follow) {
    if follow.on || follow.below <= Follow::NEAR {
        return;
    }
    let th = crate::theme::cur();
    let galley = ui.painter().layout_no_wrap("↓ Jump to latest".to_string(), crate::theme::ui_bold(12.5), th.info);
    let size = galley.size() + egui::vec2(24.0, 12.0);
    let rect = egui::Rect::from_center_size(egui::pos2(area.center().x, area.bottom() - size.y / 2.0 - 10.0), size);
    let resp = ui.interact(rect, ui.scope_id().with("jump_to_latest"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if resp.hovered() { gray(0x33) } else { gray(0x22) };
    ui.painter().rect(rect, size.y / 2.0, fill, egui::Stroke::new(1.0, crate::theme::alpha(th.info, 0.7)), egui::StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, th.info);
    if resp.clicked() {
        follow.on = true;
        ui.ctx().request_repaint();
    }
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
        Entry::SignIn => {
            ui.label(RichText::new("You are signed out of Claude, or your sign-in has expired.").color(red()).small());
            if ui.button("Sign in").on_hover_text("Opens your browser. Conversations carry on where they were.").clicked() {
                ui.data_mut(|d| d.insert_temp(egui::Id::NULL.with(ENTRY_ACTION), EntryAction::SignIn));
            }
        }
        Entry::TerminalOnly(name) => {
            ui.label(RichText::new(format!("/{name} only works in a terminal.")).color(dim()).small());
            if ui.button(format!("Open /{name} in a terminal")).clicked() {
                ui.data_mut(|d| d.insert_temp(egui::Id::NULL.with(ENTRY_ACTION), EntryAction::Terminal(name.clone())));
            }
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
            Some(_) => r.on_hover_text(crate::os::label("Click to expand · ctrl+click to view the file")),
            None => r,
        };
        if r.clicked() {
            match file.filter(|_| ui.input(|i| i.modifiers.command)) {
                Some(path) => {
                    let line = input.get("offset").and_then(Value::as_u64).unwrap_or(1);
                    request_open_file(ui.ctx(), &crate::paths::to_url(Path::new(&path), Some(&line.to_string())));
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
                link(ui, url, url);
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

pub fn link(ui: &mut Ui, text: &str, target: &str) {
    let color = ui.visuals().hyperlink_color;
    let r = ui
        .add(egui::Label::new(RichText::new(text).color(color).underline()).sense(Sense::click()))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{}\nClick to open", target.strip_prefix("file:///").unwrap_or(target)));
    if r.clicked() {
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
    let absolute = crate::paths::is_absolute_at(p.as_bytes(), 0);
    let relative = !absolute && (p.contains('/') || p.contains('\\') || p.rsplit_once('.').is_some_and(|(n, e)| !n.is_empty() && (1..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric())));
    if !absolute && !relative {
        return None;
    }
    let path = if absolute { crate::paths::expand_home(p) } else { cwd.join(p) };
    if !path.exists() {
        return None;
    }
    if path.to_string_lossy().contains(['<', '>']) {
        return None;
    }
    Some(crate::paths::to_url(&path, line.as_deref().filter(|_| path.is_file())))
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
            let is_path = crate::paths::is_absolute_at(bytes, i);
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
    /// Only its size has been asked for so far.
    Unseen,
    Loading,
    Ready(egui::TextureHandle),
    /// An animation: each frame, and the time into the loop at which it ends.
    Moving(std::sync::Arc<Vec<(egui::TextureHandle, f64)>>),
    /// Not something that would decode: drawn the plain way.
    Plain,
}

/// Small textures for the pictures in a conversation, by image uri, with each picture's real size.
static THUMBS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, (Vec2, Thumb)>>> = std::sync::LazyLock::new(Default::default);

fn forget_thumb(uri: &str) {
    THUMBS.lock().unwrap_or_else(|e| e.into_inner()).remove(uri);
}

/// Pictures waiting to be shrunk, and how many threads are at it.
static THUMB_JOBS: std::sync::Mutex<(Vec<(Img, egui::Context)>, usize)> = std::sync::Mutex::new((Vec::new(), 0));
const THUMB_WORKERS: usize = 3;

/// Shrink a picture on another thread and hand the result to the graphics card. A conversation can
/// hold a thousand pictures and asks for them all when it opens, so only a few are decoded at once.
fn load_thumb(img: &Img, ctx: &egui::Context) {
    let mut jobs = THUMB_JOBS.lock().unwrap_or_else(|e| e.into_inner());
    jobs.0.push((img.clone(), ctx.clone()));
    if jobs.1 < THUMB_WORKERS {
        jobs.1 += 1;
        std::thread::spawn(|| {
            loop {
                let (img, ctx) = {
                    let mut jobs = THUMB_JOBS.lock().unwrap_or_else(|e| e.into_inner());
                    // The newest first: that is what is on screen now.
                    let Some(job) = jobs.0.pop() else {
                        jobs.1 -= 1;
                        return;
                    };
                    job
                };
                // A picture that cannot be read must not take the worker with it.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make_thumb(&img, &ctx)));
            }
        });
    }
}

fn make_thumb(img: &Img, ctx: &egui::Context) {
    let (uri, bytes) = (&img.uri, &img.bytes);
    // Scrolled away while this was waiting.
    if !matches!(THUMBS.lock().unwrap_or_else(|e| e.into_inner()).get(uri), Some((_, Thumb::Loading))) {
        return;
    }
    if bytes.starts_with(b"GIF8") {
        let made = moving_thumb(img, ctx);
        if let Some(slot) = THUMBS.lock().unwrap_or_else(|e| e.into_inner()).get_mut(uri) {
            slot.1 = made.map_or(Thumb::Plain, |frames| Thumb::Moving(std::sync::Arc::new(frames)));
        }
        ctx.request_repaint();
        return;
    }
    let made = image::load_from_memory(bytes).ok().map(|full| {
        let small = if full.width() > THUMB_PIXELS.0 || full.height() > THUMB_PIXELS.1 { full.thumbnail(THUMB_PIXELS.0, THUMB_PIXELS.1) } else { full };
        let rgba = small.to_rgba8();
        let pixels = egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw());
        ctx.load_texture(uri.clone(), pixels, egui::TextureOptions::LINEAR)
    });
    // Scrolled far away while this was loading: the entry is gone and the texture is not wanted.
    if let Some(slot) = THUMBS.lock().unwrap_or_else(|e| e.into_inner()).get_mut(uri) {
        slot.1 = made.map_or(Thumb::Plain, Thumb::Ready);
    }
    ctx.request_repaint();
}

/// The frames of an animation, shrunk. A long one loses every other frame, as often as it takes to
/// stay within a fixed amount of memory: full size, a few seconds of GIF is hundreds of megabytes.
fn moving_thumb(img: &Img, ctx: &egui::Context) -> Option<Vec<(egui::TextureHandle, f64)>> {
    use image::AnimationDecoder;
    const MOST_BYTES: usize = 48 * 1024 * 1024;
    let decoder = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(&img.bytes[..])).ok()?;
    let mut frames: Vec<(egui::ColorImage, f64)> = Vec::new();
    let (mut size, mut step) = (0, 1);
    for (k, frame) in decoder.into_frames().enumerate() {
        let Ok(frame) = frame else { break };
        // Scrolled away before it was done.
        if k % 16 == 0 && !matches!(THUMBS.lock().unwrap_or_else(|e| e.into_inner()).get(&img.uri), Some((_, Thumb::Loading))) {
            return None;
        }
        let (ms, per) = frame.delay().numer_denom_ms();
        let took = (ms as f64 / per.max(1) as f64 / 1000.0).max(0.02);
        if k % step != 0 {
            // Left out: the frame before it stays up for longer.
            if let Some(last) = frames.last_mut() {
                last.1 += took;
            }
            continue;
        }
        let full = image::DynamicImage::ImageRgba8(frame.into_buffer());
        let (w, h) = (THUMB.x as u32, THUMB.y as u32);
        let small = if full.width() > w || full.height() > h { full.thumbnail(w, h) } else { full }.to_rgba8();
        size += small.as_raw().len();
        frames.push((egui::ColorImage::from_rgba_unmultiplied([small.width() as usize, small.height() as usize], small.as_raw()), took));
        if size > MOST_BYTES {
            step *= 2;
            let mut kept: Vec<(egui::ColorImage, f64)> = Vec::new();
            for (k, (image, took)) in frames.drain(..).enumerate() {
                if k % 2 == 0 {
                    kept.push((image, took));
                } else if let Some(last) = kept.last_mut() {
                    last.1 += took;
                }
            }
            frames = kept;
            size = frames.iter().map(|(image, _)| image.pixels().len() * 4).sum();
        }
    }
    let mut end = 0.0;
    let made: Vec<_> = frames
        .into_iter()
        .map(|(image, took)| {
            end += took;
            (ctx.load_texture(img.uri.clone(), image, egui::TextureOptions::LINEAR), end)
        })
        .collect();
    (!made.is_empty()).then_some(made)
}

/// Let go of everything held for a picture opened at full size. egui keeps each frame of an
/// animation under a name of its own, which forgetting the picture leaves behind.
fn forget_full(ctx: &egui::Context, uri: &str) {
    if uri.ends_with(".gif") {
        let frames = ctx.data(|d| d.get_temp::<egui::FrameDurations>(egui::Id::unique(uri))).map_or(0, |f| f.all().len());
        for k in 0..frames {
            ctx.forget_image(&format!("{uri}#{k}"));
        }
    }
    ctx.forget_image(uri);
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
        let mut thumbs = THUMBS.lock().unwrap_or_else(|e| e.into_inner());
        let slot = thumbs.entry(img.uri.clone()).or_insert_with(|| {
            let size = image::ImageReader::new(std::io::Cursor::new(&img.bytes[..])).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok());
            match size.filter(|(w, h)| *w > 0 && *h > 0) {
                Some((w, h)) => (Vec2::new(w as f32, h as f32), Thumb::Unseen),
                None => (Vec2::ZERO, Thumb::Plain),
            }
        });
        // Rows that are only being measured do not need the picture itself.
        if matches!(slot.1, Thumb::Unseen) && ui.is_visible() {
            slot.1 = Thumb::Loading;
            load_thumb(img, ui.ctx());
        }
        match &slot.1 {
            Thumb::Plain => return plain(ui),
            Thumb::Unseen | Thumb::Loading => (slot.0, None),
            Thumb::Ready(texture) => (slot.0, Some(texture.clone())),
            Thumb::Moving(frames) => {
                let length = frames.last().map_or(1.0, |f| f.1);
                let now = ui.input(|i| i.time) % length;
                let k = frames.iter().position(|f| now < f.1).unwrap_or(0);
                if frames.len() > 1 && ui.is_visible() && ui.is_rect_visible(egui::Rect::from_min_size(ui.cursor().min, max)) {
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((frames[k].1 - now).max(0.02)));
                }
                (slot.0, Some(frames[k].0.clone()))
            }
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
                *lightbox = Some(ImageRef::one(img));
            }
        }
    });
}

fn file_thumb(ui: &mut Ui, path: &Path, img: &Img, lightbox: &mut Option<ImageRef>) {
    ui.vertical(|ui| {
        let r = thumb(ui, img, 1.2, THUMB, 4, Sense::click());
        if r.on_hover_text(path.display().to_string()).on_hover_cursor(egui::CursorIcon::ZoomIn).clicked() {
            *lightbox = Some(ImageRef::one(img));
        }
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        ui.label(RichText::new(name).small().color(dim()));
    });
}

/// A picture's own size, and its thumbnail if there is one.
fn known(img: &Img) -> (Option<Vec2>, Option<egui::TextureId>) {
    if let Some((full, thumb)) = THUMBS.lock().unwrap_or_else(|e| e.into_inner()).get(&img.uri) {
        let small = match thumb {
            Thumb::Ready(texture) => Some(texture.id()),
            _ => None,
        };
        return (Some(*full).filter(|f| f.x > 0.0 && f.y > 0.0), small);
    }
    let size = image::ImageReader::new(std::io::Cursor::new(&img.bytes[..])).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok());
    (size.filter(|(w, h)| *w > 0 && *h > 0).map(|(w, h)| Vec2::new(w as f32, h as f32)), None)
}

const MOST_ZOOM: f32 = 16.0;
const NOTE_SECS: f32 = 1.6;

/// The zoom level after (or before) `now`, from the steps the buttons go through.
fn zoom_step(now: f32, up: bool) -> f32 {
    const STEPS: [f32; 15] = [0.05, 0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, MOST_ZOOM];
    let next = if up { STEPS.into_iter().find(|s| *s > now * 1.01) } else { STEPS.into_iter().rfind(|s| *s < now * 0.99) };
    next.unwrap_or(now)
}

/// A chevron for stepping through pictures, in `rect`. `forward` points it right.
fn step_button(ui: &Ui, rect: egui::Rect, forward: bool, enabled: bool) -> bool {
    let resp = ui.interact(rect, ui.scope_id().with(("step", forward)), if enabled { Sense::click() } else { Sense::hover() });
    let color = if !enabled { gray(0x3a) } else if resp.hovered() { Color32::WHITE } else { gray(0xb0) };
    ui.painter().rect_filled(rect, 8, Color32::from_black_alpha(if enabled && resp.hovered() { 200 } else { 110 }));
    let (c, dx) = (rect.center(), if forward { 5.0 } else { -5.0 });
    let stroke = egui::Stroke::new(2.0, color);
    ui.painter().line_segment([c + egui::vec2(-dx, -10.0), c + egui::vec2(dx, 0.0)], stroke);
    ui.painter().line_segment([c + egui::vec2(dx, 0.0), c + egui::vec2(-dx, 10.0)], stroke);
    let tip = if forward { "Next picture (→)" } else { "Previous picture (←)" };
    enabled && resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked()
}

fn bar_button(ui: &Ui, rect: egui::Rect, label: &str, tip: &str, on: bool) -> bool {
    let resp = ui.interact(rect, ui.scope_id().with(("bar", tip)), Sense::click());
    if resp.hovered() || on {
        ui.painter().rect_filled(rect, 6, crate::theme::alpha(Color32::WHITE, if resp.hovered() { 0.16 } else { 0.08 }));
    }
    let color = if resp.hovered() || on { Color32::WHITE } else { gray(0xc0) };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, crate::theme::ui_font(13.0), color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked()
}

/// The picture viewer, over the whole window. Everything has its place worked out from the window
/// and the picture's own size, never from what was drawn last, so nothing moves while it loads.
pub fn lightbox_ui(ctx: &egui::Context, lightbox: &mut Option<ImageRef>) {
    use egui::{Key, Modifiers, Rect, pos2, vec2};
    let Some(open) = lightbox.as_mut() else { return };
    let count = open.images.len();
    let index = open.index.min(count - 1);
    let img = open.images[index].clone();
    let screen = ctx.content_rect();
    let id = egui::Id::unique("lightbox");
    let area = egui::Area::new(id).kind(egui::UiKind::Modal).order(egui::Order::Foreground).sense(Sense::hover()).fixed_pos(screen.min).constrain(false).fade_in(false);
    let modal = egui::Modal::new(id).area(area).frame(Frame::NONE).backdrop_color(Color32::from_black_alpha(215));
    let mut step: isize = 0;
    let resp = modal.show(ctx, |ui| {
        ui.set_min_size(screen.size());
        let mut close = false;
        let image = egui::Image::from_bytes(img.uri.clone(), img.bytes.clone()).show_loading_spinner(false);
        let loaded = image.load_for_size(ctx, screen.size());
        let (size, small) = known(&img);
        let size = size.or(match &loaded {
            Ok(egui::load::TexturePoll::Ready { texture }) => Some(texture.size),
            _ => None,
        });
        // Room for the arrows at the sides and the controls below.
        let side = if count > 1 { 64.0 } else { 24.0 };
        let view = Rect::from_min_max(screen.min + vec2(side, 24.0), screen.max - vec2(side, 64.0));
        let fit = size.map_or(1.0, |s| (view.width() / s.x).min(view.height() / s.y).clamp(0.01, 1.0));
        let middle = view.center();

        let back = ui.interact(screen, ui.scope_id().with("back"), Sense::click_and_drag());
        let mut zoom_to: Option<(Option<f32>, egui::Pos2)> = None;
        let now = open.zoom.unwrap_or(fit);
        let pointer = back.hover_pos().unwrap_or(middle);
        let (up, down, whole, own, turn) = ui.input_mut(|i| {
            let mut key = |k: Key| i.consume_key(Modifiers::NONE, k);
            let next = key(Key::ArrowRight) as isize + key(Key::ArrowDown) as isize;
            let before = key(Key::ArrowLeft) as isize + key(Key::ArrowUp) as isize;
            step += next - before;
            let (down, whole, own) = (key(Key::Minus), key(Key::Num0), key(Key::Num1));
            let up = key(Key::Equals) | key(Key::Plus) | i.consume_key(Modifiers::SHIFT, Key::Plus) | i.consume_key(Modifiers::SHIFT, Key::Equals);
            (up, down, whole, own, i.zoom_delta() * (i.smooth_scroll_delta().y / 240.0).exp())
        });
        if back.contains_pointer() && turn != 1.0 {
            zoom_to = Some((Some(now * turn), pointer));
        }
        if back.dragged() && open.zoom.is_some() {
            open.pan += back.drag_delta();
        }

        // The controls, in a bar of fixed size.
        let counter = if count > 1 { 74.0 } else { 0.0 };
        let bar = Rect::from_center_size(pos2(screen.center().x, screen.bottom() - 32.0), vec2(counter + 344.0, 36.0));
        let mut x = bar.left() + 4.0;
        let mut place = |w: f32| {
            let r = Rect::from_min_size(pos2(x, bar.top() + 4.0), vec2(w, 28.0));
            x += w + 4.0;
            r
        };
        let spot_counter = (count > 1).then(|| place(counter - 4.0));
        let spots = [32.0, 56.0, 32.0, 40.0, 48.0, 52.0, 48.0].map(&mut place);

        let shown_size = |zoom: f32| size.map(|s| s * zoom);
        let picture = shown_size(open.shown.map_or(now, |s| s.0)).map(|s| Rect::from_center_size(middle + open.shown.map_or(open.pan, |s| s.1), s));
        let on_picture = back.interact_pointer_pos().is_some_and(|p| picture.is_none_or(|r| r.contains(p)));
        // The second half of a double-click on the thumbnail is not meant for the viewer.
        let settled = open.opened.elapsed().as_secs_f32() > 0.35;
        if settled && back.double_clicked() && on_picture {
            zoom_to = Some((if open.zoom.is_some() { None } else { Some(if fit < 1.0 { 1.0 } else { 2.0 }) }, pointer));
        } else if settled && back.clicked() && !on_picture && !bar.contains(pointer) {
            close = true;
        }

        if up || down {
            zoom_to = Some((Some(zoom_step(now, up)), middle));
        }
        if whole {
            zoom_to = Some((None, middle));
        }
        if own {
            zoom_to = Some((Some(1.0), middle));
        }
        if let Some((to, about)) = zoom_to.take() {
            open.zoom_to(to, about - middle, fit);
        }
        open.settle(size, view.size(), fit, ui.input(|i| i.stable_dt), ui.style().animation_time > 0.0);
        let (zoom, pan) = open.shown.unwrap_or((fit, Vec2::ZERO));
        if (zoom, pan) != (open.zoom.unwrap_or(fit), open.pan) {
            ctx.request_repaint();
        }

        // The thumbnail stands in until the picture itself is ready.
        let rect = size.map(|s| Rect::from_center_size(middle + pan, s * zoom));
        match (rect, &loaded) {
            (Some(rect), Ok(egui::load::TexturePoll::Ready { .. })) => image.paint_at(ui, rect),
            (_, Err(_)) => {
                ui.painter().text(middle, egui::Align2::CENTER_CENTER, "This picture cannot be shown.", crate::theme::ui_font(14.0), gray(0xb0));
            }
            (Some(rect), _) if small.is_some() => {
                let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter().image(small.unwrap_or_default(), egui::emath::GuiRounding::round_to_pixels(rect, ui.pixels_per_point()), whole, Color32::WHITE);
            }
            _ => egui::Spinner::new().paint_at(ui, Rect::from_center_size(middle, Vec2::splat(28.0))),
        }
        if back.hovered() {
            let over = back.hover_pos().zip(rect).is_some_and(|(p, r)| r.contains(p));
            if over && open.zoom.is_some() {
                ctx.set_cursor_icon(if back.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
            }
        }

        if count > 1 {
            let arrow = |x: f32| Rect::from_center_size(pos2(x, middle.y), vec2(40.0, 72.0));
            if step_button(ui, arrow(screen.left() + 32.0), false, index > 0) {
                step -= 1;
            }
            if step_button(ui, arrow(screen.right() - 32.0), true, index + 1 < count) {
                step += 1;
            }
        }

        ui.interact(bar, ui.scope_id().with("bar"), Sense::click_and_drag());
        ui.painter().rect_filled(bar, 10, Color32::from_black_alpha(210));
        ui.painter().rect_stroke(bar, 10, egui::Stroke::new(1.0, gray(0x3a)), egui::StrokeKind::Inside);
        if let Some(r) = spot_counter {
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, format!("{} of {count}", index + 1), crate::theme::ui_font(12.5), dim());
        }
        let percent = format!("{:.0}%", open.zoom.unwrap_or(fit) * 100.0);
        let mut pick = None;
        if bar_button(ui, spots[0], "−", "Zoom out (−)", false) {
            pick = Some(Some(zoom_step(now, false)));
        }
        if bar_button(ui, spots[1], &percent, "Actual size (1)", false) {
            pick = Some(Some(1.0));
        }
        if bar_button(ui, spots[2], "+", "Zoom in (+, or the mouse wheel)", false) {
            pick = Some(Some(zoom_step(now, true)));
        }
        if bar_button(ui, spots[3], "Fit", "Fit to the window (0, or double-click)", open.zoom.is_none()) {
            pick = Some(None);
        }
        if let Some(to) = pick {
            open.zoom_to(to, Vec2::ZERO, fit);
            ctx.request_repaint();
        }
        if bar_button(ui, spots[4], "Copy", "Copy the picture", false) {
            open.copy(&img, ctx);
        }
        if bar_button(ui, spots[5], "Open", "Open in your picture app", false) {
            open.note = (!open_outside(&img)).then(|| ("Could not open it", std::time::Instant::now()));
        }
        if bar_button(ui, spots[6], "Close", "Close (Esc)", false) {
            close = true;
        }
        open.take_copy(ctx);
        if let Some((text, at)) = open.note {
            let left = NOTE_SECS - at.elapsed().as_secs_f32();
            if left > 0.0 {
                let galley = ui.painter().layout_no_wrap(text.into(), crate::theme::ui_font(12.5), Color32::WHITE);
                let spot = Rect::from_center_size(pos2(bar.center().x, bar.top() - 20.0), galley.size() + vec2(20.0, 8.0));
                ui.painter().rect_filled(spot, 8, Color32::from_black_alpha(220));
                ui.painter().galley(spot.min + vec2(10.0, 4.0), galley, Color32::WHITE);
                ctx.request_repaint_after(std::time::Duration::from_secs_f32(left));
            } else {
                open.note = None;
            }
        }
        close
    });
    let next = (index as isize + step).clamp(0, count as isize - 1) as usize;
    let closing = resp.inner || resp.should_close();
    // The full-size copy is big: let go of it as soon as it is no longer the one on show.
    if closing || next != index {
        forget_full(ctx, &img.uri);
    }
    if closing {
        *lightbox = None;
    } else if next != index {
        open.index = next;
        (open.zoom, open.pan, open.shown) = (None, Vec2::ZERO, None);
        ctx.request_repaint();
    }
}

impl ImageRef {
    /// Zoom to `to`, keeping what is at `about` (from the middle of the view) where it is.
    fn zoom_to(&mut self, to: Option<f32>, about: Vec2, fit: f32) {
        let Some(to) = to else {
            (self.zoom, self.pan) = (None, Vec2::ZERO);
            return;
        };
        let now = self.zoom.unwrap_or(fit);
        let to = to.clamp(fit.min(0.05), MOST_ZOOM);
        self.pan = about - (about - self.pan) * (to / now);
        self.zoom = Some(to);
    }

    /// Keep the picture in view, and move what is shown towards where it should be.
    fn settle(&mut self, size: Option<Vec2>, view: Vec2, fit: f32, dt: f32, smooth: bool) {
        let zoom = self.zoom.unwrap_or(fit);
        if let Some(size) = size {
            // A picture smaller than the view stays in the middle; a bigger one stops at its edges.
            let spare = ((size * zoom - view) / 2.0).max(Vec2::ZERO);
            self.pan = self.pan.clamp(-spare, spare);
        }
        let to = (zoom, self.pan);
        self.shown = Some(match self.shown {
            Some((z, p)) if smooth => {
                let k = 1.0 - (-dt.min(0.1) * 24.0).exp();
                let next = (z + (to.0 - z) * k, p + (to.1 - p) * k);
                let near = (next.0 / to.0 - 1.0).abs() < 0.002 && (next.1 - to.1).length() < 0.5;
                if near { to } else { next }
            }
            _ => to,
        });
    }

    /// Decode the picture on another thread for the clipboard; `take_copy` puts it there.
    fn copy(&mut self, img: &Img, ctx: &egui::Context) {
        let (tx, rx) = std::sync::mpsc::channel();
        let (bytes, ctx) = (img.bytes.clone(), ctx.clone());
        std::thread::spawn(move || {
            let made = image::load_from_memory(&bytes).ok().map(|full| {
                let rgba = full.to_rgba8();
                egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw())
            });
            let _ = tx.send(made);
            ctx.request_repaint();
        });
        self.copying = Some(rx);
    }

    fn take_copy(&mut self, ctx: &egui::Context) {
        let Some(got) = self.copying.as_ref().and_then(|rx| rx.try_recv().ok()) else { return };
        self.copying = None;
        let said = match got {
            Some(image) => {
                ctx.copy_image(image);
                "Copied"
            }
            None => "Could not copy it",
        };
        self.note = Some((said, std::time::Instant::now()));
    }
}

/// Hand a picture to whatever app opens such files.
fn open_outside(img: &Img) -> bool {
    let name = img.uri.trim_start_matches("bytes://").replace(['/', '\\', ':'], "_");
    let path = std::env::temp_dir().join(format!("coterminal-{name}"));
    let written = std::fs::write(&path, &img.bytes[..]).is_ok();
    if written {
        crate::os::reveal(&path, false);
    }
    written
}

const ENTRY_ACTION: &str = "coterminal-entry-action";

/// A button in the conversation that was pressed.
#[derive(Clone, Default)]
pub enum EntryAction {
    #[default]
    SignIn,
    /// Run this Claude Code command in a terminal.
    Terminal(String),
}

pub fn take_entry_action(ctx: &egui::Context) -> Option<EntryAction> {
    ctx.data_mut(|d| d.remove_temp(egui::Id::NULL.with(ENTRY_ACTION)))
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
    let (path, line) = crate::paths::from_url(&target)?;
    let open_outside = |p: &std::path::Path| {
        crate::os::reveal(p, false);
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
                    crate::os::reveal(&v.path, false);
                }
                if ui.small_button("Show in folder").clicked() {
                    crate::os::reveal(&v.path, true);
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

    fn png(w: u32, h: u32) -> Img {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(w, h, image::Rgb([70, 110, 60])).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        Img::from_bytes(bytes.into_inner(), "png")
    }

    /// One frame of the viewer in a 1000x700 window: where the picture is, if it is drawn.
    fn viewer_frame(ctx: &egui::Context, open: &mut Option<ImageRef>, time: f64, events: Vec<egui::Event>) -> Option<egui::Rect> {
        fn pictures(shape: &egui::Shape, out: &mut Vec<egui::Rect>) {
            match shape {
                egui::Shape::Vec(all) => all.iter().for_each(|s| pictures(s, out)),
                egui::Shape::Rect(r) if r.brush.is_some() => out.push(r.rect),
                _ => {}
            }
        }
        let input = egui::RawInput { events, time: Some(time), screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| lightbox_ui(ui.ctx(), open));
        out.textures_delta.clear();
        let mut found = Vec::new();
        out.shapes.iter().for_each(|s| pictures(&s.shape, &mut found));
        found.pop()
    }

    /// Zooming keeps what is under the mouse there, dragging stops at the edges, and keys work.
    #[test]
    fn pictures_zoom_and_pan() {
        let ctx = egui::Context::default();
        egui_extras::install_image_loaders(&ctx);
        let mut open = Some(ImageRef::new(vec![png(800, 400), png(100, 100)], 0));
        let mut time = 0.0;
        let mut run = |open: &mut Option<ImageRef>, events: Vec<egui::Event>| {
            let (mut seen, mut drawn) = (None, 0);
            for k in 0..1000 {
                if drawn >= 40 {
                    break;
                }
                time += 1.0 / 60.0;
                let shown = viewer_frame(&ctx, open, time, if k == 0 { events.clone() } else { Vec::new() });
                drawn += shown.is_some() as i32;
                seen = shown.or(seen);
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
            seen.expect("the picture is drawn")
        };
        let key = |key| vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }];
        let start = run(&mut open, Vec::new());
        assert_eq!(start.size(), egui::vec2(800.0, 400.0));
        let mouse = egui::pos2(300.0, 250.0);
        let wheel = egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, 240.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Default::default() };
        let near = run(&mut open, vec![egui::Event::PointerMoved(mouse), wheel]);
        assert!(near.width() > 1600.0, "zoomed in: {near:?}");
        let at = |r: egui::Rect| (mouse.x - r.left()) / r.width();
        assert!((at(near) - at(start)).abs() < 0.01, "the same spot is under the mouse: {} and {}", at(start), at(near));
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        run(&mut open, vec![button(mouse, true)]);
        let dragged = run(&mut open, vec![egui::Event::PointerMoved(mouse + egui::vec2(3000.0, 0.0))]);
        assert!(dragged.left() > near.left() && dragged.left() <= 65.0, "it stops at the edge: {dragged:?}");
        run(&mut open, vec![button(mouse, false)]);
        assert_eq!(run(&mut open, key(egui::Key::Num0)), start, "0 fits it again");
        assert_eq!(run(&mut open, key(egui::Key::ArrowRight)).size(), egui::vec2(100.0, 100.0));
        let empty = egui::pos2(200.0, 100.0);
        std::thread::sleep(std::time::Duration::from_millis(100));
        for pressed in [true, false] {
            viewer_frame(&ctx, &mut open, 100.0, vec![egui::Event::PointerMoved(empty), button(empty, pressed)]);
        }
        assert!(open.is_none(), "a click beside it closes the viewer");
    }

    /// A picture is in its place from the first frame it is drawn, however it loads.
    #[test]
    fn an_opened_picture_does_not_move() {
        for sizes in [vec![(900, 1400)], vec![(900, 1400), (120, 80)], vec![(300, 200)]] {
            let ctx = egui::Context::default();
            egui_extras::install_image_loaders(&ctx);
            let mut open = Some(ImageRef::new(sizes.iter().map(|(w, h)| png(*w, *h)).collect(), 0));
            let mut seen = Vec::new();
            for k in 0..600 {
                if seen.len() > 8 {
                    break;
                }
                seen.extend(viewer_frame(&ctx, &mut open, k as f64 / 60.0, Vec::new()));
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(!seen.is_empty(), "{sizes:?} never showed");
            assert!(seen.iter().all(|r| *r == seen[0]), "{sizes:?} moved: {seen:?}");
        }
    }

    #[test]
    fn buttons_in_the_conversation_are_pressed() {
        for (entry, want) in [(Entry::SignIn, "sign in"), (Entry::TerminalOnly("hooks".into()), "hooks")] {
            let ctx = egui::Context::default();
            let mut session = Session::blank(std::path::Path::new("."), None, &ctx);
            session.entries.push(entry);
            let (mut md, mut heights) = (CommonMarkCache::default(), HeightCache::default());
            let mut pressed = None;
            // Down the left edge, where the button is, whatever height it ends up at.
            for step in 0..60 {
                let pos = egui::pos2(20.0, step as f32 * 2.0);
                for down in [true, false] {
                    let events = vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: down, modifiers: Default::default() }];
                    let input = egui::RawInput { events, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500.0, 300.0))), ..Default::default() };
                    let mut out = ctx.run_ui(input, |ui| {
                        transcript(ui, &session, &mut md, &mut None, false, &mut None, &mut heights);
                    });
                    out.textures_delta.clear();
                    pressed = pressed.or(take_entry_action(&ctx));
                }
            }
            let got = match pressed {
                Some(EntryAction::SignIn) => "sign in".to_string(),
                Some(EntryAction::Terminal(name)) => name,
                None => "nothing".into(),
            };
            assert_eq!(got, want);
        }
    }

    fn long_answer() -> String {
        let para = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. ".repeat(4);
        let mut text = String::new();
        for k in 0..12 {
            text.push_str(&format!("## Section {k}\n\n{para}\n\n- one `x.rs`\n- two\n  - nested\n\n{para}\n\n```rust\nfn main() {{\n    println!(\"{k}\");\n}}\n```\n\n> quoted {k}\n\n1. first\n2. second\n\n---\n\n{para}\n\n"));
        }
        text
    }

    /// Drag across `text` from `from` to `to` (relative to where it is drawn), press copy, and
    /// return what reached the clipboard.
    fn copy_after_drag(text: &str, width: f32, from: egui::Vec2, to: egui::Vec2) -> String {
        let ctx = egui::Context::default();
        let mut md = CommonMarkCache::default();
        let origin = egui::pos2(10.0, 10.0);
        let (a, b) = (origin + from, origin + to);
        let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let frames = vec![
            vec![],
            vec![egui::Event::PointerMoved(a)],
            vec![button(a, true)],
            vec![egui::Event::PointerMoved(a.lerp(b, 0.5))],
            vec![egui::Event::PointerMoved(b)],
            vec![button(b, false)],
            vec![],
            vec![egui::Event::Copy],
        ];
        let mut copied = String::new();
        for events in frames {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let rect = egui::Rect::from_min_size(origin, egui::vec2(width, 500.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                    CommonMarkViewer::new().show(ui, &mut md, text);
                });
            });
            out.textures_delta.clear();
            for c in out.platform_output.commands {
                if let egui::OutputCommand::CopyText(t) = c {
                    copied = t;
                }
            }
        }
        copied
    }

    /// Selecting inside plain text copies only that, even beside a bold run that wraps onto the
    /// next line (whose box then reaches back over the plain text).
    #[test]
    fn copy_takes_only_the_selection() {
        let text = "alpha beta **gamma delta epsilon zeta eta theta iota kappa lambda mu** nu xi";
        // Left to right, then right to left, within "alpha beta" on the first line.
        for (from, to) in [(egui::vec2(2.0, 6.0), egui::vec2(30.0, 6.0)), (egui::vec2(30.0, 6.0), egui::vec2(2.0, 6.0))] {
            let copied = copy_after_drag(text, 220.0, from, to);
            assert!(!copied.is_empty(), "something was copied");
            assert!("alpha beta".contains(copied.as_str()), "copied {copied:?} from {from:?} to {to:?}");
        }
    }

    /// A drag that starts on the very edge of a span (here the start of `inline code`) leaves
    /// nothing selected in that span, and none of it may be copied.
    #[test]
    fn copy_from_the_edge_of_a_span_leaves_it_out() {
        let text = "Plain words here and `inline code` then more plain words";
        let mut seen = Vec::new();
        // Across where "Plain words here and " ends, at the edge or just past it.
        for x in (100..=112).map(|x| x as f32) {
            let copied = copy_after_drag(text, 600.0, egui::vec2(x, 6.0), egui::vec2(40.0, 6.0));
            assert!(!copied.contains("code"), "from x {x} copied {copied:?}");
            seen.push(copied);
        }
        assert!(seen.iter().any(|c| c.ends_with("and ")), "some drags take the plain text up to the code: {seen:?}");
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
            for _ in 0..500 {
                let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, screen))), ..Default::default() };
                let mut full = ctx.run_ui(input, |ui| {
                    let area = egui::ScrollArea::vertical().vertical_scroll_offset(offset).auto_shrink([false, false]).show(ui, |ui| {
                        transcript(ui, &session, &mut md, &mut None, false, &mut None, &mut heights);
                    });
                    out = area.content_size.y;
                });
                full.textures_delta.clear();
                if heights.waiting == 0 {
                    break;
                }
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

    #[test]
    fn a_long_animation_is_cut_to_size_and_keeps_its_length() {
        let mut bytes = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
            for k in 0..240u32 {
                let picture = image::RgbaImage::from_pixel(500, 400, image::Rgba([k as u8, 0, 0, 255]));
                encoder.encode_frame(image::Frame::from_parts(picture, 0, 0, image::Delay::from_numer_denom_ms(50, 1))).unwrap();
            }
        }
        let img = Img::from_bytes(bytes, "gif");
        let ctx = egui::Context::default();
        THUMBS.lock().unwrap().insert(img.uri.clone(), (Vec2::new(500.0, 400.0), Thumb::Loading));
        let frames = moving_thumb(&img, &ctx).expect("it decodes");
        let bytes: usize = frames.iter().map(|(t, _)| t.resolution()[0] * t.resolution()[1] * 4).sum();
        assert!(frames.len() >= 60 && bytes <= 50 * 1024 * 1024, "{} frames, {bytes} bytes", frames.len());
        assert!((frames.last().unwrap().1 - 12.0).abs() < 0.1, "still twelve seconds: {}", frames.last().unwrap().1);
        // One that has scrolled away is dropped.
        forget_thumb(&img.uri);
        assert!(moving_thumb(&img, &ctx).is_none());
    }

    /// How long frames take while a real conversation changes width:
    /// Scrolling up through a real conversation and back, again and again: no pass should be slower
    /// than the one before. `BENCH_SESSION=<id> cargo test --release scroll_cost -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn scroll_cost() {
        let ctx = egui::Context::default();
        egui_extras::install_image_loaders(&ctx);
        let session = crate::session::load_for_test(&std::env::var("BENCH_SESSION").unwrap(), &ctx);
        let (mut md, mut heights, mut follow) = (CommonMarkCache::default(), HeightCache::default(), Follow::default());
        let (mut time, screen) = (0.0, egui::vec2(900.0, 1000.0));
        println!("{} entries, {} pictures", session.entries.len(), session.entries.iter().map(|e| entry_images(e).len()).sum::<usize>());
        let mut frame = |heights: &mut HeightCache, wheel: f32| {
            time += 1.0 / 60.0;
            let mut events = vec![egui::Event::PointerMoved(egui::pos2(400.0, 500.0))];
            if wheel != 0.0 {
                events.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, wheel), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: Default::default() });
            }
            let input = egui::RawInput { events, time: Some(time), screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)), ..Default::default() };
            let started = std::time::Instant::now();
            let mut out = ctx.run_ui(input, |ui| {
                let area = egui::ScrollArea::vertical().max_height(screen.y).auto_shrink([false, false]);
                follow_scroll(ui, &mut follow, area, |ui| {
                    transcript(ui, &session, &mut md, &mut None, false, &mut None, heights);
                    ((), heights.take_shift())
                });
            });
            let ui_ms = started.elapsed().as_secs_f32() * 1000.0;
            ctx.tessellate(std::mem::take(&mut out.shapes), 1.0);
            out.textures_delta.clear();
            (ui_ms, started.elapsed().as_secs_f32() * 1000.0)
        };
        let begun = std::time::Instant::now();
        let mut n = 0;
        while n < 3 || (heights.waiting > 0 && begun.elapsed().as_secs() < 25) {
            frame(&mut heights, 0.0);
            n += 1;
        }
        println!("measured in {n} frames, {:.1} s, {} left, {} rows", begun.elapsed().as_secs_f32(), heights.waiting, heights.layout.len());
        for pass in 0..5 {
            for (name, wheel) in [("up", 300.0), ("down", -300.0), ("still", 0.0)] {
                let mut took: Vec<(f32, f32)> = (0..300).map(|_| frame(&mut heights, wheel)).collect();
                took.sort_by(|a, b| a.1.total_cmp(&b.1));
                let textures = ctx.tex_manager().read().allocated().map(|(_, t)| t.bytes_used()).sum::<usize>() / 1_000_000;
                println!("{pass} {name:<6} median {:>6.1} ms (ui {:>6.1})  p95 {:>6.1}  worst {:>6.1}   textures {textures} MB, memo {}", took[150].1, took[150].0, took[285].1, took[299].1, MEMO.with(|m| m.borrow().len()));
            }
        }
    }

    /// `BENCH_SESSION=<id> cargo test --release resize_cost -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn resize_cost() {
        let ctx = egui::Context::default();
        let session = crate::session::load_for_test(&std::env::var("BENCH_SESSION").unwrap(), &ctx);
        let (mut md, mut heights, mut follow) = (CommonMarkCache::default(), HeightCache::default(), Follow::default());
        let mut frame = |heights: &mut HeightCache, name: &str, width: f32| {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 1000.0))), ..Default::default() };
            let started = std::time::Instant::now();
            let mut out = ctx.run_ui(input, |ui| {
                let area = egui::ScrollArea::vertical().auto_shrink([false, false]);
                follow_scroll(ui, &mut follow, area, |ui| {
                    transcript(ui, &session, &mut md, &mut None, false, &mut None, heights);
                    ((), heights.take_shift())
                });
            });
            let shapes = std::mem::take(&mut out.shapes);
            ctx.tessellate(shapes, 1.0);
            out.textures_delta.clear();
            let took = started.elapsed().as_secs_f32() * 1000.0;
            if !name.is_empty() || took > 16.0 {
                println!("{name:<22}{took:>8.1} ms");
            }
        };
        println!("{} entries", session.entries.len());
        frame(&mut heights, "first", 900.0);
        for _ in 0..3 {
            frame(&mut heights, "still", 900.0);
        }
        for k in 1..6 {
            frame(&mut heights, "dragging", 900.0 + 10.0 * k as f32);
        }
        for _ in 0..4 {
            frame(&mut heights, "stopped", 950.0);
        }
        for _ in 0..4 {
            frame(&mut heights, "maximised", 1900.0);
        }
        let started = std::time::Instant::now();
        let mut frames = 0;
        while heights.waiting > 0 {
            frame(&mut heights, "", 1900.0);
            frames += 1;
        }
        println!("all measured after {frames} more frames, {:.0} ms", started.elapsed().as_secs_f32() * 1000.0);
    }

    /// Rows out of sight are laid out bit by bit after the width changes. What is in view must not
    /// move while that happens, whether the view is at the end or somewhere in the middle.
    #[test]
    fn the_view_holds_still_while_rows_are_measured() {
        let ctx = egui::Context::default();
        let mut session = Session::blank(Path::new("."), None, &ctx);
        for k in 0..50 {
            session.entries.push(Entry::User { text: format!("question {k}"), images: Vec::new() });
            session.entries.push(Entry::Text { text: format!("{}\n\nNumber {k}.", long_answer()), files: Vec::new() });
        }
        let (mut md, mut heights, mut follow) = (CommonMarkCache::default(), HeightCache::default(), Follow::default());
        let mut frame = |heights: &mut HeightCache, follow: &mut Follow, width: f32, scroll: Option<f32>| {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 600.0))), ..Default::default() };
            let mut below = 0.0;
            let mut out = ctx.run_ui(input, |ui| {
                let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
                if let Some(to) = scroll {
                    area = area.vertical_scroll_offset(to);
                }
                let shown = follow_scroll(ui, follow, area, |ui| {
                    transcript(ui, &session, &mut md, &mut None, false, &mut None, heights);
                    ((), heights.take_shift())
                });
                below = shown.content_size.y - shown.inner_rect.height() - shown.state.unclamped_offset().y;
            });
            out.textures_delta.clear();
            below
        };
        let mut waited = 0;
        for width in [700.0, 500.0, 1100.0] {
            frame(&mut heights, &mut follow, width, None);
            frame(&mut heights, &mut follow, width, None);
            while heights.waiting > 0 {
                let below = frame(&mut heights, &mut follow, width, None);
                assert!(below.abs() < 1.0, "at the end, width {width}: {below}");
                waited += 1;
            }
        }
        assert!(waited > 3, "it took more than one frame: {waited}");
        follow.on = false;
        frame(&mut heights, &mut follow, 1100.0, Some(60_000.0));
        for width in [1100.0, 600.0, 900.0] {
            let was = heights.anchor.unwrap();
            frame(&mut heights, &mut follow, width, None);
            let (entry, at) = heights.anchor.unwrap();
            assert_eq!(entry, was.0, "width {width}");
            frame(&mut heights, &mut follow, width, None);
            while heights.waiting > 0 {
                frame(&mut heights, &mut follow, width, None);
                let now = heights.anchor.unwrap();
                assert!(!follow.on && now.0 == entry && (now.1 - at).abs() < 1.0, "width {width}: {entry} at {at}, then {now:?}");
            }
        }
    }

    #[test]
    fn the_view_follows_new_text_until_scrolled_up() {
        let ctx = egui::Context::default();
        let mut follow = Follow::default();
        let mut time = 0.0;
        // One frame with `lines` of content and the wheel turned by `wheel` (up is positive).
        // `click` presses or lets go of the mouse where the button is.
        let mut frame_with = |follow: &mut Follow, lines: usize, wheel: f32, click: Option<bool>| {
            time += 0.2;
            let mut input = egui::RawInput { time: Some(time), screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 400.0))), ..Default::default() };
            let button = egui::pos2(150.0, 375.0);
            input.events.push(egui::Event::PointerMoved(if click.is_some() { button } else { egui::pos2(100.0, 100.0) }));
            if let Some(pressed) = click {
                input.events.push(egui::Event::PointerButton { pos: button, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() });
            }
            if wheel != 0.0 {
                input.events.push(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, wheel), modifiers: Default::default(), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel });
            }
            let mut below = 0.0;
            let mut out = ctx.run_ui(input, |ui| {
                let area = egui::ScrollArea::vertical().auto_shrink([false, false]);
                let shown = follow_scroll(ui, follow, area, |ui| (ui.allocate_space(egui::vec2(100.0, lines as f32 * 20.0)), Shift::default()));
                below = (shown.content_size.y - shown.inner_rect.height()).max(0.0) - shown.state.unclamped_offset().y;
                jump_to_latest(ui, shown.inner_rect, follow);
            });
            out.textures_delta.clear();
            below
        };
        let mut frame = |follow: &mut Follow, lines: usize, wheel: f32| frame_with(follow, lines, wheel, None);
        for lines in [10, 50, 51, 80] {
            frame(&mut follow, lines, 0.0);
            assert!(frame(&mut follow, lines, 0.0).abs() < 1.0, "at the end with {lines} lines");
        }
        // A small turn upwards lets go, and it stays let go while text arrives.
        for _ in 0..3 {
            frame(&mut follow, 80, 10.0);
        }
        assert!(!follow.on);
        let below = frame(&mut follow, 100, 0.0);
        assert!(!follow.on && below > 400.0, "left alone while text arrives: {below}");
        // Scrolling down to just short of the end picks it up again.
        frame(&mut follow, 100, 15.0 - below);
        for _ in 0..5 {
            frame(&mut follow, 100, 0.0);
        }
        assert!(follow.on, "close enough to the end");
        frame(&mut follow, 130, 0.0);
        assert!(frame(&mut follow, 130, 0.0).abs() < 1.0);
        // The button goes back to the end and follows from there.
        frame(&mut follow, 130, 300.0);
        for _ in 0..5 {
            frame(&mut follow, 130, 0.0);
        }
        assert!(!follow.on);
        for click in [Some(true), Some(false), None, None] {
            frame_with(&mut follow, 130, 0.0, click);
        }
        assert!(follow.on, "the button was clicked");
        frame_with(&mut follow, 140, 0.0, None);
        assert!(frame_with(&mut follow, 140, 0.0, None).abs() < 1.0);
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
