use crate::session::{Img, PastSession, PermissionRequest, Session, Status, list_sessions};
use crate::view::{self, accent, bash, dim, gray, red};
use egui::{Color32, Frame, Key, Margin, Modifiers, RichText, Sense, Ui, vec2};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use serde_json::{Value, json};
use std::path::Path;


pub const MODES: [&str; 5] = ["default", "acceptEdits", "plan", "auto", "bypassPermissions"];
const LOCAL_COMMANDS: [(&str, &str); 26] = [
    ("login", "Sign in to Claude, or change account"),
    ("logout", "Sign out of Claude, in every pane"),
    ("add-dir", "Let Claude work in another folder too"),
    ("copy", "Copy Claude's last reply (/copy 2 for the one before)"),
    ("diff", "Show what has changed since the last commit"),
    ("export", "Copy the conversation, or save it to a file"),
    ("fork", "Carry on a copy of this conversation in a new pane"),
    ("memory", "Open a CLAUDE.md file"),
    ("plan", "Plan mode: work out a plan before changing anything"),
    ("release-notes", "What's new in Claude Code"),
    ("theme", "Coterminal's themes and settings"),
    ("quit", "End this Claude (click the pane to start again)"),
    ("remote-control", "Toggle Remote Control (claude.ai / mobile)"),
    ("status", "Model, mode, folder, session and MCP servers"),
    ("mcp", "MCP servers and their connection state"),
    ("agents", "List the available subagents"),
    ("permissions", "Set or cycle the permission mode, or edit the rules"),
    ("clear", "Start a fresh conversation in this pane"),
    ("model", "Switch model (Alt+P)"),
    ("resume", "Restart this pane on its last session"),
    ("exit", "End this Claude"),
    ("verbose", "Toggle full tool output (Ctrl+O)"),
    ("help", "Show keyboard shortcuts"),
    ("rewind", "Pick a prompt to rewind to; optionally restore the files too"),
    ("btw", "Ask a side question without interrupting Claude"),
    ("tasks", "Background tasks: live output, stop"),
];

const COLOR_NAMES: [&str; 9] = ["red", "blue", "green", "yellow", "purple", "orange", "pink", "cyan", "default"];
const EFFORTS: [&str; 6] = ["low", "medium", "high", "xhigh", "max", "auto"];
const MCP_ACTIONS: [(&str, &str); 4] = [("auth", "Sign in to a server"), ("reconnect", "Reconnect a server"), ("enable", "Turn a server on"), ("disable", "Turn a server off")];

#[derive(Default)]
pub struct InputState {
    pub text: String,
    pub history: Vec<String>,
    pub hist_pos: Option<usize>,
    /// What was being typed before Up went back through history, given back by Down.
    pub draft: String,
    pub popup_sel: usize,
    pub popup_dismissed_for: Option<String>,
    pub verbose: bool,
    pub model_picker: bool,
    pub rewind_picker: bool,
    pub rewind_sel: usize,
    pub tasks_panel: bool,
    pub task_sel: Option<String>,
    pub task_polled: Option<std::time::Instant>,
    pub picker_sel: Option<usize>,
    pub color: Option<Color32>,
    pub pending_send: Option<String>,
    pub resume_list: Option<std::sync::Arc<std::sync::Mutex<Option<Vec<PastSession>>>>>,
    pub resume_filter: String,
    pub resume_sel: usize,
    pub help: bool,
    pub files: Option<Vec<String>>,
    /// The last `@` query and what it matched, so the file list is searched per keystroke, not per frame.
    pub file_hits: Option<(String, Vec<String>)>,
    pub card_sel: usize,
    pub card_text: String,
    pub q_index: usize,
    pub q_answers: Vec<Vec<usize>>,
    pub q_other: Vec<String>,
}

pub enum FooterAction {
    Clear,
    Resume,
    ResumeId(String),
    Stop,
    /// Carry on a copy of the conversation in a new pane.
    Fork,
    AddDir(std::path::PathBuf),
    /// Run a Claude Code command in a terminal.
    Terminal(String),
    Settings,
}

pub fn mode_label(mode: &str) -> Option<(&'static str, Color32)> {
    match mode {
        "acceptEdits" => Some(("⏵⏵ accept edits on", Color32::from_rgb(0xaf, 0x87, 0xff))),
        "plan" => Some(("⏸ plan mode on", Color32::from_rgb(0x48, 0x96, 0x8c))),
        "auto" => Some(("⏵⏵ auto mode on", Color32::from_rgb(0xe5, 0xc0, 0x7b))),
        "bypassPermissions" => Some(("⏵⏵ bypass permissions on", Color32::from_rgb(0xff, 0x6b, 0x80))),
        _ => None,
    }
}

fn parse_color(name: &str) -> Option<Color32> {
    Some(match name.trim() {
        "red" => Color32::from_rgb(0xe0, 0x5a, 0x5a),
        "blue" => Color32::from_rgb(0x3b, 0x78, 0xff),
        "green" => Color32::from_rgb(0x4e, 0xba, 0x65),
        "yellow" => Color32::from_rgb(0xe5, 0xc0, 0x7b),
        "purple" => Color32::from_rgb(0xaf, 0x87, 0xff),
        "orange" => Color32::from_rgb(0xef, 0x8c, 0x2b),
        "pink" => Color32::from_rgb(0xff, 0x6b, 0xb0),
        "cyan" => Color32::from_rgb(0x48, 0xc8, 0xd8),
        _ => return None,
    })
}

pub fn cycle_mode(session: &mut Session) {
    let i = MODES.iter().position(|m| *m == session.permission_mode).unwrap_or(0);
    let next = MODES[(i + 1) % MODES.len()];
    session.set_permission_mode(next);
}

enum Suggestion {
    Command { name: String, hint: String, description: String },
    File(String),
    Arg { value: String, description: String },
}

impl Suggestion {
    fn completion(&self) -> String {
        match self {
            Suggestion::Command { name, .. } => format!("/{name} "),
            Suggestion::File(p) => format!("@{p} "),
            Suggestion::Arg { value, .. } => format!("{value} "),
        }
    }
}

fn suggestions(inp: &mut InputState, session: &Session) -> Vec<Suggestion> {
    let text = inp.text.as_str();
    if let Some(query) = text.strip_prefix('/') {
        if let Some((cmd, rest)) = query.split_once(char::is_whitespace) {
            return arg_suggestions(cmd, rest.trim_start(), session);
        }
        let q = query.to_lowercase();
        let mut out: Vec<Suggestion> = LOCAL_COMMANDS
            .iter()
            .map(|(n, d)| Suggestion::Command { name: n.to_string(), hint: String::new(), description: crate::os::label(d).into_owned() })
            .chain(crate::cli::TERMINAL_COMMANDS.iter().map(|(n, d)| Suggestion::Command { name: n.to_string(), hint: String::new(), description: d.to_string() }))
            .chain(session.commands.iter().filter(|c| !crate::cli::TERMINAL_COMMANDS.iter().any(|(n, _)| *n == c.name)).filter(|c| !LOCAL_COMMANDS.iter().any(|(n, _)| *n == c.name)).map(|c| {
                Suggestion::Command { name: c.name.clone(), hint: c.hint.clone(), description: c.description.clone() }
            }))
            .filter(|s| matches!(s, Suggestion::Command { name, .. } if name.to_lowercase().contains(&q)))
            .collect();
        out.sort_by_key(|s| match s {
            Suggestion::Command { name, .. } => !name.to_lowercase().starts_with(&q),
            _ => true,
        });
        out.truncate(8);
        return out;
    }
    let token = text.rsplit(char::is_whitespace).next().unwrap_or_default();
    let Some(query) = token.strip_prefix('@') else { return Vec::new() };
    let files = inp.files.get_or_insert_with(|| list_files(&session.cwd));
    let q = query.to_lowercase().replace('\\', "/");
    if inp.file_hits.as_ref().is_none_or(|(asked, _)| *asked != q) {
        let mut hits: Vec<(bool, &String)> = files
            .iter()
            .filter(|f| f.to_lowercase().contains(&q))
            .map(|f| (!f.rsplit('/').next().unwrap_or(f).to_lowercase().contains(&q), f))
            .take(400)
            .collect();
        hits.sort_by_key(|(name_miss, f)| (*name_miss, f.len()));
        let found = hits.into_iter().take(8).map(|(_, f)| f.clone()).collect();
        inp.file_hits = Some((q, found));
    }
    inp.file_hits.iter().flat_map(|(_, found)| found).map(|f| Suggestion::File(f.clone())).collect()
}

fn arg_suggestions(cmd: &str, rest: &str, session: &Session) -> Vec<Suggestion> {
    let arg = |value: &str, description: &str| Suggestion::Arg { value: value.to_string(), description: description.to_string() };
    let matches = |value: &str, q: &str| value.to_lowercase().starts_with(&q.to_lowercase());
    let mut out: Vec<Suggestion> = match cmd {
        "model" => session.models.iter().filter(|m| matches(&m.value, rest)).map(|m| arg(&m.value, &m.description)).collect(),
        "color" => COLOR_NAMES.iter().filter(|c| matches(c, rest)).map(|c| arg(c, "")).collect(),
        "effort" => EFFORTS.iter().filter(|e| matches(e, rest)).map(|e| arg(e, "")).collect(),
        "fast" => ["on", "off"].iter().filter(|e| matches(e, rest)).map(|e| arg(e, "")).collect(),
        "output-style" => session.output_styles.iter().filter(|s| matches(s, rest)).map(|s| arg(s, "")).collect(),
        "memory" => crate::cli::MEMORY_FILES.iter().filter(|(f, _)| matches(f, rest)).map(|(f, d)| arg(f, d)).collect(),
        "permissions" => MODES.iter().filter(|m| matches(m, rest)).map(|m| arg(m, "")).chain(matches("rules", rest).then(|| arg("rules", "Allow and deny rules (opens a terminal)"))).collect(),
        "mcp" => match rest.split_once(char::is_whitespace) {
            None => MCP_ACTIONS.iter().filter(|(a, _)| matches(a, rest)).map(|(a, d)| arg(a, d)).collect(),
            Some((_, server)) => session
                .mcp_servers
                .iter()
                .filter(|m| matches(&m.name, server.trim_start()))
                .map(|m| arg(&m.name, &m.status))
                .collect(),
        },
        _ => Vec::new(),
    };
    if out.len() == 1 && matches!(&out[0], Suggestion::Arg { value, .. } if value.eq_ignore_ascii_case(rest.rsplit(char::is_whitespace).next().unwrap_or_default())) {
        out.clear();
    }
    out.truncate(8);
    out
}

