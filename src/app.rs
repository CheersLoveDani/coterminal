use crate::feed;
use crate::footer::{self, FooterAction, FooterCtx, InputState};
use crate::icons;
use crate::keys::{self, Action, Chord};
use crate::theme::Tabs;
use crate::widgets::{self, Glyph};
use crate::layout::{self, Dir, Layout, Preset, Split, Zone};
use crate::session::{Entry, Img, Session, Status, media_for_path, transcript_exists};
use crate::theme::{self, accent, dim, gray};
use crate::view::{self, ImageRef};
use egui::{Align2, Color32, CornerRadius, FontId, Frame, Key, Margin, Modifiers, Rect, RichText, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2};
use egui_commonmark::CommonMarkCache;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const SKIP_FLAG: &str = "--dangerously-skip-permissions";
const PALETTE: [[u8; 3]; 7] = [
    [0x2e, 0x7d, 0x32],
    [0x15, 0x65, 0xc0],
    [0x6a, 0x1b, 0x9a],
    [0x00, 0x83, 0x8f],
    [0xc6, 0x28, 0x28],
    [0xef, 0x6c, 0x00],
    [0xad, 0x14, 0x57],
];
const PANE_LABELS: [&str; 4] = ["p1", "p2", "p4", "p3"];
const START_MODES: [(&str, &str); 4] = [("", "Ask before acting (default)"), ("acceptEdits", "Accept edits"), ("plan", "Plan mode"), ("auto", "Auto mode")];
const MODEL_CHOICES: [&str; 5] = ["", "opus", "sonnet", "haiku", "fable"];

fn pane_label(i: usize) -> String {
    PANE_LABELS.get(i).map(|s| s.to_string()).unwrap_or_else(|| format!("p{}", i + 1))
}

/// How new Claudes are started. Tabs can override each part.
#[derive(Serialize, Deserialize, Clone, PartialEq, Default)]
struct Launch {
    #[serde(default)]
    skip_permissions: bool,
    #[serde(default)]
    permission_mode: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    extra: String,
}

impl Launch {
    /// Older state files only had a flat argument list.
    fn from_legacy(args: &[String]) -> Self {
        let extra: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != SKIP_FLAG).collect();
        Self { skip_permissions: args.iter().any(|a| a == SKIP_FLAG), extra: join_args(&extra), ..Default::default() }
    }

    fn args(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.skip_permissions {
            out.push(SKIP_FLAG.to_string());
        } else if !self.permission_mode.is_empty() {
            out.extend(["--permission-mode".to_string(), self.permission_mode.clone()]);
        }
        if !self.model.trim().is_empty() {
            out.extend(["--model".to_string(), self.model.trim().to_string()]);
        }
        out.extend(split_args(&self.extra));
        out
    }

    fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.skip_permissions {
            parts.push("skips permission prompts".to_string());
        } else if let Some((_, label)) = START_MODES.iter().find(|(m, _)| *m == self.permission_mode && !m.is_empty()) {
            parts.push(label.to_lowercase());
        } else {
            parts.push("asks before acting".to_string());
        }
        if !self.model.trim().is_empty() {
            parts.push(format!("model {}", self.model.trim()));
        }
        if !self.extra.trim().is_empty() {
            parts.push(self.extra.trim().to_string());
        }
        parts.join(" · ")
    }
}

fn join_args(args: &[&str]) -> String {
    args.iter().map(|a| if a.contains(' ') { format!("\"{a}\"") } else { a.to_string() }).collect::<Vec<_>>().join(" ")
}

/// Splits on whitespace, keeping "double quoted" stretches together.
fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for ch in s.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

#[derive(Serialize, Deserialize, Clone)]
struct TabConfig {
    id: u64,
    name: String,
    color: [u8; 3],
    cwd: PathBuf,
    sessions: Vec<Option<String>>,
    #[serde(default)]
    history: Vec<String>,
    #[serde(default)]
    args: String,
    #[serde(default)]
    layout: Layout,
    /// None follows the app-wide setting.
    #[serde(default)]
    skip_permissions: Option<bool>,
    #[serde(default)]
    permission_mode: Option<String>,
    #[serde(default)]
    model: String,
    /// Shown in a window of its own instead of the main one.
    #[serde(default)]
    detached: bool,
    /// Where its own window was last: x, y, width, height.
    #[serde(default)]
    window: Option<[f32; 4]>,
}

/// Drop feedback drawn in the window under the mouse while a pane is dragged in from another.
#[derive(Clone, Copy)]
struct CrossHint {
    /// 0 for the main window, otherwise the detached tab's id.
    key: u64,
    rect: Rect,
    text: &'static str,
    ok: bool,
}

#[derive(Clone, Copy)]
struct Cross {
    dst: usize,
    at: Option<(usize, Zone)>,
    new_tab: bool,
    hint: CrossHint,
}

/// `--preview-working` draws the working line on every pane, to look at it without running Claude.
fn preview_working() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::args().any(|a| a == "--preview-working"))
}

fn detached_title(tab: &str) -> String {
    format!("{tab} · Coterminal")
}

fn detached_id(tab: u64) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("tab", tab))
}

/// Where a dragged pane lands on the tab strip.
#[derive(Clone, Copy)]
enum TabDrop {
    Onto(usize),
    New,
}

#[derive(Serialize, Deserialize)]
struct Config {
    tabs: Vec<TabConfig>,
    active: usize,
    /// Kept so older builds can still read the file; `launch` is what this build uses.
    claude_args: Vec<String>,
    #[serde(default)]
    launch: Option<Launch>,
    #[serde(default)]
    theme: String,
    #[serde(default = "yes")]
    flash_taskbar: bool,
    #[serde(default = "yes")]
    highlight_attention: bool,
    #[serde(default = "yes")]
    animations: bool,
    #[serde(default = "yes")]
    ambient: bool,
    #[serde(default = "default_zoom")]
    zoom: f32,
    /// Shortcut overrides by action id, e.g. "split_pane": "Ctrl+Shift+D".
    #[serde(default)]
    keys: std::collections::HashMap<String, String>,
    /// How many panes a new tab opens with.
    #[serde(default = "one")]
    default_panes: usize,
    /// Start Claude in a new pane straight away instead of waiting for Enter.
    #[serde(default = "yes")]
    auto_start: bool,
    /// Download new releases in the background and offer a restart.
    #[serde(default = "yes")]
    auto_update: bool,
}

fn one() -> usize {
    1
}

const ZOOM_RANGE: std::ops::RangeInclusive<f32> = 0.7..=2.5;

fn default_zoom() -> f32 {
    1.15
}

fn yes() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Self { tabs: Vec::new(), active: 0, claude_args: Vec::new(), launch: None, theme: String::new(), flash_taskbar: true, highlight_attention: true, animations: true, ambient: true, zoom: default_zoom(), keys: Default::default(), default_panes: 1, auto_start: true, auto_update: true }
    }
}

fn new_tab_config(cwd: &std::path::Path, index: usize, panes: usize) -> TabConfig {
    let panes = panes.clamp(1, layout::MAX_PANES);
    TabConfig {
        id: rand_id(),
        name: cwd.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Claude".into()),
        color: PALETTE[index % PALETTE.len()],
        cwd: cwd.to_path_buf(),
        sessions: vec![None; panes],
        history: Vec::new(),
        args: String::new(),
        layout: Layout::grid(panes),
        skip_permissions: None,
        permission_mode: None,
        model: String::new(),
        detached: false,
        window: None,
    }
}

fn rand_id() -> u64 {
    uuid::Uuid::new_v4().as_u64_pair().0
}

pub fn config_path() -> PathBuf {
    // CLAUDE_GRID_CONFIG is the name from before the app was renamed.
    for var in ["COTERMINAL_CONFIG", "CLAUDE_GRID_CONFIG"] {
        if let Some(p) = std::env::var_os(var) {
            return PathBuf::from(p);
        }
    }
    let base = dirs::config_dir().unwrap_or_default();
    let path = base.join("coterminal").join("state.json");
    // Carry settings over from the old name the first time.
    let old = base.join("claude-grid").join("state.json");
    if !path.exists() && old.exists() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::copy(&old, &path);
    }
    path
}

#[derive(Default)]
struct Pane {
    session: Option<Session>,
    inp: InputState,
    popup: Option<Badge>,
    attachments: Vec<(Img, &'static str)>,
    md: CommonMarkCache,
    saved_id: Option<String>,
    jump: Option<view::Jump>,
    heights: view::HeightCache,
    derived: Option<Derived>,
    seen_sends: u64,
}

struct Derived {
    key: (u64, usize, Status),
    built: std::time::Instant,
    agents: Vec<AgentInfo>,
    artifacts: Vec<(String, String)>,
    feed: Vec<feed::FeedItem>,
}

struct Tab {
    cfg: TabConfig,
    panes: Vec<Pane>,
    focused: usize,
    zoomed: Option<usize>,
    recent: Option<std::sync::Arc<std::sync::Mutex<Option<Vec<crate::session::PastSession>>>>>,
    recent_at: Option<std::time::Instant>,
}

impl Tab {
    fn new(mut cfg: TabConfig) -> Self {
        let count = if cfg.sessions.is_empty() { 4 } else { cfg.sessions.len().min(layout::MAX_PANES) };
        let panes: Vec<Pane> = (0..count)
            .map(|i| Pane {
                saved_id: cfg.sessions.get(i).cloned().flatten().filter(|id| transcript_exists(id)),
                ..Default::default()
            })
            .collect();
        if !cfg.layout.valid(count) {
            cfg.layout = Layout::grid(count);
        }
        Self { cfg, panes, focused: 0, zoomed: None, recent: None, recent_at: None }
    }

    fn launch(&self, global: &Launch) -> Launch {
        let skip = self.cfg.skip_permissions.unwrap_or(global.skip_permissions);
        Launch {
            skip_permissions: skip,
            permission_mode: self.cfg.permission_mode.clone().unwrap_or_else(|| global.permission_mode.clone()),
            model: if self.cfg.model.trim().is_empty() { global.model.clone() } else { self.cfg.model.clone() },
            extra: [global.extra.trim(), self.cfg.args.trim()].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" "),
        }
    }

    /// Add a pane beside `at`, on the side with more room.
    fn split_pane(&mut self, at: usize, wide: bool) -> bool {
        if self.panes.len() >= layout::MAX_PANES || at >= self.panes.len() {
            return false;
        }
        self.panes.push(Pane::default());
        let new = self.panes.len() - 1;
        self.cfg.layout.add(new);
        self.cfg.layout.move_to(new, at, if wide { Zone::Right } else { Zone::Below });
        if !self.cfg.layout.valid(self.panes.len()) {
            self.cfg.layout = Layout::grid(self.panes.len());
        }
        self.focused = new;
        self.zoomed = None;
        true
    }

    fn remove_pane(&mut self, i: usize) {
        if self.panes.len() <= 1 || i >= self.panes.len() {
            return;
        }
        if let Some(mut s) = self.take_pane(i).session.take() {
            s.kill();
        }
    }

    /// Lift a pane out, Claude and all. A tab's only pane is swapped for an empty one.
    fn take_pane(&mut self, i: usize) -> Pane {
        if self.panes.len() <= 1 {
            return std::mem::take(&mut self.panes[0]);
        }
        let pane = self.panes.remove(i);
        self.cfg.layout.remove(i);
        if !self.cfg.layout.valid(self.panes.len()) {
            self.cfg.layout = Layout::grid(self.panes.len());
        }
        self.zoomed = None;
        if self.focused > i || self.focused >= self.panes.len() {
            self.focused = self.focused.saturating_sub(1);
        }
        pane
    }

    /// Switch to a preset arrangement. Idle panes are dropped to fit; running Claudes are never closed.
    fn apply_preset(&mut self, preset: Preset) {
        let want = preset.panes();
        while self.panes.len() < want {
            self.panes.push(Pane::default());
        }
        while self.panes.len() > want {
            let Some(idle) = self.panes.iter().rposition(|p| p.session.is_none()) else { break };
            self.panes.remove(idle);
        }
        self.cfg.layout = if self.panes.len() == want { preset.build() } else { Layout::grid(self.panes.len()) };
        self.zoomed = None;
        self.focused = self.focused.min(self.panes.len() - 1);
    }

    fn attention(&self) -> Attn {
        self.panes.iter().map(|p| p.session.as_ref().map_or(Attn::None, attn_of)).max().unwrap_or(Attn::None)
    }

    fn recent_sessions(&mut self, ctx: &egui::Context) -> Option<Vec<crate::session::PastSession>> {
        let stale = self.recent_at.is_none_or(|t| t.elapsed().as_secs() > 20);
        if stale {
            let slot = std::sync::Arc::new(std::sync::Mutex::new(None));
            let keep = self.recent.as_ref().and_then(|r| r.lock().unwrap().clone());
            *slot.lock().unwrap() = keep;
            let (cwd, ctx, s2) = (self.cfg.cwd.clone(), ctx.clone(), slot.clone());
            std::thread::spawn(move || {
                let list = crate::session::list_sessions(&cwd, 30);
                *s2.lock().unwrap() = Some(list);
                ctx.request_repaint();
            });
            self.recent = Some(slot);
            self.recent_at = Some(std::time::Instant::now());
        }
        self.recent.as_ref()?.lock().unwrap().clone()
    }

    fn busy(&self) -> bool {
        self.panes.iter().any(|p| p.session.as_ref().is_some_and(|s| s.status == Status::Busy))
    }

    fn unseen(&self) -> bool {
        self.panes.iter().any(|p| p.session.as_ref().is_some_and(|s| s.unseen))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Badge {
    Agents,
    Artifacts,
    Feed,
}

/// What a pane is waiting on, most urgent last.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Attn {
    None,
    /// Claude finished and nobody has looked yet.
    Done,
    /// Claude is blocked on a permission, plan or question.
    Input,
}

fn attn_of(s: &Session) -> Attn {
    if !s.pending.is_empty() {
        Attn::Input
    } else if s.unseen {
        Attn::Done
    } else {
        Attn::None
    }
}

/// 0..1, a slow breathing pulse.
fn pulse(ctx: &egui::Context) -> f32 {
    let t = ctx.input(|i| i.time);
    (0.5 + 0.5 * (t * 3.6).sin()) as f32
}

enum PaneAction {
    Focus,
    ResumeId(String),
    Start { resume: bool },
    ToggleZoom,
    Stop,
    Jump(usize),
    DragStart,
    Remove,
    Split,
}

enum LayoutCmd {
    Split,
    Equalize,
    Preset(Preset),
}

pub struct App {
    tabs: Vec<Tab>,
    active: usize,
    launch: Launch,
    theme: usize,
    flash_taskbar: bool,
    highlight_attention: bool,
    animations: bool,
    ambient: bool,
    zoom: f32,
    default_panes: usize,
    auto_start: bool,
    auto_update: bool,
    updater: crate::update::Updater,
    /// Panes (tab id, pane index) to reopen after restarting into a new build.
    reopen: Vec<(u64, usize)>,
    /// Restart was clicked while Claudes were working; a second click within a few seconds goes ahead.
    restart_armed: Option<std::time::Instant>,
    restart_now: bool,
    /// A tab that was just created and whose panes should start Claude.
    start_tab: Option<u64>,
    keys: std::collections::HashMap<String, String>,
    binds: Vec<Chord>,
    /// The action whose shortcut is waiting for a key press in Settings.
    capturing: Option<usize>,
    /// Where each pane is drawn right now, easing towards its place in the layout.
    anim: std::collections::HashMap<(u64, usize), Rect>,
    last_area: Option<Rect>,
    splitting: bool,
    prefs_open: bool,
    /// The pane being dragged to a new spot.
    drag: Option<usize>,
    /// The tab the dragged pane belongs to.
    drag_tab: u64,
    drop_tab: Option<TabDrop>,
    /// Folders to open, from the command line or from later launches.
    inbox: crate::instance::Inbox,
    /// Whether Explorer's right-click entry is installed; looked up when Settings first shows it.
    explorer_menu: Option<bool>,
    cross: Option<CrossHint>,
    /// The tab the main window shows, kept while a detached window is being drawn.
    main_active: usize,
    /// A tab to bring forward once the current frame's drawing is done.
    goto: Option<usize>,
    /// A detached window being dragged by its title bar.
    window_drag: Option<u64>,
    dock_hint: bool,
    lightbox_owner: u64,
    file_owner: u64,
    prefs_owner: u64,
    /// The geometry each detached window was opened with.
    geom: std::collections::HashMap<u64, Option<[f32; 4]>>,
    /// What each window's taskbar button has been told: the flash and the badge. Key 0 is the main window.
    signalled: std::collections::HashMap<u64, (Attn, Attn)>,
    /// Pane rects and last grid area of each detached window, by tab id.
    views: std::collections::HashMap<u64, (Vec<(usize, Rect)>, Option<Rect>)>,
    pane_rects: Vec<(usize, Rect)>,
    lightbox: Option<ImageRef>,
    file_view: Option<view::FileView>,
    focus_input: bool,
    renaming: Option<(usize, String)>,
    settings: Option<(usize, TabConfig)>,
    dirty: bool,
    click_refocus: bool,
    autostart: Option<String>,
    /// --resume-last: reopen the first pane's last conversation at startup without sending anything.
    autoresume: bool,
    transcript_rects: Vec<Rect>,
}

impl App {
    pub fn new(ctx: &egui::Context) -> Self {
        let cfg: Config = std::fs::read_to_string(config_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let launch = cfg.launch.clone().unwrap_or_else(|| Launch::from_legacy(&cfg.claude_args));
        let theme = theme::index_of(&cfg.theme);
        theme::set(theme, ctx);
        let zoom = if cfg.zoom.is_finite() { cfg.zoom.clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end()) } else { default_zoom() };
        ctx.set_zoom_factor(zoom);
        let tabs: Vec<Tab> = cfg.tabs.into_iter().map(Tab::new).collect();
        let active = cfg.active.min(tabs.len().saturating_sub(1));
        Self {
            tabs,
            active,
            launch,
            theme,
            flash_taskbar: cfg.flash_taskbar,
            highlight_attention: cfg.highlight_attention,
            animations: cfg.animations,
            ambient: cfg.ambient,
            zoom,
            default_panes: cfg.default_panes.clamp(1, layout::MAX_PANES),
            auto_start: cfg.auto_start,
            auto_update: cfg.auto_update,
            updater: crate::update::Updater::start(ctx, cfg.auto_update),
            reopen: crate::update::take_panes(&config_path()),
            restart_armed: None,
            restart_now: false,
            start_tab: None,
            binds: keys::resolve(&cfg.keys),
            keys: cfg.keys,
            capturing: None,
            anim: std::collections::HashMap::new(),
            last_area: None,
            splitting: false,
            prefs_open: std::env::args().any(|a| a == "--settings"),
            drag: None,
            drag_tab: 0,
            drop_tab: None,
            inbox: {
                let inbox = crate::instance::watch(&config_path(), ctx);
                inbox.lock().unwrap().extend(crate::instance::folder_arg());
                inbox
            },
            explorer_menu: None,
            cross: None,
            main_active: 0,
            goto: None,
            window_drag: None,
            dock_hint: false,
            lightbox_owner: 0,
            file_owner: 0,
            prefs_owner: 0,
            geom: Default::default(),
            signalled: Default::default(),
            views: Default::default(),
            pane_rects: Vec::new(),
            lightbox: None,
            file_view: None,
            focus_input: true,
            renaming: None,
            settings: None,
            dirty: false,
            click_refocus: false,
            autostart: std::env::args().skip_while(|a| a != "--prompt").nth(1),
            autoresume: std::env::args().any(|a| a == "--resume-last"),
            transcript_rects: Vec::new(),
        }
    }

