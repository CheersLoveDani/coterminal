use base64::Engine;
use serde_json::{Value, json};
use std::collections::HashMap;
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
    Tool { id: String, name: String, input: Value, result: Option<ToolResult> },
    Info(String),
    Error(String),
    Done { duration_ms: u64, cost: f64, turns: u64 },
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
    tool_index: HashMap<String, usize>,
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
            tool_index: HashMap::new(),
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
        let _ = tx;
        session.status = Status::Idle;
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
                    Some("assistant") => self.on_assistant(&v),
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
        if v.get("parent_tool_use_id").is_some_and(|p| !p.is_null()) {
            return;
        }
        if let Some(id) = v.get("session_id").and_then(Value::as_str) {
            self.session_id = Some(id.to_string());
        }
        match v.get("type").and_then(Value::as_str) {
            Some("system") => {
                if v.get("subtype").and_then(Value::as_str) == Some("init") {
                    self.model = v.get("model").and_then(Value::as_str).map(str::to_string);
                }
            }
            Some("stream_event") => self.on_stream_event(&v["event"]),
            Some("assistant") => {
                self.live_text.clear();
                self.on_assistant(&v);
            }
            Some("user") => self.on_user(&v, false),
            Some("result") => {
                self.live_text.clear();
                self.status = Status::Idle;
                self.busy_since = None;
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
                }
            }
            _ => {}
        }
    }

    fn on_assistant(&mut self, v: &Value) {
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
                    self.entries.push(Entry::Tool {
                        id,
                        name: b.get("name").and_then(Value::as_str).unwrap_or("tool").to_string(),
                        input: b.get("input").cloned().unwrap_or(Value::Null),
                        result: None,
                    });
                }
                _ => {}
            }
        }
    }

    fn on_user(&mut self, v: &Value, from_history: bool) {
        let content = v.pointer("/message/content");
        if let Some(s) = content.and_then(Value::as_str) {
            if from_history && !is_internal_user_text(s) {
                self.entries.push(Entry::User { text: s.to_string(), images: Vec::new() });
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
                        Some(Entry::Tool { result: slot, .. }) => *slot = Some(result),
                        _ => self.entries.push(Entry::Info(result.text)),
                    }
                }
                Some("text") if from_history => {
                    let t = b.get("text").and_then(Value::as_str).unwrap_or_default();
                    if !is_internal_user_text(t) {
                        text.push_str(t);
                    }
                }
                Some("image") if from_history => {
                    if let Some(img) = image_from_block(b) {
                        images.push(img);
                    }
                }
                _ => {}
            }
        }
        if !text.is_empty() || !images.is_empty() {
            self.entries.push(Entry::User { text, images });
        }
    }

    pub fn send(&mut self, text: String, images: Vec<(Img, &'static str)>) {
        let mut content = Vec::new();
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
        self.status = Status::Busy;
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
        self.entries.push(Entry::Info("Interrupted".into()));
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