fn list_files(cwd: &Path) -> Vec<String> {
    let mut cmd = std::process::Command::new("git");
    cmd.args(["ls-files", "--cached", "--others", "--exclude-standard"]).current_dir(cwd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    if let Ok(out) = cmd.output() {
        if out.status.success() {
            return String::from_utf8_lossy(&out.stdout).lines().take(200_000).map(str::to_string).collect();
        }
    }
    let mut out = Vec::new();
    let mut stack = vec![cwd.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || matches!(name.as_str(), "node_modules" | "target" | "Binaries" | "Intermediate" | "Saved" | "DerivedDataCache") {
                continue;
            }
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(rel) = p.strip_prefix(cwd) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
            if out.len() > 50_000 {
                return out;
            }
        }
    }
    out
}

pub const DENIED: &str = "The user doesn't want to proceed with this tool use. STOP what you are doing and wait for the user to tell you how to proceed.";

pub struct FooterCtx<'a> {
    pub inp: &'a mut InputState,
    pub attachments: &'a mut Vec<(Img, &'static str)>,
    pub session: &'a mut Session,
    pub md: &'a mut CommonMarkCache,
    pub focused: bool,
    pub focus_request: &'a mut bool,
    pub input_id: egui::Id,
}

fn rewind_into_box(ui: &Ui, inp: &mut InputState, session: &mut Session, input_id: egui::Id) {
    let Some(text) = session.rewind_last() else { return };
    inp.text = text;
    inp.hist_pos = None;
    move_cursor_to_end(ui, input_id, &inp.text);
}

fn move_cursor_to_end(ui: &Ui, input_id: egui::Id, text: &str) {
    let mut state = egui::TextEdit::load_state(ui.ctx(), input_id).unwrap_or_default();
    let end = egui::text::CCursor::new(text.chars().count());
    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
    state.store(ui.ctx(), input_id);
}

/// Where the footer goes in a pane, given how tall it last was: the height left for the
/// conversation, and the footer's rect. The rect is as tall as the footer may get, so it can
/// reach below the pane until the new height is known.
pub fn place(inner: egui::Rect, last_h: f32) -> (f32, egui::Rect) {
    let h = inner.height();
    // Keep a little of the conversation in view, unless the pane is too small for that.
    let most = (h - 46.0).max(h.min(120.0));
    let footer_h = last_h.min(most);
    let top = inner.bottom() - footer_h;
    ((h - footer_h - 6.0).max(0.0), egui::Rect::from_min_size(egui::pos2(inner.left(), top), vec2(inner.width(), most)))
}

/// Lay something out in the footer's width. Whatever is too wide is cut off: egui would otherwise
/// widen the whole footer to fit it, and the input would run past the edge of the pane.
fn boxed<R>(ui: &mut Ui, salt: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let room = egui::Rect::from_min_max(ui.cursor().min, ui.max_rect().max.max(ui.cursor().min));
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(salt).max_rect(room).layout(egui::Layout::top_down(egui::Align::Min)));
    let mut clip = ui.clip_rect();
    clip.min.x = clip.min.x.max(room.left() - 3.0);
    clip.max.x = clip.max.x.min(room.right() + 3.0);
    child.set_clip_rect(clip);
    let out = add(&mut child);
    let used = child.min_rect().height();
    ui.allocate_rect(egui::Rect::from_min_size(room.min, vec2(room.width(), used)), Sense::hover());
    out
}

/// `boxed`, scrolling once it is taller than `max_h` so that what is below it stays in the pane.
fn scrolled<R>(ui: &mut Ui, salt: &str, max_h: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    boxed(ui, salt, |ui| {
        let max_h = max_h.max(16.0);
        egui::ScrollArea::vertical().id_salt(salt).max_height(max_h).min_scrolled_height(max_h).auto_shrink([false, true]).show(ui, add).inner
    })
}

/// Scroll to the selected row when the arrow keys move to it.
fn follow_keys(ui: &Ui, rect: egui::Rect) {
    if ui.input(|i| i.key_down(Key::ArrowUp) || i.key_down(Key::ArrowDown)) {
        ui.scroll_to_rect(rect, None);
    }
}

/// A height known only once it has been drawn, remembered for laying out what is above it.
fn remember_height(ui: &Ui, id: egui::Id, h: f32) {
    let was: Option<f32> = ui.data(|d| d.get_temp(id));
    if was.is_none_or(|w| (w - h).abs() > 0.5) {
        ui.data_mut(|d| d.insert_temp(id, h));
        ui.ctx().request_discard("footer part changed height");
        ui.ctx().request_repaint();
    }
}

pub fn footer(ui: &mut Ui, f: FooterCtx) -> Option<FooterAction> {
    let FooterCtx { inp, attachments, session, md, focused, focus_request, input_id } = f;
    let mut status_drawn = false;
    let action = body(ui, inp, attachments, session, md, focused, focus_request, input_id, &mut status_drawn);
    if focused && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        if session.status == Status::Busy {
            session.interrupt();
        } else if inp.help || inp.model_picker || inp.tasks_panel {
            inp.help = false;
            inp.model_picker = false;
            inp.tasks_panel = false;
        } else if !session.side.is_empty() {
            session.side.clear();
        } else if !inp.text.is_empty() {
            inp.text.clear();
        } else {
            rewind_into_box(ui, inp, session, input_id);
        }
    }
    if !status_drawn {
        status_line(ui, session, inp);
    }
    action
}

fn rewind_picker(ui: &mut Ui, inp: &mut InputState, session: &mut Session, input_id: egui::Id) {
    let prompts: Vec<_> = session.prompts().into_iter().rev().collect();
    let n = prompts.len();
    let mut sel = inp.rewind_sel.min(n.saturating_sub(1));
    let mut chosen: Option<(usize, bool)> = None;
    let mut close = false;
    ui.input_mut(|i| {
        if i.consume_key(Modifiers::NONE, Key::ArrowDown) && n > 0 {
            sel = (sel + 1) % n;
        }
        if i.consume_key(Modifiers::NONE, Key::ArrowUp) && n > 0 {
            sel = (sel + n - 1) % n;
        }
        if i.consume_key(Modifiers::COMMAND, Key::Enter) && n > 0 {
            chosen = Some((sel, true));
        }
        if i.consume_key(Modifiers::NONE, Key::Enter) && n > 0 {
            chosen = Some((sel, false));
        }
        if i.consume_key(Modifiers::NONE, Key::Escape) {
            close = true;
        }
    });
    Frame::new()
        .fill(gray(0x18))
        .stroke(egui::Stroke::new(1.0, crate::theme::cur().focus))
        .inner_margin(Margin::same(8))
        .corner_radius(4)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Rewind to before a prompt").strong());
            ui.label(RichText::new(crate::os::label("↑↓ pick · enter rewinds the conversation · ctrl+enter also restores files · esc closes")).small().color(dim()));
            if n == 0 {
                ui.label(RichText::new("No prompts to rewind to").small().color(dim()));
            }
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                for (k, p) in prompts.iter().enumerate() {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
                    let resp = ui.interact(rect, ui.make_persistent_id(("rewind_row", k)), Sense::click());
                    if resp.hovered() && mouse_moved(ui) {
                        sel = k;
                    }
                    if k == sel {
                        follow_keys(ui, rect);
                        ui.painter().rect_filled(rect, 3, crate::theme::cur().selection);
                    }
                    if resp.clicked() {
                        chosen = Some((k, ui.input(|i| i.modifiers.command)));
                    }
                    let color = if k == sel { Color32::WHITE } else { gray(0xc8) };
                    let galley = ui.painter().layout_no_wrap(format!("❯ {}", p.text), egui::FontId::monospace(13.0), color);
                    ui.painter().with_clip_rect(rect).galley(egui::pos2(rect.left() + 6.0, rect.center().y - galley.size().y / 2.0), galley, color);
                }
            });
        });
    inp.rewind_sel = sel;
    if close {
        inp.rewind_picker = false;
    }
    let Some((k, files)) = chosen else { return };
    inp.rewind_picker = false;
    if let Some(text) = session.rewind_to(prompts[k].pos, files) {
        inp.text = text;
        inp.hist_pos = None;
        move_cursor_to_end(ui, input_id, &inp.text);
    }
}

fn tasks_panel(ui: &mut Ui, inp: &mut InputState, session: &mut Session) {
    const POLL: std::time::Duration = std::time::Duration::from_secs(1);
    let mut close = false;
    let mut toggle: Option<String> = None;
    let mut stop: Option<String> = None;
    Frame::new()
        .fill(gray(0x18))
        .stroke(egui::Stroke::new(1.0, crate::theme::cur().info))
        .inner_margin(Margin::same(8))
        .corner_radius(4)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Background tasks").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("✕").clicked() {
                        close = true;
                    }
                });
            });
            if session.background.is_empty() {
                ui.label(RichText::new("Nothing running in the background").small().color(dim()));
            }
            for t in &session.background {
                let secs = t.start.elapsed().map(|d| d.as_secs()).unwrap_or(0);
                let open = inp.task_sel.as_deref() == Some(t.id.as_str());
                ui.horizontal(|ui| {
                    if ui.small_button(if open { "▾ output" } else { "▸ output" }).clicked() {
                        toggle = Some(t.id.clone());
                    }
                    if ui.small_button("stop").clicked() {
                        stop = Some(t.id.clone());
                    }
                    ui.add(egui::Label::new(RichText::new(format!("{} · {}", one_line(&t.desc, 200), crate::view::fmt_secs(secs))).small().color(crate::theme::cur().info)).truncate());
                });
            }
            let Some(id) = inp.task_sel.clone() else { return };
            if inp.task_polled.is_none_or(|t| t.elapsed() >= POLL) {
                session.request_task_output(&id);
                inp.task_polled = Some(std::time::Instant::now());
            }
            ui.ctx().request_repaint_after(POLL);
            let output = session.task_output.get(&id).map(String::as_str).unwrap_or("…");
            let mut start = output.len().saturating_sub(20_000);
            while !output.is_char_boundary(start) {
                start += 1;
            }
            egui::ScrollArea::vertical().id_salt(("task_out", &id)).max_height(220.0).stick_to_bottom(true).show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(&output[start..]).monospace().small().color(gray(0xc8))).wrap());
            });
        });
    if close {
        inp.tasks_panel = false;
    }
    if let Some(id) = toggle {
        inp.task_sel = if inp.task_sel.as_deref() == Some(id.as_str()) { None } else { Some(id) };
        inp.task_polled = None;
    }
    if let Some(id) = stop {
        session.stop_task(&id);
    }
}