    fn save(&mut self) {
        self.save_state(false);
    }

    /// Close this window and open the build that is on disk now, with the same panes running.
    fn restart(&mut self, ctx: &egui::Context) {
        let mut running = Vec::new();
        for tab in &self.tabs {
            for (i, pane) in tab.panes.iter().enumerate() {
                if pane.session.as_ref().is_some_and(|s| s.status != Status::Exited) {
                    running.push((tab.cfg.id, i));
                }
            }
        }
        self.save_state(true);
        crate::update::remember_panes(&config_path(), &running);
        if self.updater.relaunch() {
            ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
        } else {
            crate::update::remember_panes(&config_path(), &[]);
        }
    }

    fn save_state(&mut self, wait: bool) {
        let tabs = self
            .tabs
            .iter()
            .map(|t| TabConfig {
                sessions: t
                    .panes
                    .iter()
                    .map(|p| {
                        p.session
                            .as_ref()
                            .filter(|s| s.entries.iter().any(|e| matches!(e, Entry::User { .. })))
                            .and_then(|s| s.session_id.clone())
                            .or_else(|| p.saved_id.clone())
                    })
                    .collect(),
                ..t.cfg.clone()
            })
            .collect();
        let cfg = Config {
            tabs,
            active: self.active,
            claude_args: self.launch.args(),
            launch: Some(self.launch.clone()),
            theme: theme::THEMES[self.theme].id.to_string(),
            flash_taskbar: self.flash_taskbar,
            highlight_attention: self.highlight_attention,
            animations: self.animations,
            ambient: self.ambient,
            zoom: self.zoom,
            keys: self.keys.clone(),
            default_panes: self.default_panes,
            auto_start: self.auto_start,
            auto_update: self.auto_update,
        };
        self.dirty = false;
        let Ok(json) = serde_json::to_string_pretty(&cfg) else { return };
        write_state(json, wait);
    }

    fn poll_sessions(&mut self, ctx: &egui::Context, minimized: bool) {
        let mut animate = false;
        crate::session::set_in_front(ctx.input(|i| i.raw.viewports.values().any(|v| v.focused != Some(false))));
        // What each window is waiting on, and whether a pane in it finished just now. Key 0 is the main window.
        let mut windows: Vec<(u64, Attn, bool)> = vec![(0, Attn::None, false)];
        for (ti, tab) in self.tabs.iter_mut().enumerate() {
            let key = if tab.cfg.detached { tab.cfg.id } else { 0 };
            let (mut level, mut finished) = (Attn::None, false);
            for (pi, pane) in tab.panes.iter_mut().enumerate() {
                let Some(s) = pane.session.as_mut() else { continue };
                s.set_visible((tab.cfg.detached || (!minimized && ti == self.active)) && tab.zoomed.is_none_or(|z| z == pi));
                let before = s.session_id.clone();
                let was_unseen = s.unseen;
                s.poll();
                finished |= s.unseen && !was_unseen;
                animate |= !s.pending.is_empty() || (theme::cur().glow && (ti == self.active || tab.cfg.detached) && s.status == Status::Busy);
                if s.session_id != before && s.entries.iter().any(|e| matches!(e, Entry::User { .. })) {
                    pane.saved_id = s.session_id.clone();
                    self.dirty = true;
                }
                if (ti == self.active || tab.cfg.detached) && pi == tab.focused {
                    s.unseen = false;
                }
                level = level.max(attn_of(s));
            }
            match windows.iter_mut().find(|w| w.0 == key) {
                Some(w) => *w = (key, w.1.max(level), w.2 || finished),
                None => windows.push((key, level, finished)),
            }
        }
        self.signal_taskbar(ctx, &windows);
        if animate && !minimized && (self.highlight_attention || theme::cur().glow) {
            // The pulse can tick slowly while no window of ours is in front.
            let in_front = ctx.input(|i| i.raw.viewports.values().any(|v| v.focused != Some(false)));
            ctx.request_repaint_after(std::time::Duration::from_millis(if in_front { 50 } else { 150 }));
        }
    }

    /// Flash and badge each window's taskbar button while something in it waits on the user.
    fn signal_taskbar(&mut self, ctx: &egui::Context, windows: &[(u64, Attn, bool)]) {
        self.signalled.retain(|key, _| windows.iter().any(|w| w.0 == *key));
        let th = theme::cur();
        for &(key, level, finished) in windows {
            let id = if key == 0 { egui::ViewportId::ROOT } else { detached_id(key) };
            let away = ctx.input(|i| i.raw.viewports.get(&id).is_some_and(|v| v.focused == Some(false) || v.minimized == Some(true)));
            let (flashed, badged) = self.signalled.entry(key).or_insert((Attn::None, Attn::None));
            let level = if self.flash_taskbar { level } else { Attn::None };
            // The flash: Windows stops it by itself once the window comes to the front.
            let attention = |kind| ctx.send_viewport_cmd_to(id, egui::ViewportCommand::RequestUserAttention(kind));
            if !away {
                *flashed = Attn::None;
            } else if level == Attn::Input && *flashed < Attn::Input {
                attention(egui::UserAttentionType::Critical);
                *flashed = Attn::Input;
            } else if level < Attn::Input && *flashed == Attn::Input {
                attention(egui::UserAttentionType::Reset);
                *flashed = Attn::None;
            } else if self.flash_taskbar && finished && *flashed < Attn::Done {
                attention(egui::UserAttentionType::Informational);
                *flashed = Attn::Done;
            }
            // The badge stays for as long as the window has something waiting, focused or not.
            if level != *badged {
                let title = match self.tabs.iter().find(|t| key != 0 && t.cfg.id == key) {
                    Some(tab) => detached_title(&tab.cfg.name),
                    None => "Coterminal".to_string(),
                };
                let color = match level {
                    Attn::None => None,
                    Attn::Done => Some(th.green),
                    Attn::Input => Some(th.attention),
                };
                if crate::os::badge(&title, color.map(|c| [c.r(), c.g(), c.b()])) {
                    *badged = level;
                }
            }
        }
    }

    fn hit(&self, ctx: &egui::Context, action: Action) -> bool {
        let chord = self.binds[action as usize];
        take_key(ctx, chord.key, |m| chord.matches(m))
    }

