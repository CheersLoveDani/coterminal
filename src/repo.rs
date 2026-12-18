//! What git says about a project folder, and the pull request of its branch: read in the
//! background, for the home tab.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Repo {
    pub branch: String,
    /// Files changed or new since the last commit, and lines in the ones git already tracks.
    pub files: usize,
    pub added: usize,
    pub removed: usize,
    pub pr: Option<Pr>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Pr {
    pub number: u64,
    pub url: String,
    pub state: PrState,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PrState {
    Draft,
    Waiting,
    Failing,
    Passing,
    Merged,
    Closed,
}

#[derive(Default)]
struct Slot {
    repo: Option<Repo>,
    read: Option<Instant>,
    asked_pr: Option<(String, Instant)>,
    reading: bool,
}

const FRESH: Duration = Duration::from_secs(10);
/// Pull requests are looked up over the network, so less often.
const PR_FRESH: Duration = Duration::from_secs(120);

#[derive(Default)]
pub struct Watch {
    folders: HashMap<PathBuf, Arc<Mutex<Slot>>>,
}

impl Watch {
    /// What is known about `dir` now. With `refresh`, an old answer is also read again.
    pub fn get(&mut self, dir: &Path, refresh: bool, ctx: &egui::Context) -> Option<Repo> {
        let slot = self.folders.entry(dir.to_path_buf()).or_default();
        let mut now = slot.lock().unwrap_or_else(|e| e.into_inner());
        if refresh && !now.reading && now.read.is_none_or(|t| t.elapsed() > FRESH) {
            now.reading = true;
            let (slot, dir, ctx) = (slot.clone(), dir.to_path_buf(), ctx.clone());
            std::thread::spawn(move || {
                let mut repo = read(&dir);
                let (old, asked) = {
                    let s = slot.lock().unwrap_or_else(|e| e.into_inner());
                    (s.repo.clone(), s.asked_pr.clone())
                };
                let mut asked_now = None;
                if let Some((repo, upstream)) = repo.as_mut() {
                    let known = asked.filter(|(branch, at)| *branch == repo.branch && at.elapsed() < PR_FRESH);
                    if known.is_some() {
                        repo.pr = old.as_ref().and_then(|r| r.pr.clone());
                    } else if *upstream && !matches!(repo.branch.as_str(), "main" | "master") {
                        repo.pr = pull_request(&dir);
                        asked_now = Some((repo.branch.clone(), Instant::now()));
                    }
                }
                let repo = repo.map(|r| r.0);
                let changed = repo != old;
                let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
                s.repo = repo;
                s.read = Some(Instant::now());
                s.asked_pr = asked_now.or(s.asked_pr.take());
                s.reading = false;
                drop(s);
                if changed {
                    ctx.request_repaint();
                }
            });
        }
        now.repo.clone()
    }
}

fn run(program: &str, args: &[&str], dir: &Path) -> Option<String> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args).current_dir(dir).stdin(std::process::Stdio::null()).env("GH_PROMPT_DISABLED", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The folder's git state, and whether its branch has been pushed.
fn read(dir: &Path) -> Option<(Repo, bool)> {
    // Without the optional locks, so a Claude using git at the same moment never finds it locked.
    let (mut repo, upstream) = parse_status(&run("git", &["--no-optional-locks", "status", "--porcelain=v2", "--branch"], dir)?);
    if repo.files > 0 {
        if let Some(stat) = run("git", &["--no-optional-locks", "diff", "HEAD", "--shortstat"], dir) {
            (repo.added, repo.removed) = parse_shortstat(&stat);
        }
    }
    Some((repo, upstream))
}

fn parse_status(text: &str) -> (Repo, bool) {
    let mut repo = Repo::default();
    let mut upstream = false;
    for line in text.lines() {
        if let Some(branch) = line.strip_prefix("# branch.head ") {
            repo.branch = branch.to_string();
        } else if line.starts_with("# branch.upstream ") {
            upstream = true;
        } else if !line.starts_with('#') && !line.is_empty() {
            repo.files += 1;
        }
    }
    (repo, upstream)
}

/// " 9 files changed, 1029 insertions(+), 146 deletions(-)"
fn parse_shortstat(text: &str) -> (usize, usize) {
    let count = |what: &str| text.split(',').find(|p| p.contains(what)).and_then(|p| p.trim().split(' ').next()?.parse().ok()).unwrap_or(0);
    (count("insertion"), count("deletion"))
}

fn pull_request(dir: &Path) -> Option<Pr> {
    let text = run("gh", &["pr", "view", "--json", "number,url,state,isDraft,statusCheckRollup,reviewDecision"], dir)?;
    parse_pr(&serde_json::from_str(&text).ok()?)
}

fn parse_pr(v: &serde_json::Value) -> Option<Pr> {
    let text = |v: &serde_json::Value, key: &str| v.get(key).and_then(|x| x.as_str()).unwrap_or_default().to_string();
    let checks = v.get("statusCheckRollup").and_then(|c| c.as_array()).cloned().unwrap_or_default();
    let failed = |c: &serde_json::Value| ["conclusion", "state"].iter().any(|k| matches!(text(c, k).as_str(), "FAILURE" | "ERROR" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED" | "STARTUP_FAILURE"));
    // Checks have a status, the older commit statuses only a state.
    let running = |c: &serde_json::Value| !matches!(text(c, "status").as_str(), "" | "COMPLETED") || matches!(text(c, "state").as_str(), "PENDING" | "EXPECTED");
    let state = match text(v, "state").as_str() {
        "MERGED" => PrState::Merged,
        "CLOSED" => PrState::Closed,
        _ if v.get("isDraft").and_then(|d| d.as_bool()) == Some(true) => PrState::Draft,
        _ if checks.iter().any(failed) || text(v, "reviewDecision") == "CHANGES_REQUESTED" => PrState::Failing,
        _ if checks.iter().any(running) || text(v, "reviewDecision") == "REVIEW_REQUIRED" => PrState::Waiting,
        _ => PrState::Passing,
    };
    Some(Pr { number: v.get("number")?.as_u64()?, url: text(v, "url"), state })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn git_output_is_read() {
        let (repo, upstream) = parse_status("# branch.oid 1234\n# branch.head glow-up\n# branch.upstream origin/glow-up\n# branch.ab +1 -0\n1 .M N... 100644 100644 100644 a b src/app.rs\n? src/new.rs\n");
        assert_eq!((repo.branch.as_str(), repo.files, upstream), ("glow-up", 2, true));
        assert_eq!(parse_shortstat(" 9 files changed, 1029 insertions(+), 146 deletions(-)\n"), (1029, 146));
        assert_eq!(parse_shortstat(" 1 file changed, 1 deletion(-)\n"), (0, 1));
    }

    #[test]
    fn a_pull_request_is_summed_up() {
        let pr = |extra: serde_json::Value| {
            let mut v = json!({"number": 12, "url": "u", "state": "OPEN", "isDraft": false, "reviewDecision": "", "statusCheckRollup": []});
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            parse_pr(&v).unwrap().state
        };
        assert_eq!(pr(json!({})), PrState::Passing);
        assert_eq!(pr(json!({"isDraft": true})), PrState::Draft);
        assert_eq!(pr(json!({"state": "MERGED"})), PrState::Merged);
        let (ok, bad, busy) = (json!({"status": "COMPLETED", "conclusion": "SUCCESS"}), json!({"status": "COMPLETED", "conclusion": "FAILURE"}), json!({"status": "IN_PROGRESS", "conclusion": ""}));
        assert_eq!(pr(json!({"statusCheckRollup": [ok, busy]})), PrState::Waiting);
        assert_eq!(pr(json!({"statusCheckRollup": [ok, busy, bad]})), PrState::Failing);
        assert_eq!(pr(json!({"statusCheckRollup": [ok]})), PrState::Passing);
    }
}
