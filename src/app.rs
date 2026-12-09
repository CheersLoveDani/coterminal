use crate::session::{Img, Session, Status, media_for_path};
use crate::view::{self, ACCENT, DIM, ImageRef};
use egui::{Align2, Color32, CornerRadius, FontId, Frame, Key, Margin, Modifiers, Rect, RichText, Sense, Stroke, Ui, UiBuilder, Vec2, pos2, vec2};
use egui_commonmark::CommonMarkCache;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const BG: Color32 = Color32::from_gray(0x0c);
const PANE_BG: Color32 = Color32::from_gray(0x0f);
const BORDER: Color32 = Color32::from_gray(0x2a);
const FOCUS: Color32 = Color32::from_rgb(0x3b, 0x78, 0xff);
const GAP: f32 = 4.0;
const BYPASS: Color32 = Color32::from_rgb(0xff, 0x6b, 0x80);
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

#[derive(Serialize, Deserialize, Clone)]
struct TabConfig {
    id: u64,
    name: String,
    color: [u8; 3],
    cwd: PathBuf,
    sessions: Vec<Option<String>>,
}

#[derive(Serialize, Deserialize)]
struct Config {
    tabs: Vec<TabConfig>,
    active: usize,
    claude_args: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        let docs = dirs::document_dir().unwrap_or_default();
        let tsic = docs.join("Unreal Projects").join("TSIC");
        let defaults = [
            ("TSIC", tsic.clone()),
            ("TSIC", tsic.clone()),
            ("TSIC", tsic.clone()),
            ("Def Editor", docs.join("Projects").join("tsic-definition-editor")),
            ("Level Editor", docs.join("Unreal Projects").join("LevelEditor")),
            ("CCTV", docs.join("Projects").join("cctv")),
            ("Stream Thing", docs.join("Projects").join("stream-thing")),
        ];
        let tabs = defaults
            .iter()
            .enumerate()
            .map(|(i, (name, dir))| TabConfig { name: name.to_string(), ..new_tab_config(dir, i) })
            .collect();
        Self { tabs, active: 0, claude_args: vec!["--dangerously-skip-permissions".into()] }
    }
}

fn new_tab_config(cwd: &std::path::Path, index: usize) -> TabConfig {
    TabConfig {
        id: rand_id(),
        name: cwd.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Claude".into()),
        color: PALETTE[index % PALETTE.len()],
        cwd: cwd.to_path_buf(),
        sessions: vec![None; 4],
    }
}

fn rand_id() -> u64 {
    uuid::Uuid::new_v4().as_u64_pair().0
}

fn config_path() -> PathBuf {
    if let Some(p) = std::env::var_os("CLAUDE_GRID_CONFIG") {
        return PathBuf::from(p);
    }
    dirs::config_dir().unwrap_or_default().join("claude-grid").join("state.json")
}

#[derive(Default)]
struct Pane {
    session: Option<Session>,
    input: String,
    attachments: Vec<(Img, &'static str)>,
    md: CommonMarkCache,
    saved_id: Option<String>,
}

struct Tab {
    cfg: TabConfig,
    panes: Vec<Pane>,
    focused: usize,
    zoomed: Option<usize>,
}

impl Tab {
    fn new(cfg: TabConfig) -> Self {
        let panes = (0..4)
            .map(|i| Pane { saved_id: cfg.sessions.get(i).cloned().flatten(), ..Default::default() })
            .collect();
        Self { cfg, panes, focused: 0, zoomed: None }
    }

    fn busy(&self) -> bool {
        self.panes.iter().any(|p| p.session.as_ref().is_some_and(|s| s.status == Status::Busy))
    }

