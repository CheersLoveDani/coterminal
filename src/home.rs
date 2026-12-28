//! The home tab: every Claude in every tab, what it is doing, and which ones are waiting.
//! They can be answered, replied to and started from here too.
use crate::footer::ago;
use crate::layout::{self, Dir};
use crate::repo::{PrState, Repo};
use crate::session::{Entry, Limit, PastSession, Session, Status};
use crate::theme::{self, alpha, mix, round};
use crate::view;
use crate::widgets;
use egui::text::{LayoutJob, TextWrapping};
use egui::{Align2, Color32, FontId, Frame, Galley, Key, Margin, Modifiers, Rect, Response, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// The sections, in the order they are shown.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    NeedsYou,
    Finished,
    Working,
    Ready,
    Stopped,
    /// A tab with no Claude open in it.
    Closed,
}

impl Kind {
    fn heading(self) -> &'static str {
        match self {
            Kind::NeedsYou => "Needs your input",
            Kind::Finished => "Finished",
            Kind::Working => "Working",
            Kind::Ready => "Ready",
            Kind::Stopped => "Stopped",
            Kind::Closed => "Nothing open",
        }
    }

    fn color(self) -> Color32 {
        let th = theme::cur();
        match self {
            Kind::NeedsYou => th.attention,
            Kind::Finished => th.green,
            Kind::Working => th.accent,
            Kind::Ready => mix(th.dim, Color32::WHITE, 0.25),
            Kind::Stopped => th.red,
            Kind::Closed => th.dim,
        }
    }
}

/// What can be answered on the card itself. The request's id goes with it, so that an answer
/// never lands on a request that took its place.
#[derive(Clone, PartialEq, Debug, Default)]
pub enum Ask {
    #[default]
    Nothing,
    Question { request: String, options: Vec<(String, String)> },
    Permission { request: String, always: bool },
    /// Has to be read in full first: a plan, an edit, several questions at once.
    Review,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Choice {
    Option(usize),
    Allow,
    Always,
    Deny,
}

pub struct Card {
    /// Where a click goes: the index of the tab, and of the pane in it.
    pub tab: usize,
    pub pane: usize,
    /// The tab's id, which unlike its index never changes.
    pub tab_id: u64,
    pub tab_name: String,
    pub tab_color: Color32,
    pub session: Option<String>,
    pub kind: Kind,
    pub title: String,
    pub place: String,
    pub status: String,
    pub detail: String,
    pub model: String,
    /// Tokens in the conversation, and how many fit.
    pub context: Option<(u64, u64)>,
    pub ask: Ask,
    pub repo: Option<Repo>,
}

impl Card {
    pub fn empty(kind: Kind) -> Self {
        Self {
            tab: 0,
            pane: 0,
            tab_id: 0,
            tab_name: String::new(),
            tab_color: Color32::GRAY,
            session: None,
            kind,
            title: String::new(),
            place: String::new(),
            status: String::new(),
            detail: String::new(),
            model: String::new(),
            context: None,
            ask: Ask::Nothing,
            repo: None,
        }
    }

    fn key(&self) -> (u64, usize) {
        (self.tab_id, self.pane)
    }

    /// Whether something typed here can be sent to it.
    fn replies(&self) -> bool {
        match self.kind {
            Kind::NeedsYou => matches!(self.ask, Ask::Question { .. }),
            Kind::Finished | Kind::Working | Kind::Ready => true,
            Kind::Stopped | Kind::Closed => false,
        }
    }

    fn choices(&self) -> Vec<(String, Choice)> {
        match &self.ask {
            Ask::Question { options, .. } => options.iter().enumerate().map(|(k, (label, _))| (format!("{}  {label}", k + 1), Choice::Option(k))).collect(),
            Ask::Permission { always: true, .. } => vec![("1  Allow".into(), Choice::Allow), ("2  Always allow".into(), Choice::Always), ("3  Deny".into(), Choice::Deny)],
            Ask::Permission { .. } => vec![("1  Allow".into(), Choice::Allow), ("2  Deny".into(), Choice::Deny)],
            Ask::Nothing | Ask::Review => Vec::new(),
        }
    }

    fn request(&self) -> Option<&str> {
        match &self.ask {
            Ask::Question { request, .. } | Ask::Permission { request, .. } => Some(request),
            Ask::Nothing | Ask::Review => None,
        }
    }

