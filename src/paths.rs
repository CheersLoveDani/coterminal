//! Recognising file paths in text and carrying them in `file:///` links, for both
//! `C:\dir\file` and `/dir/file`.
use std::path::{Path, PathBuf};

fn drive_at(bytes: &[u8], i: usize) -> bool {
    bytes.len() > i + 2 && bytes[i].is_ascii_alphabetic() && bytes[i + 1] == b':' && matches!(bytes[i + 2], b'\\' | b'/')
}

/// Does an absolute path start at `bytes[i]`? `C:\` and `C:/` everywhere; off Windows also
/// `/dir` and `~/dir`, unless the slash is in the middle of a longer path.
fn absolute_at(bytes: &[u8], i: usize, windows: bool) -> bool {
    if drive_at(bytes, i) {
        return true;
    }
    if windows || i >= bytes.len() {
        return false;
    }
    let inside = i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || matches!(bytes[i - 1], b'/' | b'.' | b'_' | b'-' | b'~'));
    let root = |at: usize| bytes.get(at) == Some(&b'/') && bytes.get(at + 1).is_some_and(|n| !n.is_ascii_whitespace() && *n != b'/');
    !inside && (root(i) || (bytes[i] == b'~' && root(i + 1)))
}

/// Does an absolute path start at `bytes[i]` on this system?
pub fn is_absolute_at(bytes: &[u8], i: usize) -> bool {
    absolute_at(bytes, i, cfg!(windows))
}

/// `~/dir` with the home folder filled in; anything else unchanged.
pub fn expand_home(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), dirs::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest),
        _ => PathBuf::from(path),
    }
}

fn url_for(path: &str, line: Option<&str>) -> String {
    let full = path.replace('\\', "/");
    let full = match full.strip_prefix('/') {
        // `/dir/file`, but not `//server/share`.
        Some(rest) if !rest.starts_with('/') => rest,
        _ => &full,
    };
    match line {
        Some(n) => format!("file:///{full}#L{n}"),
        None => format!("file:///{full}"),
    }
}

/// The `file:///` link for `path`, to `line` when given.
pub fn to_url(path: &Path, line: Option<&str>) -> String {
    url_for(&path.to_string_lossy(), line)
}

fn parse_url(url: &str, windows: bool) -> Option<(PathBuf, Option<usize>)> {
    let rest = url.strip_prefix("file:///")?;
    let (path, line) = match rest.rsplit_once("#L") {
        Some((p, n)) => (p, n.parse::<usize>().ok()),
        None => (rest, None),
    };
    let path = if windows { path.replace('/', "\\") } else { format!("/{path}") };
    Some((PathBuf::from(path), line))
}

/// The file and line a `file:///` link made by [`to_url`] points at.
pub fn from_url(url: &str) -> Option<(PathBuf, Option<usize>)> {
    parse_url(url, cfg!(windows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_paths_detected_everywhere() {
        for windows in [true, false] {
            assert!(absolute_at(b"C:\\x", 0, windows));
            assert!(absolute_at(b"d:/x", 0, windows));
            assert!(absolute_at(b"see C:\\x", 4, windows));
            assert!(!absolute_at(b"C:x", 0, windows));
            assert!(!absolute_at(b"1:\\x", 0, windows));
            assert!(!absolute_at(b"C:", 0, windows));
        }
    }

    #[test]
    fn posix_paths_detected_off_windows() {
        assert!(absolute_at(b"/Users/x", 0, false));
        assert!(absolute_at(b"~/x", 0, false));
        assert!(absolute_at(b"in /tmp/a.png", 3, false));
        assert!(!absolute_at(b"/", 0, false));
        assert!(!absolute_at(b"//x", 0, false));
        assert!(!absolute_at(b"/ x", 0, false));
        // The slashes inside a path do not start another one.
        assert!(!absolute_at(b"src/app.rs", 3, false));
        assert!(!absolute_at(b"/Users/x", 6, false));
    }

    #[test]
    fn posix_paths_ignored_on_windows() {
        assert!(!absolute_at(b"/Users/x", 0, true));
        assert!(!absolute_at(b"~/x", 0, true));
    }

    #[test]
    fn windows_url_round_trip() {
        let url = url_for("C:\\a b\\c.rs", Some("12"));
        assert_eq!(url, "file:///C:/a b/c.rs#L12");
        assert_eq!(parse_url(&url, true), Some((PathBuf::from("C:\\a b\\c.rs"), Some(12))));
    }

    #[test]
    fn windows_unc_url_round_trip() {
        let url = url_for("\\\\server\\share\\f.txt", None);
        assert_eq!(url, "file://///server/share/f.txt");
        assert_eq!(parse_url(&url, true), Some((PathBuf::from("\\\\server\\share\\f.txt"), None)));
    }

    #[test]
    fn posix_url_round_trip() {
        let url = url_for("/Users/dan/é x.rs", None);
        assert_eq!(url, "file:///Users/dan/é x.rs");
        assert_eq!(parse_url(&url, false), Some((PathBuf::from("/Users/dan/é x.rs"), None)));
        assert_eq!(parse_url("file:///tmp/a.rs#L7", false), Some((PathBuf::from("/tmp/a.rs"), Some(7))));
    }

    #[test]
    fn parse_url_rejects_other_schemes() {
        assert_eq!(parse_url("https://example.com/a", false), None);
        assert_eq!(parse_url("https://example.com/a", true), None);
    }

    #[test]
    fn home_is_expanded() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(expand_home("~/a/b"), home.join("a/b"));
        assert_eq!(expand_home("/a/~/b"), PathBuf::from("/a/~/b"));
        assert_eq!(expand_home("~user/a"), PathBuf::from("~user/a"));
    }
}