    /// While a shortcut is being rebound, the next key press becomes it. Escape cancels.
    fn capture_shortcut(&mut self, ctx: &egui::Context, which: usize) {
        let pressed = ctx.input_mut(|i| {
            let hit = i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                _ => None,
            });
            if hit.is_some() {
                i.events.retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_)));
            }
            hit
        });
        let Some((key, modifiers)) = pressed else { return };
        self.capturing = None;
        let chord = Chord::from_event(key, modifiers);
        if key == Key::Escape && !chord.ctrl && !chord.shift && !chord.alt {
            return;
        }
        let (id, _, default) = keys::ACTIONS[which];
        if chord == default {
            self.keys.remove(id);
        } else {
            self.keys.insert(id.to_string(), chord.stored());
        }
        self.binds = keys::resolve(&self.keys);
        self.dirty = true;
    }

    fn handle_hotkeys(&mut self, ctx: &egui::Context) {
        if let Some(which) = self.capturing {
            self.capture_shortcut(ctx, which);
            return;
        }
        let zoom = self.hit(ctx, Action::ZoomPane);
        let prev = self.hit(ctx, Action::PrevTab);
        let next = self.hit(ctx, Action::NextTab);
        let mode = take_key(ctx, Key::Tab, |m| m.shift && !m.ctrl && !m.alt);
        let verbose = take_key(ctx, Key::O, |m| m.command && !m.shift && !m.alt);
        let model = take_key(ctx, Key::P, |m| m.alt && !m.ctrl);
        let page_next = take_key(ctx, Key::PageDown, |m| m.ctrl);
        let page_prev = take_key(ctx, Key::PageUp, |m| m.ctrl);
        let new_tab = self.hit(ctx, Action::NewTab);
        let digits = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
        let jump = digits.iter().position(|k| take_key(ctx, *k, |m| m.command && !m.alt && !m.shift));
        let pane_next = self.hit(ctx, Action::PaneRight);
        let pane_prev = self.hit(ctx, Action::PaneLeft);
        let pane_down = self.hit(ctx, Action::PaneDown);
        let pane_up = self.hit(ctx, Action::PaneUp);
        if self.click_refocus {
            self.click_refocus = false;
            if ctx.memory(|m| m.focused().is_none()) {
                self.focus_input = true;
            }
        }
        let next_attention = self.hit(ctx, Action::NextAttention);
        let split = self.hit(ctx, Action::SplitPane);
        let close_pane = self.hit(ctx, Action::ClosePane);
        if new_tab {
            self.add_tab();
        }
        if self.tabs.is_empty() {
            return;
        }
        if next_attention {
            self.jump_to_attention();
        }
        if split || close_pane {
            let tab = &self.tabs[self.active];
            let (i, last, running) = (tab.focused, tab.panes.len() == 1, tab.panes[tab.focused].session.is_some());
            // Closing the only pane just ends its Claude; the pane itself stays.
            let action = if split { PaneAction::Split } else if last { PaneAction::Stop } else { PaneAction::Remove };
            if split || !last || running {
                self.apply(i, action, ctx);
            }
        }
        if let Some(d) = jump {
            self.active = if d == 8 { self.tabs.len() - 1 } else { d.min(self.tabs.len() - 1) };
            self.focus_input = true;
            self.dirty = true;
        }
        let tab = &mut self.tabs[self.active];
        if pane_next || pane_prev || pane_down || pane_up {
            let (f, n) = (tab.focused, tab.panes.len());
            if tab.zoomed.is_some() {
                tab.focused = if pane_next || pane_down { (f + 1) % n } else { (f + n - 1) % n };
                tab.zoomed = Some(tab.focused);
            } else {
                let dir = if pane_next {
                    Dir::Right
                } else if pane_prev {
                    Dir::Left
                } else if pane_down {
                    Dir::Down
                } else {
                    Dir::Up
                };
                if let Some(to) = layout::neighbour(&self.pane_rects, f, dir) {
                    tab.focused = to;
                }
            }
            self.focus_input = true;
        }
        if zoom {
            tab.zoomed = if tab.zoomed.is_some() { None } else { Some(tab.focused) };
            self.focus_input = true;
        }
        let pane = &mut tab.panes[tab.focused];
        if verbose {
            pane.inp.verbose = !pane.inp.verbose;
        }
        if model {
            pane.inp.model_picker = !pane.inp.model_picker;
        }
        if let Some(s) = pane.session.as_mut() {
            if mode {
                footer::cycle_mode(s);
            }
        }
        let next = next || page_next;
        let prev = prev || page_prev;
        if next || prev {
            let n = self.tabs.len();
            for _ in 0..n {
                self.active = if next { (self.active + 1) % n } else { (self.active + n - 1) % n };
                if !self.tabs[self.active].cfg.detached {
                    break;
                }
            }
            self.focus_input = true;
            self.dirty = true;
        }

        let pasted: Vec<_> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::PasteImage(img) => Some(img.clone()),
                    _ => None,
                })
                .collect()
        });
        let tab = &mut self.tabs[self.active];
        for img in pasted {
            if let Some(png) = encode_png(&img) {
                tab.panes[tab.focused].attachments.push((Img::from_bytes(png, "png"), "image/png"));
            }
        }
    }

    /// Focus the next pane that is blocked on input (or, failing that, finished and unseen), across tabs.
    fn jump_to_attention(&mut self) {
        let Some(cur_tab) = self.tabs.get(self.active) else { return };
        let start = (self.active, cur_tab.focused);
        let mut order: Vec<(usize, usize)> = Vec::new();
        for (ti, tab) in self.tabs.iter().enumerate() {
            order.extend((0..tab.panes.len()).map(|pi| (ti, pi)));
        }
        let at = order.iter().position(|p| *p == start).unwrap_or(0);
        let shift = (at + 1).min(order.len());
        order.rotate_left(shift);
        let level = |(ti, pi): (usize, usize)| self.tabs[ti].panes[pi].session.as_ref().map_or(Attn::None, attn_of);
        let target = order.iter().copied().find(|p| level(*p) == Attn::Input).or_else(|| order.iter().copied().find(|p| level(*p) == Attn::Done));
        if let Some((ti, pi)) = target {
            self.active = ti;
            let tab = &mut self.tabs[ti];
            tab.focused = pi;
            if tab.zoomed.is_some() {
                tab.zoomed = Some(pi);
            }
            self.focus_input = true;
            self.dirty = true;
        }
    }

    fn handle_drops(&mut self, ctx: &egui::Context, pane_rects: &[(usize, Rect)]) {
        let (dropped, pos) = ctx.input(|i| (i.raw.dropped_files.clone(), i.pointer.hover_pos()));
        if dropped.is_empty() {
            return;
        }
        let Some(tab) = self.tabs.get_mut(self.active) else { return };
        let target = pos
            .and_then(|p| pane_rects.iter().find(|(_, r)| r.contains(p)).map(|(i, _)| *i))
            .unwrap_or(tab.focused);
        tab.focused = target;
        let pane = &mut tab.panes[target];
        for f in dropped {
            let path = f.path().to_path_buf();
            match (media_for_path(&path), std::fs::read(&path)) {
                (Some(media), Ok(bytes)) => {
                    let ext = crate::session::ext_for_media(media);
                    pane.attachments.push((Img::from_bytes(bytes, ext), media));
                }
                _ => {
                    if !pane.inp.text.is_empty() && !pane.inp.text.ends_with(' ') {
                        pane.inp.text.push(' ');
                    }
                    pane.inp.text.push_str(&format!("\"{}\"", path.display()));
                }
            }
        }
        self.focus_input = true;
    }

    fn tab_bar(&mut self, ui: &mut Ui) {
        let mut close = None;
        let mut select = None;
        let mut change_dir = None;
        let mut add = false;
        let mut layout_cmd = None;
        let mut jump_attention = false;
        let dragging_pane = self.drag.is_some() && self.tabs.get(self.active).is_some_and(|t| t.cfg.id == self.drag_tab);
        let src_cwd = self.tabs.get(self.active).map(|t| t.cfg.cwd.clone());
        let docked = self.tabs.iter().filter(|t| !t.cfg.detached).count();
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let mut drop_tab = None;
        let mut undock = None;
        let mut hint: Option<&str> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = if matches!(theme::cur().tabs, Tabs::Classic | Tabs::Pill) { 2.0 } else { 0.0 };
            for (i, tab) in self.tabs.iter_mut().enumerate() {
                let active = i == self.active;
                if tab.cfg.detached {
                    continue;
                }
                if let Some((ri, buf)) = self.renaming.as_mut().filter(|(ri, _)| *ri == i) {
                    let r = ui.add(egui::TextEdit::singleline(buf).desired_width(140.0));
                    r.request_focus();
                    if r.lost_focus() {
                        if !buf.trim().is_empty() {
                            tab.cfg.name = buf.trim().to_string();
                        }
                        let _ = ri;
                        self.renaming = None;
                        self.dirty = true;
                    }
                    continue;
                }
                let [r, g, b] = tab.cfg.color;
                let base = Color32::from_rgb(r, g, b);
                let fill = if active { base } else { base.gamma_multiply(0.45) };
                let label = format!("{} {}", i + 1, tab.cfg.name);
                let th = theme::cur();
                let galley = if th.glow { ui.painter().layout_no_wrap(label, theme::ui_bold(13.0), Color32::PLACEHOLDER) } else { ui.painter().layout_no_wrap(label, FontId::proportional(12.5), Color32::WHITE) };
                let width = if th.glow { (galley.size().x + 78.0).max(140.0) } else { (galley.size().x + 60.0).max(150.0) };
                let (rect, resp) = ui.allocate_exact_size(vec2(width, th.tabs_h), Sense::click_and_drag());
                let over_tab = ui.rect_contains_pointer(rect);
                let t_act = theme::ease(ui.ctx().animate_bool_with_time(resp.id.with("active"), active, 0.2));
                let t_hov = theme::ease(ui.ctx().animate_bool_with_time(resp.id.with("hover"), over_tab, 0.12));
                let pill = rect.shrink2(vec2(3.0, 4.0));
                let level = if self.highlight_attention { tab.attention() } else { Attn::None };
                let beat = pulse(ui.ctx());
                let pr = theme::round(10);
                let (shape, shape_r) = match th.tabs {
                    Tabs::Classic => (rect, CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }),
                    Tabs::Pill => (pill, CornerRadius::same(pr)),
                    Tabs::Square | Tabs::Underline => (rect, CornerRadius::ZERO),
                    Tabs::Rounded => (rect, CornerRadius::ZERO),
                };
                if th.tabs == Tabs::Square {
                    ui.painter().rect_filled(shape, 0, theme::alpha(Color32::WHITE, 0.04 * t_hov));
                    ui.painter().rect_filled(shape, 0, theme::alpha(th.pane_bg, t_act));
                    ui.painter().line_segment([shape.right_top(), shape.right_bottom()], Stroke::new(1.0, th.border));
                    if t_act > 0.01 {
                        ui.painter().rect_filled(Rect::from_min_max(shape.min, pos2(shape.right(), shape.top() + 2.0)), 0, theme::alpha(th.glow2, t_act));
                    }
                } else if th.tabs == Tabs::Rounded {
                    ui.painter().rect_filled(shape, shape_r, theme::alpha(Color32::WHITE, 0.07 * t_hov * (1.0 - t_act)));
                    ui.painter().rect_filled(shape, shape_r, theme::alpha(theme::mix(th.pane_bg, Color32::WHITE, 0.09), t_act));
                    if t_act > 0.01 {
                        ui.painter().rect_stroke(shape, shape_r, Stroke::new(1.0, theme::alpha(theme::mix(th.border, Color32::WHITE, 0.18), t_act)), egui::StrokeKind::Inside);
                    }
                } else if th.tabs == Tabs::Underline {
                    ui.painter().rect_filled(shape.shrink2(vec2(2.0, 5.0)), theme::round(6), theme::alpha(Color32::WHITE, 0.06 * t_hov));
                    if t_act > 0.01 {
                        let line = Rect::from_min_max(pos2(shape.left() + 8.0, shape.bottom() - 3.0), pos2(shape.right() - 8.0, shape.bottom()));
                        ui.painter().rect_filled(line, CornerRadius { nw: 2, ne: 2, sw: 0, se: 0 }, theme::alpha(th.glow2, t_act));
                    }
                } else if th.glow {
                    if t_act > 0.01 {
                        theme::halo(ui.painter(), pill, pr, base, 0.6 * t_act, 20);
                    }
                    let rest = theme::alpha(Color32::WHITE, 0.035 + 0.05 * t_hov);
                    ui.painter().rect_filled(pill, pr, rest);
                    ui.painter().rect_filled(pill, pr, theme::alpha(theme::mix(th.pane_bg, base, 0.10 + 0.32 * th.halo), t_act));
                    let edge = theme::mix(theme::mix(th.border, Color32::WHITE, 0.12 * t_hov), theme::mix(base, Color32::WHITE, 0.4), t_act);
                    ui.painter().rect_stroke(pill, pr, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
                    if t_act > 0.01 {
                        let inset = 16.0 + 20.0 * (1.0 - t_act);
                        let line = Rect::from_min_max(pos2(pill.left() + inset, pill.bottom() - 2.0), pos2(pill.right() - inset, pill.bottom()));
                        theme::halo(ui.painter(), line, 1, theme::mix(base, Color32::WHITE, 0.3), 0.9 * t_act, 8);
                        ui.painter().rect_filled(line, 1, theme::alpha(theme::mix(base, Color32::WHITE, 0.55), t_act));
                    }
                } else {
                    ui.painter().rect_filled(rect, CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }, fill);
                }
                if dragging_pane && !active && pointer.is_some_and(|p| rect.contains(p)) {
                    let ok = if tab.panes.len() >= layout::MAX_PANES {
                        hint = Some("that tab is full");
                        false
                    } else if src_cwd.as_ref() != Some(&tab.cfg.cwd) {
                        hint = Some("different folder");
                        false
                    } else {
                        hint = Some("move to this tab");
                        drop_tab = Some(TabDrop::Onto(i));
                        true
                    };
                    let color = if ok { th.focus } else { th.red };
                    ui.painter().rect_filled(shape, shape_r, theme::alpha(color, 0.18));
                    ui.painter().rect_stroke(shape, shape_r, Stroke::new(2.0, color), egui::StrokeKind::Inside);
                }
                if level == Attn::Input {
                    ui.painter().rect_stroke(shape, shape_r, Stroke::new(2.0, theme::alpha(th.attention, 0.45 + 0.55 * beat)), egui::StrokeKind::Inside);
                }
                let mut text_x = rect.left() + if th.glow { 18.0 } else { 12.0 };                if level == Attn::Input {
                    let at = pos2(text_x + 3.0, rect.center().y);
                    ui.painter().circle_filled(at, 4.0 + 2.5 * beat, theme::alpha(th.attention, 0.25));
                    ui.painter().circle_filled(at, 3.5, th.attention);
                    text_x += 12.0;
                } else if tab.busy() {
                    ui.painter().circle_filled(pos2(text_x + 3.0, rect.center().y), 3.5, accent());
                    text_x += 12.0;
                } else if tab.unseen() {
                    ui.painter().circle_filled(pos2(text_x + 3.0, rect.center().y), 3.5, Color32::WHITE);
                    text_x += 12.0;
                } else if th.glow {
                    let at = pos2(text_x + 3.0, rect.center().y);
                    ui.painter().circle_filled(at, 6.5, theme::alpha(base, 0.25 + 0.25 * t_act));
                    ui.painter().circle_filled(at, 3.5, theme::mix(base, Color32::WHITE, 0.25 + 0.25 * t_act));
                    text_x += 15.0;
                }
                let text_color = if th.glow { theme::mix(theme::mix(th.dim, Color32::WHITE, 0.05 + 0.4 * t_hov), Color32::WHITE, t_act) } else { Color32::WHITE };
                ui.painter().galley(pos2(text_x, rect.center().y - galley.size().y / 2.0), galley, text_color);
                let x_rect = Rect::from_center_size(pos2(rect.right() - if th.glow { 20.0 } else { 14.0 }, rect.center().y), Vec2::splat(18.0));
                let x_resp = ui.interact(x_rect, ui.scope_id().with(("close", tab.cfg.id)), Sense::click());
                if x_resp.hovered() {
                    ui.painter().rect_filled(x_rect, if th.glow { 6 } else { 3 }, Color32::from_white_alpha(30));
                }
                let x_alpha = if th.glow { (0.35 * t_act).max(t_hov * 0.9) } else { 1.0 };
                ui.painter().text(x_rect.center(), Align2::CENTER_CENTER, "×", FontId::proportional(15.0), theme::alpha(Color32::WHITE, x_alpha));
                if x_resp.clicked() {
                    close = Some(i);
                } else if resp.double_clicked() {
                    self.renaming = Some((i, tab.cfg.name.clone()));
                } else if resp.clicked() {
                    select = Some(i);
                }
                if docked > 1 && pointer.is_some_and(|p| p.y > rect.bottom() + 28.0) {
                    if resp.dragged() {
                        hint = Some("release to open in its own window");
                    }
                    if resp.drag_stopped() {
                        undock = Some(i);
                    }
                }
                resp.on_hover_text(tab.cfg.cwd.display().to_string()).context_menu(|ui| {
                    widgets::ui_text(ui);
                    if ui.button("Tab settings…").clicked() {
                        self.settings = Some((i, tab.cfg.clone()));
                        ui.close();
                    }
                    if ui.add_enabled(docked > 1, egui::Button::new("Move to its own window")).clicked() {
                        undock = Some(i);
                        ui.close();
                    }
                    ui.separator();
                    if ui.button("Rename").clicked() {
                        self.renaming = Some((i, tab.cfg.name.clone()));
                        ui.close();
                    }
                    if ui.button("Change folder…").clicked() {
                        change_dir = Some(i);
                        ui.close();
                    }
                    ui.menu_button("Colour", |ui| {
                        for c in PALETTE {
                            let (r, _) = ui.allocate_exact_size(vec2(80.0, 16.0), Sense::click());
                            ui.painter().rect_filled(r, 2, Color32::from_rgb(c[0], c[1], c[2]));
                            if ui.interact(r, ui.scope_id().with(c), Sense::click()).clicked() {
                                tab.cfg.color = c;
                                self.dirty = true;
                                ui.close();
                            }
                        }
                    });
                    if ui.button("Close tab").clicked() {
                        close = Some(i);
                        ui.close();
                    }
                });
            }
            ui.add_space(4.0);
            if widgets::tool_button(ui, Glyph::Plus, None, true).on_hover_text(format!("New tab ({})", keys::hint(Action::NewTab))).clicked() {
                add = true;
            }
            ui.spacing_mut().item_spacing.x = 2.0;
            let (sep, _) = ui.allocate_exact_size(vec2(11.0, 16.0), Sense::hover());
            ui.painter().line_segment([sep.center_top(), sep.center_bottom()], Stroke::new(1.0, theme::mix(theme::cur().border, Color32::WHITE, 0.08)));
            if let Some(tab) = self.tabs.get(self.active) {
                let count = tab.panes.len();
                let menu = widgets::tool_button(ui, Glyph::Grid, Some(&count.to_string()), true).on_hover_text("Panes and layout");
                egui::Popup::menu(&menu).show(|ui| {
                    widgets::ui_text(ui);
                    ui.label(RichText::new("Panes").small().color(dim()));
                    if ui.add_enabled(count < layout::MAX_PANES, egui::Button::new(format!("+  Split pane   ({})", keys::hint(Action::SplitPane)))).clicked() {
                        layout_cmd = Some(LayoutCmd::Split);
                        ui.close();
                    }
                    if ui.button("Even out sizes").clicked() {
                        layout_cmd = Some(LayoutCmd::Equalize);
                        ui.close();
                    }
                    ui.separator();
                    ui.label(RichText::new("Arrange").small().color(dim()));
                    for preset in Preset::ALL {
                        let resp = ui.horizontal(|ui| {
                            let (icon, _) = ui.allocate_exact_size(vec2(26.0, 18.0), Sense::hover());
                            for (_, r) in preset.build().rects(icon, 2.0) {
                                ui.painter().rect_filled(r, 1, gray(0x8a));
                            }
                            ui.button(preset.label())
                        });
                        if resp.inner.clicked() {
                            layout_cmd = Some(LayoutCmd::Preset(preset));
                            ui.close();
                        }
                    }
                    ui.separator();
                    ui.label(RichText::new("Drag a pane by its header (or ⠿) to move it.\nDrag the gaps between panes to resize;\ndouble-click a gap to even it out.").small().color(dim()));
                });
                if widgets::tool_button(ui, Glyph::Split, None, count < layout::MAX_PANES).on_hover_text(format!("Split the focused pane ({})", keys::hint(Action::SplitPane))).clicked() {
                    layout_cmd = Some(LayoutCmd::Split);
                }
            }
            if widgets::tool_button(ui, Glyph::Gear, None, true).on_hover_text("Settings").clicked() {
                self.prefs_open = !self.prefs_open || self.prefs_owner != 0;
                self.prefs_owner = 0;
            }
            let (mut blocked, mut finished) = (0, 0);
            for tab in &self.tabs {
                for s in tab.panes.iter().filter_map(|p| p.session.as_ref()) {
                    match attn_of(s) {
                        Attn::Input => blocked += 1,
                        Attn::Done => finished += 1,
                        Attn::None => {}
                    }
                }
            }
            if self.highlight_attention && blocked + finished > 0 {
                let th = theme::cur();
                let (text, color) = if blocked > 0 {
                    (format!("● {blocked} need{} input", if blocked == 1 { "s" } else { "" }), theme::mix(th.attention, Color32::WHITE, 0.35 * pulse(ui.ctx())))
                } else {
                    (format!("● {finished} finished"), th.green)
                };
                if ui.add(egui::Button::new(RichText::new(text).font(theme::ui_bold(12.5)).color(color)).frame(false)).on_hover_text(format!("Jump to the next one ({})", keys::hint(Action::NextAttention))).clicked() {
                    jump_attention = true;
                }
            }
            if let Some(ready) = self.updater.ready() {
                let working = self.tabs.iter().flat_map(|t| &t.panes).filter(|p| p.session.as_ref().is_some_and(|s| s.status == Status::Busy)).count();
                let armed = self.restart_armed.is_some_and(|t| t.elapsed().as_secs() < 5);
                let th = theme::cur();
                let what = ready.version.map_or("New build".to_string(), |v| format!("v{v}"));
                let (text, color) = if armed {
                    (format!("Interrupt {working} working and restart?"), th.attention)
                } else {
                    (format!("{what} ready · restart"), th.info)
                };
                let tip = "Restart into the new version. Every pane reopens on its conversation; a Claude that is mid-turn is interrupted.";
                if ui.add(egui::Button::new(RichText::new(text).font(theme::ui_bold(12.5)).color(color)).frame(false)).on_hover_text(tip).clicked() {
                    if working == 0 || armed {
                        self.restart_now = true;
                    } else {
                        self.restart_armed = Some(std::time::Instant::now());
                    }
                }
                if armed {
                    ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                }
            }
            let ctrl_w = 46.0 * 3.0;
            let rest = ui.available_rect_before_wrap();
            let bar = ui.max_rect();
            let drag_rect = Rect::from_min_max(pos2(rest.left(), bar.top()), pos2(rest.right() - ctrl_w, bar.bottom()));
            let drag = ui.interact(drag_rect, ui.scope_id().with("titlebar"), Sense::click_and_drag());
            if dragging_pane && pointer.is_some_and(|p| drag_rect.contains(p)) {
                let th = theme::cur();
                let slot = Rect::from_min_size(pos2(drag_rect.left() + 6.0, bar.top() + 5.0), vec2(150.0, bar.height() - 5.0));
                ui.painter().rect_filled(slot, 0, theme::alpha(th.focus, 0.18));
                ui.painter().rect_stroke(slot, 0, Stroke::new(2.0, th.focus), egui::StrokeKind::Inside);
                ui.painter().text(slot.center(), Align2::CENTER_CENTER, "New tab", theme::ui_bold(12.5), Color32::WHITE);
                drop_tab = Some(TabDrop::New);
            }
            let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            if drag.double_clicked() {
                ui.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            } else if drag.drag_started() {
                ui.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            let mut x = rest.right() - ctrl_w;
            let icons = [ChromeIcon::Minimise, if maximized { ChromeIcon::Restore } else { ChromeIcon::Maximise }, ChromeIcon::Close];
            for icon in icons {
                let r = Rect::from_min_max(pos2(x, bar.top()), pos2(x + 46.0, bar.bottom()));
                x += 46.0;
                if window_button(ui, r, icon) {
                    let cmd = match icon {
                        ChromeIcon::Minimise => egui::ViewportCommand::Minimized(true),
                        ChromeIcon::Close => egui::ViewportCommand::Close,
                        _ => egui::ViewportCommand::Maximized(!maximized),
                    };
                    ui.send_viewport_cmd(cmd);
                }
            }
        });
        self.drop_tab = drop_tab;
        if self.dock_hint {
            let th = theme::cur();
            let bar = ui.min_rect();
            let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("dock_hint")));
            painter.rect_filled(bar, 0, theme::alpha(theme::mix(th.titlebar, th.focus, 0.45), 0.92));
            painter.rect_stroke(bar, 0, Stroke::new(2.0, th.focus), egui::StrokeKind::Inside);
            painter.text(bar.center(), Align2::CENTER_CENTER, "Release to dock here", theme::ui_bold(13.0), Color32::WHITE);
        }
        if let (Some(text), Some(p)) = (hint, pointer) {
            let th = theme::cur();
            let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("tab_drop_hint")));
            let galley = painter.layout_no_wrap(text.to_string(), theme::ui_font(12.5), Color32::WHITE);
            let chip = Rect::from_min_size(p + vec2(14.0, 38.0), galley.size() + vec2(16.0, 8.0));
            painter.rect_filled(chip, theme::round(5), theme::mix(th.pane_bg, Color32::BLACK, 0.2));
            painter.rect_stroke(chip, theme::round(5), Stroke::new(1.0, th.border), egui::StrokeKind::Inside);
            painter.galley(chip.min + vec2(8.0, 4.0), galley, Color32::WHITE);
        }
        if let Some(i) = undock {
            self.undock(i);
        }
        if add {
            self.add_tab();
        }
        if jump_attention {
            self.jump_to_attention();
        }
        if let (Some(LayoutCmd::Split), Some(tab)) = (&layout_cmd, self.tabs.get(self.active)) {
            let i = tab.focused;
            self.apply(i, PaneAction::Split, ui.ctx());
        }
        if let (Some(cmd), Some(tab)) = (layout_cmd, self.tabs.get_mut(self.active)) {
            match cmd {
                LayoutCmd::Split => {}
                LayoutCmd::Equalize => tab.cfg.layout.equalize_all(),
                LayoutCmd::Preset(p) => tab.apply_preset(p),
            }
            self.focus_input = true;
            self.dirty = true;
        }
        if let Some(i) = select {
            self.active = i;
            self.focus_input = true;
            self.dirty = true;
        }
        if let Some(i) = change_dir {
            if let Some(dir) = rfd::FileDialog::new().set_directory(&self.tabs[i].cfg.cwd).pick_folder() {
                self.tabs[i].cfg.cwd = dir;
                self.dirty = true;
            }
        }
        if let Some(i) = close {
            self.tabs.remove(i);
            self.active = self.active.min(self.tabs.len().saturating_sub(1));
            if i < self.active {
                self.active -= 1;
            }
            self.dirty = true;
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let Some((i, edit)) = self.settings.as_mut() else { return };
        let i = *i;
        let mut save = false;
        let mut cancel = false;
        let mut open = true;
        egui::Window::new("Tab settings")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                widgets::ui_text(ui);
                ui.set_width(560.0);
                if widgets::window_header(ui, "Tab settings") {
                    open = false;
                }
                ui.add_space(12.0);
                egui::Grid::new("tab_settings").num_columns(2).spacing(vec2(12.0, 10.0)).show(ui, |ui| {
                    ui.label("Name");
                    ui.add(egui::TextEdit::singleline(&mut edit.name).desired_width(360.0));
                    ui.end_row();

                    ui.label("Folder");
                    ui.horizontal(|ui| {
                        let mut path = edit.cwd.display().to_string();
                        if ui.add(egui::TextEdit::singleline(&mut path).desired_width(260.0)).changed() {
                            edit.cwd = PathBuf::from(path);
                        }
                        if ui.button("Browse…").clicked() {
                            if let Some(dir) = rfd::FileDialog::new().set_directory(&edit.cwd).pick_folder() {
                                edit.cwd = dir;
                            }
                        }
                        if ui.button("Open").on_hover_text(if cfg!(target_os = "macos") { "Open in Finder" } else { "Open in Explorer" }).clicked() {
                            crate::os::reveal(&edit.cwd, false);
                        }
                    });
                    ui.end_row();
                    if !edit.cwd.is_dir() {
                        ui.label("");
                        ui.label(RichText::new("That folder doesn't exist").small().color(theme::red()));
                        ui.end_row();
                    }

                    ui.label("Colour");
                    ui.horizontal(|ui| {
                        for c in PALETTE {
                            let (r, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                            ui.painter().rect_filled(r, 3, Color32::from_rgb(c[0], c[1], c[2]));
                            if edit.color == c {
                                ui.painter().rect_stroke(r, 3, Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Outside);
                            }
                            if resp.clicked() {
                                edit.color = c;
                            }
                        }
                        ui.color_edit_button_srgb(&mut edit.color);
                    });
                    ui.end_row();

                    ui.label("Permissions");
                    let default_label = format!("App default ({})", if self.launch.skip_permissions { "skip prompts" } else { "ask" });
                    let shown = match edit.skip_permissions {
                        None => default_label.clone(),
                        Some(false) => "Ask before acting".to_string(),
                        Some(true) => "Skip permission prompts".to_string(),
                    };
                    egui::ComboBox::from_id_salt("tab_skip").width(240.0).selected_text(shown).show_ui(ui, |ui| {
                        ui.selectable_value(&mut edit.skip_permissions, None, default_label);
                        ui.selectable_value(&mut edit.skip_permissions, Some(false), "Ask before acting");
                        ui.selectable_value(&mut edit.skip_permissions, Some(true), "Skip permission prompts");
                    });
                    ui.end_row();

                    let skipping = edit.skip_permissions.unwrap_or(self.launch.skip_permissions);
                    ui.label("Start in");
                    ui.horizontal(|ui| {
                        if skipping {
                            ui.disable();
                        }
                        let name = |m: &str| START_MODES.iter().find(|(id, _)| *id == m).map_or(m.to_string(), |(_, l)| l.to_string());
                        let shown = match &edit.permission_mode {
                            None => "App default".to_string(),
                            Some(m) => name(m),
                        };
                        egui::ComboBox::from_id_salt("tab_mode").width(240.0).selected_text(shown).show_ui(ui, |ui| {
                            ui.selectable_value(&mut edit.permission_mode, None, "App default");
                            for (id, label) in START_MODES {
                                ui.selectable_value(&mut edit.permission_mode, Some(id.to_string()), label);
                            }
                        });
                    });
                    ui.end_row();

                    ui.label("Model");
                    ui.add(egui::TextEdit::singleline(&mut edit.model).desired_width(240.0).hint_text(if self.launch.model.is_empty() { "app default" } else { self.launch.model.as_str() }));
                    ui.end_row();

                    ui.label("Extra options");
                    ui.add(
                        egui::TextEdit::singleline(&mut edit.args)
                            .desired_width(360.0)
                            .hint_text("e.g. --add-dir C:\\Other"),
                    );
                    ui.end_row();
                    if !self.launch.extra.trim().is_empty() {
                        ui.label("");
                        ui.label(RichText::new(format!("Added after the app-wide options: {}", self.launch.extra.trim())).small().color(dim()));
                        ui.end_row();
                    }

                    ui.label("Prompt history");
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("{} prompts shared by this tab's panes", edit.history.len())).small());
                        if ui.small_button("Clear").clicked() {
                            edit.history.clear();
                        }
                    });
                    ui.end_row();
                });
                ui.add_space(8.0);
                ui.label(RichText::new("Folder and Claude options apply to Claudes started after saving.").small().color(dim()));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() || ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift) {
                        save = true;
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        cancel = true;
                    }
                });
            });
        if save {
            if let Some((_, edit)) = self.settings.take() {
                if let Some(tab) = self.tabs.get_mut(i) {
                    if tab.cfg.cwd != edit.cwd {
                        tab.recent_at = None;
                    }
                    tab.cfg = TabConfig { sessions: tab.cfg.sessions.clone(), layout: tab.cfg.layout.clone(), detached: tab.cfg.detached, window: tab.cfg.window, ..edit };
                    self.dirty = true;
                }
            }
        } else if cancel || !open {
            self.settings = None;
        }
    }

    fn prefs_window(&mut self, ctx: &egui::Context) {
        if !self.prefs_open {
            return;
        }
        let mut open = true;
        let before = (self.launch.clone(), self.theme, self.flash_taskbar, self.highlight_attention, self.animations, self.ambient);
        let mut pick_theme = None;
        let room = ctx.content_rect().height() - 90.0;
        egui::Window::new("Settings")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show(ctx, |ui| {
                widgets::ui_text(ui);
                ui.set_width(684.0);
                if widgets::window_header(ui, "Settings") {
                    open = false;
                }
                egui::ScrollArea::vertical().max_height((room - 70.0).clamp(200.0, 780.0)).min_scrolled_height((room - 70.0).clamp(200.0, 780.0)).auto_shrink([false, true]).show(ui, |ui| {
                    widgets::section(ui, "Theme", "");
                    ui.horizontal_wrapped(|ui| {
                        for (i, t) in theme::THEMES.iter().enumerate() {
                            let (rect, resp) = ui.allocate_exact_size(vec2(162.0, 84.0), Sense::click());
                            let chosen = i == self.theme;
                            let p = ui.painter();
                            let card_r = theme::round(8);
                            p.rect_filled(rect, card_r, t.bg);
                            let pane = Rect::from_min_size(rect.min + vec2(10.0, 10.0), vec2(48.0, 34.0));
                            let pane2 = pane.translate(vec2(56.0, 0.0));
                            p.rect_filled(pane, t.radius / 2, t.pane_bg);
                            p.rect_stroke(pane, t.radius / 2, Stroke::new(1.5, t.focus), egui::StrokeKind::Inside);
                            p.rect_filled(pane2, t.radius / 2, t.pane_bg);
                            p.rect_stroke(pane2, t.radius / 2, Stroke::new(1.0, t.border), egui::StrokeKind::Inside);
                            p.circle_filled(pane.min + vec2(8.0, 9.0), 2.5, t.accent);
                            p.line_segment([pane.min + vec2(14.0, 9.0), pane.min + vec2(38.0, 9.0)], Stroke::new(2.0, t.dim));
                            p.line_segment([pane.min + vec2(8.0, 18.0), pane.min + vec2(30.0, 18.0)], Stroke::new(2.0, t.glow2));
                            p.text(pos2(rect.left() + 10.0, rect.bottom() - 28.0), Align2::LEFT_TOP, t.name, theme::ui_bold(12.5), t.text);
                            let outline = if chosen { Stroke::new(2.0, Color32::WHITE) } else if resp.hovered() { Stroke::new(1.0, gray(0x88)) } else { Stroke::new(1.0, gray(0x3a)) };
                            p.rect_stroke(rect, card_r, outline, egui::StrokeKind::Inside);
                            if resp.on_hover_text(t.blurb).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                pick_theme = Some(i);
                            }
                        }
                    });

                    widgets::section(ui, "Display", "");
                    widgets::row(ui, "Zoom", |ui| {
                        const PRESETS: [f32; 5] = [1.0, 1.15, 1.25, 1.5, 1.75];
                        let labels: Vec<String> = PRESETS.iter().map(|z| format!("{:.0}%", z * 100.0)).collect();
                        let mut target = widgets::segmented(ui, &labels, PRESETS.iter().position(|z| (self.zoom - z).abs() < 0.005)).map(|i| PRESETS[i]);
                        ui.add_space(6.0);
                        if ui.button("−").on_hover_text(crate::os::label("Smaller (Ctrl −)")).clicked() {
                            target = Some(self.zoom - 0.05);
                        }
                        ui.label(RichText::new(format!("{:.0}%", self.zoom * 100.0)).color(dim()));
                        if ui.button("+").on_hover_text(crate::os::label("Larger (Ctrl +)")).clicked() {
                            target = Some(self.zoom + 0.05);
                        }
                        if let Some(z) = target {
                            ui.ctx().set_zoom_factor(z.clamp(*ZOOM_RANGE.start(), *ZOOM_RANGE.end()));
                        }
                    });
                    widgets::row(ui, "New tabs open with", |ui| {
                        const COUNTS: [usize; 5] = [1, 2, 3, 4, 6];
                        let labels: Vec<String> = COUNTS.iter().map(|n| n.to_string()).collect();
                        if let Some(i) = widgets::segmented(ui, &labels, COUNTS.iter().position(|n| *n == self.default_panes)) {
                            self.default_panes = COUNTS[i];
                            self.dirty = true;
                        }
                        ui.label(RichText::new(if self.default_panes == 1 { "pane" } else { "panes" }).color(dim()));
                    });
                    widgets::row(ui, "New panes", |ui| {
                        if widgets::toggle(ui, &mut self.auto_start, "Start Claude straight away") {
                            self.dirty = true;
                        }
                    });
                    widgets::row(ui, "Motion", |ui| {
                        widgets::toggle(ui, &mut self.animations, "Animate panes, focus and hover");
                    });

                    widgets::section(ui, "How Claude starts", "Used by every tab unless its own settings (right-click the tab) say otherwise. Applies to Claudes started from now on.");
                    widgets::row(ui, "Permissions", |ui| {
                        widgets::toggle(ui, &mut self.launch.skip_permissions, "Skip permission prompts");
                    });
                    if self.launch.skip_permissions {
                        widgets::row(ui, "", |ui| {
                            ui.label(RichText::new("Claude will edit files and run commands without asking first.").small().color(theme::cur().attention));
                        });
                    }
                    widgets::row(ui, "Start in", |ui| {
                        if self.launch.skip_permissions {
                            ui.disable();
                        }
                        let shown = START_MODES.iter().find(|(id, _)| *id == self.launch.permission_mode).map_or(self.launch.permission_mode.as_str(), |(_, l)| l);
                        egui::ComboBox::from_id_salt("launch_mode").width(260.0).selected_text(shown).show_ui(ui, |ui| {
                            for (id, label) in START_MODES {
                                ui.selectable_value(&mut self.launch.permission_mode, id.to_string(), label);
                            }
                        });
                    });
                    widgets::row(ui, "Model", |ui| {
                        let labels: Vec<String> = MODEL_CHOICES.iter().map(|m| if m.is_empty() { "Default".to_string() } else { m.to_string() }).collect();
                        if let Some(i) = widgets::segmented(ui, &labels, MODEL_CHOICES.iter().position(|m| *m == self.launch.model)) {
                            self.launch.model = MODEL_CHOICES[i].to_string();
                        }
                        ui.add(egui::TextEdit::singleline(&mut self.launch.model).desired_width(150.0).hint_text("or a model name"));
                    });
                    widgets::row(ui, "Extra options", |ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.launch.extra).desired_width(420.0).hint_text("e.g. --add-dir C:\\Other --effort high"));
                    });
                    widgets::row(ui, "Runs as", |ui| {
                        ui.label(RichText::new(format!("claude {}", self.launch.args().join(" "))).monospace().color(dim()));
                    });

                    widgets::section(ui, "Alerts", "");
                    widgets::row(ui, "Waiting on you", |ui| {
                        widgets::toggle(ui, &mut self.highlight_attention, "Highlight the pane and its tab");
                    });
                    widgets::row(ui, "In the background", |ui| {
                        widgets::toggle(ui, &mut self.flash_taskbar, if cfg!(target_os = "macos") { "Bounce the Dock icon" } else { "Flash and badge the taskbar icon" });
                    });

                    widgets::section(ui, "Updates", "");
                    widgets::row(ui, "Version", |ui| {
                        let kind = if self.updater.dev { " (development build)" } else { "" };
                        ui.label(RichText::new(format!("{}{kind}", crate::update::VERSION)).color(dim()));
                    });
                    widgets::row(ui, "New releases", |ui| {
                        if self.updater.dev || !cfg!(windows) {
                            ui.disable();
                        }
                        if widgets::toggle(ui, &mut self.auto_update, if cfg!(windows) { "Download in the background, then offer a restart" } else { "Not on this system yet: get new versions from GitHub" }) {
                            self.updater.set_auto(self.auto_update);
                            self.dirty = true;
                        }
                    });

                    let (section, row, toggle, note) = if cfg!(target_os = "macos") {
                        ("Finder", "Finder menu", "\"Open in Coterminal\" when you right-click a folder", "Opening a folder adds a tab to this window. Look under Quick Actions in the right-click menu.")
                    } else {
                        (
                            "Windows",
                            "Explorer menu",
                            "\"Open in Coterminal\" when you right-click a folder",
                            "Opening a folder adds a tab to this window. Without Developer Mode it sits under \"Show more options\".",
                        )
                    };
                    widgets::section(ui, section, "");
                    widgets::row(ui, row, |ui| {
                        let mut on = *self.explorer_menu.get_or_insert_with(crate::instance::menu_registered);
                        if widgets::toggle(ui, &mut on, toggle) {
                            self.explorer_menu = Some(if crate::instance::set_menu(on) { on } else { !on });
                        }
                    });
                    widgets::row(ui, "", |ui| {
                        ui.label(RichText::new(note).small().color(dim()));
                    });

                    widgets::section(ui, "Shortcuts", "Click a shortcut, then press the new keys. Escape cancels.");
                    for (k, (id, label, _)) in keys::ACTIONS.iter().enumerate() {
                        widgets::row(ui, label, |ui| {
                            let waiting = self.capturing == Some(k);
                            let text = if waiting { "Press keys…".to_string() } else { self.binds[k].to_string() };
                            if ui.add(egui::Button::new(RichText::new(text).monospace()).selected(waiting).min_size(vec2(170.0, 24.0))).clicked() {
                                self.capturing = if waiting { None } else { Some(k) };
                            }
                            if self.keys.contains_key(*id) && ui.button("Reset").clicked() {
                                self.keys.remove(*id);
                                self.binds = keys::resolve(&self.keys);
                                self.dirty = true;
                            }
                        });
                    }
                    ui.add_space(8.0);
                });
            });
        if let Some(i) = pick_theme {
            self.theme = i;
            theme::set(i, ctx);
        }
        if !open {
            self.capturing = None;
        }
        if (self.capturing.is_none() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))) || !open {
            self.prefs_open = false;
            self.focus_input = true;
        }
        if before != (self.launch.clone(), self.theme, self.flash_taskbar, self.highlight_attention, self.animations, self.ambient) {
            self.dirty = true;
        }
    }

    /// Keep the main window on a tab that is actually shown in it.
    fn fix_active(&mut self) {
        if self.tabs.is_empty() {
            return;
        }
        if let Some(to) = self.goto.take() {
            self.active = to;
        }
        if self.tabs.iter().all(|t| t.cfg.detached) {
            self.tabs[0].cfg.detached = false;
        }
        let n = self.tabs.len();
        self.active = self.active.min(n - 1);
        if self.tabs[self.active].cfg.detached {
            self.active = (1..n).map(|k| (self.active + k) % n).find(|i| !self.tabs[*i].cfg.detached).unwrap_or(0);
        }
    }

    /// Give a tab its own window. The main window always keeps at least one tab.
    fn undock(&mut self, i: usize) {
        if i >= self.tabs.len() || self.tabs.iter().filter(|t| !t.cfg.detached).count() <= 1 {
            return;
        }
        self.tabs[i].cfg.detached = true;
        self.fix_active();
        self.dirty = true;
    }

    fn dock(&mut self, id: u64) {
        if let Some(i) = self.tabs.iter().position(|t| t.cfg.id == id) {
            self.tabs[i].cfg.detached = false;
            self.active = i;
            self.focus_input = true;
            self.dirty = true;
        }
    }

    /// Move a pane, with its running Claude, out of the active tab.
    fn move_pane(&mut self, src: usize, drop: TabDrop) {
        let from = self.active;
        if src >= self.tabs[from].panes.len() {
            return;
        }
        let to = match drop {
            TabDrop::Onto(t) => {
                let ok = t != from && self.tabs.get(t).is_some_and(|d| d.cfg.cwd == self.tabs[from].cfg.cwd && d.panes.len() < layout::MAX_PANES);
                if !ok {
                    return;
                }
                t
            }
            TabDrop::New => {
                let s = &self.tabs[from].cfg;
                let mut cfg = new_tab_config(&s.cwd, self.tabs.len(), 1);
                cfg.args = s.args.clone();
                cfg.skip_permissions = s.skip_permissions;
                cfg.permission_mode = s.permission_mode.clone();
                cfg.model = s.model.clone();
                cfg.history = s.history.clone();
                self.tabs.push(Tab::new(cfg));
                self.tabs.len() - 1
            }
        };
        let pane = self.tabs[from].take_pane(src);
        let dst = &mut self.tabs[to];
        if matches!(drop, TabDrop::New) {
            dst.panes[0] = pane;
        } else {
            dst.panes.push(pane);
            let new = dst.panes.len() - 1;
            dst.cfg.layout.add(new);
            if !dst.cfg.layout.valid(dst.panes.len()) {
                dst.cfg.layout = Layout::grid(dst.panes.len());
            }
            dst.focused = new;
            dst.zoomed = None;
        }
        if !self.tabs[to].cfg.detached {
            self.goto = Some(to);
        }
        self.focus_input = true;
        self.dirty = true;
    }

    /// Where the mouse is, in the same desktop coordinates egui reports window rects in.
    fn desktop_cursor(ctx: &egui::Context) -> Option<egui::Pos2> {
        let (x, y) = crate::os::cursor()?;
        // macOS reports points; turn them into the pixels egui's window rects are scaled from.
        #[cfg(target_os = "macos")]
        let (x, y) = {
            let native = ctx.native_pixels_per_point().unwrap_or(1.0);
            (x * native, y * native)
        };
        let scale = ctx.pixels_per_point();
        Some(pos2(x / scale, y / scale))
    }

    /// While a pane is dragged outside its own window: the pane, or the main tab strip, of
    /// another window under the mouse.
    fn cross_target(&self, ctx: &egui::Context) -> Option<Cross> {
        let at = Self::desktop_cursor(ctx)?;
        let here = ctx.viewport_id();
        let infos = ctx.input(|i| i.raw.viewports.clone());
        if infos.get(&here).and_then(|v| v.inner_rect).is_some_and(|r| r.contains(at)) {
            return None;
        }
        let from = self.active;
        let th = theme::cur();
        let mut windows: Vec<(egui::ViewportId, u64, usize)> = vec![(egui::ViewportId::ROOT, 0, self.main_active)];
        windows.extend(self.tabs.iter().enumerate().filter(|(_, t)| t.cfg.detached).map(|(i, t)| (detached_id(t.cfg.id), t.cfg.id, i)));
        for (viewport, key, index) in windows {
            if viewport == here {
                continue;
            }
            let Some(win) = infos.get(&viewport).and_then(|v| v.inner_rect) else { continue };
            if !win.contains(at) {
                continue;
            }
            let local = pos2(at.x - win.left(), at.y - win.top());
            if key == 0 && local.y < th.tabs_h {
                let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(win.width(), th.tabs_h));
                return Some(Cross { dst: index, at: None, new_tab: true, hint: CrossHint { key, rect, text: "new tab", ok: true } });
            }
            let dst = self.tabs.get(index)?;
            let (pane, rect) = self.views.get(&key)?.0.iter().find(|(_, r)| r.contains(local)).map(|(i, r)| (*i, *r))?;
            let zone = layout::zone_at(rect, local);
            let (ok, text) = if dst.panes.len() >= layout::MAX_PANES {
                (false, "that tab is full")
            } else if dst.cfg.cwd != self.tabs[from].cfg.cwd {
                (false, "different folder")
            } else {
                (true, "drop here")
            };
            return Some(Cross { dst: index, at: Some((pane, zone)), new_tab: false, hint: CrossHint { key, rect: layout::zone_rect(rect, zone).shrink(3.0), text, ok } });
        }
        None
    }

    /// Drop a pane dragged out of the active tab's window into another window.
    fn move_pane_cross(&mut self, src: usize, cross: Cross) {
        if cross.new_tab {
            self.move_pane(src, TabDrop::New);
            return;
        }
        let from = self.active;
        if !cross.hint.ok || cross.dst == from || cross.dst >= self.tabs.len() || src >= self.tabs[from].panes.len() {
            return;
        }
        let pane = self.tabs[from].take_pane(src);
        let dst = &mut self.tabs[cross.dst];
        dst.panes.push(pane);
        let new = dst.panes.len() - 1;
        dst.cfg.layout.add(new);
        if let Some((beside, zone)) = cross.at {
            dst.cfg.layout.move_to(new, beside, zone);
        }
        if !dst.cfg.layout.valid(dst.panes.len()) {
            dst.cfg.layout = Layout::grid(dst.panes.len());
        }
        dst.focused = new;
        dst.zoomed = None;
        self.focus_input = true;
        self.dirty = true;
    }

    /// Image previews, the file viewer and Settings open in whichever window asked for them.
    /// `key` is 0 for the main window, otherwise the detached tab's id.
    fn overlays(&mut self, ctx: &egui::Context, key: u64, had_lightbox: bool) {
        if !had_lightbox && self.lightbox.is_some() {
            self.lightbox_owner = key;
        }
        if let Some(v) = view::take_open_file(ctx) {
            self.file_view = Some(v);
            self.file_owner = key;
        }
        // If the window that owned one has since been docked, the main window takes it over.
        let here = |owner: u64, tabs: &[Tab]| owner == key || (key == 0 && !tabs.iter().any(|t| t.cfg.detached && t.cfg.id == owner));
        if here(self.lightbox_owner, &self.tabs) {
            view::lightbox_ui(ctx, &mut self.lightbox);
        }
        if here(self.file_owner, &self.tabs) {
            view::file_viewer_ui(ctx, &mut self.file_view);
        }
        if here(self.prefs_owner, &self.tabs) {
            self.prefs_window(ctx);
        }
    }

    /// Tabs that have been pulled out each get a window of their own.
    fn detached_windows(&mut self, ctx: &egui::Context) {
        let ids: Vec<u64> = self.tabs.iter().filter(|t| t.cfg.detached).map(|t| t.cfg.id).collect();
        self.views.retain(|id, _| *id == 0 || ids.contains(id));
        self.geom.retain(|id, _| ids.contains(id));
        for id in ids {
            let Some(index) = self.tabs.iter().position(|t| t.cfg.id == id) else { continue };
            let title = detached_title(&self.tabs[index].cfg.name);
            let saved = self.tabs[index].cfg.window;
            let [x, y, w, h] = self.geom.entry(id).or_insert(saved).unwrap_or([f32::NAN, f32::NAN, 1100.0, 760.0]);
            let mut builder = egui::ViewportBuilder::default();
            if x.is_finite() && y.is_finite() {
                builder = builder.with_position([x, y]);
            }
            let builder = builder
                .with_title(title)
                .with_inner_size([w.max(480.0), h.max(320.0)])
                .with_min_inner_size([480.0, 320.0])
                .with_decorations(false)
                .with_resizable(true)
                .with_drag_and_drop(true);
            let dock = ctx.show_viewport_immediate(detached_id(id), builder, |ui, _class| self.detached_ui(ui, id, index));
            if dock {
                self.dock(id);
            }
        }
        // A detached window dragged by its title bar docks when let go over the main tab strip.
        if let Some(id) = self.window_drag {
            let strip = ctx.input(|i| i.raw.viewports.get(&egui::ViewportId::ROOT).and_then(|v| v.inner_rect)).map(|r| Rect::from_min_size(r.min, vec2(r.width(), theme::cur().tabs_h + 8.0)));
            let over = Self::desktop_cursor(ctx).zip(strip).is_some_and(|(at, strip)| strip.contains(at));
            self.dock_hint = over;
            if !crate::os::left_down() {
                self.window_drag = None;
                self.dock_hint = false;
                if over {
                    self.dock(id);
                }
            }
            ctx.request_repaint();
        }
    }

    /// One detached tab's window. Returns true when it should go back into the main window.
    fn detached_ui(&mut self, ui: &mut Ui, id: u64, index: usize) -> bool {
        let ctx = ui.ctx().clone();
        let mut dock = ctx.input(|i| i.viewport().close_requested());
        if ctx.input(|i| i.viewport().minimized == Some(true)) {
            return dock;
        }
        let th = theme::cur();
        // Remember where the window is, once the mouse has let go of it.
        let (outer, inner, maximized) = ctx.input(|i| (i.viewport().outer_rect, i.viewport().inner_rect, i.viewport().maximized.unwrap_or(false)));
        if let (Some(outer), Some(inner), false, false) = (outer, inner, maximized, crate::os::left_down()) {
            let now = [outer.left(), outer.top(), inner.width(), inner.height()];
            let moved = self.tabs[index].cfg.window.is_none_or(|was| was.iter().zip(now).any(|(a, b)| (a - b).abs() > 1.0));
            if moved && now.iter().all(|v| v.is_finite()) {
                self.tabs[index].cfg.window = Some(now);
                self.dirty = true;
            }
        }
        if self.file_view.is_some() && self.file_owner == id && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.file_view = None;
        }
        let mut main_active = self.active;
        let (rects, area) = self.views.remove(&id).unwrap_or_default();
        let main_rects = std::mem::replace(&mut self.pane_rects, rects);
        let main_area = std::mem::replace(&mut self.last_area, area);
        let main_transcripts = std::mem::take(&mut self.transcript_rects);
        self.active = index;
        edge_resize(&ctx);
        self.handle_hotkeys(&ctx);
        // A shortcut such as New tab changes which tab the main window shows, not this one.
        if self.active != index {
            main_active = self.active;
            self.active = index;
        }
        let mut split = false;
        let mut gear = false;
        let mut title_drag = false;
        egui::Panel::top("detached_bar").frame(Frame::new().fill(th.titlebar).inner_margin(Margin { left: 10, right: 0, top: 0, bottom: 0 })).show(ui, |ui| {
            ui.horizontal(|ui| {
                let tab = &self.tabs[index];
                let [r, g, b] = tab.cfg.color;
                let (dot, _) = ui.allocate_exact_size(vec2(12.0, th.tabs_h), Sense::hover());
                ui.painter().circle_filled(dot.center(), 3.5, Color32::from_rgb(r, g, b));
                ui.label(RichText::new(&tab.cfg.name).font(theme::ui_bold(13.0)).color(Color32::WHITE));
                ui.add_space(8.0);
                if widgets::tool_button(ui, Glyph::Split, None, tab.panes.len() < layout::MAX_PANES).on_hover_text(format!("Split the focused pane ({})", keys::hint(Action::SplitPane))).clicked() {
                    split = true;
                }
                if widgets::tool_button(ui, Glyph::Dock, None, true).on_hover_text("Dock back into the main window (or drag this window onto its tab strip)").clicked() {
                    dock = true;
                }
                if widgets::tool_button(ui, Glyph::Gear, None, true).on_hover_text("Settings").clicked() {
                    gear = true;
                }
                let ctrl_w = 46.0 * 3.0;
                let rest = ui.available_rect_before_wrap();
                let bar = ui.max_rect();
                let drag_rect = Rect::from_min_max(pos2(rest.left(), bar.top()), pos2(rest.right() - ctrl_w, bar.bottom()));
                let drag = ui.interact(drag_rect, ui.scope_id().with("titlebar"), Sense::click_and_drag());
                let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
                if drag.double_clicked() {
                    ui.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                } else if drag.drag_started() {
                    ui.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    title_drag = true;
                }
                let mut x = rest.right() - ctrl_w;
                for icon in [ChromeIcon::Minimise, if maximized { ChromeIcon::Restore } else { ChromeIcon::Maximise }, ChromeIcon::Close] {
                    let r = Rect::from_min_max(pos2(x, bar.top()), pos2(x + 46.0, bar.bottom()));
                    x += 46.0;
                    if window_button(ui, r, icon) {
                        match icon {
                            ChromeIcon::Minimise => ui.send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
                            // Closing the window keeps the tab and its Claudes: it goes back to the main window.
                            ChromeIcon::Close => dock = true,
                            _ => ui.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized)),
                        }
                    }
                }
            });
        });
        if title_drag {
            self.window_drag = Some(id);
        }
        if gear {
            self.prefs_open = !self.prefs_open || self.prefs_owner != id;
            self.prefs_owner = id;
        }
        if split {
            let focused = self.tabs[index].focused;
            self.apply(focused, PaneAction::Split, &ctx);
        }
        let had_lightbox = self.lightbox.is_some();
        let rects = egui::CentralPanel::no_frame()
            .show(ui, |ui| {
                let full = ui.max_rect();
                ui.painter().rect_filled(full, 0, th.bg);
                let mut child = ui.new_child(UiBuilder::new().max_rect(full.shrink(th.margin)));
                self.grid(&mut child)
            })
            .inner;
        self.handle_drops(&ctx, &rects);
        self.overlays(&ctx, id, had_lightbox);
        ui.painter().rect_stroke(ctx.content_rect(), 0, Stroke::new(1.0, gray(0x33)), egui::StrokeKind::Inside);
        let rects = std::mem::replace(&mut self.pane_rects, main_rects);
        let area = std::mem::replace(&mut self.last_area, main_area);
        self.views.insert(id, (rects, area));
        self.transcript_rects = main_transcripts;
        self.active = main_active.min(self.tabs.len().saturating_sub(1));
        dock
    }

    /// Show the tab for `dir`, creating one if there isn't any, and bring the window forward.
    fn open_folder(&mut self, dir: PathBuf, ctx: &egui::Context) {
        let same = |a: &std::path::Path, b: &std::path::Path| a.to_string_lossy().trim_end_matches(['\\', '/']).eq_ignore_ascii_case(b.to_string_lossy().trim_end_matches(['\\', '/']));
        match self.tabs.iter().position(|t| same(&t.cfg.cwd, &dir)) {
            Some(i) if self.tabs[i].cfg.detached => ctx.send_viewport_cmd_to(detached_id(self.tabs[i].cfg.id), egui::ViewportCommand::Focus),
            Some(i) => {
                self.active = i;
                self.dirty = true;
            }
            None => {
                let cfg = new_tab_config(&dir, self.tabs.len(), self.default_panes);
                self.start_tab = Some(cfg.id);
                self.tabs.push(Tab::new(cfg));
                self.active = self.tabs.len() - 1;
                self.dirty = true;
            }
        }
        self.focus_input = true;
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
    }

    fn add_tab(&mut self) {
        let Some(dir) = rfd::FileDialog::new().set_title("Folder for the new tab").pick_folder() else { return };
        let cfg = new_tab_config(&dir, self.tabs.len(), self.default_panes);
        self.start_tab = Some(cfg.id);
        self.tabs.push(Tab::new(cfg));
        self.active = self.tabs.len() - 1;
        self.focus_input = true;
        self.dirty = true;
    }

    fn grid(&mut self, ui: &mut Ui) -> Vec<(usize, Rect)> {
        let area = ui.available_rect_before_wrap();
        if self.tabs.is_empty() {
            self.pane_rects.clear();
            self.drag = None;
            self.empty_state(ui, area);
            return Vec::new();
        }
        let th = theme::cur();
        let gap = th.gap;
        let ctx = ui.ctx().clone();
        let tab = &mut self.tabs[self.active];
        tab.focused = tab.focused.min(tab.panes.len() - 1);
        tab.zoomed = tab.zoomed.filter(|z| *z < tab.panes.len());
        let zoomed = tab.zoomed;
        let rects: Vec<(usize, Rect)> = match zoomed {
            Some(z) => vec![(z, area)],
            None => tab.cfg.layout.rects(area, gap),
        };
        let tab_id = tab.cfg.id;
        let mut rects = rects;
        let snap = !self.animations || self.splitting || self.last_area != Some(area);
        self.last_area = Some(area);
        self.splitting = false;
        let dt = ctx.input(|i| i.stable_dt).min(0.05);
        let k = 1.0 - (-dt * 18.0).exp();
        let mut moving = false;
        for (i, target) in rects.iter_mut() {
            let start = Rect::from_center_size(target.center(), target.size() * 0.94);
            let cur = self.anim.entry((tab_id, *i)).or_insert(if snap { *target } else { start });
            let gap_left = (cur.min - target.min).abs().max_elem().max((cur.max - target.max).abs().max_elem());
            if snap || gap_left < 0.75 {
                *cur = *target;
            } else {
                cur.min += (target.min - cur.min) * k;
                cur.max += (target.max - cur.max) * k;
                moving = true;
                *target = cur.round();
            }
        }
        if moving {
            ctx.request_repaint();
        }
        self.pane_rects = rects.clone();
        let focus_t = |i: usize, focused: bool| -> f32 {
            if self.animations { theme::ease(ctx.animate_bool_with_time(egui::Id::unique(("pane_focus", tab_id, i)), focused, 0.22)) } else { focused as u8 as f32 }
        };

        if th.shadow && th.halo == 0.0 {
            for &(_, rect) in &rects {
                theme::lift(ui.painter(), rect, th.radius);
            }
        }
        if th.halo > 0.0 {
            let beat = pulse(&ctx);
            for &(i, rect) in &rects {
                let pane = &tab.panes[i];
                let level = if self.highlight_attention { pane.session.as_ref().map_or(Attn::None, attn_of) } else { Attn::None };
                let tint = pane.inp.color.filter(|_| pane.session.is_some());
                let halo = match level {
                    Attn::Input => Some((th.attention, 0.45 + 0.5 * beat, 34)),
                    _ if focus_t(i, tab.focused == i) > 0.01 => Some((tint.unwrap_or(th.focus), 0.85 * focus_t(i, tab.focused == i), 34)),
                    Attn::Done => Some((th.green, 0.55, 24)),
                    Attn::None => None,
                };
                if let Some((color, strength, blur)) = halo {
                    theme::halo(ui.painter(), rect, th.radius, color, strength, blur);
                }
            }
        }

        let clicked_at = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None });
        let released_at = ui.input(|i| if i.pointer.any_click() { i.pointer.interact_pos() } else { None });
        let mut actions = Vec::new();
        for &(i, rect) in &rects {
            if clicked_at.is_some_and(|p| rect.contains(p)) && i != self.tabs[self.active].focused {
                actions.push((i, PaneAction::Focus));
            }
            if released_at.is_some_and(|p| rect.contains(p)) {
                self.click_refocus = true;
            }
            let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("pane", self.tabs[self.active].cfg.id, i)));
            child.set_clip_rect(rect);
            let tab = &mut self.tabs[self.active];
            let before = (tab.cfg.history.len(), tab.cfg.history.last().cloned());
            std::mem::swap(&mut tab.panes[i].inp.history, &mut tab.cfg.history);
            let action = self.pane_ui(&mut child, i, rect);
            let tab = &mut self.tabs[self.active];
            std::mem::swap(&mut tab.panes[i].inp.history, &mut tab.cfg.history);
            if tab.cfg.history.len() > 500 {
                let extra = tab.cfg.history.len() - 500;
                tab.cfg.history.drain(..extra);
            }
            if (tab.cfg.history.len(), tab.cfg.history.last().cloned()) != before {
                self.dirty = true;
            }
            if let Some(a) = action {
                actions.push((i, a));
            }
        }
        ui.allocate_rect(area, Sense::hover());

        if self.highlight_attention {
            let beat = pulse(&ctx);
            let tab = &self.tabs[self.active];
            for &(i, rect) in &rects {
                let level = tab.panes.get(i).and_then(|p| p.session.as_ref()).map_or(Attn::None, attn_of);
                if level == Attn::None {
                    continue;
                }
                let (text, color) = if level == Attn::Input { ("NEEDS INPUT", theme::mix(th.attention, Color32::WHITE, 0.3 * beat)) } else { ("FINISHED", th.green) };
                let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::new(10.5, egui::FontFamily::Name("bold".into())), Color32::BLACK);
                let size = galley.size() + vec2(14.0, 5.0);
                let top = if th.glow { rect.top() + (th.header - size.y) / 2.0 } else { rect.top() };
                let pill = Rect::from_min_size(pos2(rect.center().x - size.x / 2.0, top), size);
                let radius = if th.glow { CornerRadius::same(8) } else { CornerRadius { nw: 0, ne: 0, sw: 6, se: 6 } };
                ui.painter().rect_filled(pill, radius, color);
                ui.painter().galley(pill.center() - galley.size() / 2.0, galley, Color32::BLACK);
            }
        }

        if zoomed.is_none() && self.drag.is_none() {
            let tab = &mut self.tabs[self.active];
            for (split, strip) in tab.cfg.layout.splitters(area, gap) {
                let vertical = matches!(split, Split::Col(_));
                let hit = if vertical { strip.expand2(vec2(2.0, 0.0)) } else { strip.expand2(vec2(0.0, 2.0)) };
                let resp = ui.interact(hit, ui.scope_id().with(("split", tab.cfg.id, split)), Sense::click_and_drag());
                if resp.hovered() || resp.dragged() {
                    ctx.set_cursor_icon(if vertical { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::ResizeVertical });
                    let c = strip.center();
                    let line = if vertical { Rect::from_center_size(c, vec2(2.0, strip.height() - 12.0)) } else { Rect::from_center_size(c, vec2(strip.width() - 12.0, 2.0)) };
                    if th.glow {
                        theme::halo(ui.painter(), line, 1, th.focus, 0.6, 8);
                    }
                    ui.painter().rect_filled(line, 1, theme::alpha(th.focus, if resp.dragged() { 1.0 } else { 0.6 }));
                }
                if resp.double_clicked() {
                    tab.cfg.layout.equalize(split);
                    self.dirty = true;
                } else if resp.dragged() {
                    self.splitting = true;
                    if let Some(p) = resp.interact_pointer_pos() {
                        let delta = if vertical { p.x - strip.center().x } else { p.y - strip.center().y };
                        if delta.abs() >= 0.5 {
                            tab.cfg.layout.drag_split(split, delta, area, gap);
                            self.dirty = true;
                        }
                    }
                }
            }
        }

        // Where a column divider meets a row divider, one handle moves both.
        if zoomed.is_none() && self.drag.is_none() {
            let tab = &mut self.tabs[self.active];
            let strips = tab.cfg.layout.splitters(area, gap);
            let mut joints: Vec<(usize, Vec<(usize, usize)>, egui::Pos2)> = Vec::new();
            for (split, strip) in &strips {
                let Split::Col(c) = *split else { continue };
                let mut rows: Vec<(usize, usize, f32)> = strips
                    .iter()
                    .filter_map(|(s, r)| match *s {
                        Split::Row(cc, rr) if cc == c || cc == c + 1 => Some((cc, rr, r.center().y)),
                        _ => None,
                    })
                    .collect();
                rows.sort_by(|a, b| a.2.total_cmp(&b.2));
                for (cc, rr, y) in rows {
                    match joints.last_mut() {
                        // Rows on either side that line up share a handle.
                        Some((jc, members, at)) if *jc == c && (at.y - y).abs() < 10.0 => members.push((cc, rr)),
                        _ => joints.push((c, vec![(cc, rr)], pos2(strip.center().x, y))),
                    }
                }
            }
            for (c, members, at) in joints {
                let hit = Rect::from_center_size(at, Vec2::splat(gap.max(6.0) + 12.0));
                let resp = ui.interact(hit, ui.scope_id().with(("joint", tab.cfg.id, c, members[0])), Sense::click_and_drag());
                if resp.hovered() || resp.dragged() {
                    ctx.set_cursor_icon(egui::CursorIcon::Move);
                    let color = theme::alpha(th.focus, if resp.dragged() { 1.0 } else { 0.7 });
                    let arm = gap.max(6.0) / 2.0 + 14.0;
                    ui.painter().line_segment([at - vec2(arm, 0.0), at + vec2(arm, 0.0)], Stroke::new(2.0, color));
                    ui.painter().line_segment([at - vec2(0.0, arm), at + vec2(0.0, arm)], Stroke::new(2.0, color));
                    ui.painter().circle_filled(at, 4.0, color);
                }
                if resp.double_clicked() {
                    tab.cfg.layout.equalize(Split::Col(c));
                    for (cc, rr) in &members {
                        tab.cfg.layout.equalize(Split::Row(*cc, *rr));
                    }
                    self.dirty = true;
                } else if resp.dragged() {
                    self.splitting = true;
                    if let Some(p) = resp.interact_pointer_pos() {
                        let d = p - at;
                        if d.x.abs() >= 0.5 {
                            tab.cfg.layout.drag_split(Split::Col(c), d.x, area, gap);
                            self.dirty = true;
                        }
                        if d.y.abs() >= 0.5 {
                            for (cc, rr) in &members {
                                tab.cfg.layout.drag_split(Split::Row(*cc, *rr), d.y, area, gap);
                            }
                            self.dirty = true;
                        }
                    }
                }
            }
        }

        if let Some(src) = self.drag.filter(|_| self.drag_tab == tab_id) {
            let pointer = ui.input(|i| i.pointer.latest_pos());
            // Ask Windows, not egui: the drag may be over another of our windows.
            let down = crate::os::left_down();
            let cross = self.cross_target(&ctx);
            self.cross = cross.map(|c| c.hint);
            let pointer = if cross.is_some() { None } else { pointer };
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            let target = pointer.and_then(|p| rects.iter().find(|(i, r)| *i != src && r.contains(p)).map(|(i, r)| (*i, *r, layout::zone_at(*r, p))));
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("pane_drag")));
            if let Some((_, r)) = rects.iter().find(|(i, _)| *i == src) {
                painter.rect_filled(*r, th.radius, Color32::from_black_alpha(120));
            }
            if let Some((_, r, zone)) = target {
                let z = layout::zone_rect(r, zone).shrink(3.0);
                painter.rect_filled(z, th.radius, theme::alpha(th.focus, 0.2));
                painter.rect_stroke(z, th.radius, Stroke::new(2.0, th.focus), egui::StrokeKind::Inside);
                let hint = match zone {
                    Zone::Swap => "swap places",
                    Zone::Left => "dock left",
                    Zone::Right => "dock right",
                    Zone::Above => "dock above",
                    Zone::Below => "dock below",
                };
                painter.text(z.center(), Align2::CENTER_CENTER, hint, FontId::monospace(14.0), Color32::WHITE);
            }
            if let Some(p) = pointer {
                let chip = Rect::from_min_size(p + vec2(14.0, 12.0), vec2(64.0, 22.0));
                painter.rect_filled(chip, theme::round(5), theme::mix(th.pane_bg, th.focus, 0.35));
                painter.rect_stroke(chip, theme::round(5), Stroke::new(1.0, th.focus), egui::StrokeKind::Inside);
                painter.text(chip.center(), Align2::CENTER_CENTER, format!("⠿ {}", pane_label(src)), FontId::monospace(12.5), Color32::WHITE);
            }
            if !down {
                self.cross = None;
                if let Some(c) = cross {
                    self.move_pane_cross(src, c);
                } else if let Some(drop) = self.drop_tab.take() {
                    self.move_pane(src, drop);
                } else if let Some((dst, _, zone)) = target {
                    let tab = &mut self.tabs[self.active];
                    tab.cfg.layout.move_to(src, dst, zone);
                    tab.focused = src;
                    self.focus_input = true;
                    self.dirty = true;
                }
                self.drag = None;
            }
            ctx.request_repaint();
        }

        let key = if self.tabs[self.active].cfg.detached { tab_id } else { 0 };
        if let Some(h) = self.cross.filter(|h| h.key == key) {
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("cross_drop")));
            let color = if h.ok { th.focus } else { th.red };
            painter.rect_filled(h.rect, th.radius, theme::alpha(color, 0.2));
            painter.rect_stroke(h.rect, th.radius, Stroke::new(2.0, color), egui::StrokeKind::Inside);
            painter.text(h.rect.center(), Align2::CENTER_CENTER, h.text, theme::ui_bold(13.0), Color32::WHITE);
            ctx.request_repaint();
        }
        for (i, action) in actions {
            self.apply(i, action, ui.ctx());
        }
        rects
    }

    fn empty_state(&mut self, ui: &mut Ui, area: Rect) {
        let resp = ui.interact(area, ui.scope_id().with("empty_add_tab"), Sense::click());
        let enter = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        let color = if resp.hovered() { accent() } else { gray(0xbb) };
        ui.painter().text(area.center() - vec2(0.0, 14.0), Align2::CENTER_CENTER, "+  Click to add a tab", FontId::monospace(18.0), color);
        ui.painter().text(
            area.center() + vec2(0.0, 14.0),
            Align2::CENTER_CENTER,
            crate::os::label("pick a folder; its four panes run Claude there · Ctrl+T or + also add tabs"),
            FontId::monospace(12.0),
            dim(),
        );
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() || enter {
            self.add_tab();
        }
    }

    fn apply(&mut self, i: usize, action: PaneAction, ctx: &egui::Context) {
        let tab = &mut self.tabs[self.active];
        if i >= tab.panes.len() {
            return;
        }
        let args = tab.launch(&self.launch).args();
        match action {
            PaneAction::DragStart => {
                if tab.zoomed.is_none() && tab.panes.len() > 1 {
                    self.drag = Some(i);
                    self.drag_tab = tab.cfg.id;
                }
                tab.focused = i;
            }
            PaneAction::Split => {
                let wide = self.pane_rects.iter().find(|(p, _)| *p == i).is_none_or(|(_, r)| r.width() >= r.height() * 1.15);
                let added = tab.split_pane(i, wide);
                let new = tab.focused;
                self.focus_input = true;
                self.dirty = true;
                if added && self.auto_start {
                    self.apply(new, PaneAction::Start { resume: false }, ctx);
                }
            }
            PaneAction::Remove => {
                tab.remove_pane(i);
                self.focus_input = true;
                self.dirty = true;
            }
            PaneAction::Focus => {
                tab.focused = i;
                self.focus_input = true;
            }
            PaneAction::ResumeId(id) => {
                tab.panes[i].saved_id = Some(id);
                self.apply(i, PaneAction::Start { resume: true }, ctx);
            }
            PaneAction::Start { resume } => {
                let pane = &mut tab.panes[i];
                let id = if resume { pane.saved_id.clone().filter(|id| transcript_exists(id)) } else { None };
                let env = [
                    ("CLAUDE_TAB".to_string(), format!("{}-{}", self.active + 1, tab.cfg.name.replace(' ', ""))),
                    ("CLAUDE_INSTANCE".to_string(), pane_label(i)),
                ];
                let mut session = Session::spawn(&tab.cfg.cwd, id.as_deref(), &args, &env, ctx);
                if let Some(text) = pane.inp.pending_send.take() {
                    session.send(text, std::mem::take(&mut pane.attachments));
                }
                pane.session = Some(session);
                pane.md = CommonMarkCache::default();
                pane.heights = view::HeightCache::default();
                pane.derived = None;
                pane.seen_sends = 0;
                tab.focused = i;
                self.focus_input = true;
                self.dirty = true;
            }
            PaneAction::Jump(entry) => {
                let pane = &mut tab.panes[i];
                pane.jump = Some(view::Jump { entry, at: std::time::Instant::now(), scrolled: false });
                pane.popup = None;
            }
            PaneAction::ToggleZoom => {
                tab.focused = i;
                tab.zoomed = if tab.zoomed.is_some() { None } else { Some(i) };
                self.focus_input = true;
            }
            PaneAction::Stop => {
                let pane = &mut tab.panes[i];
                if let Some(mut s) = pane.session.take() {
                    let used = s.entries.iter().any(|e| matches!(e, Entry::User { .. }));
                    if used {
                        pane.saved_id = s.session_id.clone();
                    }
                    s.kill();
                }
                pane.popup = None;
                pane.inp.model_picker = false;
                pane.inp.help = false;
                if tab.zoomed == Some(i) {
                    tab.zoomed = None;
                }
                self.dirty = true;
            }
        }
    }

    fn pane_ui(&mut self, ui: &mut Ui, i: usize, rect: Rect) -> Option<PaneAction> {
        let tab_index = self.active;
        let settings_closed = self.settings.is_none();
        let tab = &mut self.tabs[tab_index];
        let focused = tab.focused == i;
        let zoomed = tab.zoomed == Some(i);

        let tab_id = tab.cfg.id;
        let tab_cwd = tab.cfg.cwd.clone();
        let tab_name = tab.cfg.name.clone();
        let start_with = tab.launch(&self.launch);
        let can_move = !zoomed && tab.panes.len() > 1;
        let can_remove = tab.panes.len() > 1;
        let can_split = tab.panes.len() < layout::MAX_PANES;
        let highlight = self.highlight_attention;
        let th = theme::cur();
        let beat = pulse(ui.ctx());
        let pane = &mut tab.panes[i];
        let level = if highlight { pane.session.as_ref().map_or(Attn::None, attn_of) } else { Attn::None };
        let tint = pane.inp.color.filter(|_| pane.session.is_some());
        let anim_on = self.animations;
        let dragging = self.drag.is_some();
        let ctx = ui.ctx().clone();
        let ease_to = |salt: &str, on: bool, secs: f32| -> f32 {
            if anim_on { theme::ease(ctx.animate_bool_with_time(egui::Id::unique((salt, tab_id, i)), on, secs)) } else { on as u8 as f32 }
        };
        let t_focus = ease_to("pane_focus", focused, 0.22);
        let t_hover = ease_to("pane_hover", ui.rect_contains_pointer(rect), 0.15);
        let stroke = if th.glow {
            match level {
                Attn::Input => Stroke::new(2.0, theme::mix(th.border, th.info, 0.1 + 0.9 * beat)),
                Attn::Done => Stroke::new(1.5, th.green),
                Attn::None => {
                    let idle = theme::mix(th.border, Color32::WHITE, 0.12 * t_hover);
                    Stroke::new(1.0 + 0.6 * t_focus * th.halo, theme::mix(idle, tint.unwrap_or(th.focus), t_focus))
                }
            }
        } else {
            match (level, focused, tint) {
                (Attn::Input, _, _) => Stroke::new(2.0, theme::mix(th.border, th.info, 0.1 + 0.9 * beat)),
                (Attn::Done, _, _) => Stroke::new(1.5, th.green),
                (_, true, Some(c)) => Stroke::new(2.0, c),
                (_, true, None) => Stroke::new(1.5, th.focus),
                (_, false, Some(c)) => Stroke::new(1.0, c.gamma_multiply(0.5)),
                (_, false, None) => Stroke::new(1.0, th.border),
            }
        };
        // Glow themes use slightly see-through panes so the backdrop and halos tint them.
        let pane_fill = if th.halo > 0.0 { theme::alpha(th.pane_bg, 0.88) } else { th.pane_bg };
        ui.painter().rect_filled(rect, th.radius, pane_fill);
        if !highlight {
            let badge = pane.session.as_ref().and_then(|s| {
                if !s.pending.is_empty() && !focused {
                    Some(accent())
                } else if s.unseen {
                    Some(Color32::WHITE)
                } else {
                    None
                }
            });
            if let Some(color) = badge {
                let at = pos2(rect.left() + 16.0, rect.top() + 1.0);
                ui.painter().circle_filled(at, 6.0, th.pane_bg);
                ui.painter().circle_filled(at, 4.0, color);
            }
        }

        let mut header_action = None;
        let (chrome, inner, bar) = if th.glow {
            let bar = Rect::from_min_max(rect.min + vec2(1.5, 1.5), pos2(rect.right() - 1.5, rect.top() + th.header));
            let r = th.radius.saturating_sub(1);
            ui.painter().rect_filled(bar, CornerRadius { nw: r, ne: r, sw: 0, se: 0 }, theme::alpha(Color32::WHITE, 0.028 + 0.03 * t_focus + 0.012 * t_hover));
            let grab = ui.interact(bar, ui.scope_id().with(("pane_header", tab_id, i)), Sense::click_and_drag());
            if grab.double_clicked() {
                header_action = Some(PaneAction::ToggleZoom);
            } else if (grab.drag_started() || grab.dragged()) && can_move && !dragging {
                header_action = Some(PaneAction::DragStart);
            }
            if grab.hovered() && can_move {
                ctx.set_cursor_icon(egui::CursorIcon::Grab);
            }
            let (dot, status, status_color, title, busy) = match pane.session.as_ref() {
                None => (theme::alpha(th.dim, 0.7), String::new(), th.dim, tab_name.clone(), false),
                Some(s) => {
                    let (dot, status, color) = if !s.pending.is_empty() {
                        (th.attention, "needs input".to_string(), th.attention)
                    } else {
                        match s.status {
                            Status::Busy => {
                                let secs = s.busy_since.map(|t| t.elapsed().as_secs());
                                (th.accent, secs.map_or("working".to_string(), |n| format!("working · {}", view::fmt_secs(n))), th.accent)
                            }
                            Status::Idle => (th.green, "ready".to_string(), th.green),
                            Status::Starting => (th.dim, "starting…".to_string(), th.dim),
                            Status::Exited => (th.red, "stopped".to_string(), th.red),
                        }
                    };
                    let title = s.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| tab_name.clone());
                    (dot, status, color, title, s.status == Status::Busy)
                }
            };
            let p = ui.painter().with_clip_rect(Rect::from_min_max(bar.min, pos2(bar.right() - 72.0, bar.bottom())));
            let mid = bar.center().y;
            let dot_at = pos2(bar.left() + 17.0, mid);
            let ring = if busy { (5.5 + 3.5 * beat, 0.34 - 0.2 * beat) } else { (7.0, 0.16) };
            p.circle_filled(dot_at, ring.0, theme::alpha(dot, ring.1));
            p.circle_filled(dot_at, 3.5, dot);
            let lg = p.layout_no_wrap(pane_label(i), theme::ui_bold(11.5), Color32::PLACEHOLDER);
            let chip = Rect::from_min_size(pos2(bar.left() + 32.0, mid - 10.0), vec2(lg.size().x + 14.0, 20.0));
            p.rect_filled(chip, theme::round(6), theme::alpha(theme::mix(th.dim, tint.unwrap_or(th.focus), t_focus), 0.14 + 0.14 * t_focus));
            p.galley(pos2(chip.left() + 7.0, mid - lg.size().y / 2.0), lg, theme::mix(gray(0xb0), Color32::WHITE, t_focus));
            let title_rect = p.text(pos2(chip.right() + 10.0, mid), Align2::LEFT_CENTER, title, theme::ui_bold(13.0), theme::mix(gray(0x9c), Color32::WHITE, 0.25 + 0.75 * t_focus));
            p.text(pos2(title_rect.right() + 12.0, mid), Align2::LEFT_CENTER, status, theme::ui_font(11.5), status_color);
            let rule_y = bar.bottom();
            ui.painter().line_segment([pos2(bar.left(), rule_y), pos2(bar.right(), rule_y)], Stroke::new(1.0, theme::alpha(th.border, 0.9)));
            let inner = Rect::from_min_max(pos2(rect.left() + th.pad, bar.bottom() + 12.0), pos2(rect.right() - th.pad, rect.bottom() - th.pad));
            (rect.shrink(6.0), inner, Some(bar))
        } else {
            let c = rect.shrink(th.pad);
            (c, c, None)
        };
        ui.painter().rect_stroke(rect, th.radius, stroke, egui::StrokeKind::Inside);
        // A working Claude: the accent line runs round the whole pane.
        if pane.session.as_ref().is_some_and(|s| s.status == Status::Busy && s.pending.is_empty()) || preview_working() {
            // Only while its window is in front: behind a game it would redraw everything 30 times a second.
            if anim_on && ctx.input(|i| i.viewport().focused != Some(false)) {
                theme::runner(ui.painter(), rect.shrink(1.0), th.radius, th.accent, ctx.input(|i| i.time));
                ctx.request_repaint_after(std::time::Duration::from_millis(33));
            } else {
                ui.painter().rect_stroke(rect, th.radius, Stroke::new(1.5, th.accent), egui::StrokeKind::Inside);
            }
        }
        let mut ui = ui.new_child(UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));

        let Some(session) = pane.session.as_mut() else {
            let body = inner;
            let resp = ui.interact(body, ui.scope_id().with("start"), Sense::click());
            let hover = resp.hovered();
            let sel_now = pane.inp.resume_sel;
            let list_top;
            let list_rect;
            let (row_h, row_step, rows_from) = if th.glow { (38.0, 42.0, 30.0) } else { (34.0, 36.0, 22.0) };
            if th.glow {
                let t_cta = ease_to("pane_cta", sel_now == 0 && (hover || focused), 0.18);
                let cx = body.center().x;
                let tile_y = body.top() + (body.height() * 0.2).clamp(46.0, 170.0);
                let tile = Rect::from_center_size(pos2(cx, tile_y), Vec2::splat(58.0 + 4.0 * t_cta));
                let clip = ui.painter().with_clip_rect(rect.shrink(2.0));
                theme::halo(&clip, tile, 18, th.focus, 0.16 + 0.5 * t_cta, 32);
                clip.rect_filled(tile, theme::round(18), theme::alpha(Color32::WHITE, 0.045 + 0.055 * t_cta));
                clip.rect_stroke(tile, theme::round(18), Stroke::new(1.0, theme::mix(theme::alpha(Color32::WHITE, 0.13), th.focus, 0.25 + 0.75 * t_cta)), egui::StrokeKind::Inside);
                icons::plus(&clip, tile.center(), 9.0 + t_cta, Stroke::new(2.0, theme::mix(gray(0xa0), Color32::WHITE, t_cta)));

                // Keycaps stand in for a sentence of instructions.
                let keys = [("Enter", "new"), ("↑ ↓", "recent")];
                let caps: Vec<_> = keys
                    .iter()
                    .map(|(k, word)| (clip.layout_no_wrap(k.to_string(), theme::ui_bold(11.0), Color32::PLACEHOLDER), clip.layout_no_wrap(word.to_string(), theme::ui_font(11.5), Color32::PLACEHOLDER)))
                    .collect();
                let caps_w: f32 = caps.iter().map(|(k, w)| k.size().x + 12.0 + 6.0 + w.size().x).sum::<f32>() + 18.0 * (caps.len() - 1) as f32;
                let keys_y = tile.bottom() + 24.0;
                let mut x = cx - caps_w / 2.0;
                for (k, word) in caps {
                    let cap = Rect::from_min_size(pos2(x, keys_y - 9.0), vec2(k.size().x + 12.0, 18.0));
                    clip.rect_filled(cap, theme::round(5), theme::alpha(Color32::WHITE, 0.06));
                    clip.rect_stroke(cap, theme::round(5), Stroke::new(1.0, theme::alpha(Color32::WHITE, 0.14)), egui::StrokeKind::Inside);
                    clip.galley(pos2(cap.left() + 6.0, keys_y - k.size().y / 2.0), k, gray(0xc8));
                    let wx = cap.right() + 6.0;
                    x = wx + word.size().x + 18.0;
                    clip.galley(pos2(wx, keys_y - word.size().y / 2.0), word, th.dim);
                }

                let mut chips: Vec<(icons::Icon, String, Color32)> = Vec::new();
                if let Some(folder) = tab_cwd.file_name() {
                    chips.push((icons::Icon::Folder, folder.to_string_lossy().to_string(), th.dim));
                }
                if start_with.skip_permissions {
                    chips.push((icons::Icon::Warn, "no prompts".to_string(), th.attention));
                } else {
                    let mode = match start_with.permission_mode.as_str() {
                        "acceptEdits" => "accepts edits",
                        "plan" => "plan mode",
                        "auto" => "auto",
                        _ => "asks first",
                    };
                    chips.push((icons::Icon::Ask, mode.to_string(), th.green));
                }
                if !start_with.model.trim().is_empty() {
                    chips.push((icons::Icon::Spark, start_with.model.trim().to_string(), th.info));
                }
                if !start_with.extra.trim().is_empty() {
                    chips.push((icons::Icon::Terminal, start_with.extra.trim().chars().take(28).collect(), th.dim));
                }
                let mut laid: Vec<_> = chips.into_iter().map(|(icon, text, color)| (icon, clip.layout_no_wrap(text, theme::ui_font(11.5), Color32::PLACEHOLDER), color)).collect();
                let width_of = |laid: &[(icons::Icon, std::sync::Arc<egui::Galley>, Color32)]| laid.iter().map(|(_, g, _)| g.size().x + 38.0).sum::<f32>() + 6.0 * laid.len().saturating_sub(1) as f32;
                while laid.len() > 1 && width_of(&laid) > body.width() - 8.0 {
                    laid.pop();
                }
                let mut x = cx - width_of(&laid) / 2.0;
                let chip_y = tile.bottom() + 54.0;
                for (icon, g, color) in laid {
                    let chip = Rect::from_min_size(pos2(x, chip_y - 12.0), vec2(g.size().x + 38.0, 24.0));
                    clip.rect_filled(chip, theme::round(12), theme::alpha(color, 0.09));
                    icons::draw(&clip, icon, pos2(chip.left() + 15.0, chip_y), theme::mix(color, Color32::WHITE, 0.15));
                    x = chip.right() + 6.0;
                    clip.galley(pos2(chip.left() + 28.0, chip_y - g.size().y / 2.0), g, theme::mix(color, Color32::WHITE, 0.35));
                }
                list_top = tile.bottom() + 84.0;
                let lw = (body.width() - 4.0).min(640.0);
                list_rect = Rect::from_min_max(pos2(cx - lw / 2.0, list_top), pos2(cx + lw / 2.0, body.bottom()));
            } else {
                if hover && sel_now == 0 {
                    ui.painter().rect_filled(rect.shrink(1.0), 4, th.hover);
                }
                ui.painter().text(
                    body.left_top() + vec2(4.0, 2.0),
                    Align2::LEFT_TOP,
                    format!("{}  ·  {}", pane_label(i), tab_cwd.display()),
                    FontId::monospace(12.0),
                    dim(),
                );
                let cta_color = if hover && sel_now == 0 || focused && sel_now == 0 { accent() } else { gray(0xbb) };
                let cta_y = body.top() + (body.height() * 0.22).clamp(40.0, 140.0);
                ui.painter().text(
                    pos2(body.center().x, cta_y),
                    Align2::CENTER_CENTER,
                    "+  Click anywhere here for a new Claude",
                    FontId::monospace(17.0),
                    cta_color,
                );
                ui.painter().text(
                    pos2(body.center().x, cta_y + 24.0),
                    Align2::CENTER_CENTER,
                    "or press Enter · ↑↓ to pick a conversation below, Enter to continue it",
                    FontId::monospace(12.0),
                    dim(),
                );
                ui.painter().text(
                    pos2(body.center().x, cta_y + 46.0),
                    Align2::CENTER_CENTER,
                    format!("{} {}  ·  ⚙ to change", if start_with.skip_permissions { "⚠" } else { "▸" }, start_with.summary()),
                    FontId::monospace(11.5),
                    if start_with.skip_permissions { theme::mix(th.attention, th.dim, 0.35) } else { dim() },
                );
                list_top = cta_y + 74.0;
                list_rect = Rect::from_min_max(pos2(body.left() + 12.0, list_top), pos2(body.right() - 12.0, body.bottom() - 4.0));
            }
            let mut chosen: Option<String> = None;
            let recent = self.tabs[tab_index].recent_sessions(ui.ctx());
            let pane = &mut self.tabs[tab_index].panes[i];
            if list_rect.height() > 40.0 {
                let mut items: Vec<crate::session::PastSession> = recent.unwrap_or_default();
                if th.glow {
                    if !items.is_empty() {
                        let label = ui.painter().text(list_rect.left_top() + vec2(14.0, 6.0), Align2::LEFT_TOP, "Recent", theme::ui_bold(11.0), theme::alpha(th.dim, 0.9));
                        ui.painter().line_segment([pos2(label.right() + 10.0, label.center().y), pos2(list_rect.right() - 14.0, label.center().y)], Stroke::new(1.0, theme::alpha(Color32::WHITE, 0.07)));
                    }
                } else {
                    ui.painter().text(list_rect.left_top(), Align2::LEFT_TOP, "Recent conversations in this folder", FontId::monospace(12.5), gray(0xaa));
                }
                let mut y = list_rect.top() + rows_from;
                let mut row_ids: Vec<String> = Vec::new();
                if let Some(last) = pane.saved_id.as_deref() {
                    if let Some(pos) = items.iter().position(|s| s.id == last) {
                        let s = items.remove(pos);
                        items.insert(0, s);
                    }
                }
                for s in items {
                    if y + row_h > list_rect.bottom() {
                        break;
                    }
                    let row = Rect::from_min_size(pos2(list_rect.left(), y), vec2(list_rect.width(), row_h));
                    let r = ui.interact(row, ui.scope_id().with(("recent", &s.id)), Sense::click());
                    row_ids.push(s.id.clone());
                    let k = row_ids.len();
                    if r.hovered() && footer::mouse_moved(&ui) {
                        pane.inp.resume_sel = k;
                    }
                    let selected = pane.inp.resume_sel == k;
                    let last_here = pane.saved_id.as_deref() == Some(s.id.as_str());
                    let head = if s.title.is_empty() { s.prompt.clone() } else { s.title.clone() };
                    if th.glow {
                        let t = if anim_on { theme::ease(ctx.animate_bool_with_time(ui.scope_id().with(("recent_t", &s.id)), selected, 0.12)) } else { selected as u8 as f32 };
                        if t > 0.01 {
                            ui.painter().rect_filled(row, theme::round(9), theme::alpha(Color32::WHITE, 0.055 * t));
                            let bar = Rect::from_min_size(pos2(row.left() + 3.0, row.center().y - 8.0 * t), vec2(2.5, 16.0 * t));
                            ui.painter().rect_filled(bar, 1, theme::alpha(th.accent, t));
                        }
                        let mid = row.center().y;
                        let tone = if last_here { th.accent } else { theme::mix(th.dim, Color32::WHITE, 0.5 * t) };
                        icons::bubble(ui.painter(), pos2(row.left() + 22.0, mid), tone);
                        let when = footer::ago(s.modified);
                        let wg = ui.painter().layout_no_wrap(when, theme::ui_font(11.5), theme::alpha(th.dim, 0.85));
                        let text_right = row.right() - wg.size().x - 26.0;
                        ui.painter().galley(pos2(row.right() - wg.size().x - 14.0, mid - wg.size().y / 2.0), wg, th.dim);
                        let p = ui.painter().with_clip_rect(Rect::from_min_max(row.min, pos2(text_right, row.bottom())));
                        p.text(pos2(row.left() + 40.0, mid), Align2::LEFT_CENTER, head.lines().next().unwrap_or_default(), theme::ui_font(13.0), theme::mix(gray(0xc4), Color32::WHITE, t));
                        // Fade long titles out instead of cutting them off.
                        let fade = Rect::from_min_max(pos2(text_right - 36.0, row.top() + 2.0), pos2(text_right, row.bottom() - 2.0));
                        let under = theme::mix(th.pane_bg, Color32::WHITE, 0.055 * t);
                        theme::gradient(ui.painter(), fade, theme::alpha(under, 0.0), under, theme::alpha(under, 0.0), under);
                    } else {
                        if selected {
                            ui.painter().rect_filled(row, 3, th.selection);
                        }
                        let head = if last_here { format!("↻ {head}   (last in this pane)") } else { head };
                        let p = ui.painter().with_clip_rect(row);
                        p.text(row.left_top() + vec2(6.0, 2.0), Align2::LEFT_TOP, head, FontId::monospace(13.0), if last_here { Color32::WHITE } else { gray(0xd0) });
                        p.text(
                            row.left_top() + vec2(6.0, 18.0),
                            Align2::LEFT_TOP,
                            if s.title.is_empty() { footer::ago(s.modified) } else { format!("{} · {}", footer::ago(s.modified), s.prompt.chars().take(160).collect::<String>()) },
                            FontId::monospace(11.0),
                            dim(),
                        );
                    }
                    if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        chosen = Some(s.id.clone());
                    }
                    y += row_step;
                }
                if focused && settings_closed {
                    let n = row_ids.len();
                    let (up, down, enter) = ui.input_mut(|i| {
                        (
                            i.consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                            i.consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                            i.consume_key(egui::Modifiers::NONE, Key::Enter),
                        )
                    });
                    if down {
                        pane.inp.resume_sel = (pane.inp.resume_sel + 1).min(n);
                    }
                    if up {
                        pane.inp.resume_sel = pane.inp.resume_sel.saturating_sub(1);
                    }
                    if enter {
                        let k = pane.inp.resume_sel;
                        pane.inp.resume_sel = 0;
                        if k == 0 || k > n {
                            return Some(PaneAction::Start { resume: false });
                        }
                        chosen = Some(row_ids[k - 1].clone());
                    }
                }
            }
            if let Some(id) = chosen {
                return Some(PaneAction::ResumeId(id));
            }
            let enter = focused && settings_closed && ui.input(|inp| inp.key_pressed(Key::Enter));
            if resp.hovered() && footer::mouse_moved(&ui) {
                let over_row = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| p.y > list_top + 20.0);
                if !over_row {
                    pane.inp.resume_sel = 0;
                }
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() || enter {
                return Some(PaneAction::Start { resume: false });
            }
            return overlay_controls(&mut ui, chrome, bar, zoomed, false, can_move && !th.glow, can_remove, can_split, None, None, None, None, &mut pane.popup).or(header_action);
        };

        let input_id = ui.scope_id().with(("input", tab_id, i));
        let fh_id = ui.scope_id().with(("footer_h", tab_id, i));
        let footer_h: f32 = ui.data(|d| d.get_temp(fh_id).unwrap_or(48.0));
        let scroll_h = (inner.height() - footer_h - 6.0).max(40.0);
        let verbose = pane.inp.verbose;
        let scroll_down = pane.seen_sends != session.sends;
        pane.seen_sends = session.sends;
        let transcript = egui::ScrollArea::vertical()
            .id_salt(("scroll", tab_id, i))
            .max_height(scroll_h)
            .min_scrolled_height(scroll_h)
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(&mut ui, |ui| {
                let above = view::transcript(ui, session, &mut pane.md, &mut self.lightbox, verbose, &mut pane.jump, &mut pane.heights);
                ui.add_space(8.0);
                if scroll_down {
                    ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                    ui.ctx().request_repaint();
                }
                above
            });
        self.transcript_rects.push(transcript.inner_rect);
        let at_bottom = transcript.state.clamped_offset().y + transcript.inner_rect.height() >= transcript.content_size.y - 4.0;
        pane.heights.at_bottom = at_bottom;
        if let Some(entry) = transcript.inner.filter(|_| !at_bottom) {
            if view::sticky_prompt(&mut ui, transcript.inner_rect, session, entry) {
                pane.jump = Some(view::Jump { entry, at: std::time::Instant::now(), scrolled: false });
            }
        }

        let footer_rect = Rect::from_min_max(pos2(inner.left(), inner.top() + scroll_h + 6.0), inner.max);
        let mut fui = ui.new_child(UiBuilder::new().max_rect(footer_rect).layout(egui::Layout::top_down(egui::Align::Min)));
        let fa = footer::footer(
            &mut fui,
            FooterCtx {
                inp: &mut pane.inp,
                attachments: &mut pane.attachments,
                session,
                md: &mut pane.md,
                focused,
                focus_request: &mut self.focus_input,
                input_id,
            },
        );
        let used = fui.min_rect().height();
        if (used - footer_h).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(fh_id, used));
            ui.ctx().request_discard("footer height changed");
        }

        if session.status == Status::Exited && session.entries.iter().any(|e| matches!(e, Entry::User { .. })) {
            if let Some(id) = session.session_id.clone().filter(|id| transcript_exists(id)) {
                pane.saved_id = Some(id);
            }
        }
        let key = (session.rev, session.entries.len(), session.status);
        // These walk the whole conversation. While text streams in, `rev` moves every frame, so
        // rebuild at once only when an entry was added or the status changed, else twice a second.
        const STREAMING_REBUILD: std::time::Duration = std::time::Duration::from_millis(500);
        let stale = match pane.derived.as_ref() {
            None => true,
            Some(d) if d.key == key => false,
            Some(d) if (d.key.1, d.key.2) != (key.1, key.2) => true,
            Some(d) => {
                let due = d.built.elapsed() >= STREAMING_REBUILD;
                if !due {
                    ui.ctx().request_repaint_after(STREAMING_REBUILD);
                }
                due
            }
        };
        if stale {
            pane.derived = Some(Derived { key, built: std::time::Instant::now(), agents: agent_list(session), artifacts: artifact_list(session), feed: feed::collect(session) });
        }
        let remote = session.remote_url.clone();
        let d = pane.derived.as_ref().expect("derived lists were just built");
        let overlay = overlay_controls(&mut ui, chrome, bar, zoomed, true, can_move && !th.glow, can_remove, can_split, Some(&d.agents), Some(&d.artifacts), Some(&d.feed), remote.as_deref(), &mut pane.popup);
        match fa {
            Some(FooterAction::Clear) => Some(PaneAction::Start { resume: false }),
            Some(FooterAction::Resume) => Some(PaneAction::Start { resume: true }),
            Some(FooterAction::ResumeId(id)) => Some(PaneAction::ResumeId(id)),
            Some(FooterAction::Stop) => Some(PaneAction::Stop),
            None => overlay.or(header_action),
        }
    }
}