fn side_cards(ui: &mut Ui, session: &mut Session, md: &mut CommonMarkCache) {
    let mut remove = None;
    for (k, q) in session.side.iter().enumerate() {
        Frame::new()
            .fill(gray(0x16))
            .stroke(egui::Stroke::new(1.0, Color32::from_rgb(0xaf, 0x87, 0xff)))
            .inner_margin(Margin::same(8))
            .corner_radius(4)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add(egui::Label::new(RichText::new(format!("btw · {}", q.question)).small().color(Color32::from_rgb(0xaf, 0x87, 0xff))).truncate());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("✕").on_hover_text("Dismiss (esc)").clicked() {
                            remove = Some(k);
                        }
                    });
                });
                match &q.answer {
                    None => {
                        ui.label(RichText::new("thinking…").small().color(dim()));
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                    }
                    Some(a) if q.failed => {
                        ui.label(RichText::new(a).small().color(crate::view::red()));
                    }
                    Some(a) => {
                        ui.push_id(("side", k), |ui| {
                            egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                                CommonMarkViewer::new().show(ui, md, a);
                            });
                        });
                    }
                }
            });
    }
    if let Some(k) = remove {
        session.side.remove(k);
    }
}

#[allow(clippy::too_many_arguments)]
fn body(
    ui: &mut Ui,
    inp: &mut InputState,
    attachments: &mut Vec<(Img, &'static str)>,
    session: &mut Session,
    md: &mut CommonMarkCache,
    focused: bool,
    focus_request: &mut bool,
    input_id: egui::Id,
    status_drawn: &mut bool,
) -> Option<FooterAction> {
    let mut action = None;
    let max_h = ui.max_rect().height();
    // These stand in for the input, with only the status line below them.
    let card_h = max_h - 26.0;

    if !session.pending.is_empty() {
        scrolled(ui, "permission", card_h, |ui| permission_card(ui, inp, session, md, focused));
        return None;
    }

    if inp.model_picker {
        scrolled(ui, "models", card_h, |ui| model_picker(ui, inp, session));
        return None;
    }
    if inp.resume_list.is_some() {
        return scrolled(ui, "resume", card_h, |ui| resume_picker(ui, inp, session.session_id.as_deref()));
    }
    if inp.rewind_picker {
        scrolled(ui, "rewind", card_h, |ui| rewind_picker(ui, inp, session, input_id));
        return None;
    }
    // What is below the panels, and below the suggestions: the input comes first, they get the rest.
    let (tail_id, rest_id) = (input_id.with("tail_h"), input_id.with("rest_h"));
    let last = |id: egui::Id| ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(60.0);
    let (tail_h, rest_h) = (last(tail_id), last(rest_id));
    let panels = inp.tasks_panel || inp.help || !session.side.is_empty();
    let panels_h = max_h - tail_h - 4.0;
    if panels && panels_h >= 24.0 {
        scrolled(ui, "panels", panels_h, |ui| {
            if inp.tasks_panel {
                tasks_panel(ui, inp, session);
            }
            if !session.side.is_empty() {
                side_cards(ui, session, md);
            }
            if inp.help {
                help_panel(ui);
            }
        });
    }
    let tail_top = ui.cursor().top();

    let has_focus = ui.memory(|m| m.has_focus(input_id));
    let sugg = if has_focus && inp.popup_dismissed_for.as_deref() != Some(inp.text.as_str()) {
        suggestions(inp, session)
    } else {
        Vec::new()
    };
    if inp.popup_sel >= sugg.len() {
        inp.popup_sel = 0;
    }

    let mut submit = false;
    let mut cursor_to_end = false;
    let offer = session.suggestion.as_deref().filter(|_| inp.text.is_empty() && attachments.is_empty() && session.status == Status::Idle);
    let edge_id = input_id.with("edge");
    let edge: (bool, bool) = ui.data(|d| d.get_temp(edge_id)).unwrap_or((true, true));
    if has_focus {
        ui.input_mut(|i| {
            if !sugg.is_empty() {
                if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    inp.popup_sel = (inp.popup_sel + 1) % sugg.len();
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    inp.popup_sel = (inp.popup_sel + sugg.len() - 1) % sugg.len();
                }
                if i.consume_key(Modifiers::NONE, Key::Escape) {
                    inp.popup_dismissed_for = Some(inp.text.clone());
                }
                let tab = i.consume_key(Modifiers::NONE, Key::Tab);
                let enter = i.key_pressed(Key::Enter) && !i.modifiers.shift;
                if let Some(s) = sugg.get(inp.popup_sel) {
                    let completion = s.completion();
                    let exact = inp.text.trim_end() == completion.trim_end();
                    if tab || (enter && !exact) {
                        i.consume_key(Modifiers::NONE, Key::Enter);
                        replace_last_token(&mut inp.text, &completion);
                    }
                }
            } else if let Some(text) = offer.filter(|_| i.consume_key(Modifiers::NONE, Key::Tab)) {
                inp.text = text.to_string();
                cursor_to_end = true;
            } else {
                // Up and Down move between lines first; only on the top or bottom line do they go
                // through earlier prompts. Where the cursor was is known from the last frame.
                let (top, bottom) = edge;
                let up = top && i.consume_key(Modifiers::NONE, Key::ArrowUp);
                let down = bottom && i.consume_key(Modifiers::NONE, Key::ArrowDown);
                if up && !inp.history.is_empty() {
                    if inp.hist_pos.is_none() {
                        inp.draft = std::mem::take(&mut inp.text);
                    }
                    let pos = inp.hist_pos.map(|p| p.saturating_sub(1)).unwrap_or(inp.history.len() - 1);
                    inp.hist_pos = Some(pos);
                    inp.text = inp.history[pos].clone();
                    cursor_to_end = true;
                }
                if down {
                    if let Some(p) = inp.hist_pos {
                        if p + 1 < inp.history.len() {
                            inp.hist_pos = Some(p + 1);
                            inp.text = inp.history[p + 1].clone();
                            cursor_to_end = true;
                        } else {
                            inp.hist_pos = None;
                            inp.text = std::mem::take(&mut inp.draft);
                            cursor_to_end = true;
                        }
                    }
                }
            }
            if i.consume_key(Modifiers::CTRL, Key::J) {
                inp.text.push('\n');
            }
            submit = i.consume_key(Modifiers::NONE, Key::Enter);
            // With nothing to complete, Tab does nothing rather than type a tab.
            i.consume_key(Modifiers::NONE, Key::Tab);
        });
    }

    if !sugg.is_empty() {
        if let Some((k, clicked)) = scrolled(ui, "suggestions", max_h - rest_h - 4.0, |ui| suggestion_popup(ui, &sugg, inp.popup_sel)) {
            inp.popup_sel = k;
            if clicked {
                replace_last_token(&mut inp.text, &sugg[k].completion());
                *focus_request = true;
            }
        }
    }

    let rest_top = ui.cursor().top();
    if !attachments.is_empty() {
        let mut remove = None;
        scrolled(ui, "attachments", (max_h * 0.35).min(140.0), |ui| ui.horizontal_wrapped(|ui| {
            for (k, (img, _)) in attachments.iter().enumerate() {
                let r = ui.add(
                    egui::Image::from_bytes(img.uri.clone(), img.bytes.clone())
                        .fit_to_original_size(1.0)
                        .max_size(vec2(96.0, 64.0))
                        .corner_radius(3)
                        .sense(Sense::click()),
                );
                if r.on_hover_text("Click to remove").clicked() {
                    remove = Some(k);
                }
            }
        }));
        if let Some(k) = remove {
            attachments.remove(k);
        }
    }

    status_line(ui, session, inp);
    *status_drawn = true;

    let bash_mode = inp.text.starts_with('!');
    let th = crate::theme::cur();
    let border = if bash_mode { bash() } else if focused { if th.glow { crate::theme::mix(th.border, th.focus, 0.8) } else { gray(0x55) } } else if th.glow { th.border } else { gray(0x2a) };
    let hint = match (session.status, offer) {
        (Status::Exited, _) => "❯ Claude stopped: type a message or press Enter to start it again".to_string(),
        (Status::Busy, _) => "❯ queue a message…".to_string(),
        (_, Some(text)) => format!("❯ {text}  (tab to use)"),
        _ if crate::theme::cur().glow => "Message Claude…   ? for shortcuts".to_string(),
        _ => "❯ message Claude…  (/ commands · @ files · ! shell · ? shortcuts)".to_string(),
    };
    if cursor_to_end {
        move_cursor_to_end(ui, input_id, &inp.text);
    }
    // The model, at the right of the input, opens the model list.
    let margin = if th.glow { 11 } else { 7 };
    let model = (!session.models.is_empty() && ui.available_width() > 260.0).then(|| {
        let name = session.current_model_display();
        let name = name.split(" (").next().unwrap_or(&name).trim().to_string();
        let galley = ui.painter().layout_no_wrap(format!("{name}  ▾"), crate::theme::ui_font(11.5), Color32::PLACEHOLDER);
        let size = galley.size() + vec2(14.0, 6.0);
        (galley, size)
    });
    let room = model.as_ref().map_or(0.0, |(_, size)| size.x + 6.0);
    let edit = egui::TextEdit::multiline(&mut inp.text)
        .id(input_id)
        .hint_text(hint)
        .desired_rows(1)
        .desired_width(f32::INFINITY)
        // Otherwise Tab also moves on to the next button, and Enter then presses that.
        .lock_focus(true)
        .text_color(if bash_mode { bash() } else { gray(0xe8) })
        .frame(
            Frame::new()
                .fill(if th.glow { crate::theme::alpha(Color32::WHITE, 0.035) } else { gray(0x14) })
                .stroke(egui::Stroke::new(1.0, border))
                .inner_margin(Margin { right: margin + room.min(110.0) as i8, ..Margin::same(margin) })
                .corner_radius(th.input_radius),
        )
        .font(egui::TextStyle::Monospace);
    let left = max_h - (ui.cursor().top() - rest_top);
    let input_h = if panels { left.min(max_h * 0.5) } else { left }.clamp(36.0, 180.0);
    let shown = boxed(ui, "input", |ui| {
        let scroll = egui::ScrollArea::vertical().id_salt(("inputscroll", input_id)).max_height(input_h).min_scrolled_height(input_h).show(ui, |ui| {
            let out = edit.show(ui);
            let rows = out.galley.rows.len();
            let edge = out.cursor_range.map_or((true, true), |r| {
                let row = out.galley.layout_from_cursor(r.primary).row;
                (row == 0, row + 1 >= rows)
            });
            ui.data_mut(|d| d.insert_temp(edge_id, edge));
            out.response.rect
        });
        // The box itself, as far as it is in view.
        scroll.inner.intersect(scroll.inner_rect)
    });
    if let Some((galley, size)) = model {
        let chip = egui::Rect::from_min_size(egui::pos2(shown.right() - size.x - margin as f32 / 2.0 - 2.0, shown.bottom() - size.y - (shown.height().min(36.0) - size.y) / 2.0), size);
        let resp = ui.interact(chip, input_id.with("model_chip"), Sense::click());
        let open = inp.model_picker;
        let fill = if resp.hovered() || open { crate::theme::alpha(Color32::WHITE, 0.10) } else { crate::theme::alpha(Color32::WHITE, 0.04) };
        ui.painter().rect_filled(chip, crate::theme::round(5), fill);
        let color = if resp.hovered() || open { Color32::WHITE } else { dim() };
        ui.painter().galley(chip.min + vec2(7.0, 3.0), galley, color);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Model for this pane").clicked() {
            inp.model_picker = !open;
            inp.help = false;
            inp.tasks_panel = false;
            *focus_request = true;
        }
    }
    let bottom = ui.min_rect().bottom();
    remember_height(ui, rest_id, bottom - rest_top);
    remember_height(ui, tail_id, bottom - tail_top);
    if focused && *focus_request {
        ui.memory_mut(|m| m.request_focus(input_id));
        *focus_request = false;
    }

    if inp.text == "?" && has_focus {
        inp.help = true;
        inp.text.clear();
    }

    if !submit || session.rewinding() {
        return action;
    }
    if session.status == Status::Exited && !inp.text.trim_start().starts_with('/') {
        let text = inp.text.trim().to_string();
        inp.text.clear();
        if !text.is_empty() {
            inp.history.push(text.clone());
            inp.pending_send = Some(text);
        }
        return Some(FooterAction::Resume);
    }
    let text = inp.text.trim().to_string();
    if text.is_empty() && attachments.is_empty() {
        return action;
    }
    if !text.is_empty() {
        inp.history.retain(|h| h != &text);
        inp.history.push(text.clone());
    }
    inp.hist_pos = None;
    inp.text.clear();
    inp.help = false;

    if let Some(cmd) = text.strip_prefix('!') {
        session.run_bash(cmd.trim().to_string());
        return action;
    }
    if let Some(rest) = text.strip_prefix('/') {
        let (name, arg) = rest.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((rest, ""));
        match name {
            "clear" | "new" => action = Some(FooterAction::Clear),
            "resume" | "continue" if !arg.is_empty() => action = Some(FooterAction::ResumeId(arg.to_string())),
            "resume" | "continue" => open_resume_picker(inp, &session.cwd, ui.ctx()),
            "login" if !arg.is_empty() => {
                if !session.sign_in_code(arg) {
                    session.info("No sign-in is waiting for a code. /login starts one.".into());
                }
            }
            "login" => session.sign_in(),
            "logout" => session.show_later(crate::cli::logout),
            "copy" => session.copy_reply(arg.parse().unwrap_or(1)),
            "diff" => {
                let cwd = session.cwd.clone();
                session.show_later(move || crate::cli::diff(&cwd));
            }
            "export" => session.export(arg),
            "fork" | "branch" if session.has_prompts() => action = Some(FooterAction::Fork),
            "fork" | "branch" => session.info("There is no conversation to copy yet.".into()),
            "add-dir" => {
                let dir = session.cwd.join(crate::paths::expand_home(arg.trim_matches('"')));
                if arg.is_empty() {
                    session.info("Usage: /add-dir <folder>".into());
                } else if !dir.is_dir() {
                    session.info(format!("{} is not a folder", dir.display()));
                } else if session.status == Status::Busy {
                    session.info("Wait for Claude to finish before adding a folder.".into());
                } else {
                    action = Some(FooterAction::AddDir(dir));
                }
            }
            // Asks which by listing them.
            "memory" | "effort" if arg.is_empty() => {
                inp.text = format!("/{name} ");
                move_cursor_to_end(ui, input_id, &inp.text);
            }
            "memory" => match crate::cli::memory_file(arg, &session.cwd) {
                Some(path) => {
                    let made = if path.exists() { Ok(()) } else { std::fs::File::create_new(&path).map(drop) };
                    match made {
                        Ok(()) => crate::os::reveal(&path, false),
                        Err(e) => session.info(format!("Could not make {}: {e}", path.display())),
                    }
                }
                None => session.info("Usage: /memory project|local|user".into()),
            },
            "plan" => {
                session.set_permission_mode("plan");
                if arg.is_empty() {
                    session.info("Plan mode on. Shift+Tab changes it.".into());
                } else {
                    session.send(arg.to_string(), std::mem::take(attachments));
                }
            }
            "fast" => {
                let on = match arg {
                    "on" => true,
                    "off" => false,
                    _ => !session.fast,
                };
                session.set_fast(on);
            }
            "release-notes" => ui.ctx().open_url(egui::OpenUrl::new_tab("https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md")),
            "theme" => action = Some(FooterAction::Settings),
            "permissions" if arg == "rules" => action = Some(FooterAction::Terminal("permissions".into())),
            "permissions" if MODES.contains(&arg) => {
                session.set_permission_mode(arg);
                session.info(format!("Permission mode: {arg}"));
            }
            _ if crate::cli::TERMINAL_COMMANDS.iter().any(|(n, _)| *n == name) => action = Some(FooterAction::Terminal(rest.to_string())),
            "exit" | "quit" => action = Some(FooterAction::Stop),
            "rewind" => {
                inp.rewind_picker = true;
                inp.rewind_sel = 0;
            }
            "btw" if !arg.is_empty() => session.ask_side(arg.to_string()),
            "btw" => {}
            "tasks" | "bashes" => inp.tasks_panel = true,
            "mcp" if !arg.is_empty() => {
                let (op, server) = arg.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((arg, ""));
                match (op, server.is_empty()) {
                    ("auth" | "login", false) => session.mcp_auth(server),
                    ("reconnect", false) => session.mcp_reconnect(server),
                    ("enable", false) => session.mcp_toggle(server, true),
                    ("disable", false) => session.mcp_toggle(server, false),
                    _ => session.info("Usage: /mcp auth|reconnect|enable|disable <server>".into()),
                }
            }
            "verbose" => inp.verbose = !inp.verbose,
            "help" => inp.help = !inp.help,
            "model" if arg.is_empty() => {
                inp.model_picker = true;
                inp.picker_sel = None;
            }
            "model" => session.set_model(arg),
            "status" => {
                let text = format!(
                    "Status\n  model: {}\n  mode: {}\n  folder: {}\n  session: {}\n  MCP: {}",
                    session.current_model_display(),
                    session.permission_mode,
                    session.cwd.display(),
                    session.session_id.clone().unwrap_or_default(),
                    session.mcp_servers.iter().map(|m| format!("{} ({})", m.name, m.status)).collect::<Vec<_>>().join(", ")
                );
                session.info(text);
            }
            "mcp" => session.show_mcp(),
            "agents" => {
                let text = format!("Available agents\n  {}", session.agents.join("\n  "));
                session.info(text);
            }
            "permissions" | "mode" => {
                cycle_mode(session);
                let m = session.permission_mode.clone();
                session.info(format!("Permission mode: {m}"));
            }
            "remote-control" | "rc" => {
                let on = session.remote_url.is_none();
                session.set_remote(on);
                session.info(if on { "Remote Control on".into() } else { "Remote Control off".into() });
            }
            "color" => {
                inp.color = parse_color(arg);
                session.send(text, std::mem::take(attachments));
            }
            _ => session.send(text, std::mem::take(attachments)),
        }
        return action;
    }
    session.send(text, std::mem::take(attachments));
    action
}

