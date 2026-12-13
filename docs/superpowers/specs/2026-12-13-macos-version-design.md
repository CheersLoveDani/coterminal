# Coterminal for macOS: design

Date: 2026-12-13. Branch: `macos`.

## Intent

Coterminal is a native Windows app (Rust + egui) that runs several Claude Code sessions side by side. Dan wants a macOS version that is **maintained and released**: Mac users download it from the same GitHub Releases page as the Windows build, and it keeps working as the app evolves, rather than being a one-off port that rots.

## Goals

- `cargo build` and `cargo test` succeed on macOS and Windows from one codebase.
- Feature parity on macOS for everything that is not inherently Windows-specific: tabs, split and draggable panes, detachable windows, themes, sessions, slash commands, file viewer, image paste and drop, single instance with "open folder in the running window".
- One local command produces a universal (arm64 + x86_64) `Coterminal.app` in a `.dmg` and publishes it as a GitHub release.
- The Windows code still type-checks (`cargo check --target x86_64-pc-windows-msvc`) after every change, checked from the Mac.
- "Open in Coterminal" works from Finder: right-click a folder → Quick Actions → Open in Coterminal (Dan asked for this explicitly).
- The README tells Mac users how to install and how to get past Gatekeeper.

## Non-goals

- Code signing and notarization. Dan chose unsigned. The app is ad-hoc signed only (required for arm64 binaries to run at all).
- Linux.
- Native macOS window chrome (traffic lights, native menu bar). The app keeps its own custom title bar on macOS, as on Windows.
- Auto-update, Homebrew cask, Mac App Store.
- Matching Windows text rendering pixel for pixel.

## Anti-goals

- Any change in behaviour or appearance on Windows. The DirectWrite text path, Explorer menu, Job Object cleanup and `pwsh` shell stay exactly as they are.
- A separate Mac fork or a long-lived Mac branch. That would drift.
- Platform checks scattered through UI code. Platform differences live behind a small number of functions.

## Constraints

- The repo is a fork of `ZiggyGameDev/claude-grid`; `master` is 5 commits ahead of upstream. Keep changes shaped so they could be offered upstream.
- `vendor/egui-wgpu` and `vendor/egui_commonmark_backend` are patched copies. The egui-wgpu patch supports the DirectWrite glyph blend in the shader. It must keep working on Metal; avoid editing vendored code unless the Mac build requires it, and keep any edit minimal.
- Rust edition 2024, eframe/egui 0.38.
- The app drives the `claude` CLI found on `PATH`. A Mac app launched from Finder gets a minimal `PATH` (`/usr/bin:/bin:/usr/sbin:/sbin`), which does not include `~/.local/bin`, Homebrew or npm global bins.
- No Apple Developer account. Everything is built, tested and published from Dan's Mac.

## Approaches considered

1. **One codebase, platform code behind `cfg` (chosen).** Windows-specific code is gated with `cfg(windows)`; macOS equivalents sit beside it behind a shared function signature. One `master`, one version number, one release. Costs some `cfg` noise; in return every feature lands on both platforms and the cross-target type-check enforces it.
2. **Separate Mac branch or fork.** Fast to start, no risk to Windows. Rejected: every upstream or Windows change needs a manual merge, which is the opposite of "maintained".
3. **Rewrite platform layer on a cross-platform abstraction crate** (e.g. replace DirectWrite with a portable rasterizer everywhere, `fs2`/`sysinfo`-style crates for everything). Cleaner in theory, but it changes Windows rendering and behaviour, which is an anti-goal.

Signing: Dan was offered signed + notarized, unsigned, or unsigned with a signing-ready pipeline, and chose **unsigned**.

## Design

### Platform layer

Each item keeps its existing public signature so call sites do not change.