struct AgentInfo {
    title: String,
    kind: String,
    steps: Vec<String>,
    running: bool,
}

fn agent_list(session: &Session) -> Vec<AgentInfo> {
    session
        .entries
        .iter()
        .filter_map(|e| match e {
            Entry::Tool { name, input, result, children, .. } if name == "Agent" || name == "Task" => Some(AgentInfo {
                title: input.get("description").and_then(|v| v.as_str()).unwrap_or("agent").to_string(),
                kind: input.get("subagent_type").and_then(|v| v.as_str()).unwrap_or("general-purpose").to_string(),
                steps: children.iter().map(|c| format!("{}({})", c.name, view::tool_summary(&c.name, &c.input))).collect(),
                running: result.is_none() && session.status != Status::Exited,
            }),
            _ => None,
        })
        .collect()
}

fn artifact_list(session: &Session) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let push = |title: String, url: String, out: &mut Vec<(String, String)>| {
        if !out.iter().any(|(_, u)| *u == url) {
            out.push((title, url));
        }
    };
    for e in &session.entries {
        match e {
            Entry::Tool { name, input, result: Some(r), .. } if name.to_lowercase().contains("artifact") && !r.is_error => {
                let title = input.get("title").and_then(|v| v.as_str()).unwrap_or("Artifact").to_string();
                for url in view::find_urls(&r.text).into_iter().filter(|u| u.contains("claude.ai")) {
                    push(title.clone(), url, &mut out);
                }
            }
            Entry::Text { text, .. } => {
                for url in view::find_urls(text).into_iter().filter(|u| u.contains("claude.ai") && u.contains("artifact")) {
                    push("Artifact".into(), url, &mut out);
                }
            }
            _ => {}
        }
    }
    out
}