fn replace_last_token(text: &mut String, completion: &str) {
    if text.starts_with('/') && !text.contains(char::is_whitespace) {
        *text = completion.to_string();
        return;
    }
    let cut = text.rfind(char::is_whitespace).map(|i| i + 1).unwrap_or(0);
    text.truncate(cut);
    text.push_str(completion);
}

fn suggestion_popup(ui: &mut Ui, sugg: &[Suggestion], sel: usize) -> Option<(usize, bool)> {
    let mut out = None;
    Frame::new().fill(gray(0x18)).inner_margin(Margin::same(4)).corner_radius(4).show(ui, |ui| {
        ui.set_width(ui.available_width());
        for (k, s) in sugg.iter().enumerate() {
            let active = k == sel;
            let color = if active { crate::theme::cur().key } else { gray(0xb0) };
            let line = match s {
                Suggestion::Command { name, hint, description } => {
                    let hint = if hint.is_empty() { String::new() } else { format!(" {hint}") };
                    let desc: String = description.chars().take(110).collect();
                    format!("/{name}{hint}   {desc}")
                }
                Suggestion::File(p) => format!("+ {p}"),
                Suggestion::Arg { value, description } => format!("{value}   {description}"),
            };
            let r = ui.add(egui::Label::new(RichText::new(line).monospace().small().color(color)).truncate().sense(Sense::click()));
            if active {
                follow_keys(ui, r.rect);
            }
            if r.clicked() {
                out = Some((k, true));
            } else if r.hovered() && mouse_moved(ui) && !active {
                out = Some((k, false));
            }
        }
    });
    out
}

pub fn mouse_moved(ui: &Ui) -> bool {
    ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO)
}

fn one_line(text: &str, max: usize) -> String {
    let first = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    let mut out: String = first.chars().take(max).collect();
    if out.len() < text.trim().len() {
        out.push('…');
    }
    out
}

