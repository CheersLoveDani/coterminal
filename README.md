# Claude Grid

Standalone Windows client (Rust + egui) that runs Claude Code sessions in a 2x2 grid per tab.

- Tabs sit in the title bar; each tab has a folder, a colour and four panes (p1 top-left, p2 top-right, p4 bottom-left, p3 bottom-right).
- A pane stays idle until you click it (or press Enter on it); then it starts `claude` in that tab's folder.
- **Ctrl+Shift+Z** toggles the focused pane to fill the grid. The pane header also has maximise/restore buttons.
- **Esc** interrupts the focused Claude. **Ctrl+Tab / Ctrl+Shift+Tab** switch tabs.
- Enter sends, Shift+Enter adds a newline. Paste (Ctrl+V) or drag-drop images to attach them; other dropped files insert their path.
- Images from tool results, attached images and image paths Claude mentions show as thumbnails; click to enlarge.
- Tabs: double-click to rename, right-click for folder/colour/close, `+` adds a tab from a folder.
- Closing a pane (x) or the app keeps the session id; "resume last session" continues it.

Each pane runs `claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages`
plus `claude_args` from the state file, with `CLAUDE_TAB` / `CLAUDE_INSTANCE` set like `claude-pane.cmd` does.

State: `%APPDATA%\claude-grid\state.json` (override with `CLAUDE_GRID_CONFIG`). Default `claude_args` is
`["--dangerously-skip-permissions"]`.

Build: `cargo build --release` -> `target\release\claude-grid.exe`.