fn overlay_controls(
    ui: &mut Ui,
    inner: Rect,
    bar: Option<Rect>,
    zoomed: bool,
    has_session: bool,
    can_grip: bool,
    can_remove: bool,
    can_split: bool,
    agents: Option<&[AgentInfo]>,
    artifacts: Option<&[(String, String)]>,
    feed: Option<&[feed::FeedItem]>,
    remote: Option<&str>,
    popup: &mut Option<Badge>,
) -> Option<PaneAction> {
    let mut action = None;
    let glow = bar.is_some();
    let hovered = glow || ui.rect_contains_pointer(inner.expand(6.0));
    let (mut x, y, h) = match bar {
        Some(b) => (b.right() - 8.0, b.center().y - 12.0, 24.0),
        None => (inner.right(), inner.top(), 20.0),
    };
    let icon_radius = if glow { 7 } else { 0 };
    let mut button = |ui: &mut Ui, sense: Sense, w: f32, salt: &str| -> (Rect, egui::Response) {
        x -= w;
        let r = Rect::from_min_size(pos2(x, y), vec2(w, h));
        x -= 3.0;
        let resp = ui.interact(r, ui.scope_id().with(("ov", salt)), sense);
        if glow {
            let t = ui.ctx().animate_bool_with_time(resp.id.with("hover"), resp.hovered(), 0.1);
            ui.painter().rect_filled(r, theme::round(7), theme::alpha(Color32::WHITE, 0.10 * t));
        } else {
            let fill = if resp.hovered() { gray(0x30) } else { theme::alpha(gray(0x16), 0.9) };
            ui.painter().rect_filled(r, 4, fill);
        }
        (r, resp)
    };
    if has_session && hovered {
        let (r, resp) = button(ui, Sense::click(), 22.0, "close");
        paint_icon(ui, r, ChromeIcon::Close, resp.hovered(), 0.8, icon_radius);
        if resp.on_hover_text(format!("End this Claude (resumable); {} closes the pane", keys::hint(Action::ClosePane))).clicked() {
            action = Some(PaneAction::Stop);
        }
    } else if can_remove && hovered {
        let (r, resp) = button(ui, Sense::click(), 22.0, "remove");
        paint_icon(ui, r, ChromeIcon::Close, resp.hovered(), 0.8, icon_radius);
        if resp.on_hover_text(format!("Close this pane ({})", keys::hint(Action::ClosePane))).clicked() {
            action = Some(PaneAction::Remove);
        }
    }
    if hovered {
        let (r, resp) = button(ui, Sense::click(), 22.0, "max");
        paint_icon(ui, r, if zoomed { ChromeIcon::Restore } else { ChromeIcon::Maximise }, resp.hovered(), 0.8, icon_radius);
        if resp.on_hover_text(format!("{} ({})", if zoomed { "Restore" } else { "Maximise" }, keys::hint(Action::ZoomPane))).clicked() {
            action = Some(PaneAction::ToggleZoom);
        }
    }
    if hovered && can_split {
        let (r, resp) = button(ui, Sense::click(), 22.0, "split");
        icons::plus(ui.painter(), r.center(), 4.5, Stroke::new(1.2, if resp.hovered() { Color32::WHITE } else { gray(0xb0) }));
        if resp.on_hover_text(format!("Split: new pane beside this one ({})", keys::hint(Action::SplitPane))).clicked() {
            action = Some(PaneAction::Split);
        }
    }
    if hovered && can_grip {
        let (r, resp) = button(ui, Sense::click_and_drag(), 22.0, "grip");
        ui.painter().text(r.center(), Align2::CENTER_CENTER, "⠿", FontId::monospace(13.0), if resp.hovered() { Color32::WHITE } else { gray(0xb0) });
        if resp.drag_started() {
            action = Some(PaneAction::DragStart);
        }
        resp.on_hover_cursor(egui::CursorIcon::Grab).on_hover_text("Drag to move this pane");
    }

    let mut badge_rects = Vec::new();
    if let Some(url) = remote {
        let (r, resp) = button(ui, Sense::click(), 30.0, "remote");
        ui.painter().text(r.center(), Align2::CENTER_CENTER, "RC", FontId::monospace(11.5), theme::green());
        if resp.on_hover_text(format!("Remote Control on: {url}\nClick to open")).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
    }
    if let Some(arts) = artifacts.filter(|a| !a.is_empty()) {
        let label = format!("◈ {}", arts.len());
        let (r, resp) = button(ui, Sense::click(), 44.0, "artifacts");
        ui.painter().text(r.center(), Align2::CENTER_CENTER, label, FontId::monospace(12.5), Color32::from_rgb(0x6c, 0xb6, 0xff));
        if resp.on_hover_text("Artifacts").clicked() {
            *popup = if *popup == Some(Badge::Artifacts) { None } else { Some(Badge::Artifacts) };
        }
        badge_rects.push((Badge::Artifacts, r));
    }
    if let Some(items) = feed.filter(|f| !f.is_empty()) {
        let (r, resp) = button(ui, Sense::click(), 44.0, "feed");
        ui.painter().text(r.center(), Align2::CENTER_CENTER, format!("≡ {}", items.len()), FontId::monospace(12.5), gray(0xc8));
        if resp.on_hover_text("Prompts, images and artifacts — click one to jump to it").clicked() {
            *popup = if *popup == Some(Badge::Feed) { None } else { Some(Badge::Feed) };
        }
        badge_rects.push((Badge::Feed, r));
    }
    if let Some(ags) = agents.filter(|a| !a.is_empty()) {
        let running = ags.iter().filter(|a| a.running).count();
        let (label, color) = if running > 0 { (format!("⧉ {running}"), accent()) } else { (format!("⧉ {}", ags.len()), dim()) };
        let (r, resp) = button(ui, Sense::click(), 44.0, "agents");
        ui.painter().text(r.center(), Align2::CENTER_CENTER, label, FontId::monospace(12.5), color);
        let tip = if running > 0 { format!("{running} agents working") } else { format!("{} agents finished", ags.len()) };
        if resp.on_hover_text(tip).clicked() {
            *popup = if *popup == Some(Badge::Agents) { None } else { Some(Badge::Agents) };
        }
        badge_rects.push((Badge::Agents, r));
    }

    let Some(which) = *popup else { return action };
    let Some(&(_, anchor)) = badge_rects.iter().find(|(b, _)| *b == which) else {
        *popup = None;
        return action;
    };
    let width = (inner.width() * 0.8).min(520.0);
    let area = egui::Area::new(ui.scope_id().with(("popup", which as u8)))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2((anchor.right() - width).max(inner.left()), anchor.bottom() + 4.0))
        .show(ui.ctx(), |ui| {
            Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_width(width);
                if which == Badge::Feed {
                    if let Some(entry) = feed::list_ui(ui, feed.unwrap_or_default(), inner.height() * 0.7) {
                        action = Some(PaneAction::Jump(entry));
                    }
                    return;
                }
                egui::ScrollArea::vertical().max_height(inner.height() * 0.7).show(ui, |ui| match which {
                    Badge::Agents => {
                        for a in agents.unwrap_or_default() {
                            let (dot, color) = if a.running { ("●", accent()) } else { ("●", theme::green()) };
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(dot).color(color));
                                ui.label(RichText::new(&a.title).strong());
                                ui.label(RichText::new(format!("{} · {} tool uses", a.kind, a.steps.len())).small().color(dim()));
                            });
                            for st in a.steps.iter().rev().take(if a.running { 5 } else { 2 }).rev() {
                                ui.add(egui::Label::new(RichText::new(format!("   ⎿ {st}")).monospace().small().color(dim())).truncate());
                            }
                            ui.add_space(4.0);
                        }
                    }
                    Badge::Feed => {}
                    Badge::Artifacts => {
                        for (title, url) in artifacts.unwrap_or_default() {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("◈").color(Color32::from_rgb(0x6c, 0xb6, 0xff)));
                                if ui.link(RichText::new(title).strong()).on_hover_text(url).clicked() {
                                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                                }
                            });
                            ui.label(RichText::new(url).small().color(dim()));
                            ui.add_space(4.0);
                        }
                    }
                });
            });
        });
    if area.response.clicked_elsewhere() && !badge_rects.iter().any(|(_, r)| ui.input(|i| i.pointer.interact_pos().is_some_and(|p| r.contains(p)))) {
        *popup = None;
    }
    action
}

