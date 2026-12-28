//! What the terminal version of Claude Code does by itself and the version behind a pane leaves to
//! its host: signing in, screens that only a terminal can show, and MCP servers asking for input.
use crate::session::Entry;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Commands Claude Code can only show in a terminal, opened there from a pane.
pub const TERMINAL_COMMANDS: [(&str, &str); 9] = [
    ("plugin", "Browse and manage plugins (opens a terminal)"),
    ("hooks", "See the configured hooks (opens a terminal)"),
    ("skills", "Browse skills (opens a terminal)"),
    ("sandbox", "Sandbox settings (opens a terminal)"),
    ("chrome", "Claude in Chrome settings (opens a terminal)"),
    ("privacy-settings", "Privacy settings (opens a terminal)"),
    ("install-github-app", "Set up Claude for a GitHub repository (opens a terminal)"),
    ("upgrade", "Upgrade your plan (opens a terminal)"),
    ("feedback", "Send feedback to Anthropic (opens a terminal)"),
];

pub const MEMORY_FILES: [(&str, &str); 3] = [
    ("project", "CLAUDE.md in this folder"),
    ("local", "CLAUDE.local.md in this folder, just for you"),
    ("user", "Your own CLAUDE.md, for every project"),
];

/// A command with no console window of its own.
pub fn quiet(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// Whether an error from Claude Code means the user has to sign in.
pub fn needs_login(text: &str) -> bool {
    let t = text.to_lowercase();
    ["failed to authenticate", "/login", "claude auth login", "not logged in", "oauth token has expired", "oauth token revoked"].iter().any(|p| t.contains(p))
}

/// The command in "/hooks isn't available in this environment."
pub fn terminal_only(text: &str) -> Option<&str> {
    let name = text.trim().strip_prefix('/')?.strip_suffix(" isn't available in this environment.")?;
    (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_:".contains(c))).then_some(name)
}

/// `text` without terminal escape codes (colours, and links around an address).
pub fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            if !c.is_control() || c == '\n' {
                out.push(c);
            }
            continue;
        }
        match chars.next() {
            Some('[') => while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {},
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\u{7}' || (c == '\u{1b}' && chars.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Whether the installed Claude Code can resume a conversation begun with another account.
pub fn can_switch_account() -> bool {
    let out = quiet("claude").arg("--help").stdin(Stdio::null()).output();
    out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("--allow-account-switch"))
}

pub fn logout() -> Entry {
    match quiet("claude").args(["auth", "logout"]).stdin(Stdio::null()).output() {
        Ok(o) if o.status.success() => Entry::Info("Signed out of Claude, in every pane. /login signs in again.".into()),
        Ok(o) => Entry::Error(format!("Could not sign out: {}", plain(&format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))).trim())),
        Err(e) => Entry::Error(format!("Could not sign out: {e}")),
    }
}

/// What has changed in `cwd` since the last commit.
pub fn diff(cwd: &Path) -> Entry {
    const MAX: usize = 200_000;
    let git = |args: &[&str]| {
        let out = quiet("git").args(args).current_dir(cwd).stdin(Stdio::null()).output();
        out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    if git(&["rev-parse", "--git-dir"]).is_none() {
        return Entry::Info("This folder is not a git repository.".into());
    }
    // Before the first commit there is no HEAD to compare with.
    let changes = git(&["diff", "HEAD", "--no-color", "--no-ext-diff"]).or_else(|| git(&["diff", "--no-color", "--no-ext-diff"])).unwrap_or_default();
    let new = git(&["ls-files", "--others", "--exclude-standard"]).unwrap_or_default();
    if changes.trim().is_empty() && new.trim().is_empty() {
        return Entry::Info("No changes since the last commit.".into());
    }
    let mut text = String::new();
    if !changes.trim().is_empty() {
        let end = (0..=MAX.min(changes.len())).rev().find(|&i| changes.is_char_boundary(i)).unwrap_or(0);
        let cut = if end < changes.len() { "\n… cut short: the diff is too long to show here" } else { "" };
        text = format!("~~~~~~~~diff\n{}{cut}\n~~~~~~~~\n", changes[..end].trim_end());
    }
    if !new.trim().is_empty() {
        let names: Vec<String> = new.lines().take(100).map(|f| format!("- `{f}`")).collect();
        text.push_str(&format!("\nNew files\n\n{}", names.join("\n")));
    }
    Entry::Text { text, files: Vec::new() }
}

pub fn memory_file(which: &str, cwd: &Path) -> Option<PathBuf> {
    match which {
        "project" => Some(cwd.join("CLAUDE.md")),
        "local" => Some(cwd.join("CLAUDE.local.md")),
        "user" => {
            let dir = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()).map(PathBuf::from).or_else(|| Some(dirs::home_dir()?.join(".claude")))?;
            Some(dir.join("CLAUDE.md"))
        }
        _ => None,
    }
}