    fn matches(&self, words: &[String]) -> bool {
        let branch = self.repo.as_ref().map_or("", |r| r.branch.as_str());
        let all = [&self.title, &self.place, &self.detail, &self.model, self.kind.heading(), branch].join(" ").to_lowercase();
        words.iter().all(|w| all.contains(w))
    }
}

/// A conversation that is not open, from any project.
#[derive(Clone)]
pub struct Recent {
    pub cwd: PathBuf,
    pub past: PastSession,
}

pub enum Action {
    Open { tab: usize, pane: usize },
    Answer { tab: usize, pane: usize, request: String, choice: Choice },
    Reply { tab: usize, pane: usize, request: Option<String>, text: String },
    Start { tab_id: u64, text: String },
    Resume(Recent),
    Browse(String),
    /// A setting kept in the state file changed.
    Save,
}

/// A card for one session; the caller fills in where it is.
pub fn card_of(s: &Session) -> Card {
    let title = s.title.clone().filter(|t| !t.trim().is_empty()).or_else(|| last_prompt(s)).unwrap_or_else(|| "New conversation".into());
    let waited = s.waiting_since.map(|t| t.elapsed().as_secs()).filter(|secs| *secs >= 60).map(|secs| view::fmt_secs(secs - secs % 60).trim_end_matches(" 0s").to_string());
    let (kind, status, detail, ask) = if let Some(req) = s.pending.front() {
        let (status, detail, ask) = asked(&req.request_id, &req.tool_name, &req.input, req.suggestions.as_array().is_some_and(|a| !a.is_empty()));
        let more = if s.pending.len() > 1 { format!(" +{}", s.pending.len() - 1) } else { String::new() };
        let waited = waited.map(|w| format!(" · {w}")).unwrap_or_default();
        (Kind::NeedsYou, format!("{status}{more}{waited}"), detail, ask)
    } else {
        let (kind, status, detail) = match s.status {
            Status::Busy => {
                let time = s.busy_since.map(|t| view::fmt_secs(t.elapsed().as_secs())).unwrap_or_default();
                (Kind::Working, time, doing(s))
            }
            Status::Starting => (Kind::Working, "starting…".into(), String::new()),
            Status::Exited => (Kind::Stopped, "stopped".into(), last_reply(s)),
            Status::Idle if s.unseen => (Kind::Finished, waited.map_or("just now".into(), |w| format!("{w} ago")), last_reply(s)),
            Status::Idle => (Kind::Ready, if s.loading_history { "loading…" } else { "ready" }.into(), last_reply(s)),
        };
        (kind, status, detail, Ask::Nothing)
    };
    let status = match s.background.len() {
        0 => status,
        n => format!("{n} in background · {status}"),
    };
    let model = if s.model.is_some() || s.model_choice.is_some() { s.current_model_display() } else { String::new() };
    Card { title, status, detail, ask, model, context: s.context, session: s.session_id.clone(), ..Card::empty(kind) }
}

/// What a request is about: a status, everything needed to answer it, and how it can be.
fn asked(id: &str, tool: &str, input: &serde_json::Value, always: bool) -> (&'static str, String, Ask) {
    let text = |key: &str| input.get(key).and_then(|v| v.as_str()).unwrap_or_default();
    match tool {
        "AskUserQuestion" => {
            let questions = input.get("questions").and_then(|q| q.as_array()).map(Vec::as_slice).unwrap_or_default();
            let question = view::tool_summary(tool, input);
            let multi = questions.first().and_then(|q| q.get("multiSelect")).and_then(|m| m.as_bool()) == Some(true);
            if questions.len() != 1 || multi {
                return ("asks a question", question, Ask::Review);
            }
            let options = questions[0].get("options").and_then(|o| o.as_array()).map(Vec::as_slice).unwrap_or_default();
            let part = |o: &serde_json::Value, key: &str| o.get(key).and_then(|v| v.as_str()).unwrap_or_default().to_string();
            let options = options.iter().map(|o| (part(o, "label"), part(o, "description"))).collect();
            ("asks a question", question, Ask::Question { request: id.into(), options })
        }
        "ExitPlanMode" => ("has a plan ready", plain(text("plan")), Ask::Review),
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => ("asks to edit", format!("{tool}: {}", view::tool_summary(tool, input)), Ask::Review),
        _ => {
            // All of it, not a summary: this is what gets allowed.
            let shell = matches!(tool, "Bash" | "PowerShell");
            let rest: serde_json::Map<String, serde_json::Value> =
                input.as_object().into_iter().flatten().filter(|(k, v)| !v.is_null() && !(shell && matches!(k.as_str(), "command" | "description"))).map(|(k, v)| (k.clone(), v.clone())).collect();
            let mut detail = if shell { format!("{tool}: {}", text("command").trim()) } else { format!("{tool}:") };
            if !rest.is_empty() {
                detail.push(' ');
                detail.push_str(&serde_json::Value::Object(rest).to_string());
            }
            ("asks permission", detail, Ask::Permission { request: id.into(), always })
        }
    }
}

/// The tools running now, or else the newest thing Claude said.
fn doing(s: &Session) -> String {
    if s.activity.as_deref() == Some("compacting") {
        return "Compacting the conversation".into();
    }
    let running: Vec<String> = (s.entries.iter().rev().take(80))
        .filter_map(|e| match e {
            Entry::Tool { id, name, input, result: None, .. } if s.tool_started.contains_key(id) => Some(format!("{name}: {}", view::tool_summary(name, input))),
            _ => None,
        })
        .collect();
    match running.as_slice() {
        [] => {}
        [one] => return one.clone(),
        [first, rest @ ..] => return format!("{first} (+{} more)", rest.len()),
    }
    let live = plain(s.live_text.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or_default());
    if live.is_empty() { last_reply(s) } else { live }
}

fn last_prompt(s: &Session) -> Option<String> {
    s.entries.iter().rev().find_map(|e| match e {
        Entry::User { text, .. } => text.lines().map(str::trim).find(|l| !l.is_empty()).map(|l| l.chars().take(120).collect()),
        _ => None,
    })
}

fn last_reply(s: &Session) -> String {
    (s.entries.iter().rev().take(200))
        .find_map(|e| match e {
            Entry::Text { text, .. } => Some(plain(text)).filter(|t| !t.is_empty()),
            Entry::Error(text) => Some(plain(text)),
            Entry::SignIn => Some("Signed out of Claude".into()),
            _ => None,
        })
        .unwrap_or_default()
}

/// The start of some Markdown on one line, without the marks.
fn plain(text: &str) -> String {
    let mut out = String::new();
    for word in text.split_whitespace().filter(|w| !w.chars().all(|c| "#-*|>=".contains(c))) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(word.chars().filter(|c| !matches!(c, '*' | '`')));
        if out.len() > 300 {
            break;
        }
    }
    out
}

/// "1 needs your input · 2 working", leaving out what there is none of.
fn headline(cards: &[Card]) -> String {
    let count = |kind| cards.iter().filter(|c| c.kind == kind).count();
    let parts: Vec<String> = [Kind::NeedsYou, Kind::Finished, Kind::Working, Kind::Ready, Kind::Stopped]
        .into_iter()
        .filter_map(|kind| match (count(kind), kind) {
            (0, _) => None,
            (1, Kind::NeedsYou) => Some("1 needs your input".into()),
            (n, Kind::NeedsYou) => Some(format!("{n} need your input")),
            (n, kind) => Some(format!("{n} {}", kind.heading().to_lowercase())),
        })
        .collect();
    if parts.is_empty() { "No Claudes running".into() } else { parts.join("  ·  ") }
}