fn take_key(ctx: &egui::Context, key: Key, pred: impl Fn(Modifiers) -> bool) -> bool {
    take_key_on(ctx, key, pred, cfg!(target_os = "macos"))
}

fn take_key_on(ctx: &egui::Context, key: Key, pred: impl Fn(Modifiers) -> bool, mac: bool) -> bool {
    ctx.input_mut(|i| {
        let mut with_option = false;
        let before = i.events.len();
        i.events.retain(|e| match e {
            egui::Event::Key { key: k, pressed: true, modifiers, .. } if *k == key && pred(*modifiers) => {
                with_option |= modifiers.alt;
                false
            }
            _ => true,
        });
        let hit = i.events.len() != before;
        if hit {
            let name = key.name();
            // On a Mac, Option with a key also types a character (π for Option+P).
            let stray = mac && with_option;
            i.events.retain(|e| match e {
                egui::Event::Key { key: k, pressed: false, .. } => *k != key,
                egui::Event::Text(t) => !stray && !t.eq_ignore_ascii_case(name),
                _ => true,
            });
        }
        hit
    })
}

#[derive(Clone, Copy)]
#[repr(u8)]
enum ChromeIcon {
    Minimise,
    Maximise,
    Restore,
    Close,
}

fn window_button(ui: &mut Ui, rect: Rect, icon: ChromeIcon) -> bool {
    let resp = ui.interact(rect, ui.scope_id().with(("winbtn", icon as u8)), Sense::click());
    paint_icon(ui, rect, icon, resp.hovered(), 1.0, 0);
    resp.clicked()
}