const SKIP: &str = "Skip";
pub const OPEN_PAGE: &str = "Open the page";

/// Something an MCP server asks the user for, as the questions the question card shows.
pub fn elicit_questions(req: &Value) -> Value {
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let server = text(req, "mcp_server_name");
    let message = text(req, "message");
    if req.get("mode").and_then(Value::as_str) == Some("url") {
        let options = json!([{"label": OPEN_PAGE, "description": "in your browser"}, {"label": "Decline"}]);
        return json!({"questions": [{"header": server, "question": format!("{message}\n{}", text(req, "url")), "options": options}]});
    }
    let mut questions: Vec<Value> = fields(req)
        .into_iter()
        .map(|(key, field, required)| {
            let mut options: Vec<Value> = choices(&field).into_iter().map(|(_, label)| json!({"label": label})).collect();
            if !required {
                options.push(json!({"label": SKIP, "description": "it is optional"}));
            }
            let title = Some(text(&field, "title")).filter(|t| !t.is_empty()).unwrap_or(key);
            let about = Some(text(&field, "description")).filter(|t| !t.is_empty()).map(|d| format!(": {d}")).unwrap_or_default();
            let multi = field.get("type").and_then(Value::as_str) == Some("array");
            json!({"header": title, "question": format!("{message}\n{title}{about}"), "options": options, "multiSelect": multi})
        })
        .collect();
    if questions.is_empty() {
        questions.push(json!({"header": server, "question": message, "options": [{"label": "Accept"}, {"label": "Decline"}]}));
    }
    json!({"questions": questions})
}

/// The reply to an MCP server, from what was picked on the question card.
pub fn elicit_reply(req: &Value, input: &Value) -> Value {
    let questions = input.get("questions").and_then(Value::as_array).cloned().unwrap_or_default();
    let answer = |k: usize| {
        let question = questions.get(k)?.get("question")?.as_str()?;
        Some(input.get("answers")?.get(question)?.as_str()?.trim().to_string())
    };
    let fields = fields(req);
    if fields.is_empty() {
        let yes = matches!(answer(0).as_deref(), Some(OPEN_PAGE | "Accept"));
        return if yes { json!({"action": "accept", "content": {}}) } else { json!({"action": "decline"}) };
    }
    let mut content = serde_json::Map::new();
    for (k, (key, field, required)) in fields.into_iter().enumerate() {
        let Some(said) = answer(k).filter(|a| !a.is_empty() && (required || a != SKIP)) else { continue };
        let choices = choices(&field);
        let value = |said: &str| choices.iter().find(|(_, label)| label == said).map(|(v, _)| v.clone()).unwrap_or_else(|| json!(said));
        let typed = match field.get("type").and_then(Value::as_str) {
            Some("integer") => said.parse::<i64>().map(|n| json!(n)).unwrap_or_else(|_| json!(said)),
            Some("number") => said.parse::<f64>().map(|n| json!(n)).unwrap_or_else(|_| json!(said)),
            Some("array") => said.split(", ").filter(|s| *s != SKIP).map(value).collect(),
            _ => value(&said),
        };
        content.insert(key, typed);
    }
    json!({"action": "accept", "content": content})
}

/// The fields of the form in `req`, in order: name, schema, and whether it has to be filled in.
fn fields(req: &Value) -> Vec<(String, Value, bool)> {
    let Some(props) = req.pointer("/requested_schema/properties").and_then(Value::as_object) else { return Vec::new() };
    let required = req.pointer("/requested_schema/required").and_then(Value::as_array).cloned().unwrap_or_default();
    let order = req.get("property_order").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut keys: Vec<&String> = props.keys().collect();
    keys.sort_by_key(|k| order.iter().position(|o| o == k.as_str()).unwrap_or(usize::MAX));
    keys.into_iter().map(|k| (k.clone(), props[k].clone(), required.iter().any(|r| r == k.as_str()))).collect()
}

