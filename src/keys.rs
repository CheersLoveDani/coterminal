//! Rebindable keyboard shortcuts.
use egui::{Key, Modifiers};
use std::collections::HashMap;
use std::sync::RwLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Chord {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

impl Chord {
    const fn new(ctrl: bool, shift: bool, alt: bool, key: Key) -> Self {
        Self { ctrl, shift, alt, key }
    }

    pub fn from_event(key: Key, m: Modifiers) -> Self {
        Self { ctrl: m.ctrl || m.command, shift: m.shift, alt: m.alt, key }
    }

    pub fn matches(&self, m: Modifiers) -> bool {
        (m.ctrl || m.command) == self.ctrl && m.shift == self.shift && m.alt == self.alt
    }

    pub fn parse(s: &str) -> Option<Self> {
        let mut chord = Self::new(false, false, false, Key::Enter);
        let mut key = None;
        for part in s.split('+').map(str::trim).filter(|p| !p.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "cmd" | "command" => chord.ctrl = true,
                "shift" => chord.shift = true,
                "alt" | "option" | "opt" => chord.alt = true,
                _ => key = Some(Key::from_name(part)?),
            }
        }
        chord.key = key?;
        Some(chord)
    }
}

impl Chord {
    fn text(&self, main: &str) -> String {
        let mut text = String::new();
        for (on, name) in [(self.ctrl, main), (self.shift, "Shift"), (self.alt, "Alt")] {
            if on {
                text.push_str(name);
                text.push('+');
            }
        }
        text + self.key.name()
    }

    /// The form kept in the state file: the same on every platform.
    pub fn stored(&self) -> String {
        self.text("Ctrl")
    }
}

/// The shortcut as the user presses it here: Cmd and Option on a Mac.
impl std::fmt::Display for Chord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&crate::os::label(&self.stored()))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub enum Action {
    SplitPane,
    ClosePane,
    ZoomPane,
    NextAttention,
    NewTab,
    NextTab,
    PrevTab,
    PaneLeft,
    PaneRight,
    PaneUp,
    PaneDown,
    Home,
}

/// (id saved in the state file, label, default)
pub const ACTIONS: [(&str, &str, Chord); 12] = [
    ("split_pane", "Split pane", Chord::new(false, true, true, Key::D)),
    ("close_pane", "Close pane", Chord::new(true, true, false, Key::W)),
    ("zoom_pane", "Maximise / restore pane", Chord::new(false, true, true, Key::Z)),
    ("next_attention", "Jump to pane needing input", Chord::new(false, false, true, Key::A)),
    ("new_tab", "New tab", Chord::new(true, false, false, Key::T)),
    ("next_tab", "Next tab", Chord::new(true, false, false, Key::Tab)),
    ("prev_tab", "Previous tab", Chord::new(true, true, false, Key::Tab)),
    ("pane_left", "Focus pane to the left", Chord::new(false, false, true, Key::ArrowLeft)),
    ("pane_right", "Focus pane to the right", Chord::new(false, false, true, Key::ArrowRight)),
    ("pane_up", "Focus pane above", Chord::new(false, false, true, Key::ArrowUp)),
    ("pane_down", "Focus pane below", Chord::new(false, false, true, Key::ArrowDown)),
    ("home", "Home: every session at a glance", Chord::new(false, false, true, Key::H)),
];

/// Defaults with the user's saved overrides applied.
pub fn resolve(overrides: &HashMap<String, String>) -> Vec<Chord> {
    let binds: Vec<Chord> = ACTIONS.iter().map(|(id, _, default)| overrides.get(*id).and_then(|s| Chord::parse(s)).unwrap_or(*default)).collect();
    publish(&binds);
    binds
}

static HINTS: RwLock<Vec<String>> = RwLock::new(Vec::new());

fn publish(binds: &[Chord]) {
    if let Ok(mut hints) = HINTS.write() {
        *hints = binds.iter().map(Chord::to_string).collect();
    }
}

/// The current shortcut for an action, for tooltips.
pub fn hint(action: Action) -> String {
    HINTS.read().ok().and_then(|h| h.get(action as usize).cloned()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords_round_trip_through_text() {
        for (_, _, chord) in ACTIONS {
            assert_eq!(Chord::parse(&chord.to_string()), Some(chord), "{chord}");
        }
        assert_eq!(Chord::parse("ctrl + shift + w"), Some(Chord::new(true, true, false, Key::W)));
        assert_eq!(Chord::parse("Ctrl+"), None);
        assert_eq!(Chord::parse("Ctrl+NotAKey"), None);
    }

    #[test]
    fn labels_use_the_platform_modifier() {
        let chord = Chord::parse("Ctrl+Shift+D").unwrap();
        assert_eq!(chord.to_string(), if cfg!(target_os = "macos") { "Cmd+Shift+D" } else { "Ctrl+Shift+D" });
    }

    #[test]
    fn tab_switching_is_always_labelled_ctrl() {
        assert_eq!(Chord::parse("Ctrl+Tab").unwrap().to_string(), "Ctrl+Tab");
        assert_eq!(Chord::parse("Ctrl+Shift+Tab").unwrap().to_string(), "Ctrl+Shift+Tab");
    }

    #[test]
    fn saved_chords_are_the_same_on_every_platform() {
        assert_eq!(Chord::parse("Cmd+Shift+W").unwrap().stored(), "Ctrl+Shift+W");
        for (_, _, chord) in ACTIONS {
            assert_eq!(Chord::parse(&chord.stored()), Some(chord));
        }
    }

    #[test]
    fn cmd_is_read_as_the_main_modifier() {
        assert_eq!(Chord::parse("cmd+t"), Chord::parse("Ctrl+T"));
        assert_eq!(Chord::parse("Command+T"), Chord::parse("Ctrl+T"));
    }

    #[test]
    fn overrides_replace_defaults_and_bad_ones_are_ignored() {
        let mut o = HashMap::new();
        o.insert("split_pane".to_string(), "Ctrl+Shift+D".to_string());
        o.insert("close_pane".to_string(), "nonsense".to_string());
        let binds = resolve(&o);
        assert_eq!(binds[Action::SplitPane as usize], Chord::new(true, true, false, Key::D));
        assert_eq!(binds[Action::ClosePane as usize], ACTIONS[Action::ClosePane as usize].2);
    }
}