fn paint_icon(ui: &mut Ui, rect: Rect, icon: ChromeIcon, hovered: bool, k: f32, radius: u8) {
    if hovered {
        let bg = if matches!(icon, ChromeIcon::Close) { Color32::from_rgb(0xc4, 0x2b, 0x1c) } else { Color32::from_white_alpha(28) };
        ui.painter().rect_filled(rect, radius, bg);
    }
    let v = |x: f32, y: f32| vec2(x * k, y * k);
    let c = rect.center();
    let col = if hovered { Color32::WHITE } else { gray(0xb0) };
    let s = Stroke::new(1.2, col);
    let p = ui.painter();
    match icon {
        ChromeIcon::Minimise => {
            p.line_segment([c + v(-5.0, 0.0), c + v(5.0, 0.0)], s);
        }
        ChromeIcon::Maximise => {
            p.rect_stroke(Rect::from_center_size(c, Vec2::splat(9.0 * k)), 0, s, egui::StrokeKind::Middle);
        }
        ChromeIcon::Restore => {
            p.rect_stroke(Rect::from_center_size(c + v(-1.5, 1.5), Vec2::splat(7.0 * k)), 0, s, egui::StrokeKind::Middle);
            p.line_segment([c + v(-1.5, -4.5), c + v(4.5, -4.5)], s);
            p.line_segment([c + v(4.5, -4.5), c + v(4.5, 1.5)], s);
        }
        ChromeIcon::Close => {
            p.line_segment([c + v(-4.0, -4.0), c + v(4.0, 4.0)], s);
            p.line_segment([c + v(-4.0, 4.0), c + v(4.0, -4.0)], s);
        }
    }
}