fn status_line(ui: &mut Ui, session: &Session, inp: &mut InputState) {
    let mode = mode_label(&session.permission_mode).filter(|_| session.permission_mode != "bypassPermissions");
    // Each part is cut short with "…" when the pane is too narrow for it, or left out.
    let note = |ui: &mut Ui, text: RichText| {
        if ui.available_width() > 24.0 {
            ui.add(egui::Label::new(text).truncate());
        }
    };
    boxed(ui, "status", |ui| ui.horizontal(|ui| {
        let right = ui.max_rect().right();
        let top = ui.cursor().top();
        let left = ui.cursor().left();
        if session.loading_history {
            note(ui, RichText::new("loading conversation…").small().color(dim()));
        }
        match session.status {
            Status::Busy => {
                let t = ui.input(|i| i.time);
                let glyphs = ["·", "✢", "✳", "✶", "✻", "✽", "✻", "✶", "✳", "✢"];
                let window_focused = ui.input(|i| i.viewport().focused != Some(false));
                let fps = if window_focused { 4.0 } else { 1.0 };
                let glyph = glyphs[((t * fps) as usize) % glyphs.len()];
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(1.0 / fps));
                let secs = session.busy_since.map(|t| t.elapsed().as_secs()).unwrap_or(0);
                let tokens = if session.out_tokens >= 1000 {
                    format!("{:.1}k", session.out_tokens as f64 / 1000.0)
                } else {
                    session.out_tokens.to_string()
                };
                let running: Vec<(&str, u64)> = session
                    .entries
                    .iter()
                    .filter_map(|e| match e {
                        crate::session::Entry::Tool { id, name, result: None, .. } => {
                            session.tool_started.get(id).map(|t| (name.as_str(), t.elapsed().as_secs()))
                        }
                        _ => None,
                    })
                    .collect();
                let verb = if session.activity.as_deref() == Some("compacting") {
                    "Compacting conversation…".to_string()
                } else if let Some((_, hook)) = session.hooks.last() {
                    format!("Running {hook} hook…")
                } else if !session.pending.is_empty() {
                    "Waiting for your answer…".to_string()
                } else if running.len() == 1 {
                    format!("Running {}… {}", running[0].0, crate::view::fmt_secs(running[0].1))
                } else if running.len() > 1 {
                    format!("Running {} tools…", running.len())
                } else {
                    const VERBS: [&str; 12] = [
                        "Thinking", "Pondering", "Cerebrating", "Germinating", "Crunching", "Brewing", "Mulling", "Noodling", "Percolating",
                        "Ruminating", "Tinkering", "Synthesizing",
                    ];
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    session.busy_since.hash(&mut h);
                    let k = h.finish() as usize % VERBS.len();
                    format!("{}…", VERBS[k])
                };
                note(ui, RichText::new(format!("{glyph} {verb}")).color(accent()));
                let queued = session.queued_count();
                if queued > 0 {
                    note(ui, RichText::new(format!("({} · ↓ {tokens} tokens)", crate::view::fmt_secs(secs))).small().color(dim()));
                    let s = if queued == 1 { "" } else { "s" };
                    note(ui, RichText::new(format!("{queued} message{s} queued · esc sends now")).small().color(accent()));
                } else {
                    note(ui, RichText::new(format!("({} · ↓ {tokens} tokens · esc to interrupt)", crate::view::fmt_secs(secs))).small().color(dim()));
                }
            }
            Status::Starting => {
                note(ui, RichText::new("starting…").small().color(dim()));
            }
            Status::Exited => {
                note(ui, RichText::new("Claude stopped · Enter restarts it (resumes if it can) · /clear for a fresh one").small().color(red()));
            }
            Status::Idle => {}
        }
        if session.status != Status::Busy {
            if let Some((_, hook)) = session.hooks.last() {
                note(ui, RichText::new(format!("running {hook} hook…")).small().color(dim()));
            }
        }
        // Leave room after it for the mode, which matters more.
        let mode_w = mode.map_or(0.0, |(label, _)| ui.painter().layout_no_wrap(label.to_string(), egui::TextStyle::Small.resolve(ui.style()), dim()).size().x + 12.0);
        let task_w = ui.available_width() - mode_w;
        if !session.background.is_empty() && task_w > 24.0 {
            let first = &session.background[0];
            let secs = first.start.elapsed().map(|d| d.as_secs()).unwrap_or(0);
            let more = if session.background.len() > 1 { format!(" +{} more", session.background.len() - 1) } else { String::new() };
            let label = egui::Label::new(RichText::new(format!("⧉ {} · {}{more}", one_line(&first.desc, 60), crate::view::fmt_secs(secs))).small().color(crate::theme::cur().info));
            let r = ui
                .scope(|ui| {
                    ui.set_max_width(task_w);
                    ui.add(label.truncate().sense(Sense::click()))
                })
                .inner
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!("{}\n\nClick for live output (/tasks)", session.background.iter().map(|t| one_line(&t.desc, 200)).collect::<Vec<_>>().join("\n")));
            if r.clicked() {
                inp.tasks_panel = !inp.tasks_panel;
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
        if let Some((label, color)) = mode {
            note(ui, RichText::new(label).small().color(color));
            note(ui, RichText::new("(shift+tab to cycle)").small().color(dim()));
        }
        if inp.verbose {
            note(ui, RichText::new(crate::os::label("verbose (ctrl+o)")).small().color(dim()));
        }
        let used = ui.min_rect().right().max(left);
        let path = session.cwd.display().to_string();
        let galley = ui.painter().layout_no_wrap(path.clone(), egui::FontId::monospace(11.0), dim());
        let w = galley.size().x;
        if right - w < used + 12.0 {
            return;
        }
        let path_rect = egui::Rect::from_min_size(egui::pos2(right - w, top + 2.0), vec2(w, 14.0));
        ui.painter().galley(path_rect.min, galley, dim());
        ui.interact(path_rect, ui.scope_id().with("cwd"), Sense::hover()).on_hover_text(&path);
    }));
}

fn help_panel(ui: &mut Ui) {
    let rows = [
        ("Enter / Shift+Enter, Ctrl+J", "send / newline"),
        ("Esc", "stop Claude; close panels and side answers; clear the box; rewind the last prompt into it"),
        ("/rewind", "pick any earlier prompt; ctrl+enter also restores files"),
        ("/btw <question>", "side question that doesn't interrupt Claude"),
        ("/tasks", "background tasks with live output"),
        ("/login", "sign in to Claude, or change account"),
        ("/fork", "carry on a copy of the conversation in a new pane"),
        ("Shift+Tab", "cycle permission mode"),
        ("Alt+P", "switch model"),
        ("Ctrl+O", "verbose tool output"),
        ("Shift+Alt+Z", "maximise / restore pane"),
        ("Ctrl+Tab / Ctrl+Shift+Tab", "next / previous tab"),
        ("Ctrl+PgDn / Ctrl+PgUp", "next / previous tab"),
        ("Ctrl+1…8, Ctrl+9", "go to tab, last tab"),
        ("Alt+H", "home: every session at a glance"),
        ("Ctrl+T", "new tab"),
        ("Alt+→ / Alt+←", "next / previous pane"),
        ("Alt+↑ / Alt+↓", "pane above / below"),
        ("Up / Down", "message history"),
        ("/  @  !", "commands, file mention, shell command"),
        ("/resume", "pick a past conversation"),
        ("Ctrl+V / drop", "attach image"),
    ];
    Frame::new().fill(gray(0x18)).inner_margin(Margin::same(6)).corner_radius(4).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::Grid::new("help").num_columns(2).spacing([16.0, 2.0]).show(ui, |ui| {
            for (k, v) in rows {
                ui.label(RichText::new(crate::os::label(k)).monospace().small().color(crate::theme::cur().key));
                ui.label(RichText::new(crate::os::label(v)).small().color(dim()));
                ui.end_row();
            }
        });
    });
}

fn model_picker(ui: &mut Ui, inp: &mut InputState, session: &mut Session) {
    let current = session.current_model_value();
    if inp.picker_sel.is_none() {
        inp.picker_sel = Some(session.models.iter().position(|m| Some(&m.value) == current.as_ref()).unwrap_or(0));
    }
    let n = session.models.len();
    let mut sel = inp.picker_sel.unwrap_or(0).min(n.saturating_sub(1));
    let mut chosen = None;
    let mut close = false;
    ui.input_mut(|i| {
        if i.consume_key(Modifiers::NONE, Key::ArrowDown) && n > 0 {
            sel = (sel + 1) % n;
        }
        if i.consume_key(Modifiers::NONE, Key::ArrowUp) && n > 0 {
            sel = (sel + n - 1) % n;
        }
        if i.consume_key(Modifiers::NONE, Key::Enter) && n > 0 {
            chosen = Some(sel);
        }
        if i.consume_key(Modifiers::NONE, Key::Escape) {
            close = true;
        }
        let nums = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        for (k, key) in nums.iter().enumerate() {
            if k < n && i.consume_key(Modifiers::NONE, *key) {
                chosen = Some(k);
            }
        }
    });
    Frame::new()
        .fill(gray(0x18))
        .stroke(egui::Stroke::new(1.0, crate::theme::cur().focus))
        .inner_margin(Margin::same(8))
        .corner_radius(4)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(format!("Select model · current: {}", session.current_model_display())).strong());
            ui.label(RichText::new("↑↓ or number to pick · enter to confirm · esc to close").small().color(dim()));
            if session.models.is_empty() {
                ui.label(RichText::new("Model list not loaded yet").small().color(dim()));
            }
            for (k, m) in session.models.iter().enumerate() {
                let is_current = Some(&m.value) == current.as_ref();
                let row_h = 20.0;
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
                let resp = ui.interact(rect, ui.make_persistent_id(("model_row", k)), Sense::click());
                if resp.hovered() && mouse_moved(ui) {
                    sel = k;
                }
                if k == sel {
                    follow_keys(ui, rect);
                    ui.painter().rect_filled(rect, 3, crate::theme::cur().selection);
                }
                let check = if is_current { "✔" } else { " " };
                let color = if k == sel { Color32::WHITE } else { gray(0xc8) };
                let text = format!("{} {}. {}", check, k + 1, m.display);
                let galley = ui.painter().layout_no_wrap(text, egui::FontId::monospace(13.5), color);
                let desc_x = rect.left() + 6.0 + galley.size().x + 14.0;
                ui.painter().galley(egui::pos2(rect.left() + 6.0, rect.center().y - galley.size().y / 2.0), galley, color);
                let desc = ui.painter().layout_no_wrap(m.description.clone(), egui::FontId::proportional(12.0), dim());
                let clip = egui::Rect::from_min_max(egui::pos2(desc_x, rect.top()), rect.max);
                ui.painter().with_clip_rect(clip).galley(egui::pos2(desc_x, rect.center().y - desc.size().y / 2.0), desc, dim());
                if resp.clicked_by(egui::PointerButton::Primary) {
                    chosen = Some(k);
                }
            }
        });
    inp.picker_sel = Some(sel);
    if let Some(k) = chosen {
        if let Some(m) = session.models.get(k).cloned() {
            session.set_model(&m.value);
        }
        close = true;
    }
    if close {
        inp.model_picker = false;
        inp.picker_sel = None;
    }
}