| Area | Today (Windows) | macOS |
|------|-----------------|-------|
| Text rasterizer (`src/dwrite.rs`, `main.rs::setup_style`) | DirectWrite glyph rasterizer, colour transfer off | Module compiled only on Windows. macOS uses egui's built-in rasterizer, i.e. the existing `COTERMINAL_EGUI_TEXT` fallback path (gamma 0.72). `dwrite::set_faces` calls in `fonts.rs` become no-ops off Windows. |
| Fonts (`src/fonts.rs`) | Reads Segoe UI, Segoe symbols/emoji, Consolas, Cascadia from `%WINDIR%\Fonts` | `system()` searches `/System/Library/Fonts`, `/System/Library/Fonts/Supplemental`, `/Library/Fonts`, `~/Library/Fonts`. UI face: SF (`SFNS.ttf`), falling back to the mono face. `Font::Consolas` and `Font::DejaVu` map to Menlo (`Menlo.ttc`). `Font::Cascadia` uses the bundled Cascadia bold plus a bundled regular (add `CascadiaMono-Regular.ttf` to `assets/` if it is not already available; it is OFL). Symbols: Apple Symbols. Colour emoji is not required. |
| Global mouse (`src/os.rs`) | `user32` `GetAsyncKeyState` / `GetCursorPos` | CoreGraphics: `CGEventSourceButtonState` for left button, `CGEventCreate` + `CGEventGetLocation` for the cursor. `cursor()` must return the same coordinate space the callers in `app.rs` expect (physical pixels, top-left origin of the desktop); convert from CG points using the display scale and verify against the detached-window drag code. |
| Single instance (`src/instance.rs::claim`) | Exclusive `share_mode(0)` open of the lock file | `flock(LOCK_EX \| LOCK_NB)` on the same lock file. The inbox mechanism is already portable. |
| "Open in Coterminal" menu (`instance.rs` `set_menu`, `menu_registered`) | Registry + Appx package | A Finder Quick Action. `set_menu(true)` writes `~/Library/Services/Open in Coterminal.workflow` (an Automator "Run Shell Script" service accepting folders in Finder, input as arguments) whose script runs the current executable with each folder: `"<current_exe>" "$f" >/dev/null 2>&1 &`. The existing single-instance inbox then hands the folder to the running window, or the new process becomes the window. `set_menu(false)` deletes the bundle; `menu_registered()` checks it exists. After writing or removing, refresh services with `/System/Library/CoreServices/pbs -update`. The Settings section is titled "Finder" on macOS with copy describing Quick Actions; the Developer Mode note is Windows-only. If the app has moved since the action was installed, toggling it off and on rewrites the path; `menu_registered()` returns false when the stored path differs from the current executable. |
| Child cleanup (`session.rs::close_with_app`) | Job Object with kill-on-close | Each `claude` child starts in its own process group (`process_group(0)`); the app keeps the list of live group ids and sends `SIGTERM` to each on normal exit and from a signal handler for `SIGINT`/`SIGTERM`/`SIGHUP`. A crash of the app can leave children behind; that is accepted. |
| Console window suppression (`creation_flags(0x0800_0000)`) | Present in 3 places | Already `cfg(windows)`; unchanged. |
| `!command` shell (`session.rs::run_bash`) | `pwsh -NoProfile -NonInteractive -Command` | `$SHELL -lc <command>`, falling back to `/bin/zsh`. |
| Reveal in file manager (`explorer.exe` in `app.rs:1270`, `view.rs:920,948,951`) | `explorer.exe <path>` and `/select,<path>` | One helper `os::reveal(path, select: bool)`: `open <path>` and `open -R <path>`. |
| Finding `claude` | `Command::new("claude")` with the inherited `PATH` | At startup on macOS, run the user's login shell once (`$SHELL -lic 'env -0'`, short timeout) and adopt its whole environment into the process (not just `PATH`), so `claude` sees the same API keys, proxy, Bedrock/Vertex and `CLAUDE_CONFIG_DIR` settings as in Terminal, and `git` and the `!command` shell resolve the same way. Skip this when the app was started from a terminal (stdin is a tty or `TERM` is set). If it fails, append `~/.local/bin`, `/opt/homebrew/bin`, `/usr/local/bin` to `PATH`. |
| `shell/` crate | COM DLL for the Windows 11 menu | Not built on macOS. Its whole body is gated `cfg(windows)` so `cargo build --workspace` still succeeds everywhere. |
| `windows` dependency | Unconditional | Moved under `[target.'cfg(windows)'.dependencies]`. |
| `package/` Appx assets | `include_bytes!` in `instance.rs` | Only included on Windows. |

### Paths and other Windows assumptions in shared code

Feature parity governs, not the table above. Some Windows assumptions live in shared, un-gated logic and must be fixed for the Mac build to be usable:

- `view.rs:708,772` only recognise `C:\`-style absolute paths as links; `view.rs:717-722` and `take_open_file` (`view.rs:911-918`) build `file:///` URLs and rewrite `/` to `\`; `session.rs:1205-1208` detects image paths by drive letter. These must also handle POSIX absolute paths (`/…`, `~/…`).
- The builder audits the rest of `src/` for the same kind of assumption (path separators, drive letters, `.exe`, `\r\n`) before planning is considered complete.

Rule for touching shared code: extract the logic into small pure functions (e.g. `is_absolute_path`, `path_to_url`, `url_to_path`) that handle both forms, and cover them with unit tests that pin the current Windows behaviour (drive-letter paths, backslashes, UNC if handled today) as well as the POSIX cases. Those tests run on macOS (the helpers are pure and platform-independent) and are the safety net for Windows, since Windows cannot be run locally.

### Keyboard

`keys.rs` already treats Ctrl and Cmd as the same modifier when matching (`m.ctrl || m.command`), so rebindable shortcuts work with Cmd today. What changes on macOS:

- Shortcut labels (`Chord`'s `Display`, the help table in `footer.rs`, hover texts like "ctrl+click to open") show `Cmd` instead of `Ctrl`. One helper returns the modifier name for the platform.
- Hard-coded checks (`Modifiers::CTRL` in `footer.rs:268,523`, `modifiers.ctrl` in `footer.rs:301`, `view.rs:584,679`, and the `m.ctrl` checks for Ctrl+O and Ctrl+1..9 in `app.rs:717-724`) use egui's `Modifiers::COMMAND` / `modifiers.command`, which is Ctrl on Windows and Cmd on macOS. Windows behaviour is unchanged.
- Exception: Ctrl+J for newline stays Ctrl on both (terminal convention). Ctrl+Tab and Ctrl+PageUp/PageDown for tab switching stay Ctrl on macOS, since Cmd+Tab belongs to the system.
- `Chord` keeps its single `ctrl` flag (matches Ctrl or Cmd); the struct and config format do not change. Tab switching on Ctrl+Tab is a display-only special case: its label reads `Ctrl+Tab` on macOS.
- Cmd+Q quits. Cmd+W is not bound (there is no Ctrl+W binding today; close pane is Ctrl+Shift+W, so Cmd+Shift+W on Mac). Leave Cmd+H, Cmd+M and Cmd+Tab to the system.
- Alt-based defaults (Shift+Alt+D, Shift+Alt+Z, Alt+A, Alt+P, Alt+arrows) stay the same on macOS, using Option. One default table for both platforms. When a chord with Option fires, the character macOS also types (å, π, …) is swallowed: extend `take_key` (`app.rs:2947`) to drop the text event produced by the same key press. Option+Left/Right therefore moves pane focus rather than jumping by word, as on Windows; users can rebind.
- Config files store chords as `"Ctrl+..."` on both platforms, so a config is portable.

### Window chrome

Windows keep `with_decorations(false)` and the app's own title bar and minimise/maximise/close buttons, in their current position. This is the builder's simplest path and Dan has not asked for a Mac-native look. Verify on macOS that drag, resize from edges (`BeginResize`), maximise and the detached windows behave; fix what does not.

The taskbar badge and flash (`RequestUserAttention`) map to a Dock bounce through winit; keep whatever winit gives for free and do not build a Dock badge.

### Packaging

- `packaging/macos/Info.plist`: bundle id `uk.co.danifullerton.coterminal` (builder may adjust), `CFBundleShortVersionString` from `Cargo.toml`, `LSMinimumSystemVersion` 11.0, `NSHighResolutionCapable`, folder document type so a folder can be dropped on the Dock icon (only if winit delivers it as an argument or event without extra work; otherwise leave out).
- `packaging/macos/Coterminal.icns` generated from the existing `package/Assets/store.png` / `coterminal.ico` artwork.
- `packaging/macos/build.sh`: builds `aarch64-apple-darwin` and `x86_64-apple-darwin` release binaries, `lipo`s them, assembles `Coterminal.app`, ad-hoc signs it (`codesign --force --deep -s -`), and produces `Coterminal-<version>-macos-universal.dmg` with an `/Applications` symlink using `hdiutil`..
- `main.rs` keeps `#![windows_subsystem = "windows"]` (ignored elsewhere).

### Build, test and release (all local)

Dan decided everything happens on his Mac: no GitHub Actions workflows, no CI.

- `packaging/macos/build.sh` is the release build (above).
- `packaging/macos/release.sh <version>`: checks the tag matches `Cargo.toml`, runs `cargo test`, runs the Windows type-check below, runs `build.sh`, then creates the GitHub release with `gh release create v<version>` and uploads the dmg. This is the maintained release path for future versions.
- Windows safety net without a Windows machine: `cargo check --workspace --target x86_64-pc-windows-msvc` (and `cargo check --tests` for that target) run on the Mac. This type-checks every Windows code path; it does not link or run. Windows binaries are not built or published from here; the release notes say the Windows download remains v0.1.0 until someone builds on Windows.
- First Mac release: version bumped to `0.2.0`, work committed on `macos`, merged to `master`, pushed to `origin`, tagged `v0.2.0`, and published as a GitHub release on `CheersLoveDani/coterminal` with the dmg attached. Dan authorised publishing.

### Docs

README: "Windows 10 or 11" becomes Windows or macOS 11+; add a macOS install section (download the dmg, drag to Applications, first launch: right-click is no longer enough on current macOS, so System Settings → Privacy & Security → Open Anyway, or `xattr -dr com.apple.quarantine /Applications/Coterminal.app`), macOS build-from-source commands, and a note that shortcuts use Cmd on Mac. Mention that Explorer integration is Windows-only.

## Testing and acceptance

- Existing unit tests pass on macOS; Windows tests type-check via `cargo check --tests --target x86_64-pc-windows-msvc`.
- New unit tests where logic is pure: modifier label per platform, font lookup fallbacks, login-shell environment parsing (`env -0` output), path/URL helpers.
- Manual acceptance on Dan's Mac (Apple Silicon, macOS 26), from the built `.app` launched via Finder, not `cargo run`:
  1. App opens; text is legible in at least the default theme and one Consolas-based theme.
  2. Add a tab on a project folder; `claude` starts and answers a prompt.
  3. Split a pane; drag a pane to another slot; detach a tab into its own window and drag it back.
  4. `!ls` runs in the footer; "open folder" reveals in Finder.
  5. Launch a second copy with a folder argument; the first window opens it as a tab.
  6. Quit; no `claude` processes are left.
  7. Turn on the Finder menu in Settings; right-click a folder in Finder → Quick Actions → Open in Coterminal opens it as a tab in the running window, and launches the app when it is not running.
- Windows cannot be run locally here. Windows safety rests on the cross-target type-check, the pinning unit tests for shared path logic, and on keeping every Windows code path textually unchanged apart from being wrapped in `cfg`. Dan or upstream should smoke-test a Windows build before the first release that includes this work.

## Left to the builder

- Exact module layout for the platform code (e.g. `os.rs` split into `os/windows.rs` and `os/macos.rs`).
- Which crates to use for CoreGraphics, `flock` and signals (`core-graphics`, `libc`, `signal-hook` or raw FFI), preferring few new dependencies.
- Font size or gamma tweaks needed for text to look right on Retina displays.
- dmg layout and icon generation details.
- Order of work, as long as "builds and runs on macOS" comes before packaging and release.

## Calls made by Claude, not decided by Dan

- Custom title bar kept on macOS instead of native traffic lights.
- Ctrl+J and Ctrl+Tab stay on Ctrl; everything else follows Cmd.
- First release is 0.2.0, Mac-only; Windows stays on the v0.1.0 binaries.
- Minimum macOS 11; universal binary.
- No Dock badge in this pass.
- Finder integration is a Quick Action installed by the Settings toggle (appears under right-click → Quick Actions), not a Finder Sync extension, which would need a signed, sandboxed app extension.
- Bundle id `uk.co.danifullerton.coterminal`.
- Shared path-handling code is edited (with pinning tests) rather than duplicated per platform.
- The whole login-shell environment is imported on macOS, not only `PATH`.
- Same Alt/Option default shortcuts on both platforms; stray Option characters swallowed.
- `Chord` and the config format are unchanged; Ctrl+Tab is a label special case.