/// What a field can be set to, each with the label to show for it.
fn choices(field: &Value) -> Vec<(Value, String)> {
    if field.get("type").and_then(Value::as_str) == Some("boolean") {
        return vec![(json!(true), "Yes".into()), (json!(false), "No".into())];
    }
    let from = field.get("items").unwrap_or(field);
    if let Some(list) = from.get("oneOf").or_else(|| from.get("anyOf")).and_then(Value::as_array) {
        return list
            .iter()
            .filter_map(|o| {
                let value = o.get("const")?;
                let label = o.get("title").and_then(Value::as_str).or(value.as_str())?;
                Some((value.clone(), label.to_string()))
            })
            .collect();
    }
    let names = from.get("enumNames").and_then(Value::as_array);
    let list = from.get("enum").and_then(Value::as_array).cloned().unwrap_or_default();
    list.into_iter()
        .enumerate()
        .filter_map(|(k, v)| {
            let label = names.and_then(|n| n.get(k)?.as_str()).or(v.as_str())?.to_string();
            Some((v, label))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_in_errors_are_noticed() {
        assert!(needs_login("Failed to authenticate: this login reached its time limit and cannot be renewed."));
        assert!(needs_login("Invalid API key · Please run /login"));
        assert!(!needs_login("API Error: 529 overloaded"));
        assert_eq!(terminal_only("/hooks isn't available in this environment."), Some("hooks"));
        assert_eq!(terminal_only("Sadly /hooks isn't available in this environment."), None);
    }

    #[test]
    fn escape_codes_are_dropped() {
        assert_eq!(plain("\u{1b}]8;;https://a.b/c\u{7}https://a.b/c\u{1b}]8;;\u{7}"), "https://a.b/c");
        assert_eq!(plain("\u{1b}]8;;https://a.b\u{1b}\\x\u{1b}]8;;\u{1b}\\ \u{1b}[31mred\u{1b}[0m"), "x red");
    }

    #[test]
    fn a_servers_form_is_asked_and_answered() {
        let req = json!({"mcp_server_name": "el", "message": "Order", "mode": "form", "property_order": ["colour", "count", "ok", "note", "tags"], "requested_schema": {"type": "object", "required": ["colour", "count"], "properties": {
            "ok": {"type": "boolean"}, "note": {"type": "string"}, "count": {"type": "integer", "description": "How many"},
            "colour": {"type": "string", "oneOf": [{"const": "r", "title": "Red"}, {"const": "b", "title": "Blue"}]},
            "tags": {"type": "array", "items": {"type": "string", "enum": ["x", "y", "z"]}},
        }}});
        let mut input = elicit_questions(&req);
        let asked: Vec<String> = input["questions"].as_array().unwrap().iter().map(|q| q["question"].as_str().unwrap().to_string()).collect();
        assert_eq!(asked[1], "Order\ncount: How many");
        assert_eq!(input["questions"][0]["options"].as_array().unwrap().len(), 2, "a required field cannot be skipped");
        input["answers"] = json!({&asked[0]: "Blue", &asked[1]: "3", &asked[2]: "No", &asked[3]: "Skip", &asked[4]: "x, z"});
        assert_eq!(elicit_reply(&req, &input), json!({"action": "accept", "content": {"colour": "b", "count": 3, "ok": false, "tags": ["x", "z"]}}));
    }

    #[test]
    fn a_server_can_send_the_user_to_a_page() {
        let req = json!({"mcp_server_name": "el", "message": "Pay", "mode": "url", "url": "https://a.b"});
        let mut input = elicit_questions(&req);
        let question = input["questions"][0]["question"].as_str().unwrap().to_string();
        input["answers"] = json!({&question: OPEN_PAGE});
        assert_eq!(elicit_reply(&req, &input)["action"], "accept");
        input["answers"] = json!({&question: "Decline"});
        assert_eq!(elicit_reply(&req, &input), json!({"action": "decline"}));
    }
}