#[derive(Default)]
pub struct State {
    /// The card picked with the arrow keys: tab id and pane.
    pub pick: Option<(u64, usize)>,
    /// Conversations kept at the top, by session id.
    pub pins: Vec<String>,
    /// Sections are tabs rather than what the sessions are doing.
    pub by_tab: bool,
    filter: String,
    compose: String,
    compose_tab: Option<u64>,
    reply: Option<((u64, usize), String)>,
    /// Where each request's buttons are and since when: they only work once they have held still.
    steady: HashMap<String, (egui::Pos2, f64)>,
}

impl State {
    pub fn new(pins: Vec<String>, by_tab: bool) -> Self {
        Self { pins, by_tab, ..Default::default() }
    }

    fn pinned(&self, card: &Card) -> bool {
        card.session.as_ref().is_some_and(|s| self.pins.contains(s))
    }

    fn toggle_pin(&mut self, card: &Card) {
        let Some(id) = &card.session else { return };
        match self.pins.iter().position(|p| p == id) {
            Some(k) => drop(self.pins.remove(k)),
            None => self.pins.push(id.clone()),
        }
    }

    /// Which section a card is in: its place in the order, its name and its colour.
    fn section(&self, card: &Card) -> (usize, String, Color32) {
        if self.pinned(card) {
            (0, "Pinned".into(), theme::cur().focus)
        } else if self.by_tab {
            (1 + card.tab, card.tab_name.clone(), mix(card.tab_color, Color32::WHITE, 0.2))
        } else {
            (1 + card.kind as usize, card.kind.heading().into(), card.kind.color())
        }
    }
}

pub struct View<'a> {
    pub cards: Vec<Card>,
    /// The tabs a new session can be started in: id and name.
    pub tabs: &'a [(u64, String)],
    /// The tab the main window was last on.
    pub current: u64,
    pub recent: &'a [Recent],
    pub limits: &'a [Limit],
    /// Whether the screen gets the keyboard: not while a dialog is open.
    pub keys: bool,
}

const GAP: f32 = 10.0;
/// Buttons that answer Claude work once they have been in one place for this long, so that a
/// card moving under the mouse never takes a click meant for another.
const SETTLE: f64 = 0.5;

fn fit(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32, rows: usize) -> Arc<Galley> {
    let mut job = LayoutJob::simple(text.to_string(), font, color, width);
    job.wrap = TextWrapping { max_width: width.max(1.0), max_rows: rows, break_anywhere: rows == 1, ..Default::default() };
    ui.painter().layout_job(job)
}

/// A child to put a widget at an exact place, without moving what comes after.
fn at(ui: &mut Ui, rect: Rect, salt: &str) -> Ui {
    let mut child = ui.new_child(UiBuilder::new().id_salt(salt).max_rect(rect));
    widgets::ui_text(&mut child);
    child
}

fn field(ui: &mut Ui, rect: Rect, id: egui::Id, text: &mut String, hint: &str) -> Response {
    let th = theme::cur();
    let focused = ui.memory(|m| m.has_focus(id));
    let frame = Frame::new()
        .fill(mix(th.pane_bg, Color32::WHITE, 0.04))
        .stroke(Stroke::new(1.0, if focused { th.focus } else { th.border }))
        .inner_margin(Margin::symmetric(10, 6))
        .corner_radius(round(8));
    let edit = egui::TextEdit::singleline(text).id(id).hint_text(hint).font(theme::ui_font(13.0)).desired_width(rect.width()).frame(frame);
    at(ui, rect, "field").add(edit)
}

fn entered(ui: &Ui, resp: &Response) -> bool {
    resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}

fn chip(ui: &mut Ui, rect: Rect, id: egui::Id, text: &str, color: Color32, centred: bool, enabled: bool) -> Response {
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let lit = if enabled && resp.hovered() { 1.0 } else { 0.0 };
    let shade = if enabled { 1.0 } else { 0.45 };
    ui.painter().rect_filled(rect, round(6), alpha(color, (0.12 + 0.12 * lit) * shade));
    ui.painter().rect_stroke(rect, round(6), Stroke::new(1.0, alpha(color, (0.35 + 0.4 * lit) * shade)), egui::StrokeKind::Inside);
    let ink = alpha(mix(color, Color32::WHITE, 0.45 + 0.4 * lit), shade);
    let text = fit(ui, text, theme::ui_font(12.0), ink, rect.width() - 16.0, 1);
    let x = if centred { rect.center().x - text.size().x / 2.0 } else { rect.left() + 9.0 };
    ui.painter().galley(pos2(x, rect.center().y - text.size().y / 2.0), text, ink);
    if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp }
}

/// A short bar that fills up, turning to the warning colours near the end.
fn meter(ui: &Ui, rect: Rect, part: f32) {
    let th = theme::cur();
    let color = if part >= 0.9 { th.red } else if part >= 0.75 { th.attention } else { mix(th.dim, Color32::WHITE, 0.2) };
    ui.painter().rect_filled(rect, 2, alpha(Color32::WHITE, 0.1));
    ui.painter().rect_filled(rect.with_max_x(rect.left() + rect.width() * part.clamp(0.0, 1.0)), 2, color);
}

fn resets_in(at: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    match at.saturating_sub(now) {
        0 => "resetting".into(),
        s if s < 3600 => format!("resets in {}m", s.div_ceil(60)),
        s if s < 86_400 => format!("resets in {}h {}m", s / 3600, s % 3600 / 60),
        s => format!("resets in {}d {}h", s / 86_400, s % 86_400 / 3600),
    }
}

/// A card measured: what its text came to, so that a row can be as tall as its tallest.
struct Sized {
    detail: Arc<Galley>,
    choices: Vec<(String, Choice)>,
    height: f32,
}

const TOP: f32 = 54.0;
const CHOICE_H: f32 = 26.0;
const REPLY_H: f32 = 38.0;