pub fn open_resume_picker(inp: &mut InputState, cwd: &Path, ctx: &egui::Context) {
    let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
    inp.resume_list = Some(slot.clone());
    inp.resume_filter.clear();
    inp.resume_sel = 0;
    let cwd = cwd.to_path_buf();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let list = list_sessions(&cwd, 80);
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(list);
        ctx.request_repaint();
    });
}

pub fn ago(t: std::time::SystemTime) -> String {
    let secs = t.elapsed().map(|d| d.as_secs()).unwrap_or(0);
    match secs {
        0..=59 => "just now".into(),
        60..=3599 => format!("{}m ago", secs / 60),
        3600..=86_399 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86_400),
    }
}

pub fn resume_picker(ui: &mut Ui, inp: &mut InputState, current: Option<&str>) -> Option<FooterAction> {
    let slot = inp.resume_list.clone()?;
    let guard = slot.lock().unwrap_or_else(|e| e.into_inner());
    let Some(all) = guard.as_ref() else {
        drop(guard);
        Frame::new().fill(gray(0x18)).inner_margin(Margin::same(8)).corner_radius(4).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Loading past conversations…").small().color(dim()));
        });
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            inp.resume_list = None;
        }
        return None;
    };
    let q = inp.resume_filter.to_lowercase();
    let shown: Vec<&PastSession> = all
        .iter()
        .filter(|s| q.is_empty() || s.title.to_lowercase().contains(&q) || s.prompt.to_lowercase().contains(&q) || s.id.starts_with(&q))
        .take(12)
        .collect();
    let n = shown.len();
    let mut sel = inp.resume_sel.min(n.saturating_sub(1));
    let mut chosen: Option<String> = None;
    let mut close = false;
    ui.input_mut(|i| {
        for e in &i.events {
            match e {
                egui::Event::Text(t) => inp.resume_filter.push_str(t),
                egui::Event::Key { key: Key::Backspace, pressed: true, .. } => {
                    inp.resume_filter.pop();
                }
                _ => {}
            }
        }
        i.events.retain(|e| !matches!(e, egui::Event::Text(_)));
        if i.consume_key(Modifiers::NONE, Key::ArrowDown) && n > 0 {
            sel = (sel + 1) % n;
        }
        if i.consume_key(Modifiers::NONE, Key::ArrowUp) && n > 0 {
            sel = (sel + n - 1) % n;
        }
        if i.consume_key(Modifiers::NONE, Key::Enter) && n > 0 {
            chosen = Some(shown[sel].id.clone());
        }
        if i.consume_key(Modifiers::NONE, Key::Escape) {
            close = true;
        }
    });
    Frame::new()
        .fill(gray(0x18))
        .stroke(egui::Stroke::new(1.0, crate::theme::cur().focus))
        .inner_margin(Margin::same(8))
        .corner_radius(4)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Resume a conversation").strong());
            let filter = if inp.resume_filter.is_empty() { "type to search".to_string() } else { format!("search: {}", inp.resume_filter) };
            ui.label(RichText::new(format!("{filter} · ↑↓ · enter to resume · esc to close")).small().color(dim()));
            if n == 0 {
                ui.label(RichText::new("No matching conversations in this folder").small().color(dim()));
            }
            for (k, s) in shown.iter().enumerate() {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
                let resp = ui.interact(rect, ui.make_persistent_id(("resume_row", &s.id)), Sense::click());
                if resp.hovered() && mouse_moved(ui) {
                    sel = k;
                }
                if k == sel {
                    follow_keys(ui, rect);
                    ui.painter().rect_filled(rect, 3, crate::theme::cur().selection);
                }
                let is_current = Some(s.id.as_str()) == current;
                let head = if s.title.is_empty() { s.prompt.clone() } else { s.title.clone() };
                let head = format!("{}{}", if is_current { "● " } else { "" }, head);
                let color = if k == sel { Color32::WHITE } else { gray(0xd0) };
                let p = ui.painter().with_clip_rect(rect);
                p.text(rect.left_top() + vec2(6.0, 2.0), egui::Align2::LEFT_TOP, head, egui::FontId::proportional(13.5), color);
                let sub = format!("{} · {} KB · {}", ago(s.modified), s.size / 1024, s.prompt.chars().take(140).collect::<String>());
                p.text(rect.left_top() + vec2(6.0, 18.0), egui::Align2::LEFT_TOP, sub, egui::FontId::proportional(11.5), dim());
                if resp.clicked_by(egui::PointerButton::Primary) {
                    chosen = Some(s.id.clone());
                }
            }
        });
    drop(guard);
    inp.resume_sel = sel;
    if close {
        inp.resume_list = None;
        return None;
    }
    let id = chosen?;
    inp.resume_list = None;
    Some(FooterAction::ResumeId(id))
}

fn card_frame(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .stroke(egui::Stroke::new(1.0, crate::theme::cur().focus))
        .inner_margin(Margin::same(8))
        .corner_radius(4)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).strong().color(crate::theme::cur().key));
            add(ui);
        });
}

fn option_row(ui: &mut Ui, n: usize, selected: bool, label: &str, desc: &str) -> bool {
    let arrow = if selected { "❯" } else { " " };
    let color = if selected { crate::theme::cur().key } else { gray(0xcc) };
    let r = ui.add(egui::Label::new(RichText::new(format!("{arrow} {n}. {label}")).monospace().color(color)).sense(Sense::click()));
    if selected {
        follow_keys(ui, r.rect);
    }
    if r.hovered() && mouse_moved(ui) && !selected {
        ui.data_mut(|d| d.insert_temp(egui::Id::NULL.with("card_hover"), n - 1));
    }
    if !desc.is_empty() {
        ui.label(RichText::new(format!("     {desc}")).small().color(dim()));
    }
    r.clicked()
}

struct Keys {
    num: Option<usize>,
    up: bool,
    down: bool,
    enter: bool,
    space: bool,
    esc: bool,
    left: bool,
    right: bool,
}

fn card_keys(ui: &mut Ui, enabled: bool, text_focused: bool) -> Keys {
    let mut k = Keys { num: None, up: false, down: false, enter: false, space: false, esc: false, left: false, right: false };
    if !enabled {
        return k;
    }
    ui.input_mut(|i| {
        k.esc = i.consume_key(Modifiers::NONE, Key::Escape);
        k.enter = i.consume_key(Modifiers::NONE, Key::Enter);
        if text_focused {
            return;
        }
        k.up = i.consume_key(Modifiers::NONE, Key::ArrowUp);
        k.down = i.consume_key(Modifiers::NONE, Key::ArrowDown);
        k.space = i.consume_key(Modifiers::NONE, Key::Space);
        k.left = i.consume_key(Modifiers::NONE, Key::ArrowLeft);
        k.right = i.consume_key(Modifiers::NONE, Key::ArrowRight);
        let nums = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        for (n, key) in nums.iter().enumerate() {
            if i.consume_key(Modifiers::NONE, *key) {
                k.num = Some(n);
            }
        }
    });
    k
}

fn permission_card(ui: &mut Ui, inp: &mut InputState, session: &mut Session, md: &mut CommonMarkCache, focused: bool) {
    let req = session.pending.front().expect("pending checked");
    match req.tool_name.as_str() {
        "AskUserQuestion" => question_card(ui, inp, session, focused),
        "ExitPlanMode" => plan_card(ui, inp, session, md, focused),
        _ => tool_card(ui, inp, session, md, focused),
    }
}

fn text_box(ui: &mut Ui, text: &mut String, hint: &str, id: egui::Id) -> bool {
    let r = ui.add(
        egui::TextEdit::singleline(text)
            .id(id)
            .hint_text(hint)
            .desired_width(f32::INFINITY)
            .font(egui::TextStyle::Monospace),
    );
    r.has_focus()
}

