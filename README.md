<h1 align="center">Coterminal</h1>

<p align="center">
  <b>Run a whole team of Claude Code sessions side by side in one fast, native app for Windows and macOS.</b><br>
  Split, drag and resize panes. Pop tabs out into their own windows. See at a glance which Claude is working and which one is waiting on you.
</p>

<p align="center">
  <img src="docs/hero.png" alt="Coterminal with three panes in one tab" width="900">
</p>

---

## Why

Claude Code is at its best when you run several sessions at once: one refactoring, one writing tests, one answering questions about the codebase. Doing that in terminal tabs means constantly checking which one has finished and which one is stuck on a permission prompt.

Coterminal puts every session on screen at once and tells you which ones need you.

- **Native and fast.** Rust and [egui](https://github.com/emilk/egui), GPU rendered, with DirectWrite text. No Electron, no web view.
- **Not a terminal emulator.** Each pane talks to `claude` over its streaming JSON interface, so replies render as real Markdown, tables, diffs and images instead of escape codes.
- **Your sessions, your account.** It drives the Claude Code CLI you already have installed. Nothing is proxied or stored anywhere else.

## Features

### Panes you can arrange however you like

- Start with one pane and **split** as you go (`Shift+Alt+D`, or the split button). Up to 12 panes per tab.
- **Drag a pane by its header** onto another pane to swap, or dock it left, right, above or below.
- **Drag the gaps** to resize. Where a vertical and horizontal gap cross, drag the joint to resize in both directions at once. Double-click a gap to even it out.
- **Layout presets** (single, columns, rows, main + side, 2×2, 3×2) from the layout menu.
- Maximise any pane with `Shift+Alt+Z` or a double-click on its header.

### Tabs and windows

- Each tab is a project: a folder, a colour, its own panes and its own launch options.
- **Drag a pane onto the tab strip** to move it to another tab, or onto empty strip space to give it a tab of its own. The running Claude moves with it.
- **Drag a tab along the strip** to put your tabs in the order you want.
- **Drag a tab out of the strip** (or right-click → *Move to its own window*) to detach it into a separate window, ideal for a second monitor. Drag the window back onto the strip to dock it.
- Panes can be dragged between windows. Window positions are remembered.
- **Open in Coterminal** from Explorer's right-click menu, in the Windows 11 menu alongside Terminal (switch it on in Settings; needs Developer Mode, otherwise it appears under *Show more options*). On macOS it is a Finder Quick Action: switch it on in Settings, then right-click a folder → *Quick Actions* → *Open in Coterminal*. If the app is already running, the folder opens as a new tab in that window.

### Always know who needs you

- The **home tab** (the house at the far left, or `Alt+H`) lists every Claude in every tab: the ones that need input first, then finished, working and ready, with what each is doing. Click one to go to it, or use the arrow keys and Enter.
  - **Answer without opening it**: pick an option, allow or deny a command, or write a reply (`R`).
  - Each card shows how full its context is, the branch, files and lines changed, and the branch's pull request (through the GitHub CLI, if you have it).
  - **Start a new Claude** in any tab (`N`), reopen a recent conversation from any project, and see how much of your plan's limits is used.
  - Pin (`P`), filter (`/`), and group by status or by project.
- A **working** Claude has an orange line running round its pane border.
- A Claude that **needs input** (a permission prompt or a question) pulses blue, and its tab is flagged.
- A counter in the title bar shows how many panes are waiting. `Alt+A` jumps to the next one.
- The taskbar icon flashes (on macOS, the Dock icon bounces) when something needs you while the app is in the background.

### Themes that change everything, not just colours

Sixteen themes. Each one sets its own palette, monospace font, tab style, corner radius and spacing.

<p align="center">
  <img src="docs/themes.png" alt="Six of the built-in themes" width="900">
</p>

| Theme | Inspired by | Font |
|---|---|---|
| Classic | The original Claude Grid look | Cascadia Mono |
| Graphite, Midnight | Quiet neutral and blue-tinted darks | Cascadia Mono |
| Studio Code | VS Code Dark Modern | Consolas |
| Redmond Terminal | Windows Terminal | Cascadia Mono |
| Fruit Company | macOS Terminal | DejaVu Sans Mono |
| Jet Brainy | JetBrains IDEs | JetBrains Mono |
| Atomic Dark | Atom One Dark | DejaVu Sans Mono |
| Octo Dark | GitHub Dark | Consolas |
| Sublime Kai | Monokai | Consolas |
| Dracula, Nord, Solarized Dark, Gruvbox Dark, Tokyo Night, Catppuccin Mocha | Their namesake palettes | varies |

### Launch options without editing JSON

<p align="center">
  <img src="docs/settings.png" alt="Settings window" width="900">
</p>

- **Skip permission prompts** (`--dangerously-skip-permissions`) as a switch. It is **off** by default.
- Starting permission mode, model, and any extra `claude` arguments.
- Set them app-wide in Settings, or override them per tab (right-click a tab → *Tab settings*).
- Zoom (default 115%), how many panes a new tab opens with, and animations on or off.

### Everything the original does

- Markdown, tables, code and diffs rendered properly. Images from tool results and pasted or dropped images show as thumbnails; click to open the viewer. Zoom with the mouse wheel, `+` and `-`, drag to move around, `0` fits and `1` is actual size, and ← → step through the pictures in the same turn. You can also copy a picture or open it in your picture app.
- Click a file path in a reply to open it in the built-in viewer at that line.
- `/rewind` to any earlier prompt, `/btw` for side questions, `/tasks` for background tasks, `/mcp` to manage servers, `/model`, `/color`.
- **`/login` signs in from a pane**: it opens your browser, then restarts the Claudes that were refused with their conversations intact. When a sign-in runs out, the pane shows a *Sign in* button. `/logout` signs out.
- `/fork` carries on a copy of the conversation in a new pane, `/add-dir` lets Claude work in another folder, `/diff` shows uncommitted changes, `/copy` and `/export` take text out, `/memory` opens a `CLAUDE.md`, `/plan`, `/fast` and `/effort` work as in the terminal, and `/mcp auth <server>` signs in to an MCP server.
- Commands that need a terminal (`/plugin`, `/hooks`, `/skills` and others) open in one.
- Claude in Chrome is on, as in the terminal, when the Chrome extension is installed. Add `--no-chrome` to the Claude arguments in Settings to turn it off.
- The **terminal button** in a pane's header opens a terminal in the tab's folder (Windows Terminal if you have it). From a pane with a conversation it can also *continue this conversation in a terminal*: it ends in the pane and carries on in the terminal with `claude --resume`. Right-click a tab → *Open a terminal here* does the first.
- A pane's **×** closes it at once. The clock button next to it ends that Claude (it stays resumable) and brings up the new-or-resume list in the same pane.
- Sessions are remembered. Reopen the app and pick up a conversation from each pane's *Recent* list.
- If the app crashes, it starts itself again (on Windows) with the same conversations open, and a *Continue interrupted* button for any that were mid-turn. After repeated crashes it stops trying and says where the log is. On macOS the conversations reopen the next time you start it.

## Getting started

**You need**

- Windows 10 or 11, or macOS 11 or later (Apple Silicon or Intel)
- [Claude Code](https://docs.claude.com/en/docs/claude-code/overview) installed and signed in (`claude` on your `PATH`)

### macOS

Download `Coterminal-<version>-macos-universal.dmg` from the [latest release](https://github.com/CheersLoveDani/coterminal/releases/latest), open it and drag **Coterminal** to **Applications**.

The app is not signed with an Apple developer certificate, so macOS blocks it the first time you open it. Either:

- open it once, then go to **System Settings → Privacy & Security**, scroll down and click **Open Anyway**; or
- run `xattr -dr com.apple.quarantine /Applications/Coterminal.app` in Terminal.

After that it opens normally.

### Windows

Download `coterminal.exe` from the [releases page](https://github.com/CheersLoveDani/coterminal/releases) and run it. `coterminal_shell.dll` is the optional Explorer menu handler; keep it beside the exe.

### Build from source

You need [Rust](https://rustup.rs) (stable).

```sh
git clone https://github.com/CheersLoveDani/coterminal.git
cd coterminal
cargo build --release --workspace
```

Then run `.\target\release\coterminal.exe` on Windows or `target/release/coterminal` on macOS. To build the macOS app bundle and disk image, run `packaging/macos/build.sh`; they land in `dist/`.

Click **+** to add a tab and pick a project folder, or start it on one directly: `coterminal.exe C:\path\to\project` (on macOS, `coterminal /path/to/project`). New tabs and panes start Claude straight away. Turn that off in Settings if you would rather pick a recent conversation to resume first.

**Updates**

Release builds check [GitHub Releases](https://github.com/CheersLoveDani/coterminal/releases) every few hours, download a newer version in the background (verified against the SHA-256 GitHub lists for it) and show *ready · restart* in the title bar. Nothing restarts on its own. Restarting reopens every pane on its conversation. Turn it off under Settings → Updates.

Builds run from a cargo `target` folder never update themselves. Instead they notice when you rebuild: `cargo build` while the app is open, then click *New build ready · restart*.

## Keyboard shortcuts

Shortcuts marked ✎ can be rebound in **Settings → Shortcuts**.

On macOS, read `Ctrl` as `Cmd` and `Alt` as `Option`. A few stay on `Ctrl`: `Ctrl+Tab` / `Ctrl+Shift+Tab` and `Ctrl+PgDn` / `Ctrl+PgUp` for tabs (the system owns `Cmd+Tab`), and `Ctrl+J` for a newline.

| Shortcut | Action |
|---|---|
| `Shift+Alt+D` ✎ | Split the focused pane |
| `Ctrl+Shift+W` ✎ | Close the focused pane |
| `Shift+Alt+Z` ✎ | Maximise / restore the focused pane |
| `Alt+A` ✎ | Jump to the next pane that needs input |
| `Alt+←` `→` `↑` `↓` ✎ | Move focus between panes |
| `Alt+H` ✎ | Home, and back |
| `Ctrl+T` ✎ | New tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` ✎ | Next / previous tab |
| `Ctrl+1` … `Ctrl+9` | Go to tab |
| `Enter` / `Shift+Enter` | Send / new line |
| `Esc` | Stop Claude; clear the box; rewind the last prompt |
| `Shift+Tab` | Cycle permission mode |
| `Ctrl+O` | Toggle verbose output |
| `Alt+P` | Switch model |
| `Ctrl` `+` / `−` / `0` | Zoom in / out / reset |

## Configuration

Everything is saved to `%APPDATA%\coterminal\state.json` as you go (on macOS, `~/Library/Application Support/coterminal/state.json`). Set `COTERMINAL_CONFIG` to use a different file, which is handy for keeping separate work and personal setups. Crashes are logged beside it in `state.crash.log`.

Command-line flags:

| Flag | Effect |
|---|---|
| `<folder>` | Open a tab for this folder, in the running window if there is one |
| `--prompt "<text>"` | Start a Claude in the first pane and send it this prompt |
| `--resume-last` | Reopen the saved conversations in the active tab |
| `--settings` | Open with the Settings window showing |
| `--preview-working` | Draw the "working" border on every pane (for theme tinkering) |

## How it works

Each pane spawns:

```
claude -p --input-format stream-json --output-format stream-json --verbose
       --include-partial-messages --permission-prompt-tool stdio
```

plus your launch options, in the tab's folder. Coterminal reads the event stream, renders it, and answers permission requests from the UI. `CLAUDE_TAB` and `CLAUDE_INSTANCE` are set in each session's environment so hooks and status lines can tell panes apart.

The source is small enough to read in an afternoon:

| File | What lives there |
|---|---|
| `src/app.rs` | Tabs, panes, windows, drag and drop, settings |
| `src/layout.rs` | The split layout model and its tests |
| `src/theme.rs` | Theme definitions and drawing helpers |
| `src/view.rs`, `src/feed.rs`, `src/footer.rs` | Transcript, activity feed and input box |
| `src/session.rs` | Talking to the `claude` process |
| `shell/`, `package/` | Explorer context-menu handler and the package manifest that registers it |
| `src/dwrite.rs`, `src/fonts.rs` | DirectWrite text rendering (Windows) and per-theme fonts |
| `src/os.rs`, `src/finder.rs`, `src/shellenv.rs`, `src/paths.rs` | The parts that differ between Windows and macOS |
| `packaging/` | Release script, macOS app bundle and disk image |

## Status

Windows and macOS. The macOS build keeps the app's own title bar and window buttons, and draws text with egui's rasterizer rather than DirectWrite, so text looks slightly different from Windows. The project is young and moves quickly, so expect rough edges and please [open an issue](https://github.com/CheersLoveDani/coterminal/issues) when you hit one.

## Releasing

A release is a tag `v<version>` matching `version` in `Cargo.toml`. Release notes come from `packaging/notes/<version>.md` when that file exists.

Releases are built on your own machine, not by GitHub Actions:

```sh
packaging/release.sh 0.4.0
```

Run it from Git Bash on Windows, or on a Mac. The version must match `Cargo.toml` and the working tree must be clean. The script runs the tests and builds, then pushes the branch, tags `v<version>` and attaches the files to the GitHub release: `coterminal.exe` and `coterminal_shell.dll` on Windows (the app updates itself from those two files, by those names), the universal disk image on macOS (after type-checking the Windows build with `packaging/check-windows.sh`). Run it on both to put both in one release: the first run creates it and the second adds its files. It needs the GitHub CLI signed in, and announces the release on Discord when `DISCORD_WEBHOOK_URL` is set in the environment.

`packaging/check-windows.sh` needs a mingw-w64 toolchain for the C code in one dependency: unpack [llvm-mingw](https://github.com/mstorsjo/llvm-mingw/releases) to `~/.local/opt/llvm-mingw`, or install `mingw-w64` with Homebrew.

## Contributing

Issues and pull requests are welcome. Run `cargo test` before sending a PR, and include a screenshot for anything visual.

## Credits

- Coterminal began as [Claude Grid](https://github.com/ZiggyGameDev/claude-grid) by ZiggyGameDev. This fork adds flexible layouts, detachable windows, themes, attention highlighting, launch options and rebindable shortcuts.
- Built on [egui](https://github.com/emilk/egui) and [egui_commonmark](https://github.com/lampsitter/egui_commonmark).
- Bundles [Cascadia Mono](https://github.com/microsoft/cascadia-code) and [JetBrains Mono](https://github.com/JetBrains/JetBrainsMono), both under the SIL Open Font License.
- Theme palettes follow the published colours of Dracula, Nord, Solarized, Gruvbox, Tokyo Night and Catppuccin.

Coterminal is an independent project. It is not affiliated with or endorsed by Anthropic, Microsoft, Apple, JetBrains, GitHub or any other company whose products inspired a theme.
