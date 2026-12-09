use base64::Engine;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

#[derive(Clone)]
pub struct Img {
    pub uri: String,
    pub bytes: egui::load::Bytes,
}

impl Img {
    pub fn from_bytes(bytes: Vec<u8>, ext: &str) -> Self {
        Self {
            uri: format!("bytes://{}.{}", uuid::Uuid::new_v4(), ext),
            bytes: egui::load::Bytes::from(bytes),
        }
    }

    pub fn from_base64(data: &str, media_type: &str) -> Option<Self> {
        let bytes = base64::engine::general_purpose::STANDARD.decode(data).ok()?;
        Some(Self::from_bytes(bytes, ext_for_media(media_type)))
    }
}

pub fn ext_for_media(media_type: &str) -> &'static str {
    match media_type {
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "png",
    }
}

pub fn media_for_path(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

pub struct ToolResult {
    pub text: String,
    pub images: Vec<Img>,
    pub is_error: bool,
}

pub enum Entry {
    User { text: String, images: Vec<Img> },
    Text { text: String, files: Vec<(PathBuf, Img)> },
    Thinking(String),
    Tool { id: String, name: String, input: Value, result: Option<ToolResult>, children: Vec<SubStep> },
    Bash { command: String, output: String },
    Info(String),
    Error(String),
    Done { duration_ms: u64, cost: f64, turns: u64 },
}

pub struct SubStep {
    pub name: String,
    pub input: Value,
}

#[derive(Clone)]
pub struct CommandInfo {
    pub name: String,
    pub description: String,
    pub hint: String,
}

#[derive(Clone)]
pub struct ModelInfo {
    pub value: String,
    pub resolved: String,
    pub display: String,
    pub description: String,
}

#[derive(Clone)]
pub struct McpServer {
    pub name: String,
    pub status: String,
}

pub struct PermissionRequest {
    pub request_id: String,
    pub tool_name: String,
    pub input: Value,
    pub suggestions: Value,
    pub tool_use_id: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Starting,
    Idle,
    Busy,
    Exited,
}

enum Incoming {
    Line(String),
    Stderr(String),
    Bash(String, String),
    Exited,
}

pub struct Session {
    pub entries: Vec<Entry>,
    pub status: Status,
    pub session_id: Option<String>,
    pub model: Option<String>,
    pub live_text: String,
    pub busy_since: Option<Instant>,
    pub cwd: PathBuf,
    pub unseen: bool,
    pub commands: Vec<CommandInfo>,
    pub models: Vec<ModelInfo>,
    pub agents: Vec<String>,
    pub mcp_servers: Vec<McpServer>,
    pub terminal_only: Vec<String>,
    pub model_choice: Option<String>,
    pub activity: Option<String>,
    pub remote_url: Option<String>,
    pub title: Option<String>,
    pub permission_mode: String,
    pub pending: VecDeque<PermissionRequest>,
    pub out_tokens: usize,
    pub queued: usize,
    pub bash_context: Vec<String>,
    tx: Sender<Incoming>,
    ctx: egui::Context,
    tool_index: HashMap<String, usize>,
    pub tool_started: HashMap<String, Instant>,
    pub background: Vec<(String, std::time::SystemTime)>,
    pub hooks: Vec<(String, String)>,
    pub tool_took: HashMap<String, std::time::Duration>,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    rx: Receiver<Incoming>,
}

impl Session {
    pub fn spawn(
        cwd: &Path,
        resume: Option<&str>,
        extra_args: &[String],
        env: &[(String, String)],
        ctx: &egui::Context,
    ) -> Self {
        let (tx, rx) = channel();
        let mut session = Self {
            entries: Vec::new(),
            status: Status::Starting,
            session_id: resume.map(str::to_string),
            model: None,
            live_text: String::new(),
            busy_since: None,
            cwd: cwd.to_path_buf(),
            unseen: false,
            commands: Vec::new(),
            models: Vec::new(),
            agents: Vec::new(),
            mcp_servers: Vec::new(),
            terminal_only: Vec::new(),
            model_choice: None,
            activity: None,
            remote_url: None,
            title: None,
            permission_mode: "default".into(),
            pending: VecDeque::new(),
            out_tokens: 0,
            queued: 0,
            bash_context: Vec::new(),
            tx: tx.clone(),
            ctx: ctx.clone(),
            tool_index: HashMap::new(),
            tool_started: HashMap::new(),
            background: Vec::new(),
            hooks: Vec::new(),
            tool_took: HashMap::new(),
            child: None,
            stdin: None,
            rx,
        };

        if let Some(id) = resume {
            session.load_history(id);
        }

        let mut cmd = Command::new("claude");
        cmd.args([
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--permission-prompt-tool",
            "stdio",
        ]);
        cmd.args(extra_args);
        if let Some(id) = resume {
            cmd.args(["--resume", id]);
        }
        cmd.envs(env.iter().map(|(k, v)| (k, v)));
        cmd.current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                session.entries.push(Entry::Error(format!("Could not start `claude`: {e}")));
                session.status = Status::Exited;
                return session;
            }
        };

        let stdout = child.stdout.take().expect("stdout piped");
        let stderr = child.stderr.take().expect("stderr piped");
        session.stdin = child.stdin.take();
        session.child = Some(child);

        spawn_reader(stdout, tx.clone(), ctx.clone(), Incoming::Line);
        spawn_reader(stderr, tx.clone(), ctx.clone(), Incoming::Stderr);
        session.status = Status::Idle;
        session.write_line(&json!({"type": "control_request", "request_id": "init", "request": {"subtype": "initialize"}}));
        session.set_remote(true);
        session
    }

    fn load_history(&mut self, id: &str) {
        let Some(home) = dirs::home_dir() else { return };
        let Ok(projects) = std::fs::read_dir(home.join(".claude").join("projects")) else { return };
        for dir in projects.flatten() {
            let file = dir.path().join(format!("{id}.jsonl"));
            let Ok(text) = std::fs::read_to_string(&file) else { continue };
            for line in text.lines() {
                let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
                if v.get("isSidechain").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                if v.get("isMeta").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                match v.get("type").and_then(Value::as_str) {
                    Some("user") => self.on_user(&v, true),
                    Some("assistant") => self.on_assistant(&v, true),
                    _ => {}
                }
            }
            self.entries.push(Entry::Info("── resumed ──".into()));
            return;
        }
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            changed = true;
            match msg {
                Incoming::Line(line) => self.on_line(&line),
                Incoming::Stderr(line) => {
                    if !line.trim().is_empty() {
                        self.entries.push(Entry::Error(line));
                    }
                }
                Incoming::Bash(command, output) => {
                    self.bash_context.push(format!(
                        "<bash-input>{command}</bash-input>\n<bash-stdout>{output}</bash-stdout>"
                    ));
                    self.entries.push(Entry::Bash { command, output });
                }
                Incoming::Exited => {}
            }
        }
        if self.status != Status::Exited {
            if let Some(child) = self.child.as_mut() {
                if let Ok(Some(code)) = child.try_wait() {
                    self.status = Status::Exited;
                    self.busy_since = None;
                    self.entries.push(Entry::Info(format!("Claude exited ({code})")));
                    changed = true;
                }
            }
        }
        changed
    }

    fn on_line(&mut self, line: &str) {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            if !line.trim().is_empty() {
                self.entries.push(Entry::Info(line.to_string()));
            }
            return;
        };
        match v.get("type").and_then(Value::as_str) {
            Some("control_request") => return self.on_control_request(&v),
            Some("control_response") => return self.on_control_response(&v),
            Some("control_cancel_request") => {
                let id = v.get("request_id").and_then(Value::as_str).unwrap_or_default();
                self.pending.retain(|p| p.request_id != id);
                return;
            }
            _ => {}
        }
        if let Some(parent) = v.get("parent_tool_use_id").and_then(Value::as_str) {
            self.on_subagent(parent, &v);
            return;
        }
        if let Some(id) = v.get("session_id").and_then(Value::as_str) {
            self.session_id = Some(id.to_string());
        }
        match v.get("type").and_then(Value::as_str) {
            Some("system") => {
                match v.get("subtype").and_then(Value::as_str) {
                    Some("init") => {
                        self.model = v.get("model").and_then(Value::as_str).map(str::to_string);
                        if let Some(m) = v.get("permissionMode").and_then(Value::as_str) {
                            self.permission_mode = m.to_string();
                        }
                        if let Some(list) = v.get("mcp_servers").and_then(Value::as_array) {
                            self.mcp_servers = list
                                .iter()
                                .map(|m| McpServer {
                                    name: m.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
                                    status: m.get("status").and_then(Value::as_str).unwrap_or_default().to_string(),
                                })
                                .collect();
                        }
                        if let Some(list) = v.get("terminal_slash_commands").and_then(Value::as_array) {
                            self.terminal_only = list.iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
                        }
                        if let Some(a) = v.get("agents").and_then(Value::as_array) {
                            self.agents = a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
                        }
                        if self.commands.is_empty() {
                            if let Some(c) = v.get("slash_commands").and_then(Value::as_array) {
                                self.commands = c
                                    .iter()
                                    .filter_map(Value::as_str)
                                    .map(|n| CommandInfo { name: n.to_string(), description: String::new(), hint: String::new() })
                                    .collect();
                            }
                        }
                    }
                    Some("status") => {
                        self.activity = v.get("status").and_then(Value::as_str).map(str::to_string);
                        if let Some(err) = v.get("compact_error").and_then(Value::as_str) {
                            self.entries.push(Entry::Info(format!("Compact failed: {err}")));
                        }
                    }
                    Some("session_title_changed") => {
                        self.title = v.get("title").and_then(Value::as_str).map(str::to_string);
                    }
                    Some("background_tasks_changed") => {
                        self.background = v
                            .get("tasks")
                            .and_then(Value::as_array)
                            .map(|a| {
                                a.iter()
                                    .map(|t| {
                                        let desc = t.get("description").and_then(Value::as_str).unwrap_or("task").to_string();
                                        let ms = t.get("start_time").and_then(Value::as_u64).unwrap_or(0);
                                        (desc, std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms))
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                    }
                    Some("hook_started") => {
                        let id = v.get("hook_id").and_then(Value::as_str).unwrap_or_default().to_string();
                        let name = v.get("hook_name").and_then(Value::as_str).unwrap_or("hook").to_string();
                        self.hooks.push((id, name));
                    }
                    Some("hook_response") => {
                        let id = v.get("hook_id").and_then(Value::as_str).unwrap_or_default();
                        self.hooks.retain(|(h, _)| h != id);
                    }
                    Some("compact_boundary") => self.entries.push(Entry::Info("── conversation compacted ──".into())),
                    Some("task_notification") | Some("task_started") => {
                        let text = ["summary", "description", "message"]
                            .iter()
                            .find_map(|k| v.get(*k).and_then(Value::as_str))
                            .unwrap_or_default();
                        if !text.is_empty() {
                            self.entries.push(Entry::Info(format!("⧉ {text}")));
                        }
                    }
                    _ => {}
                }
            }
            Some("stream_event") => self.on_stream_event(&v["event"]),
            Some("assistant") => {
                self.live_text.clear();
                self.on_assistant(&v, false);
            }
            Some("user") => self.on_user(&v, false),
            Some("result") => {
                self.live_text.clear();
                if self.queued > 0 {
                    self.queued -= 1;
                } else {
                    self.status = Status::Idle;
                    self.busy_since = None;
                }
                self.unseen = true;
                if v.get("is_error").and_then(Value::as_bool) == Some(true) {
                    let msg = v.get("result").and_then(Value::as_str).unwrap_or("error");
                    self.entries.push(Entry::Error(msg.to_string()));
                }
                self.entries.push(Entry::Done {
                    duration_ms: v.get("duration_ms").and_then(Value::as_u64).unwrap_or(0),
                    cost: v.get("total_cost_usd").and_then(Value::as_f64).unwrap_or(0.0),
                    turns: v.get("num_turns").and_then(Value::as_u64).unwrap_or(0),
                });
            }
            _ => {}
        }
    }

    fn on_stream_event(&mut self, ev: &Value) {
        match ev.get("type").and_then(Value::as_str) {
            Some("message_start") => self.live_text.clear(),
            Some("content_block_delta") => {
                if let Some(t) = ev.pointer("/delta/text").and_then(Value::as_str) {
                    self.live_text.push_str(t);
                    self.out_tokens += t.len() / 4 + 1;
                }
                if let Some(t) = ev.pointer("/delta/thinking").and_then(Value::as_str) {
                    self.out_tokens += t.len() / 4 + 1;
                }
                if let Some(t) = ev.pointer("/delta/partial_json").and_then(Value::as_str) {
                    self.out_tokens += t.len() / 4 + 1;
                }
            }
            _ => {}
        }
    }

    fn on_assistant(&mut self, v: &Value, from_history: bool) {
        let Some(blocks) = v.pointer("/message/content").and_then(Value::as_array) else { return };
        for b in blocks {
            match b.get("type").and_then(Value::as_str) {
                Some("text") => {
                    let t = b.get("text").and_then(Value::as_str).unwrap_or_default();
                    if !t.trim().is_empty() {
                        let files = find_image_paths(t, &self.cwd)
                            .into_iter()
                            .filter_map(|p| {
                                let media = media_for_path(&p)?;
                                let bytes = std::fs::read(&p).ok().filter(|b| b.len() < 30_000_000)?;
                                Some((p, Img::from_bytes(bytes, ext_for_media(media))))
                            })
                            .collect();
                        self.entries.push(Entry::Text { text: t.to_string(), files });
                    }
                }
                Some("thinking") => {
                    let t = b.get("thinking").and_then(Value::as_str).unwrap_or_default();
                    if !t.trim().is_empty() {
                        self.entries.push(Entry::Thinking(t.to_string()));
                    }
                }
                Some("tool_use") | Some("server_tool_use") => {
                    let id = b.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                    self.tool_index.insert(id.clone(), self.entries.len());
                    if !from_history {
                        self.tool_started.insert(id.clone(), Instant::now());
                    }
                    self.entries.push(Entry::Tool {
                        id,
                        name: b.get("name").and_then(Value::as_str).unwrap_or("tool").to_string(),
                        input: b.get("input").cloned().unwrap_or(Value::Null),
                        result: None,
                        children: Vec::new(),
                    });
                }
                _ => {}
            }
        }
    }

    fn on_user(&mut self, v: &Value, from_history: bool) {
        if v.get("isMeta").and_then(Value::as_bool) == Some(true) {
            return;
        }
        let content = v.pointer("/message/content");
        if let Some(s) = content.and_then(Value::as_str) {
            if !is_internal_user_text(s) && v.get("isSynthetic").and_then(Value::as_bool) != Some(true) {
                self.entries.push(Entry::User { text: s.to_string(), images: Vec::new() });
                if !from_history {
                    self.mark_remote_turn();
                }
            }
            return;
        }
        let Some(blocks) = content.and_then(Value::as_array) else { return };
        let mut text = String::new();
        let mut images = Vec::new();
        for b in blocks {
            match b.get("type").and_then(Value::as_str) {
                Some("tool_result") => {
                    let id = b.get("tool_use_id").and_then(Value::as_str).unwrap_or_default();
                    let result = parse_tool_result(b);
                    match self.tool_index.get(id).and_then(|&i| self.entries.get_mut(i)) {
                        Some(Entry::Tool { result: slot, .. }) => {
                            *slot = Some(result);
                            if let Some(t) = self.tool_started.get(id) {
                                self.tool_took.insert(id.to_string(), t.elapsed());
                            }
                        }
                        _ => self.entries.push(Entry::Info(result.text)),
                    }
                }
                Some("text") if from_history || v.get("isSynthetic").and_then(Value::as_bool) != Some(true) => {
                    let t = b.get("text").and_then(Value::as_str).unwrap_or_default();
                    if !is_internal_user_text(t) {
                        text.push_str(t);
                    }
                }
                Some("image") => {
                    if let Some(img) = image_from_block(b) {
                        images.push(img);
                    }
                }
                _ => {}
            }
        }
        if !text.is_empty() || !images.is_empty() {
            self.entries.push(Entry::User { text, images });
            if !from_history {
                self.mark_remote_turn();
            }
        }
    }

    fn mark_remote_turn(&mut self) {
        if self.status == Status::Busy {
            return;
        }
        self.status = Status::Busy;
        self.out_tokens = 0;
        self.busy_since = Some(Instant::now());
    }

    pub fn send(&mut self, text: String, images: Vec<(Img, &'static str)>) {
        let mut content = Vec::new();
        let context: Vec<String> = std::mem::take(&mut self.bash_context);
        for c in &context {
            content.push(json!({"type": "text", "text": c}));
        }
        for (img, media) in &images {
            let data = base64::engine::general_purpose::STANDARD.encode(&img.bytes[..]);
            content.push(json!({"type": "image", "source": {"type": "base64", "media_type": media, "data": data}}));
        }
        if !text.is_empty() {
            content.push(json!({"type": "text", "text": text}));
        }
        let msg = json!({"type": "user", "message": {"role": "user", "content": content}});
        if !self.write_line(&msg) {
            self.entries.push(Entry::Error("Claude is not running".into()));
            return;
        }
        self.entries.push(Entry::User { text, images: images.into_iter().map(|(i, _)| i).collect() });
        if self.status == Status::Busy {
            self.queued += 1;
            return;
        }
        self.status = Status::Busy;
        self.out_tokens = 0;
        self.busy_since = Some(Instant::now());
    }

    pub fn interrupt(&mut self) {
        if self.status != Status::Busy {
            return;
        }
        let msg = json!({
            "type": "control_request",
            "request_id": uuid::Uuid::new_v4().to_string(),
            "request": {"subtype": "interrupt"}
        });
        self.write_line(&msg);
        while !self.pending.is_empty() {
            self.answer_permission(false, None, false, "The user interrupted.");
        }
        self.queued = 0;
        self.entries.push(Entry::Info("Interrupted by user".into()));
    }

    pub fn answer_permission(&mut self, allow: bool, updated_input: Option<Value>, always: bool, message: &str) {
        let Some(req) = self.pending.pop_front() else { return };
        let response = if allow {
            let mut r = json!({"behavior": "allow", "updatedInput": updated_input.unwrap_or(req.input)});
            if always && req.suggestions.is_array() {
                r["updatedPermissions"] = req.suggestions.clone();
            }
            r
        } else {
            json!({"behavior": "deny", "message": message})
        };
        self.write_line(&json!({
            "type": "control_response",
            "response": {"subtype": "success", "request_id": req.request_id, "response": response}
        }));
    }

    pub fn set_permission_mode(&mut self, mode: &str) {
        self.control(json!({"subtype": "set_permission_mode", "mode": mode}));
        self.permission_mode = mode.to_string();
    }

    pub fn set_model(&mut self, model: &str) {
        self.control(json!({"subtype": "set_model", "model": model}));
        let info = self.models.iter().find(|m| m.value == model).cloned();
        let resolved = info.as_ref().map(|m| m.resolved.clone()).filter(|r| !r.is_empty()).unwrap_or_else(|| model.to_string());
        let display = info.map(|m| m.display).unwrap_or_else(|| model.to_string());
        self.model = Some(resolved);
        self.model_choice = Some(model.to_string());
        self.entries.push(Entry::Info(format!("Model set to {display}")));
    }

    pub fn current_model_value(&self) -> Option<String> {
        if let Some(c) = &self.model_choice {
            return Some(c.clone());
        }
        let current = self.model.as_deref()?;
        self.models
            .iter()
            .find(|m| m.value == current)
            .or_else(|| self.models.iter().find(|m| m.value != "default" && m.resolved == current))
            .or_else(|| self.models.iter().find(|m| m.resolved == current))
            .map(|m| m.value.clone())
    }

    pub fn current_model_display(&self) -> String {
        let value = self.current_model_value();
        self.models
            .iter()
            .find(|m| Some(&m.value) == value.as_ref())
            .map(|m| m.display.clone())
            .or_else(|| self.model.clone())
            .unwrap_or_else(|| "unknown".into())
    }

    pub fn set_remote(&mut self, enabled: bool) {
        let msg = json!({"type": "control_request", "request_id": "rc", "request": {"subtype": "remote_control", "enabled": enabled}});
        self.write_line(&msg);
        if !enabled {
            self.remote_url = None;
        }
    }

    pub fn info(&mut self, text: String) {
        self.entries.push(Entry::Info(text));
    }

    fn control(&mut self, request: Value) {
        let msg = json!({"type": "control_request", "request_id": uuid::Uuid::new_v4().to_string(), "request": request});
        self.write_line(&msg);
    }

    pub fn run_bash(&mut self, command: String) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let cwd = self.cwd.clone();
        std::thread::spawn(move || {
            let mut cmd = Command::new("pwsh");
            cmd.args(["-NoProfile", "-NonInteractive", "-Command", &command]).current_dir(&cwd);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            let output = match cmd.output() {
                Ok(o) => format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
                Err(e) => format!("failed to run: {e}"),
            };
            let _ = tx.send(Incoming::Bash(command, output.trim_end().to_string()));
            ctx.request_repaint();
        });
    }

    fn on_control_request(&mut self, v: &Value) {
        let id = v.get("request_id").and_then(Value::as_str).unwrap_or_default().to_string();
        let req = &v["request"];
        if req.get("subtype").and_then(Value::as_str) == Some("can_use_tool") {
            self.pending.push_back(PermissionRequest {
                request_id: id,
                tool_name: req.get("tool_name").and_then(Value::as_str).unwrap_or("tool").to_string(),
                input: req.get("input").cloned().unwrap_or(Value::Null),
                suggestions: req.get("permission_suggestions").cloned().unwrap_or(Value::Null),
                tool_use_id: req.get("tool_use_id").and_then(Value::as_str).map(str::to_string),
            });
            self.unseen = true;
            return;
        }
        self.write_line(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": id, "response": {}}}));
    }

    fn on_control_response(&mut self, v: &Value) {
        let r = &v["response"];
        if r.get("request_id").and_then(Value::as_str) == Some("rc") {
            match r.pointer("/response/session_url").and_then(Value::as_str) {
                Some(url) => self.remote_url = Some(url.to_string()),
                None => {
                    if let Some(err) = r.get("error").and_then(Value::as_str) {
                        self.entries.push(Entry::Info(format!("Remote Control unavailable: {err}")));
                    }
                }
            }
            return;
        }
        if r.get("request_id").and_then(Value::as_str) != Some("init") {
            return;
        }
        let r = &r["response"];
        if let Some(cmds) = r.get("commands").and_then(Value::as_array) {
            self.commands = cmds
                .iter()
                .map(|c| CommandInfo {
                    name: c.get("name").and_then(Value::as_str).unwrap_or_default().to_string(),
                    description: c.get("description").and_then(Value::as_str).unwrap_or_default().to_string(),
                    hint: c.get("argumentHint").and_then(Value::as_str).unwrap_or_default().to_string(),
                })
                .collect();
        }
        if let Some(models) = r.get("models").and_then(Value::as_array) {
            self.models = models
                .iter()
                .map(|m| ModelInfo {
                    value: m.get("value").and_then(Value::as_str).unwrap_or_default().to_string(),
                    resolved: m.get("resolvedModel").and_then(Value::as_str).unwrap_or_default().to_string(),
                    display: m.get("displayName").and_then(Value::as_str).unwrap_or_default().to_string(),
                    description: m.get("description").and_then(Value::as_str).unwrap_or_default().to_string(),
                })
                .collect();
        }
        if let Some(m) = r.get("current_permission_mode").and_then(Value::as_str) {
            self.permission_mode = m.to_string();
        }
    }

    fn on_subagent(&mut self, parent: &str, v: &Value) {
        if v.get("type").and_then(Value::as_str) != Some("assistant") {
            return;
        }
        let Some(&idx) = self.tool_index.get(parent) else { return };
        let Some(Entry::Tool { children, .. }) = self.entries.get_mut(idx) else { return };
        let Some(blocks) = v.pointer("/message/content").and_then(Value::as_array) else { return };
        for b in blocks {
            if b.get("type").and_then(Value::as_str) == Some("tool_use") {
                children.push(SubStep {
                    name: b.get("name").and_then(Value::as_str).unwrap_or("tool").to_string(),
                    input: b.get("input").cloned().unwrap_or(Value::Null),
                });
            }
        }
    }

    fn write_line(&mut self, v: &Value) -> bool {
        let Some(stdin) = self.stdin.as_mut() else { return false };
        let mut line = v.to_string();
        line.push('\n');
        stdin.write_all(line.as_bytes()).and_then(|_| stdin.flush()).is_ok()
    }

    pub fn kill(&mut self) {
        self.stdin = None;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.status = Status::Exited;
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.kill();
    }
}

#[derive(Clone)]
pub struct PastSession {
    pub id: String,
    pub title: String,
    pub prompt: String,
    pub modified: std::time::SystemTime,
    pub size: u64,
}

pub fn project_dir(cwd: &Path) -> Option<PathBuf> {
    let slug: String = cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    Some(dirs::home_dir()?.join(".claude").join("projects").join(slug))
}

pub fn list_sessions(cwd: &Path, limit: usize) -> Vec<PastSession> {
    use std::io::{Read, Seek, SeekFrom};
    let Some(dir) = project_dir(cwd) else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut files: Vec<(PathBuf, std::fs::Metadata)> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|e| Some((e.path(), e.metadata().ok()?)))
        .collect();
    files.sort_by_key(|(_, m)| std::cmp::Reverse(m.modified().ok()));
    let mut out = Vec::new();
    for (path, meta) in files {
        if out.len() >= limit {
            break;
        }
        let Ok(mut f) = std::fs::File::open(&path) else { continue };
        let len = meta.len();
        let mut head = vec![0u8; len.min(262_144) as usize];
        if f.read_exact(&mut head).is_err() {
            continue;
        }
        let mut tail = Vec::new();
        if len > 262_144 {
            let start = len.saturating_sub(262_144).max(262_144);
            if f.seek(SeekFrom::Start(start)).is_ok() {
                let _ = f.read_to_end(&mut tail);
            }
        }
        let mut prompt = String::new();
        let mut ai_title = String::new();
        let mut custom_title = String::new();
        for chunk in [&head, &tail] {
            for line in String::from_utf8_lossy(chunk).lines() {
                if line.contains("\"aiTitle\"") || line.contains("\"customTitle\"") {
                    if let Ok(v) = serde_json::from_str::<Value>(line) {
                        if let Some(t) = v.get("aiTitle").and_then(Value::as_str) {
                            ai_title = t.to_string();
                        }
                        if let Some(t) = v.get("customTitle").and_then(Value::as_str) {
                            custom_title = t.to_string();
                        }
                    }
                }
                if prompt.is_empty() && line.starts_with("{\"") && line.contains("\"type\":\"user\"") {
                    let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
                    if v.get("isMeta").and_then(Value::as_bool) == Some(true) || v.get("isSidechain").and_then(Value::as_bool) == Some(true) {
                        continue;
                    }
                    let text = match v.pointer("/message/content") {
                        Some(Value::String(s)) => s.clone(),
                        Some(Value::Array(a)) => a
                            .iter()
                            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                            .filter_map(|b| b.get("text").and_then(Value::as_str))
                            .collect::<Vec<_>>()
                            .join(" "),
                        _ => String::new(),
                    };
                    if !text.trim().is_empty() && !is_internal_user_text(&text) {
                        prompt = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    }
                }
            }
        }
        if prompt.is_empty() && ai_title.is_empty() && custom_title.is_empty() {
            continue;
        }
        let id = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let title = if !custom_title.is_empty() { custom_title } else { ai_title };
        out.push(PastSession { id, title, prompt, modified: meta.modified().unwrap_or(std::time::UNIX_EPOCH), size: len });
    }
    out
}

pub fn transcript_exists(id: &str) -> bool {
    let Some(home) = dirs::home_dir() else { return false };
    let Ok(projects) = std::fs::read_dir(home.join(".claude").join("projects")) else { return false };
    projects.flatten().any(|d| d.path().join(format!("{id}.jsonl")).is_file())
}

pub fn find_image_paths(text: &str, cwd: &Path) -> Vec<PathBuf> {
    const EXTS: [&str; 5] = [".png", ".jpg", ".jpeg", ".gif", ".webp"];
    let mut out: Vec<PathBuf> = Vec::new();
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        for ext in EXTS {
            let mut from = 0;
            while let Some(pos) = lower[from..].find(ext) {
                let end = from + pos + ext.len();
                from = end;
                if lower[end..].chars().next().is_some_and(|c| c.is_ascii_alphanumeric()) {
                    continue;
                }
                let head = &line[..end];
                let mut starts: Vec<usize> = Vec::new();
                let bytes = head.as_bytes();
                for i in 0..bytes.len() {
                    let drive = i + 2 < bytes.len()
                        && bytes[i].is_ascii_alphabetic()
                        && bytes[i + 1] == b':'
                        && (bytes[i + 2] == b'\\' || bytes[i + 2] == b'/');
                    let after_sep = i == 0 || matches!(bytes[i - 1], b' ' | b'\t' | b'`' | b'"' | b'\'' | b'(' | b'<' | b'[');
                    if drive || after_sep {
                        starts.push(i);
                    }
                }
                for start in starts {
                    let candidate = head[start..].trim();
                    let candidate = candidate.strip_prefix("file://").unwrap_or(candidate);
                    if candidate.is_empty() {
                        continue;
                    }
                    let path = PathBuf::from(candidate);
                    let path = if path.is_absolute() { path } else { cwd.join(path) };
                    if path.is_file() {
                        if !out.contains(&path) {
                            out.push(path);
                        }
                        break;
                    }
                }
            }
        }
    }
    out
}