fn tool_card(ui: &mut Ui, inp: &mut InputState, session: &mut Session, md: &mut CommonMarkCache, focused: bool) {
    let req: &PermissionRequest = session.pending.front().unwrap();
    let can_always = req.suggestions.as_array().is_some_and(|a| !a.is_empty());
    let options: Vec<&str> = if can_always {
        vec!["Yes", "Yes, and don't ask again for this", "No, and tell Claude what to do differently"]
    } else {
        vec!["Yes", "No, and tell Claude what to do differently"]
    };
    let deny_idx = options.len() - 1;
    let text_id = ui.make_persistent_id(("deny", &req.request_id));
    let text_focused = ui.memory(|m| m.has_focus(text_id));
    let keys = card_keys(ui, focused, text_focused);
    let title = format!("{}({})", req.tool_name, view::tool_summary(&req.tool_name, &req.input));
    let input = req.input.clone();
    let tool = req.tool_name.clone();
    let mut pick = keys.num.filter(|n| *n < options.len());
    card_frame(ui, &title, |ui| {
        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| match tool.as_str() {
            "Bash" | "PowerShell" => {
                CommonMarkViewer::new().show(ui, md, &format!("```\n{}\n```", input.get("command").and_then(Value::as_str).unwrap_or_default()));
                if let Some(d) = input.get("description").and_then(Value::as_str) {
                    ui.label(RichText::new(d).small().color(dim()));
                }
            }
            "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => {
                let body = input
                    .get("new_string")
                    .or_else(|| input.get("content"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                CommonMarkViewer::new().show(ui, md, &format!("```\n{}\n```", body.chars().take(4000).collect::<String>()));
            }
            _ => {
                CommonMarkViewer::new().show(ui, md, &format!("```json\n{}\n```", serde_json::to_string_pretty(&input).unwrap_or_default()));
            }
        });
        ui.label(RichText::new("Do you want to proceed?").strong());
        for (n, o) in options.iter().enumerate() {
            if option_row(ui, n + 1, inp.card_sel == n, o, "") {
                pick = Some(n);
            }
        }
        if inp.card_sel == deny_idx {
            text_box(ui, &mut inp.card_text, "tell Claude what to do instead (Enter to send)", text_id);
        }
    });
    if let Some(h) = ui.data_mut(|d| d.remove_temp::<usize>(egui::Id::NULL.with("card_hover"))) {
        inp.card_sel = h;
    }
    if keys.up {
        inp.card_sel = inp.card_sel.saturating_sub(1);
    }
    if keys.down {
        inp.card_sel = (inp.card_sel + 1).min(deny_idx);
    }
    if let Some(n) = pick {
        inp.card_sel = n;
        if n == deny_idx {
            ui.memory_mut(|m| m.request_focus(text_id));
            return;
        }
    }
    let commit = if keys.esc { Some(deny_idx) } else if keys.enter || pick.is_some() { Some(inp.card_sel) } else { None };
    let Some(choice) = commit else { return };
    if choice == deny_idx {
        let msg = if inp.card_text.trim().is_empty() {
            DENIED.to_string()
        } else {
            format!("The user doesn't want to proceed with this tool use. They said: {}", inp.card_text.trim())
        };
        session.answer_permission(false, None, false, &msg);
    } else {
        session.answer_permission(true, None, choice == 1 && can_always, "");
    }
    inp.card_sel = 0;
    inp.card_text.clear();
}

fn plan_card(ui: &mut Ui, inp: &mut InputState, session: &mut Session, md: &mut CommonMarkCache, focused: bool) {
    let req = session.pending.front().unwrap();
    let plan = req.input.get("plan").and_then(Value::as_str).unwrap_or_default().to_string();
    let text_id = ui.make_persistent_id(("plan", &req.request_id));
    let text_focused = ui.memory(|m| m.has_focus(text_id));
    let keys = card_keys(ui, focused, text_focused);
    let options = ["Yes, and auto-accept edits", "Yes, and manually approve edits", "No, keep planning"];
    let mut pick = keys.num.filter(|n| *n < options.len());
    card_frame(ui, "Ready to code? Here is Claude's plan:", |ui| {
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            CommonMarkViewer::new().show(ui, md, &plan);
        });
        for (n, o) in options.iter().enumerate() {
            if option_row(ui, n + 1, inp.card_sel == n, o, "") {
                pick = Some(n);
            }
        }
        if inp.card_sel == 2 {
            text_box(ui, &mut inp.card_text, "tell Claude what to change", text_id);
        }
    });
    if let Some(h) = ui.data_mut(|d| d.remove_temp::<usize>(egui::Id::NULL.with("card_hover"))) {
        inp.card_sel = h;
    }
    if keys.up {
        inp.card_sel = inp.card_sel.saturating_sub(1);
    }
    if keys.down {
        inp.card_sel = (inp.card_sel + 1).min(2);
    }
    if pick == Some(2) {
        inp.card_sel = 2;
        ui.memory_mut(|m| m.request_focus(text_id));
        return;
    }
    if let Some(n) = pick {
        inp.card_sel = n;
    }
    let commit = if keys.esc { Some(2) } else if keys.enter || pick.is_some() { Some(inp.card_sel) } else { None };
    let Some(choice) = commit else { return };
    match choice {
        0 => {
            session.answer_permission(true, None, false, "");
            session.set_permission_mode("acceptEdits");
        }
        1 => {
            session.answer_permission(true, None, false, "");
            session.set_permission_mode("default");
        }
        _ => {
            let msg = if inp.card_text.trim().is_empty() {
                "The user wants to keep planning.".to_string()
            } else {
                format!("The user wants to keep planning. Feedback: {}", inp.card_text.trim())
            };
            session.answer_permission(false, None, false, &msg);
        }
    }
    inp.card_sel = 0;
    inp.card_text.clear();
}