fn size_card(ui: &Ui, card: &Card, width: f32, replying: bool) -> Sized {
    let th = theme::cur();
    let rows = if card.kind == Kind::NeedsYou { 5 } else { 2 };
    let font = if matches!(card.ask, Ask::Permission { .. }) { FontId::monospace(12.0) } else { theme::ui_font(12.0) };
    let detail = fit(ui, &card.detail, font, alpha(th.text, 0.85), width - 28.0, rows);
    // What does not fit can't be agreed to from here.
    let choices = if detail.elided && matches!(card.ask, Ask::Permission { .. }) { Vec::new() } else { card.choices() };
    let choices_h = match (&card.ask, choices.len()) {
        (_, 0) => 0.0,
        (Ask::Question { .. }, n) => n as f32 * (CHOICE_H + 4.0) + 4.0,
        _ => CHOICE_H + 8.0,
    };
    let height = TOP + detail.size().y.max(32.0) + 8.0 + choices_h + if replying { REPLY_H } else { 0.0 } + 28.0;
    Sized { detail, choices, height }
}

/// Draw the screen, and return what was asked for on it.
pub fn ui(ui: &mut Ui, state: &mut State, view: View) -> Option<Action> {
    let View { mut cards, tabs, current, recent, limits, keys } = view;
    let th = theme::cur();
    let (filter_id, compose_id, reply_id) = (egui::Id::unique("home_filter"), egui::Id::unique("home_compose"), egui::Id::unique("home_reply"));
    let now = ui.input(|i| i.time);
    let mut action = None;

    if keys && (state.reply.is_some() || !state.filter.is_empty()) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        if state.reply.take().is_none() {
            state.filter.clear();
        }
        ui.memory_mut(|m| m.stop_text_input());
    }
    let typing = ui.memory(|m| m.focused().is_some());
    let keys = keys && !typing;
    // Its letter is taken as well, or it would be typed into the box it opens.
    let pressed = |ui: &Ui, key| {
        keys && ui.input_mut(|i| {
            let hit = i.consume_key(Modifiers::NONE, key);
            if hit {
                i.events.retain(|e| !matches!(e, egui::Event::Text(_)));
            }
            hit
        })
    };

    let headline = headline(&cards);
    let words: Vec<String> = state.filter.to_lowercase().split_whitespace().map(str::to_string).collect();
    cards.retain(|c| c.matches(&words));
    // Within a section, the order of the tabs.
    cards.sort_by_cached_key(|c| (state.section(c).0, c.tab, c.pane));
    state.steady.retain(|id, _| cards.iter().any(|c| c.request() == Some(id)));

    let arrows = [(Key::ArrowLeft, Dir::Left), (Key::ArrowRight, Dir::Right), (Key::ArrowUp, Dir::Up), (Key::ArrowDown, Dir::Down)];
    let step = arrows.into_iter().find(|(k, _)| pressed(ui, *k)).map(|(_, d)| d);
    let enter = pressed(ui, Key::Enter);
    let picked = state.pick.and_then(|key| cards.iter().position(|c| c.key() == key));
    let digits = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6];
    let digit = picked.and_then(|_| digits.iter().position(|k| pressed(ui, *k)));
    if let Some(card) = picked.map(|k| &cards[k]) {
        if card.replies() && pressed(ui, Key::R) {
            state.reply = Some((card.key(), String::new()));
            ui.memory_mut(|m| m.request_focus(reply_id));
        }
        if card.session.is_some() && pressed(ui, Key::P) {
            state.toggle_pin(card);
            action = Some(Action::Save);
        }
    }
    if pressed(ui, Key::Slash) {
        ui.memory_mut(|m| m.request_focus(filter_id));
    }
    if pressed(ui, Key::N) {
        ui.memory_mut(|m| m.request_focus(compose_id));
    }
    let moved_id = egui::Id::unique("home_moved");
    let moved: bool = ui.data_mut(|d| d.remove_temp(moved_id)).unwrap_or(false);

    ui.spacing_mut().item_spacing.y = 0.0;
    let full = ui.available_width();
    let width = (full - 32.0).clamp(120.0, 1160.0);
    let left = ui.max_rect().left() + ((full - width) / 2.0).max(0.0);
    let row = |ui: &mut Ui, h: f32| {
        let (line, _) = ui.allocate_exact_size(vec2(full, h), Sense::hover());
        Rect::from_min_size(pos2(left, line.top()), vec2(width, h))
    };

    // The headline, with the filter and the grouping beside it or below.
    row(ui, 18.0);
    let wide = width >= 760.0;
    let mut line = row(ui, 34.0);
    let room = if wide { width - 330.0 } else { width };
    let text = fit(ui, &headline, theme::ui_bold(20.0), mix(th.text, Color32::WHITE, 0.7), room, 1);
    ui.painter().galley(pos2(left, line.center().y - text.size().y / 2.0), text, th.text);
    if !wide {
        line = row(ui, 36.0);
    }
    let group = Rect::from_min_max(pos2(line.right() - 104.0, line.top() + 3.0), pos2(line.right(), line.top() + 31.0));
    let name = if state.by_tab { "By project" } else { "By status" };
    if chip(ui, group, egui::Id::unique("home_group"), name, th.dim, true, true).on_hover_text("Group the cards by status or by project").clicked() {
        state.by_tab = !state.by_tab;
        action = Some(Action::Save);
    }
    let filter_w = (width - 114.0).min(200.0);
    let rect = Rect::from_min_size(pos2(group.left() - GAP - filter_w, line.top() + 3.0), vec2(filter_w, 28.0));
    field(ui, rect, filter_id, &mut state.filter, "Filter   /");

    if !limits.is_empty() {
        let line = row(ui, 26.0);
        let mut x = left;
        for limit in limits {
            let resets = limit.resets.map(|at| format!(" · {}", resets_in(at))).unwrap_or_default();
            let text = ui.painter().layout_no_wrap(format!("{} {:.0}% used{resets}", limit.label, limit.percent), theme::ui_font(11.5), th.dim);
            if x + 46.0 + text.size().x > line.right() {
                break;
            }
            meter(ui, Rect::from_min_size(pos2(x, line.center().y - 2.0), vec2(38.0, 4.0)), limit.percent / 100.0);
            let w = text.size().x;
            ui.painter().galley(pos2(x + 46.0, line.center().y - text.size().y / 2.0), text, th.dim);
            x += 46.0 + w + 22.0;
        }
    }

    // Start something new.
    row(ui, 6.0);
    let line = row(ui, 34.0);
    let target = state.compose_tab.filter(|id| tabs.iter().any(|t| t.0 == *id)).unwrap_or(current);
    let mut chosen = target;
    let pick_w = (width * 0.3).clamp(90.0, 190.0);
    let name = tabs.iter().find(|t| t.0 == target).map(|t| t.1.clone()).unwrap_or_default();
    let mut child = at(ui, Rect::from_min_size(pos2(left, line.top() + 1.0), vec2(pick_w, 30.0)), "compose_tab");
    child.spacing_mut().interact_size.y = 30.0;
    egui::ComboBox::from_id_salt("home_compose_tab").width(pick_w - 8.0).truncate().selected_text(name).show_ui(&mut child, |ui| {
        widgets::ui_text(ui);
        for (id, name) in tabs {
            ui.selectable_value(&mut chosen, *id, name);
        }
    });
    if chosen != target {
        state.compose_tab = Some(chosen);
        ui.memory_mut(|m| m.request_focus(compose_id));
    }
    let rect = Rect::from_min_max(pos2(left + pick_w + 8.0, line.top() + 1.0), pos2(line.right(), line.top() + 31.0));
    let resp = field(ui, rect, compose_id, &mut state.compose, "Start a new Claude here: type a prompt, then Enter   N");
    if entered(ui, &resp) && !state.compose.trim().is_empty() {
        action = Some(Action::Start { tab_id: chosen, text: std::mem::take(&mut state.compose).trim().to_string() });
        ui.memory_mut(|m| m.request_focus(compose_id));
    }
    row(ui, 8.0);

    let mut rects: Vec<(usize, Rect)> = Vec::new();
    egui::ScrollArea::vertical().id_salt("home").auto_shrink([false, false]).show(ui, |ui| {
        let cols = (((width + GAP) / (330.0 + GAP)) as usize).clamp(1, 3);
        let card_w = (width - GAP * (cols - 1) as f32) / cols as f32;
        let heading = |ui: &mut Ui, name: &str, count: usize, color: Color32| {
            let bar = row(ui, 32.0);
            ui.painter().circle_filled(pos2(left + 5.0, bar.center().y), 4.0, color);
            ui.painter().text(pos2(left + 17.0, bar.center().y), Align2::LEFT_CENTER, format!("{name}  {count}"), theme::ui_bold(12.5), mix(th.dim, Color32::WHITE, 0.3));
        };
        let mut from = 0;
        while from < cards.len() {
            let (section, name, color) = state.section(&cards[from]);
            let count = cards[from..].iter().take_while(|c| state.section(c).0 == section).count();
            heading(ui, &name, count, color);
            for first in (from..from + count).step_by(cols) {
                let span = first..(first + cols).min(from + count);
                let sized: Vec<Sized> = span.clone().map(|k| size_card(ui, &cards[k], card_w, state.reply.as_ref().is_some_and(|r| r.0 == cards[k].key()))).collect();
                let h = sized.iter().map(|s| s.height).fold(0.0, f32::max);
                let line = row(ui, h + GAP);
                for (k, sized) in span.zip(sized) {
                    let rect = Rect::from_min_size(pos2(left + (k - first) as f32 * (card_w + GAP), line.top()), vec2(card_w, h));
                    rects.push((k, rect));
                    let here = keys && picked == Some(k);
                    if here && moved {
                        ui.scroll_to_rect(rect.expand(12.0), None);
                    }
                    if ui.is_rect_visible(rect) {
                        let done = draw_card(ui, state, &cards[k], sized, rect, here, digit.filter(|_| here), now, reply_id);
                        action = action.take().or(done);
                    }
                }
            }
            ui.add_space(6.0);
            from += count;
        }
        if cards.is_empty() {
            let line = row(ui, 40.0);
            ui.painter().text(line.left_center(), Align2::LEFT_CENTER, "Nothing matches the filter", theme::ui_font(13.0), th.dim);
        }

        let shown: Vec<&Recent> = recent.iter().filter(|r| {
            let all = format!("{} {} {}", r.past.title, r.past.prompt, r.cwd.display()).to_lowercase();
            words.iter().all(|w| all.contains(w))
        }).take(8).collect();
        if !shown.is_empty() {
            heading(ui, "Recent conversations", shown.len(), th.dim);
            for r in shown {
                let line = row(ui, 30.0);
                let resp = ui.interact(line, egui::Id::unique(("home_recent", &r.past.id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                if resp.hovered() {
                    ui.painter().rect_filled(line, round(6), alpha(Color32::WHITE, 0.05));
                }
                let folder = r.cwd.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let place = fit(ui, &format!("{folder} · {}", ago(r.past.modified)), theme::ui_font(11.5), th.dim, width * 0.45, 1);
                let title = if r.past.title.is_empty() { &r.past.prompt } else { &r.past.title };
                let title = fit(ui, title, theme::ui_font(13.0), mix(th.text, Color32::WHITE, 0.3), width - place.size().x - 44.0, 1);
                ui.painter().galley(pos2(left + 17.0, line.center().y - title.size().y / 2.0), title, th.text);
                ui.painter().galley(pos2(line.right() - 10.0 - place.size().x, line.center().y - place.size().y / 2.0), place, th.dim);
                if resp.on_hover_text(format!("Open it again in {}", r.cwd.display())).clicked() {
                    action = Some(Action::Resume(r.clone()));
                }
            }
        }
        ui.add_space(16.0);
    });

    if let Some(dir) = step {
        // The first press picks the first card.
        let to = picked.map_or((!cards.is_empty()).then_some(0), |k| layout::neighbour(&rects, k, dir).or(Some(k)));
        state.pick = to.map(|k| cards[k].key());
        ui.data_mut(|d| d.insert_temp(moved_id, true));
        ui.ctx().request_repaint();
    }
    if enter {
        action = picked.or((!cards.is_empty()).then_some(0)).map(|k| Action::Open { tab: cards[k].tab, pane: cards[k].pane });
    }
    // Keep the times, git and the limits up to date.
    let secs = if cards.iter().any(|c| c.kind == Kind::Working) { 1 } else { 15 };
    ui.ctx().request_repaint_after(std::time::Duration::from_secs(secs));
    action
}

#[allow(clippy::too_many_arguments)]
fn draw_card(ui: &mut Ui, state: &mut State, card: &Card, sized: Sized, rect: Rect, picked: bool, digit: Option<usize>, now: f64, reply_id: egui::Id) -> Option<Action> {
    let th = theme::cur();
    let (key, color) = (card.key(), card.kind.color());
    let id = |part: &str, n: usize| egui::Id::unique(("home_card", key, part, n));
    let mut action = None;
    let resp = ui.interact(rect, id("card", 0), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let over = ui.rect_contains_pointer(rect);
    let lit = if over || picked { 1.0 } else { 0.0 };
    let outer = ui.clip_rect();
    ui.set_clip_rect(rect.intersect(outer));
    let radius = round(th.radius.min(10));
    ui.painter().rect_filled(rect, radius, mix(th.pane_bg, Color32::WHITE, 0.03 + 0.03 * lit));
    let edge = match card.kind {
        Kind::NeedsYou | Kind::Finished | Kind::Working => mix(th.border, color, 0.6),
        _ => th.border,
    };
    let edge = if picked { Stroke::new(2.0, th.focus) } else { Stroke::new(1.0, mix(edge, Color32::WHITE, 0.2 * lit)) };
    ui.painter().rect_stroke(rect, radius, edge, egui::StrokeKind::Inside);
    let inner = rect.shrink2(vec2(14.0, 11.0));

    let status = fit(ui, &card.status, theme::ui_font(11.5), color, inner.width() * 0.5, 1);
    let status_w = status.size().x;
    let title = fit(ui, &card.title, theme::ui_bold(13.5), mix(th.text, Color32::WHITE, 0.6), inner.width() - status_w - 12.0, 1);
    let mid = inner.top() + 9.0;
    ui.painter().galley(pos2(inner.right() - status_w, mid - status.size().y / 2.0), status, color);
    ui.painter().galley(pos2(inner.left(), mid - title.size().y / 2.0), title, th.text);

    let mid = inner.top() + 29.0;
    let mut right = inner.right();
    if let Some((used, max)) = card.context.filter(|c| c.1 > 0) {
        let part = used as f32 / max as f32;
        let text = ui.painter().layout_no_wrap(format!("{:.0}%", part * 100.0), theme::ui_font(11.5), th.dim);
        let x = right - text.size().x;
        ui.painter().galley(pos2(x, mid - text.size().y / 2.0), text, th.dim);
        let bar = Rect::from_min_size(pos2(x - 46.0, mid - 2.0), vec2(40.0, 4.0));
        meter(ui, bar, part);
        let hit = Rect::from_min_max(pos2(bar.left(), mid - 8.0), pos2(right, mid + 8.0));
        ui.interact(hit, id("context", 0), Sense::hover()).on_hover_text(format!("{}k of {}k tokens of context used", used / 1000, max / 1000));
        right = bar.left() - 8.0;
    }
    ui.painter().circle_filled(pos2(inner.left() + 4.0, mid), 3.5, mix(card.tab_color, Color32::WHITE, 0.2));
    let place = if card.model.is_empty() { card.place.clone() } else { format!("{} · {}", card.place, card.model) };
    let place = fit(ui, &place, theme::ui_font(11.5), th.dim, right - inner.left() - 14.0, 1);
    ui.painter().galley(pos2(inner.left() + 14.0, mid - place.size().y / 2.0), place, th.dim);

    let mut y = rect.top() + TOP;
    let detail_h = sized.detail.size().y.max(32.0);
    ui.painter().galley(pos2(inner.left(), y), sized.detail, th.text);
    y += detail_h + 8.0;

    if let Some(request) = card.request().filter(|_| !sized.choices.is_empty()) {
        let spot = pos2(inner.left(), y);
        let held = state.steady.entry(request.to_string()).or_insert((spot, now));
        if held.0.distance(spot) > 1.0 {
            *held = (spot, now);
        }
        let ready = now - held.1 >= SETTLE;
        if !ready {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(SETTLE));
        }
        let stacked = matches!(card.ask, Ask::Question { .. });
        let each = (inner.width() - 6.0 * (sized.choices.len() - 1) as f32) / sized.choices.len() as f32;
        for (n, (label, choice)) in sized.choices.iter().enumerate() {
            let spot = if stacked { Rect::from_min_size(pos2(inner.left(), y + n as f32 * (CHOICE_H + 4.0)), vec2(inner.width(), CHOICE_H)) } else { Rect::from_min_size(pos2(inner.left() + n as f32 * (each + 6.0), y), vec2(each, CHOICE_H)) };
            let tint = match choice {
                Choice::Option(_) => th.info,
                Choice::Allow | Choice::Always => th.green,
                Choice::Deny => th.red,
            };
            let mut hit = chip(ui, spot, egui::Id::unique(("home_choice", request, n)), label, tint, !stacked, ready);
            match (&card.ask, choice) {
                (Ask::Question { options, .. }, Choice::Option(k)) if !options[*k].1.is_empty() => hit = hit.on_hover_text(&options[*k].1),
                (_, Choice::Always) => hit = hit.on_hover_text("Allow it, and don't ask again for this"),
                _ => {}
            }
            if ready && (hit.clicked() || digit == Some(n)) {
                action = Some(Action::Answer { tab: card.tab, pane: card.pane, request: request.to_string(), choice: *choice });
            }
        }
    }

    // The bottom line: git on the left, the card's own buttons on the right.
    let replying = state.reply.as_ref().is_some_and(|r| r.0 == key);
    let mut foot = Rect::from_min_max(pos2(inner.left(), rect.bottom() - 29.0), pos2(inner.right(), rect.bottom() - 7.0));
    if replying {
        foot = foot.translate(vec2(0.0, -REPLY_H));
    }
    let mut right = foot.right();
    let mut button = |ui: &mut Ui, n: usize, text: &str, w: f32| {
        let spot = Rect::from_min_max(pos2(right - w, foot.top()), pos2(right, foot.bottom()));
        right -= w + 6.0;
        chip(ui, spot, id("button", n), text, th.dim, true, true)
    };
    let pinned = state.pinned(card);
    if card.session.is_some() && (lit > 0.0 || pinned) && button(ui, 0, if pinned { "Unpin" } else { "Pin" }, 52.0).on_hover_text("Keep it at the top   P").clicked() {
        state.toggle_pin(card);
        action = Some(Action::Save);
    }
    if card.replies() && !replying && lit > 0.0 && button(ui, 1, "Reply", 52.0).on_hover_text("Write to it from here   R").clicked() {
        state.reply = Some((key, String::new()));
        ui.memory_mut(|m| m.request_focus(reply_id));
    }
    if card.kind == Kind::NeedsYou && sized.choices.is_empty() && button(ui, 2, "Open to answer", 110.0).clicked() {
        action = Some(Action::Open { tab: card.tab, pane: card.pane });
    }
    if let Some(repo) = &card.repo {
        let mut x = foot.left();
        let mut part = |ui: &Ui, text: &str, color: Color32| {
            let text = fit(ui, text, theme::ui_font(11.5), color, right - x - 4.0, 1);
            let spot = Rect::from_min_size(pos2(x, foot.center().y - text.size().y / 2.0), text.size());
            if right - x > 24.0 {
                ui.painter().galley(spot.min, text, color);
                x = spot.right() + 9.0;
                return Some(spot);
            }
            None
        };
        if let Some(pr) = &repo.pr {
            let (color, what) = match pr.state {
                PrState::Passing => (th.green, "checks passed"),
                PrState::Waiting => (th.attention, "waiting for checks or review"),
                PrState::Failing => (th.red, "checks failed or changes requested"),
                PrState::Merged => (th.focus, "merged"),
                PrState::Draft => (th.dim, "draft"),
                PrState::Closed => (th.dim, "closed"),
            };
            if let Some(spot) = part(ui, &format!("PR #{}", pr.number), color) {
                let hit = ui.interact(spot.expand(3.0), id("pr", 0), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("Pull request #{}: {what}\nClick to open it", pr.number));
                if hit.clicked() {
                    action = Some(Action::Browse(pr.url.clone()));
                }
            }
        }
        if repo.files > 0 {
            part(ui, &format!("{} file{}", repo.files, if repo.files == 1 { "" } else { "s" }), mix(th.dim, Color32::WHITE, 0.2));
            if repo.added > 0 {
                part(ui, &format!("+{}", repo.added), th.green);
            }
            if repo.removed > 0 {
                part(ui, &format!("−{}", repo.removed), th.red);
            }
        }
        part(ui, &repo.branch, th.dim);
    }

    if replying {
        let spot = Rect::from_min_size(pos2(inner.left(), rect.bottom() - 11.0 - 28.0), vec2(inner.width(), 28.0));
        let hint = match card.kind {
            Kind::NeedsYou => "Your own answer, then Enter",
            Kind::Working => "Queue a message, then Enter",
            _ => "Reply, then Enter",
        };
        if let Some((_, text)) = state.reply.as_mut() {
            let box_ = field(ui, spot, reply_id, text, hint);
            if entered(ui, &box_) && !text.trim().is_empty() {
                action = Some(Action::Reply { tab: card.tab, pane: card.pane, request: card.request().map(str::to_string), text: text.trim().to_string() });
                state.reply = None;
            }
        }
    }
    ui.set_clip_rect(outer);
    // The buttons are on top of the card, so a click on one is not a click on it.
    if resp.clicked() && action.is_none() {
        action = Some(Action::Open { tab: card.tab, pane: card.pane });
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::PermissionRequest;
    use serde_json::json;
    use std::path::Path;

    #[test]
    fn a_session_is_described_by_what_it_is_doing() {
        let ctx = egui::Context::default();
        let mut s = Session::blank(Path::new("."), None, &ctx);
        s.status = Status::Idle;
        s.entries.push(Entry::User { text: "\nfix the login page\nplease".into(), images: Vec::new() });
        s.entries.push(Entry::Text { text: "## Done\n\n**The login page** works, see `login.rs`.".into(), files: Vec::new() });
        let c = card_of(&s);
        assert_eq!((c.kind, c.title.as_str(), c.detail.as_str()), (Kind::Ready, "fix the login page", "Done The login page works, see login.rs."));
        s.unseen = true;
        assert_eq!(card_of(&s).kind, Kind::Finished);

        s.status = Status::Busy;
        s.entries.push(Entry::Tool { id: "t".into(), name: "Bash".into(), input: json!({"command": "cargo test"}), result: None, children: Vec::new() });
        s.tool_started.insert("t".into(), std::time::Instant::now());
        let c = card_of(&s);
        assert_eq!((c.kind, c.detail.as_str()), (Kind::Working, "Bash: cargo test"));

        // Waiting for an answer comes before everything else.
        s.pending.push_back(PermissionRequest { request_id: "r".into(), tool_name: "Bash".into(), input: json!({"command": "rm old.txt"}), suggestions: serde_json::Value::Null, tool_use_id: None, elicit: None });
        let c = card_of(&s);
        assert_eq!((c.kind, c.status.as_str(), c.detail.as_str()), (Kind::NeedsYou, "asks permission", "Bash: rm old.txt"));
        assert_eq!(c.ask, Ask::Permission { request: "r".into(), always: false });
    }

    #[test]
    fn a_permission_shows_everything_it_would_allow() {
        let (_, detail, _) = asked("r", "Bash", &json!({"command": "ls\nrm -rf build", "description": "list", "run_in_background": true}), true);
        assert_eq!(detail, "Bash: ls\nrm -rf build {\"run_in_background\":true}");
        // Edits and plans have to be read in the session.
        assert_eq!(asked("r", "Write", &json!({"file_path": "a", "content": "b"}), true).2, Ask::Review);
        assert_eq!(asked("r", "ExitPlanMode", &json!({"plan": "# Do it"}), true).2, Ask::Review);
        let question = |multi: bool| json!({"questions": [{"question": "Which?", "multiSelect": multi, "options": [{"label": "A", "description": "first"}, {"label": "B"}]}]});
        assert_eq!(asked("r", "AskUserQuestion", &question(false), false).2, Ask::Question { request: "r".into(), options: vec![("A".into(), "first".into()), ("B".into(), String::new())] });
        assert_eq!(asked("r", "AskUserQuestion", &question(true), false).2, Ask::Review);
    }

    fn card(tab: usize, kind: Kind) -> Card {
        Card { tab, tab_id: 100 + tab as u64, tab_name: format!("project {tab}"), session: Some(format!("s{tab}")), title: format!("tab {tab}"), detail: "words ".repeat(80), ..Card::empty(kind) }
    }

    struct Screen {
        ctx: egui::Context,
        state: State,
        time: f64,
        command: String,
    }

    impl Screen {
        fn new() -> Self {
            let ctx = egui::Context::default();
            crate::fonts::install(&ctx, crate::fonts::Font::Cascadia);
            let mut s = Self { ctx, state: State::default(), time: 0.0, command: "rm old.txt".into() };
            for _ in 0..4 {
                s.frame(vec![]);
            }
            s
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> Option<Action> {
            self.time += 0.2;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 900.0))), time: Some(self.time), events, ..Default::default() };
            let mut action = None;
            let tabs = [(100, "project 0".to_string()), (101, "project 1".to_string())];
            let mut out = self.ctx.run_ui(input, |ui| {
                let mut asking = card(2, Kind::NeedsYou);
                asking.detail = self.command.clone();
                asking.ask = Ask::Permission { request: "r".into(), always: false };
                let cards = vec![card(0, Kind::Ready), card(1, Kind::Working), asking, card(3, Kind::Ready)];
                let done = super::ui(ui, &mut self.state, View { cards, tabs: &tabs, current: 100, recent: &[], limits: &[], keys: true });
                action = action.take().or(done);
            });
            out.textures_delta.clear();
            action
        }

        fn key(&mut self, key: Key) -> Option<Action> {
            self.frame(vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }])
        }

        fn text(&mut self, text: &str) {
            self.frame(vec![egui::Event::Text(text.into())]);
        }

        fn click(&mut self, id: egui::Id) -> Option<Action> {
            let at = self.ctx.read_response(id).expect("it is shown").rect.center();
            let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
            self.frame(vec![egui::Event::PointerMoved(at)]);
            assert!(self.frame(vec![button(true)]).is_none());
            self.frame(vec![button(false)])
        }
    }

    #[test]
    fn the_keyboard_opens_a_card() {
        let mut s = Screen::new();
        // With nothing picked, Enter opens the first: the one that needs input.
        assert!(matches!(s.key(Key::Enter), Some(Action::Open { tab: 2, pane: 0 })));
        for k in [Key::ArrowDown, Key::ArrowDown, Key::ArrowDown, Key::ArrowRight] {
            s.key(k);
        }
        assert_eq!(s.state.pick, Some((103, 0)));
        assert!(matches!(s.key(Key::Enter), Some(Action::Open { tab: 3, pane: 0 })));
    }

    #[test]
    fn a_click_opens_the_card_under_it() {
        let mut s = Screen::new();
        assert!(matches!(s.click(egui::Id::unique(("home_card", (101u64, 0usize), "card", 0usize))), Some(Action::Open { tab: 1, pane: 0 })));
    }

    #[test]
    fn a_permission_is_answered_only_when_all_of_it_can_be_read() {
        let deny = egui::Id::unique(("home_choice", "r", 1usize));
        let mut s = Screen::new();
        match s.click(deny) {
            Some(Action::Answer { tab: 2, request, choice: Choice::Deny, .. }) => assert_eq!(request, "r"),
            _ => panic!("the button answers"),
        }
        let mut s = Screen::new();
        s.key(Key::ArrowDown);
        assert!(matches!(s.key(Key::Num1), Some(Action::Answer { choice: Choice::Allow, .. })));
        // A long one has no buttons, and the number keys do nothing.
        s.command = "echo one && ".repeat(200);
        s.frame(vec![]);
        s.frame(vec![]);
        assert!(s.key(Key::Num1).is_none());
        assert!(s.ctx.read_response(deny).is_none());
    }

    #[test]
    fn a_request_that_just_moved_can_not_be_answered_yet() {
        let mut s = Screen::new();
        s.key(Key::ArrowDown);
        // The same command on another line pushes the buttons down.
        s.command = "a\nb\nc\nd".into();
        assert!(s.key(Key::Num1).is_none());
        for _ in 0..3 {
            s.frame(vec![]);
        }
        assert!(s.key(Key::Num1).is_some());
    }

    #[test]
    fn replies_and_prompts_are_typed_here() {
        let mut s = Screen::new();
        s.state.pick = Some((101, 0));
        s.frame(vec![egui::Event::Key { key: Key::R, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }, egui::Event::Text("r".into())]);
        s.text("carry on");
        match s.key(Key::Enter) {
            Some(Action::Reply { tab: 1, text, .. }) => assert_eq!(text, "carry on"),
            _ => panic!("the reply is sent"),
        }
        s.frame(vec![]);
        s.key(Key::N);
        s.text("new idea");
        match s.key(Key::Enter) {
            Some(Action::Start { tab_id: 100, text }) => assert_eq!(text, "new idea"),
            _ => panic!("a session is started"),
        }
    }

    #[test]
    fn pins_and_the_filter_change_what_comes_first() {
        let mut s = Screen::new();
        s.state.pick = Some((103, 0));
        assert!(matches!(s.key(Key::P), Some(Action::Save)));
        s.state.pick = None;
        assert!(matches!(s.key(Key::Enter), Some(Action::Open { tab: 3, .. })));
        s.key(Key::Slash);
        s.text("tab 1");
        s.key(Key::Enter);
        s.frame(vec![]);
        assert!(matches!(s.key(Key::Enter), Some(Action::Open { tab: 1, .. })));
        s.key(Key::Escape);
        assert!(s.state.filter.is_empty());
    }
}
