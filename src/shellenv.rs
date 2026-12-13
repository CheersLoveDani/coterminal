//! A Mac app started from Finder gets a bare environment: no `~/.local/bin` or Homebrew on
//! `PATH`, none of the variables set in the shell's start-up files. Ask the login shell for its
//! environment once at start-up, so `claude` and `git` run the way they do in a terminal.
use std::ffi::OsString;

/// Printed before the environment, so anything the start-up files print first can be skipped.
const MARKER: &[u8] = b"__COTERMINAL_ENV__\0";

/// The variables in the output of `printf MARKER; env -0`.
fn parse(out: &[u8]) -> Vec<(OsString, OsString)> {
    use std::os::unix::ffi::OsStringExt;
    let Some(at) = out.windows(MARKER.len()).position(|w| w == MARKER) else { return Vec::new() };
    out[at + MARKER.len()..]
        .split(|b| *b == 0)
        .filter_map(|entry| {
            let eq = entry.iter().position(|b| *b == b'=').filter(|eq| *eq > 0)?;
            Some((OsString::from_vec(entry[..eq].to_vec()), OsString::from_vec(entry[eq + 1..].to_vec())))
        })
        .collect()
}

/// Variables that describe the shell that printed them, not the user's setup.
fn adoptable(name: &std::ffi::OsStr) -> bool {
    !["_", "SHLVL", "PWD", "OLDPWD"].iter().any(|skip| name == *skip)
}

/// `PATH` with the places `claude` is usually installed added, for when the shell cannot be asked.
fn fallback_path(current: Option<OsString>, home: &std::path::Path) -> OsString {
    let mut path = current.unwrap_or_default();
    for dir in [home.join(".local/bin"), "/opt/homebrew/bin".into(), "/usr/local/bin".into()] {
        if !path.is_empty() {
            path.push(":");
        }
        path.push(dir);
    }
    path
}

/// Run `cmd` and return what it printed, or `None` if it has not finished by `timeout`.
/// Only the command itself is waited for: something it leaves running in the background may
/// keep the pipe open for ever.
fn capture(mut cmd: std::process::Command, timeout: std::time::Duration) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let mut child = cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).process_group(0).spawn().ok()?;
    let group = -(child.id() as i32);
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = stdout.read(&mut buf) {
            if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let deadline = Instant::now() + timeout;
    let mut out = Vec::new();
    let finished = loop {
        out.extend(rx.try_iter().flatten());
        match child.try_wait() {
            Ok(Some(_)) => break true,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => break false,
        }
    };
    if finished {
        // What it wrote just before leaving may still be on its way through the pipe.
        while let Ok(chunk) = rx.recv_timeout(Duration::from_millis(50)) {
            out.extend(chunk);
        }
    }
    // Whatever is left of it, started for this question only, goes too.
    unsafe { libc::kill(group, libc::SIGKILL) };
    let _ = child.wait();
    finished.then_some(out)
}

/// What the login shell's environment looks like, or `None` if it did not answer in time.
#[cfg(target_os = "macos")]
fn ask_shell() -> Option<Vec<(OsString, OsString)>> {
    let shell = std::env::var_os("SHELL").filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/zsh".into());
    let mut cmd = std::process::Command::new(shell);
    cmd.args(["-lic", "printf '__COTERMINAL_ENV__\\0'; /usr/bin/env -0"]);
    let vars = parse(&capture(cmd, std::time::Duration::from_secs(5))?);
    (!vars.is_empty()).then_some(vars)
}

/// Take on the login shell's environment. Call before any thread is started. Does nothing when
/// the app was started from a terminal, which has already set everything up.
#[cfg(target_os = "macos")]
pub fn adopt() {
    if unsafe { libc::isatty(0) } == 1 || std::env::var_os("TERM").is_some() {
        return;
    }
    match ask_shell() {
        Some(vars) => {
            for (name, value) in vars.into_iter().filter(|(name, _)| adoptable(name)) {
                unsafe { std::env::set_var(name, value) };
            }
        }
        None => {
            if let Some(home) = dirs::home_dir() {
                unsafe { std::env::set_var("PATH", fallback_path(std::env::var_os("PATH"), &home)) };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(out: &[u8]) -> Vec<(String, String)> {
        parse(out).into_iter().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect()
    }

    fn pair(k: &str, v: &str) -> (String, String) {
        (k.to_string(), v.to_string())
    }

    #[test]
    fn parses_nul_separated() {
        assert_eq!(pairs(b"__COTERMINAL_ENV__\0A=1\0B=x=y\0"), vec![pair("A", "1"), pair("B", "x=y")]);
    }

    #[test]
    fn keeps_newlines_inside_values() {
        assert_eq!(pairs(b"__COTERMINAL_ENV__\0A=one\ntwo\0B=3\0"), vec![pair("A", "one\ntwo"), pair("B", "3")]);
    }

    #[test]
    fn ignores_banner_before_marker() {
        assert_eq!(pairs(b"welcome\nFAKE=1\0__COTERMINAL_ENV__\0PATH=/a\0"), vec![pair("PATH", "/a")]);
    }

    #[test]
    fn empty_without_marker() {
        assert!(parse(b"hello").is_empty());
        assert!(parse(b"A=1\0B=2\0").is_empty());
    }

    #[test]
    fn skips_entries_without_a_name() {
        assert_eq!(pairs(b"__COTERMINAL_ENV__\0=x\0noequals\0A=1\0"), vec![pair("A", "1")]);
    }

    #[test]
    fn shell_bookkeeping_is_not_adopted() {
        for name in ["_", "SHLVL", "PWD", "OLDPWD"] {
            assert!(!adoptable(name.as_ref()), "{name}");
        }
        assert!(adoptable("PATH".as_ref()));
        assert!(adoptable("ANTHROPIC_API_KEY".as_ref()));
    }

    #[test]
    fn output_is_returned_even_if_something_keeps_the_pipe_open() {
        // A start-up file that leaves a background process running must not hold the app up.
        let mut cmd = std::process::Command::new("/bin/sh");
        cmd.args(["-c", "sleep 30 & printf hi"]);
        let started = std::time::Instant::now();
        assert_eq!(capture(cmd, std::time::Duration::from_secs(3)), Some(b"hi".to_vec()));
        assert!(started.elapsed() < std::time::Duration::from_secs(3), "waited for the background process");
    }

    #[test]
    fn a_shell_that_never_finishes_is_given_up_on() {
        let mut cmd = std::process::Command::new("/bin/sh");
        cmd.args(["-c", "printf partial; sleep 30"]);
        let started = std::time::Instant::now();
        assert_eq!(capture(cmd, std::time::Duration::from_millis(300)), None);
        assert!(started.elapsed() < std::time::Duration::from_secs(3));
    }

    #[test]
    fn fallback_path_appends_the_usual_places() {
        let path = fallback_path(Some("/usr/bin:/bin".into()), std::path::Path::new("/Users/x"));
        assert_eq!(path, OsString::from("/usr/bin:/bin:/Users/x/.local/bin:/opt/homebrew/bin:/usr/local/bin"));
        assert_eq!(fallback_path(None, std::path::Path::new("/Users/x")), OsString::from("/Users/x/.local/bin:/opt/homebrew/bin:/usr/local/bin"));
    }
}