    fn unseen(&self) -> bool {
        self.panes.iter().any(|p| p.session.as_ref().is_some_and(|s| s.unseen))
    }
}

enum PaneAction {
    Focus,
    Start { resume: bool },
    ToggleZoom,
    Restore,
    Stop,
}

pub struct App {
    tabs: Vec<Tab>,
    active: usize,
    claude_args: Vec<String>,
    lightbox: Option<ImageRef>,
    focus_input: bool,
    renaming: Option<(usize, String)>,
    dirty: bool,
    autostart: Option<String>,
}

impl App {
    pub fn new() -> Self {
        let cfg: Config = std::fs::read_to_string(config_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let mut tabs: Vec<Tab> = cfg.tabs.into_iter().map(Tab::new).collect();
        if tabs.is_empty() {
            tabs = Config::default().tabs.into_iter().map(Tab::new).collect();
        }
        let active = cfg.active.min(tabs.len() - 1);
        Self {
            tabs,
            active,
            claude_args: cfg.claude_args,
            lightbox: None,
            focus_input: true,
            renaming: None,
            dirty: false,
            autostart: std::env::args().skip_while(|a| a != "--prompt").nth(1),
        }
    }

    fn save(&mut self) {
        let tabs = self
            .tabs
            .iter()
            .map(|t| TabConfig {
                sessions: t
                    .panes
                    .iter()
                    .map(|p| p.session.as_ref().and_then(|s| s.session_id.clone()).or_else(|| p.saved_id.clone()))
                    .collect(),
                ..t.cfg.clone()
            })
            .collect();
        let cfg = Config { tabs, active: self.active, claude_args: self.claude_args.clone() };
        let path = config_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string_pretty(&cfg) {
            let _ = std::fs::write(path, json);
        }
        self.dirty = false;
    }

    fn poll_sessions(&mut self, ctx: &egui::Context) {
        let mut any_busy = false;
        for (ti, tab) in self.tabs.iter_mut().enumerate() {
            for (pi, pane) in tab.panes.iter_mut().enumerate() {
                let Some(s) = pane.session.as_mut() else { continue };
                let before = s.session_id.clone();
                s.poll();
                if s.session_id != before {
                    pane.saved_id = s.session_id.clone();
                    self.dirty = true;
                }
                if ti == self.active && pi == tab.focused {
                    s.unseen = false;
                }
                any_busy |= s.status == Status::Busy;
            }
        }
        if any_busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn handle_hotkeys(&mut self, ctx: &egui::Context) {
        let zoom = ctx.input_mut(|i| i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Z));
        let next = ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Tab));
        let prev = ctx.input_mut(|i| i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab));
        let tab = &mut self.tabs[self.active];
        if zoom {
            tab.zoomed = if tab.zoomed.is_some() { None } else { Some(tab.focused) };
            self.focus_input = true;
        }
        let busy = tab.panes[tab.focused].session.as_ref().is_some_and(|s| s.status == Status::Busy);
        if busy && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if let Some(s) = tab.panes[tab.focused].session.as_mut() {
                s.interrupt();
            }
        }
        if next || prev {
            let n = self.tabs.len();
            self.active = if next { (self.active + 1) % n } else { (self.active + n - 1) % n };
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

    fn handle_drops(&mut self, ctx: &egui::Context, pane_rects: &[(usize, Rect)]) {
        let (dropped, pos) = ctx.input(|i| (i.raw.dropped_files.clone(), i.pointer.hover_pos()));
        if dropped.is_empty() {
            return;
        }
        let tab = &mut self.tabs[self.active];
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
                    if !pane.input.is_empty() && !pane.input.ends_with(' ') {
                        pane.input.push(' ');
                    }
                    pane.input.push_str(&format!("\"{}\"", path.display()));
                }
            }
        }
        self.focus_input = true;
    }

    fn tab_bar(&mut self, ui: &mut Ui) {
        let mut close = None;
        let mut select = None;
        let mut change_dir = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (i, tab) in self.tabs.iter_mut().enumerate() {
                let active = i == self.active;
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
                let galley = ui.painter().layout_no_wrap(label, FontId::proportional(12.5), Color32::WHITE);
                let width = (galley.size().x + 60.0).max(150.0);
                let (rect, resp) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
                ui.painter().rect_filled(rect, CornerRadius { nw: 6, ne: 6, sw: 0, se: 0 }, fill);
                let mut text_x = rect.left() + 12.0;
                if tab.busy() {
                    ui.painter().circle_filled(pos2(text_x + 3.0, rect.center().y), 3.5, ACCENT);
                    text_x += 12.0;
                } else if tab.unseen() {
                    ui.painter().circle_filled(pos2(text_x + 3.0, rect.center().y), 3.5, Color32::WHITE);
                    text_x += 12.0;
                }
                ui.painter().galley(pos2(text_x, rect.center().y - galley.size().y / 2.0), galley, Color32::WHITE);
                let x_rect = Rect::from_center_size(pos2(rect.right() - 14.0, rect.center().y), Vec2::splat(18.0));
                let x_resp = ui.interact(x_rect, ui.scope_id().with(("close", tab.cfg.id)), Sense::click());
                if x_resp.hovered() {
                    ui.painter().rect_filled(x_rect, 3, Color32::from_white_alpha(30));
                }
                ui.painter().text(x_rect.center(), Align2::CENTER_CENTER, "×", FontId::proportional(15.0), Color32::WHITE);
                if x_resp.clicked() {
                    close = Some(i);
                } else if resp.double_clicked() {
                    self.renaming = Some((i, tab.cfg.name.clone()));
                } else if resp.clicked() {
                    select = Some(i);
                }
                resp.on_hover_text(tab.cfg.cwd.display().to_string()).context_menu(|ui| {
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
            ui.add_space(6.0);
            if ui.add(egui::Button::new(RichText::new("+").size(16.0)).frame(false)).on_hover_text("New tab (pick a folder)").clicked() {
                if let Some(dir) = rfd::FileDialog::new().set_title("Folder for the new tab").pick_folder() {
                    let cfg = new_tab_config(&dir, self.tabs.len());
                    self.tabs.push(Tab::new(cfg));
                    self.active = self.tabs.len() - 1;
                    self.dirty = true;
                }
            }
            let ctrl_w = 46.0 * 3.0;
            let rest = ui.available_rect_before_wrap();
            let bar = ui.max_rect();
            let drag_rect = Rect::from_min_max(pos2(rest.left(), bar.top() - 6.0), pos2(rest.right() - ctrl_w, bar.bottom()));
            let drag = ui.interact(drag_rect, ui.scope_id().with("titlebar"), Sense::click_and_drag());
            let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            if drag.double_clicked() {
                ui.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            } else if drag.drag_started() {
                ui.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            let mut x = rest.right() - ctrl_w;
            let icons = [ChromeIcon::Minimise, if maximized { ChromeIcon::Restore } else { ChromeIcon::Maximise }, ChromeIcon::Close];
            for icon in icons {
                let r = Rect::from_min_max(pos2(x, bar.top() - 6.0), pos2(x + 46.0, bar.bottom()));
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
            if self.tabs.is_empty() {
                self.tabs.push(Tab::new(Config::default().tabs.remove(0)));
            }
            self.active = self.active.min(self.tabs.len() - 1);
            if i < self.active {
                self.active -= 1;
            }
            self.dirty = true;
        }
    }

    fn grid(&mut self, ui: &mut Ui) -> Vec<(usize, Rect)> {
        let area = ui.available_rect_before_wrap();
        let tab = &self.tabs[self.active];
        let rects: Vec<(usize, Rect)> = match tab.zoomed {
            Some(z) => vec![(z, area)],
            None => {
                let w = (area.width() - GAP) / 2.0;
                let h = (area.height() - GAP) / 2.0;
                (0..4)
                    .map(|i| {
                        let x = area.left() + (i % 2) as f32 * (w + GAP);
                        let y = area.top() + (i / 2) as f32 * (h + GAP);
                        (i, Rect::from_min_size(pos2(x, y), vec2(w, h)))
                    })
                    .collect()
            }
        };

        let clicked_at = ui.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None });
        let mut actions = Vec::new();
        for &(i, rect) in &rects {
            if clicked_at.is_some_and(|p| rect.contains(p)) && i != self.tabs[self.active].focused {
                actions.push((i, PaneAction::Focus));
            }
            let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("pane", self.tabs[self.active].cfg.id, i)));
            child.set_clip_rect(rect);
            if let Some(a) = self.pane_ui(&mut child, i, rect) {
                actions.push((i, a));
            }
        }
        ui.allocate_rect(area, Sense::hover());

        for (i, action) in actions {
            self.apply(i, action, ui.ctx());
        }
        rects
    }

    fn apply(&mut self, i: usize, action: PaneAction, ctx: &egui::Context) {
        let args = self.claude_args.clone();
        let tab = &mut self.tabs[self.active];
        match action {
            PaneAction::Focus => {
                tab.focused = i;
                self.focus_input = true;
            }
            PaneAction::Start { resume } => {
                let pane = &mut tab.panes[i];
                let id = if resume { pane.saved_id.clone() } else { None };
                let env = [
                    ("CLAUDE_TAB".to_string(), format!("{}-{}", self.active + 1, tab.cfg.name.replace(' ', ""))),
                    ("CLAUDE_INSTANCE".to_string(), PANE_LABELS[i].to_string()),
                ];
                pane.session = Some(Session::spawn(&tab.cfg.cwd, id.as_deref(), &args, &env, ctx));
                pane.md = CommonMarkCache::default();
                tab.focused = i;
                self.focus_input = true;
                self.dirty = true;
            }
            PaneAction::ToggleZoom => {
                tab.focused = i;
                tab.zoomed = if tab.zoomed.is_some() { None } else { Some(i) };
                self.focus_input = true;
            }
            PaneAction::Restore => {
                tab.zoomed = None;
                self.focus_input = true;
            }
            PaneAction::Stop => {
                let pane = &mut tab.panes[i];
                if let Some(mut s) = pane.session.take() {
                    pane.saved_id = s.session_id.clone().or(pane.saved_id.take());
                    s.kill();
                }
                if tab.zoomed == Some(i) {
                    tab.zoomed = None;
                }
                self.dirty = true;
            }
        }
    }

    fn pane_ui(&mut self, ui: &mut Ui, i: usize, rect: Rect) -> Option<PaneAction> {
        let tab_index = self.active;
        let tab = &mut self.tabs[tab_index];
        let focused = tab.focused == i;
        let zoomed = tab.zoomed == Some(i);
        let tab_label = format!("{}-{}", tab_index + 1, tab.cfg.name.replace(' ', ""));
        let tab_id = tab.cfg.id;
        let pane = &mut tab.panes[i];
        let stroke = if focused { Stroke::new(1.5, FOCUS) } else { Stroke::new(1.0, BORDER) };
        ui.painter().rect_filled(rect, 4, PANE_BG);
        ui.painter().rect_stroke(rect, 4, stroke, egui::StrokeKind::Inside);

        let inner = rect.shrink(6.0);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
        let mut action = None;

        let header_title = match &pane.session {
            Some(s) => {
                let id = s.session_id.as_deref().map(|id| &id[..8.min(id.len())]).unwrap_or("…");
                format!("{tab_label} / {} · {} · {id}", PANE_LABELS[i], s.model.as_deref().unwrap_or("claude"))
            }
            None => format!("{tab_label} / {}", PANE_LABELS[i]),
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(header_title).small().color(if focused { Color32::from_gray(0xd0) } else { DIM }));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if pane.session.is_some() && chrome_button(ui, ChromeIcon::Close, "End this Claude (resumable)") {
                    action = Some(PaneAction::Stop);
                }
                let max_tip = if zoomed { "Restore (Ctrl+Shift+Z)" } else { "Maximise (Ctrl+Shift+Z)" };
                if chrome_button(ui, if zoomed { ChromeIcon::Restore } else { ChromeIcon::Maximise }, max_tip) {
                    action = Some(PaneAction::ToggleZoom);
                }
                if zoomed && chrome_button(ui, ChromeIcon::Minimise, "Back to the grid") {
                    action = Some(PaneAction::Restore);
                }
            });
        });

        let Some(session) = pane.session.as_mut() else {
            let body = ui.available_rect_before_wrap();
            let resp = ui.interact(body, ui.scope_id().with("start"), Sense::click());
            let hover = resp.hovered();
            ui.painter().text(
                body.center() - vec2(0.0, 14.0),
                Align2::CENTER_CENTER,
                format!("{tab_label} / {}  -  click to start Claude", PANE_LABELS[i]),
                FontId::monospace(14.0),
                if hover { Color32::WHITE } else { DIM },
            );
            let mut resumed = false;
            if pane.saved_id.is_some() {
                let btn_rect = Rect::from_center_size(body.center() + vec2(0.0, 16.0), vec2(200.0, 24.0));
                let r = ui.put(btn_rect, egui::Button::new(RichText::new("↻ resume last session").small()));
                resumed = r.clicked();
            }
            let enter = focused && ui.input(|inp| inp.key_pressed(Key::Enter));
            if resumed {
                return Some(PaneAction::Start { resume: true });
            }
            if resp.clicked() || enter {
                return Some(PaneAction::Start { resume: false });
            }
            return action;
        };

        let input_id = ui.scope_id().with(("input", tab_id, i));
        let footer_h = 100.0 + if pane.attachments.is_empty() { 0.0 } else { 72.0 };
        let scroll_h = (ui.available_height() - footer_h).max(40.0);
        egui::ScrollArea::vertical()
            .id_salt(("scroll", tab_id, i))
            .max_height(scroll_h)
            .min_scrolled_height(scroll_h)
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(&mut ui, |ui| {
                ui.add_space(4.0);
                view::transcript(ui, session, &mut pane.md, &mut self.lightbox);
                ui.add_space(8.0);
            });

        ui.separator();
        if !pane.attachments.is_empty() {
            let mut remove = None;
            ui.horizontal(|ui| {
                for (k, (img, _)) in pane.attachments.iter().enumerate() {
                    let r = ui.add(
                        egui::Image::from_bytes(img.uri.clone(), img.bytes.clone())
                            .max_size(vec2(96.0, 64.0))
                            .corner_radius(3)
                            .sense(Sense::click()),
                    );
                    if r.on_hover_text("Click to remove").clicked() {
                        remove = Some(k);
                    }
                }
            });
            if let Some(k) = remove {
                pane.attachments.remove(k);
            }
        }

        let has_focus = ui.memory(|m| m.has_focus(input_id));
        let submit = has_focus && ui.input_mut(|inp| inp.consume_key(Modifiers::NONE, Key::Enter));
        let edit = egui::TextEdit::multiline(&mut pane.input)
            .id(input_id)
            .hint_text(if session.status == Status::Exited { "Claude has exited" } else { "❯ message Claude…  (Enter send · Shift+Enter newline · paste/drop images)" })
            .desired_rows(2)
            .desired_width(f32::INFINITY)
            .frame(Frame::new().fill(Color32::from_gray(0x16)).inner_margin(Margin::same(6)).corner_radius(4))
            .font(egui::TextStyle::Monospace);
        egui::ScrollArea::vertical().id_salt(("inputscroll", tab_id, i)).max_height(120.0).show(&mut ui, |ui| {
            ui.add(edit);
        });
        if focused && self.focus_input {
            ui.memory_mut(|m| m.request_focus(input_id));
            self.focus_input = false;
        }
        if submit && session.status != Status::Exited {
            let text = pane.input.trim().to_string();
            if !text.is_empty() || !pane.attachments.is_empty() {
                session.send(text, std::mem::take(&mut pane.attachments));
                pane.input.clear();
            }
        }

        let bypass = self.claude_args.iter().any(|a| a.contains("skip-permissions") || a == "bypassPermissions");
        ui.horizontal(|ui| match session.status {
            Status::Busy => {
                ui.add(egui::Spinner::new().size(11.0).color(ACCENT));
                let secs = session.busy_since.map(|t| t.elapsed().as_secs()).unwrap_or(0);
                ui.label(RichText::new(format!("Working… {secs}s · esc to interrupt")).small().color(ACCENT));
            }
            Status::Starting => {
                ui.label(RichText::new("starting…").small().color(DIM));
            }
            Status::Idle => {
                if bypass {
                    ui.label(RichText::new("⏵⏵ bypass permissions on").small().color(BYPASS));
                }
                ui.add(egui::Label::new(RichText::new(format!("· {}", session.cwd.display())).small().color(DIM)).truncate());
            }
            Status::Exited => {
                if ui.button(RichText::new("Claude exited — restart (resume)").small()).clicked() {
                    action = Some(PaneAction::Start { resume: true });
                }
            }
        });
        if session.status == Status::Exited && action.is_none() {
            pane.saved_id = session.session_id.clone().or(pane.saved_id.take());
        }
        action
    }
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
    paint_icon(ui, rect, icon, resp.hovered(), 1.0);
    resp.clicked()
}