fn edge_resize(ctx: &egui::Context) {
    use egui::{CursorIcon as C, ResizeDirection as D};
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let r = ctx.content_rect();
    let m = 5.0;
    let (l, rt, t, b) = (pos.x < r.left() + m, pos.x > r.right() - m, pos.y < r.top() + m, pos.y > r.bottom() - m);
    let (dir, cursor) = match (l, rt, t, b) {
        (true, _, true, _) => (D::NorthWest, C::ResizeNorthWest),
        (_, true, true, _) => (D::NorthEast, C::ResizeNorthEast),
        (true, _, _, true) => (D::SouthWest, C::ResizeSouthWest),
        (_, true, _, true) => (D::SouthEast, C::ResizeSouthEast),
        (true, _, _, _) => (D::West, C::ResizeWest),
        (_, true, _, _) => (D::East, C::ResizeEast),
        (_, _, true, _) => (D::North, C::ResizeNorth),
        (_, _, _, true) => (D::South, C::ResizeSouth),
        _ => return,
    };
    ctx.set_cursor_icon(cursor);
    if ctx.input(|i| i.pointer.primary_pressed()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
    }
}

fn encode_png(img: &egui::ColorImage) -> Option<Vec<u8>> {
    let [w, h] = img.resolution();
    let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_srgba_unmultiplied()).collect();
    let buf = image::RgbaImage::from_raw(w as u32, h as u32, rgba)?;
    let mut out = std::io::Cursor::new(Vec::new());
    buf.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.transcript_rects.clear();
        let requests = std::mem::take(&mut *self.inbox.lock().unwrap());
        for dir in requests {
            self.open_folder(dir, &ctx);
        }
        self.fix_active();
        // A tab made since the last frame: start Claude in each of its panes.
        if let Some(id) = self.start_tab.take() {
            if self.auto_start && self.tabs.get(self.active).is_some_and(|t| t.cfg.id == id) {
                for i in 0..self.tabs[self.active].panes.len() {
                    self.apply(i, PaneAction::Start { resume: false }, &ctx);
                }
                self.tabs[self.active].focused = 0;
            }
        }
        if !self.reopen.is_empty() {
            let (was, panes) = (self.active, std::mem::take(&mut self.reopen));
            for (tab_id, pane) in panes {
                let Some(ti) = self.tabs.iter().position(|t| t.cfg.id == tab_id) else { continue };
                let focused = self.tabs[ti].focused;
                self.active = ti;
                self.apply(pane, PaneAction::Start { resume: true }, &ctx);
                self.tabs[ti].focused = focused;
            }
            self.active = was;
        }
        if std::mem::take(&mut self.restart_now) {
            self.restart(&ctx);
        }
        self.main_active = self.active;
        if self.drag.is_none() {
            self.cross = None;
        }
        if let Some(prompt) = self.autostart.take_if(|_| !self.tabs.is_empty()) {
            self.apply(0, PaneAction::Start { resume: false }, &ctx);
            let tab = &mut self.tabs[self.active];
            if let Some(s) = tab.panes[0].session.as_mut() {
                s.send(prompt, Vec::new());
            }
        }
        // Ctrl +/-/0 change the zoom inside egui; remember whatever it ends up as.
        let zoom_now = ctx.zoom_factor();
        if (zoom_now - self.zoom).abs() > 0.001 {
            self.zoom = zoom_now;
            self.dirty = true;
        }
        if std::mem::take(&mut self.autoresume) && !self.tabs.is_empty() {
            // Reopen every pane of the active tab that has a saved conversation.
            let saved: Vec<usize> = self.tabs[self.active].panes.iter().enumerate().filter(|(_, p)| p.saved_id.is_some()).map(|(i, _)| i).collect();
            for i in saved {
                self.apply(i, PaneAction::Start { resume: true }, &ctx);
            }
        }
        let minimized = ctx.input(|i| i.viewport().minimized == Some(true));
        self.poll_sessions(&ctx, minimized);
        self.detached_windows(&ctx);
        self.fix_active();
        self.main_active = self.active;
        if minimized {
            if self.dirty {
                self.save();
            }
            return;
        }
        edge_resize(&ctx);
        self.handle_hotkeys(&ctx);
        self.fix_active();
        if self.file_view.is_some() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.file_view = None;
        }

        egui::Panel::top("tabs")
            .frame(Frame::new().fill(theme::cur().titlebar).inner_margin(Margin { left: if theme::cur().glow { 0 } else { 4 }, right: 0, top: 0, bottom: 0 }))
            .show(ui, |ui| self.tab_bar(ui));
        self.fix_active();

        let had_lightbox = self.lightbox.is_some();
        let rects = egui::CentralPanel::no_frame()
            .show(ui, |ui| {
                let th = theme::cur();
                let full = ui.max_rect();
                if th.halo > 0.0 {
                    theme::gradient(ui.painter(), full, th.bg, theme::mix(th.bg, th.bg2, 0.6), theme::mix(th.bg, th.bg2, 0.5), th.bg2);
                    let t = if self.ambient { ui.input(|i| i.time) as f32 } else { 0.0 };
                    let (w, h) = (full.width(), full.height());
                    let p = ui.painter().with_clip_rect(full);
                    theme::blob(&p, full.min + vec2(w * (0.20 + 0.12 * (t * 0.11).sin()), h * (0.28 + 0.16 * (t * 0.07).cos())), h * 0.95, th.focus, 0.16);
                    theme::blob(&p, full.min + vec2(w * (0.80 + 0.10 * (t * 0.09).cos()), h * (0.72 + 0.16 * (t * 0.05).sin())), h * 1.05, th.glow2, 0.11);
                    theme::blob(&p, full.min + vec2(w * (0.55 + 0.22 * (t * 0.04).sin()), h * (0.08 + 0.10 * (t * 0.06).cos())), h * 0.7, th.accent, 0.06);
                    if self.ambient && ui.input(|i| i.viewport().focused != Some(false)) {
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
                    }
                } else {
                    ui.painter().rect_filled(full, 0, th.bg);
                }
                let inner = full.shrink(th.margin);
                let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
                self.grid(&mut child)
            })
            .inner;
        self.handle_drops(&ctx, &rects);
        self.views.insert(0, (self.pane_rects.clone(), None));
        self.overlays(&ctx, 0, had_lightbox);
        self.settings_window(&ctx);
        ui.painter().rect_stroke(ctx.content_rect(), 0, Stroke::new(1.0, gray(0x33)), egui::StrokeKind::Inside);

        // Dragging a gap changes the layout every frame; write it once, when the mouse lets go.
        if self.dirty && !ctx.input(|i| i.pointer.any_down()) {
            self.save();
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        press_beside_line_selects_from_its_end(ctx, &self.transcript_rects, raw);
        instant_wheel(raw);
    }

    fn on_exit(&mut self) {
        self.save_state(true);
        #[cfg(unix)]
        crate::session::kill_children();
    }
}

fn write_state(json: String, wait: bool) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static LATEST: AtomicU64 = AtomicU64::new(0);
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let generation = LATEST.fetch_add(1, Ordering::SeqCst) + 1;
    let write = move || {
        let _guard = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        if LATEST.load(Ordering::SeqCst) != generation {
            return;
        }
        let path = config_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, json);
    };
    if wait {
        write();
    } else {
        std::thread::spawn(write);
    }
}

fn press_beside_line_selects_from_its_end(ctx: &egui::Context, transcripts: &[Rect], raw: &mut egui::RawInput) {
    use egui::{Event, PointerButton};
    let Some(press) = raw.events.iter().position(|e| matches!(e, Event::PointerButton { button: PointerButton::Primary, pressed: true, .. })) else {
        return;
    };
    let Event::PointerButton { pos, .. } = raw.events[press] else {
        return;
    };
    let Some(area) = transcripts.iter().find(|r| r.contains(pos)) else {
        return;
    };
    let Some(layer) = ctx.layer_id_at(pos) else {
        return;
    };
    let target = ctx.viewport(|vp| {
        let widgets: Vec<_> = vp.prev_pass.widgets.get_layer(layer).filter(|w| w.enabled && area.intersects(w.interact_rect)).collect();
        if widgets.iter().any(|w| w.sense.senses_click() && w.interact_rect.contains(pos)) {
            return None;
        }
        widgets
            .iter()
            .filter(|w| w.sense.senses_click() && w.sense.senses_drag())
            .map(|w| w.interact_rect)
            .filter(|r| r.right() < pos.x && r.left() >= area.left() && r.y_range().contains(pos.y))
            .max_by(|a, b| a.right().total_cmp(&b.right()))
            .map(|r| pos2(r.right() - 1.0, pos.y))
    });
    let Some(target) = target else {
        return;
    };
    for e in &mut raw.events[..=press] {
        match e {
            Event::PointerMoved(p) | Event::PointerButton { pos: p, .. } => *p = target,
            _ => {}
        }
    }
}

// egui eases any wheel step of 8 points or more over several frames; steps below that apply at once.
fn instant_wheel(raw: &mut egui::RawInput) {
    use egui::{Event, MouseWheelUnit, TouchPhase};
    const STEP: f32 = 7.5;
    const LINES_PER_NOTCH: f32 = 3.0;
    const LINE_HEIGHT: f32 = 20.0;
    let line = LINES_PER_NOTCH * LINE_HEIGHT;
    let page = raw.screen_rect.map_or(800.0, |r| r.height());
    let mut out = Vec::with_capacity(raw.events.len());
    for e in raw.events.drain(..) {
        let Event::MouseWheel { unit, delta, modifiers, phase: TouchPhase::Move, source } = e else {
            out.push(e);
            continue;
        };
        let points = match unit {
            MouseWheelUnit::Point => delta,
            MouseWheelUnit::Line => delta * line,
            MouseWheelUnit::Page => delta * page,
        };
        let n = (points.length() / STEP).ceil().max(1.0);
        for _ in 0..n as usize {
            out.push(Event::MouseWheel { unit: MouseWheelUnit::Point, delta: points / n, modifiers, phase: TouchPhase::Move, source });
        }
    }
    raw.events = out;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    fn texts(ctx: &egui::Context) -> Vec<String> {
        ctx.input(|i| i.events.iter().filter_map(|e| if let egui::Event::Text(t) = e { Some(t.clone()) } else { None }).collect())
    }

    #[test]
    fn option_shortcut_on_a_mac_does_not_type_its_character() {
        let ctx = egui::Context::default();
        ctx.input_mut(|i| i.events = vec![press(Key::P, Modifiers::ALT), egui::Event::Text("π".into())]);
        assert!(take_key_on(&ctx, Key::P, |m| m.alt && !m.ctrl, true));
        assert!(texts(&ctx).is_empty());
    }

    #[test]
    fn typing_survives_when_the_shortcut_is_not_pressed() {
        let ctx = egui::Context::default();
        ctx.input_mut(|i| i.events = vec![press(Key::P, Modifiers::NONE), egui::Event::Text("π".into())]);
        assert!(!take_key_on(&ctx, Key::P, |m| m.alt && !m.ctrl, true));
        assert_eq!(texts(&ctx), ["π"]);
    }

    #[test]
    fn other_text_is_kept_off_the_mac() {
        let ctx = egui::Context::default();
        ctx.input_mut(|i| i.events = vec![press(Key::P, Modifiers::ALT), egui::Event::Text("p".into()), egui::Event::Text("x".into())]);
        assert!(take_key_on(&ctx, Key::P, |m| m.alt && !m.ctrl, false));
        assert_eq!(texts(&ctx), ["x"]);
    }
}