fn question_card(ui: &mut Ui, inp: &mut InputState, session: &mut Session, focused: bool) {
    let req = session.pending.front().unwrap();
    let questions: Vec<Value> = req.input.get("questions").and_then(Value::as_array).cloned().unwrap_or_default();
    if questions.is_empty() {
        session.answer_permission(true, None, false, "");
        return;
    }
    if inp.q_answers.len() != questions.len() {
        inp.q_answers = vec![Vec::new(); questions.len()];
        inp.q_other = vec![String::new(); questions.len()];
        inp.q_index = 0;
        inp.card_sel = 0;
    }
    let qi = inp.q_index.min(questions.len() - 1);
    let q = &questions[qi];
    let question = q.get("question").and_then(Value::as_str).unwrap_or_default().to_string();
    let header = q.get("header").and_then(Value::as_str).unwrap_or("Question").to_string();
    let multi = q.get("multiSelect").and_then(Value::as_bool).unwrap_or(false);
    let opts: Vec<(String, String)> = q
        .get("options")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|o| {
                    (
                        o.get("label").and_then(Value::as_str).unwrap_or_default().to_string(),
                        o.get("description").and_then(Value::as_str).unwrap_or_default().to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let other_idx = opts.len();
    // A multi-select question has a last row that moves on, as Enter ticks the option it is on.
    let last_idx = if multi { other_idx + 1 } else { other_idx };
    let last_question = qi + 1 == questions.len();
    let text_id = ui.make_persistent_id(("other", &req.request_id, qi));
    let text_focused = ui.memory(|m| m.has_focus(text_id));
    let keys = card_keys(ui, focused, text_focused);
    let mut pick = keys.num.filter(|n| *n <= other_idx);
    let mut go_to = None;
    let progress = if questions.len() > 1 { format!("  ({}/{})", qi + 1, questions.len()) } else { String::new() };
    card_frame(ui, &format!("☐ {header}{progress}"), |ui| {
        if questions.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for (k, q) in questions.iter().enumerate() {
                    let name = q.get("header").and_then(Value::as_str).unwrap_or("Question");
                    let answered = !inp.q_answers[k].is_empty() || !inp.q_other[k].trim().is_empty();
                    let text = format!("{} {name}", if answered { "✔" } else { "○" });
                    let color = if k == qi { crate::theme::cur().key } else { dim() };
                    let text = RichText::new(text).small().color(color);
                    let r = ui.add(egui::Label::new(if k == qi { text.underline().strong() } else { text }).sense(Sense::click()));
                    if r.on_hover_text("Go to this question (← →)").clicked() {
                        go_to = Some(k);
                    }
                }
            });
        }
        ui.add(egui::Label::new(RichText::new(&question).strong()).wrap());
        for (n, (label, desc)) in opts.iter().enumerate() {
            let mark = if multi { if inp.q_answers[qi].contains(&n) { "[✔] " } else { "[ ] " } } else { "" };
            if option_row(ui, n + 1, inp.card_sel == n, &format!("{mark}{label}"), desc) {
                pick = Some(n);
            }
        }
        if option_row(ui, other_idx + 1, inp.card_sel == other_idx, "Type something else", "") {
            pick = Some(other_idx);
        }
        if inp.card_sel == other_idx || !inp.q_other[qi].is_empty() {
            text_box(ui, &mut inp.q_other[qi], "your answer", text_id);
        }
        if multi && option_row(ui, last_idx + 1, inp.card_sel == last_idx, if last_question { "Submit" } else { "Next" }, "") {
            pick = Some(last_idx);
        }
        let moves = if questions.len() > 1 { " · ← → between questions" } else { "" };
        let hint = if multi { format!("enter or space to tick{moves} · esc to cancel") } else { format!("enter to select{moves} · esc to cancel") };
        ui.label(RichText::new(hint).small().color(dim()));
    });
    if let Some(h) = ui.data_mut(|d| d.remove_temp::<usize>(egui::Id::NULL.with("card_hover"))) {
        inp.card_sel = h;
    }
    if keys.up {
        inp.card_sel = inp.card_sel.saturating_sub(1);
    }
    if keys.down {
        inp.card_sel = (inp.card_sel + 1).min(last_idx);
    }
    if keys.esc {
        session.answer_permission(false, None, false, "The user declined to answer the question.");
        inp.q_answers.clear();
        inp.card_sel = 0;
        return;
    }
    if keys.left && qi > 0 {
        go_to = Some(qi - 1);
    }
    if keys.right && !last_question {
        go_to = Some(qi + 1);
    }
    if let Some(k) = go_to.filter(|k| *k != qi) {
        inp.q_index = k;
        inp.card_sel = inp.q_answers[k].first().copied().unwrap_or(0);
        return;
    }
    // Enter on a row acts as a click on it; in the text box, it moves on.
    if pick.is_none() && keys.enter && !text_focused {
        pick = Some(inp.card_sel);
    }
    if pick.is_none() && keys.space && multi && inp.card_sel < other_idx {
        pick = Some(inp.card_sel);
    }
    match pick {
        Some(n) if n == other_idx => {
            inp.card_sel = n;
            ui.memory_mut(|m| m.request_focus(text_id));
            return;
        }
        Some(n) if n < other_idx => {
            inp.card_sel = n;
            if multi {
                let a = &mut inp.q_answers[qi];
                if let Some(p) = a.iter().position(|x| *x == n) {
                    a.remove(p);
                } else {
                    a.push(n);
                }
                return;
            }
            inp.q_answers[qi] = vec![n];
            inp.q_other[qi].clear();
        }
        Some(_) => {}
        None if keys.enter && text_focused => {
            if !multi && !inp.q_other[qi].trim().is_empty() {
                inp.q_answers[qi].clear();
            }
        }
        None => return,
    }

    if !last_question {
        inp.q_index = qi + 1;
        inp.card_sel = inp.q_answers[qi + 1].first().copied().unwrap_or(0);
        return;
    }
    let mut answers = serde_json::Map::new();
    for (k, q) in questions.iter().enumerate() {
        let question = q.get("question").and_then(Value::as_str).unwrap_or_default();
        let labels: Vec<String> = q
            .get("options")
            .and_then(Value::as_array)
            .map(|a| inp.q_answers[k].iter().filter_map(|&n| a.get(n)?.get("label")?.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let mut parts = labels;
        if !inp.q_other[k].trim().is_empty() {
            parts.push(inp.q_other[k].trim().to_string());
        }
        answers.insert(question.to_string(), json!(parts.join(", ")));
    }
    let mut input = session.pending.front().unwrap().input.clone();
    input["answers"] = Value::Object(answers);
    session.answer_permission(true, Some(input), false, "");
    inp.q_answers.clear();
    inp.card_sel = 0;
}

#[cfg(test)]
mod tab_tests {
    use super::*;

    #[test]
    fn tab_then_enter_sends_the_suggestion() {
        let ctx = egui::Context::default();
        let mut session = Session::blank(Path::new("."), None, &ctx);
        session.status = Status::Idle;
        session.suggestion = Some("run the tests".into());
        let (mut inp, mut attachments, mut md) = (InputState::default(), Vec::new(), CommonMarkCache::default());
        let (mut focus, mut pressed, mut closed) = (true, Vec::new(), false);
        for key in [None, None, Some(Key::Tab), None, Some(Key::Enter), None] {
            let mut input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(700.0, 500.0))), ..Default::default() };
            if let Some(key) = key {
                input.events.push(egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
            }
            let mut out = ctx.run_ui(input, |ui| {
                let action = footer(ui, FooterCtx { inp: &mut inp, attachments: &mut attachments, session: &mut session, md: &mut md, focused: true, focus_request: &mut focus, input_id: egui::Id::unique("input") });
                assert!(action.is_none());
                // Stands in for the pane's close button.
                closed |= ui.button("close").clicked();
            });
            out.textures_delta.clear();
            pressed.push(inp.text.clone());
        }
        assert!(!closed, "Enter went to the next button");
        assert_eq!(pressed[3], "run the tests");
        assert_eq!(inp.text, "");
        assert_eq!((session.sends, inp.history.last().map(String::as_str)), (1, Some("run the tests")), "it was sent");
    }
    /// Up to look back through history, then Down, gives back what was being typed.
    #[test]
    fn down_brings_back_what_was_being_typed() {
        let ctx = egui::Context::default();
        let mut session = Session::blank(Path::new("."), None, &ctx);
        session.status = Status::Idle;
        let (mut inp, mut attachments, mut md) = (InputState::default(), Vec::new(), CommonMarkCache::default());
        inp.history = vec!["first".into(), "second".into()];
        inp.text = "a long message I have not sent yet".into();
        let mut focus = true;
        let mut seen = Vec::new();
        for key in [None, Some(Key::ArrowUp), Some(Key::ArrowUp), Some(Key::ArrowDown), Some(Key::ArrowDown)] {
            let mut input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(700.0, 500.0))), ..Default::default() };
            if let Some(key) = key {
                input.events.push(egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
            }
            let mut out = ctx.run_ui(input, |ui| {
                footer(ui, FooterCtx { inp: &mut inp, attachments: &mut attachments, session: &mut session, md: &mut md, focused: true, focus_request: &mut focus, input_id: egui::Id::unique("input") });
            });
            out.textures_delta.clear();
            seen.push(inp.text.clone());
        }
        assert_eq!(seen[1..], ["second", "first", "second", "a long message I have not sent yet"]);
    }
    /// In a prompt of several lines, Up and Down move between its lines before earlier prompts.
    #[test]
    fn arrows_move_lines_before_history() {
        let ctx = egui::Context::default();
        let mut session = Session::blank(Path::new("."), None, &ctx);
        session.status = Status::Idle;
        let (mut inp, mut attachments, mut md) = (InputState::default(), Vec::new(), CommonMarkCache::default());
        inp.history = vec!["old".into()];
        inp.text = "line one\nline two".into();
        let id = egui::Id::new("input");
        let mut focus = true;
        let mut seen = Vec::new();
        use Key::*;
        for (k, key) in [None, None, Some(ArrowUp), Some(ArrowUp), Some(ArrowDown), Some(ArrowUp), Some(ArrowDown), Some(ArrowDown)].into_iter().enumerate() {
            let mut input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(700.0, 500.0))), ..Default::default() };
            if let Some(key) = key {
                input.events.push(egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
            }
            let mut out = ctx.run_ui(input, |ui| {
                if k == 1 {
                    move_cursor_to_end(ui, id, &inp.text);
                }
                footer(ui, FooterCtx { inp: &mut inp, attachments: &mut attachments, session: &mut session, md: &mut md, focused: true, focus_request: &mut focus, input_id: id });
            });
            out.textures_delta.clear();
            seen.push(inp.text.clone());
        }
        let draft = "line one\nline two";
        assert_eq!(seen[2], draft, "the first Up moves to the first line");
        assert_eq!(seen[3], "old", "the second Up, on the top line, goes back a prompt");
        assert_eq!(seen[4], draft, "Down brings the draft back");
        assert_eq!(seen[5], draft, "with the cursor at its end, Up moves a line again");
        assert_eq!(seen[6], draft, "and Down moves back to the last line");
        assert_eq!(seen[7], draft, "Down on the last line with nothing newer keeps the draft");
    }
    /// Enter ticks options in a multi-select question, and ← → move between questions.
    #[test]
    fn questions_tick_and_go_back() {
        let ctx = egui::Context::default();
        let mut session = Session::blank(Path::new("."), None, &ctx);
        session.status = Status::Idle;
        let questions = serde_json::json!({"questions": [
            {"question": "Which?", "header": "Pick", "multiSelect": true, "options": [{"label": "A"}, {"label": "B"}]},
            {"question": "Sure?", "header": "Check", "options": [{"label": "X"}, {"label": "Y"}]},
        ]});
        session.pending.push_back(crate::session::PermissionRequest { request_id: "q".into(), tool_name: "AskUserQuestion".into(), input: questions, suggestions: Value::Null, tool_use_id: None, elicit: None });
        let (mut inp, mut attachments, mut md) = (InputState::default(), Vec::new(), CommonMarkCache::default());
        let mut focus = true;
        let mut seen = Vec::new();
        use Key::*;
        for key in [None, Some(Enter), Some(ArrowDown), Some(Enter), Some(ArrowRight), Some(ArrowLeft), Some(ArrowDown), Some(ArrowDown), Some(ArrowDown), Some(Enter), Some(ArrowDown), Some(Enter)] {
            let mut input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(700.0, 500.0))), ..Default::default() };
            if let Some(key) = key {
                input.events.push(egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE });
            }
            let mut out = ctx.run_ui(input, |ui| {
                footer(ui, FooterCtx { inp: &mut inp, attachments: &mut attachments, session: &mut session, md: &mut md, focused: true, focus_request: &mut focus, input_id: egui::Id::unique("input") });
            });
            out.textures_delta.clear();
            seen.push((inp.q_index, inp.card_sel, inp.q_answers.clone()));
        }
        let ticked = vec![vec![0, 1], vec![]];
        assert_eq!(seen[1], (0, 0, vec![vec![0], vec![]]), "Enter ticks A and stays");
        assert_eq!(seen[3], (0, 1, ticked.clone()), "and B");
        assert_eq!(seen[4].0, 1, "→ goes to the next question");
        assert_eq!(seen[5], (0, 0, ticked.clone()), "← comes back with the ticks kept");
        assert_eq!(seen[8].1, 3, "down to Next");
        assert_eq!(seen[9].0, 1, "Next moves on");
        assert!(session.pending.is_empty(), "picking Y on the last question answers it all");
    }
    /// The input stays inside its pane, whatever is above it and however small the pane is.
    #[test]
    fn the_input_stays_in_the_pane() {
        let task = || crate::session::BgTask { id: "1".into(), desc: "a very long description of a background task that goes on and on and on".into(), start: std::time::SystemTime::now() };
        for (w, h) in [(1200.0, 800.0), (300.0, 400.0), (170.0, 150.0)] {
            for case in ["plain", "status", "help", "typing", "suggestions", "everything"] {
                let ctx = egui::Context::default();
                let mut session = Session::blank(Path::new("."), None, &ctx);
                session.status = Status::Idle;
                let (mut inp, mut attachments, mut md) = (InputState::default(), Vec::new(), CommonMarkCache::default());
                let all = case == "everything";
                if case == "status" || all {
                    session.status = Status::Busy;
                    session.background = vec![task(), task()];
                    session.permission_mode = "plan".into();
                }
                inp.help = case == "help" || all;
                if case == "typing" || all {
                    inp.text = "a line of the message\n".repeat(30);
                }
                if case == "suggestions" {
                    inp.text = "/".into();
                    session.commands = (0..40).map(|k| crate::session::CommandInfo { name: format!("c{k}"), description: "does something".repeat(8), hint: String::new() }).collect();
                }
                let inner = egui::Rect::from_min_size(egui::pos2(20.0, 20.0), vec2(w, h));
                let id = egui::Id::unique("input");
                let (mut last_h, mut focus) = (48.0, true);
                for _ in 0..8 {
                    let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1400.0, 900.0))), ..Default::default() };
                    let mut out = ctx.run_ui(input, |ui| {
                        let (_, rect) = place(inner, last_h);
                        let mut fui = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
                        footer(&mut fui, FooterCtx { inp: &mut inp, attachments: &mut attachments, session: &mut session, md: &mut md, focused: true, focus_request: &mut focus, input_id: id });
                        last_h = fui.min_rect().height();
                    });
                    out.textures_delta.clear();
                }
                let (_, rect) = place(inner, last_h);
                let what = format!("{case} in {w}x{h}");
                assert!(last_h <= rect.height() + 1.0, "{what}: the footer is {last_h} tall, with room for {}", rect.height());
                let text = ctx.read_response(id).unwrap_or_else(|| panic!("{what}: no input")).rect;
                assert!(text.left() >= inner.left() - 1.0 && text.right() <= inner.right() + 1.0, "{what}: the input is {text:?} in {inner:?}");
                assert!(case == "typing" || all || (text.bottom() <= inner.bottom() + 1.0 && text.top() >= inner.top()), "{what}: the input is {text:?} in {inner:?}");
                if case == "typing" {
                    assert!(last_h > 100.0_f32.min(h * 0.6), "{what}: the input grows with the message: {last_h}");
                }
            }
        }
    }
}