fn chrome_button(ui: &mut Ui, icon: ChromeIcon, tip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(22.0, 18.0), Sense::click());
    paint_icon(ui, rect, icon, resp.hovered(), 0.8);
    resp.on_hover_text(tip).clicked()
}

fn paint_icon(ui: &mut Ui, rect: Rect, icon: ChromeIcon, hovered: bool, k: f32) {
    if hovered {
        let bg = if matches!(icon, ChromeIcon::Close) { Color32::from_rgb(0xc4, 0x2b, 0x1c) } else { Color32::from_white_alpha(28) };
        ui.painter().rect_filled(rect, 0, bg);
    }
    let v = |x: f32, y: f32| vec2(x * k, y * k);
    let c = rect.center();
    let col = if hovered { Color32::WHITE } else { Color32::from_gray(0xb0) };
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
        if let Some(prompt) = self.autostart.take() {
            self.apply(0, PaneAction::Start { resume: false }, &ctx);
            let tab = &mut self.tabs[self.active];
            if let Some(s) = tab.panes[0].session.as_mut() {
                s.send(prompt, Vec::new());
            }
        }
        self.poll_sessions(&ctx);
        edge_resize(&ctx);
        self.handle_hotkeys(&ctx);

        egui::Panel::top("tabs")
            .frame(Frame::new().fill(Color32::from_gray(0x1c)).inner_margin(Margin { left: 6, right: 0, top: 6, bottom: 0 }))
            .show(ui, |ui| self.tab_bar(ui));

        let rects = egui::CentralPanel::no_frame()
            .show(ui, |ui| {
                ui.painter().rect_filled(ui.max_rect(), 0, BG);
                let inner = ui.max_rect().shrink(GAP);
                let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
                self.grid(&mut child)
            })
            .inner;
        self.handle_drops(&ctx, &rects);
        view::lightbox_ui(&ctx, &mut self.lightbox);
        ui.painter().rect_stroke(ctx.content_rect(), 0, Stroke::new(1.0, Color32::from_gray(0x33)), egui::StrokeKind::Inside);

        if self.dirty {
            self.save();
        }
    }

    fn on_exit(&mut self) {
        self.save();
    }
}