fn is_internal_user_text(t: &str) -> bool {
    let t = t.trim_start();
    t.starts_with("<command-") || t.starts_with("<local-command") || t.starts_with("<system-reminder>")
        || t.starts_with("Caveat:")
}

fn image_from_block(b: &Value) -> Option<Img> {
    let src = b.get("source")?;
    let data = src.get("data")?.as_str()?;
    let media = src.get("media_type").and_then(Value::as_str).unwrap_or("image/png");
    Img::from_base64(data, media)
}

fn parse_tool_result(b: &Value) -> ToolResult {
    let mut text = String::new();
    let mut images = Vec::new();
    match b.get("content") {
        Some(Value::String(s)) => text.push_str(s),
        Some(Value::Array(items)) => {
            for item in items {
                match item.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        if !text.is_empty() {
                            text.push('\n');
                        }
                        text.push_str(item.get("text").and_then(Value::as_str).unwrap_or_default());
                    }
                    Some("image") => images.extend(image_from_block(item)),
                    _ => {}
                }
            }
        }
        _ => {}
    }
    ToolResult { text, images, is_error: b.get("is_error").and_then(Value::as_bool).unwrap_or(false) }
}

fn spawn_reader<R: std::io::Read + Send + 'static>(
    stream: R,
    tx: Sender<Incoming>,
    ctx: egui::Context,
    wrap: fn(String) -> Incoming,
) {
    std::thread::spawn(move || {
        let reader = BufReader::new(stream);
        for line in reader.lines() {
            let Ok(line) = line else { break };
            if tx.send(wrap(line)).is_err() {
                return;
            }
            ctx.request_repaint();
        }
        let _ = tx.send(Incoming::Exited);
        ctx.request_repaint();
    });
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore]
    fn list_tsic_sessions() {
        let cwd = std::path::Path::new(r"C:\Users\Administrator\Documents\Unreal Projects\TSIC");
        let t = std::time::Instant::now();
        let list = super::list_sessions(cwd, 80);
        println!("{} sessions in {:?}", list.len(), t.elapsed());
        for s in list.iter().take(8) {
            println!("{} | {} | {}", &s.id[..8], s.title, s.prompt.chars().take(80).collect::<String>());
        }
    }
}
