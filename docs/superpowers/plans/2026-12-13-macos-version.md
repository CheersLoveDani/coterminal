# Coterminal for macOS Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Coterminal builds, runs and is released for macOS from the same codebase as Windows, built, tested and published from Dan's Mac.

**Architecture:** Windows-only code is wrapped in `cfg(windows)` and left textually unchanged; macOS equivalents sit behind the same function signatures. Path handling that assumed drive letters moves into pure helpers covered by tests that pin Windows behaviour. Packaging and release are two local shell scripts.

**Tech Stack:** Rust 2024, eframe/egui 0.38 (wgpu/Metal), `libc` for flock/signals/process groups, CoreGraphics via raw FFI, `hdiutil`/`lipo`/`codesign`, `gh`.

**Spec:** `docs/superpowers/specs/2026-12-13-macos-version-design.md`

## Global Constraints

- No behaviour or appearance change on Windows. Windows code paths stay textually the same apart from `cfg` wrapping.
- After every task: `cargo test` passes on macOS, and `cargo check --workspace --tests --target x86_64-pc-windows-msvc` passes.
- No GitHub Actions. No code signing beyond ad-hoc (`codesign -s -`).
- Do not edit `vendor/` unless the Mac build cannot work otherwise; keep any edit minimal.
- Config format and `Chord` struct unchanged; chords are stored as `Ctrl+…` on both platforms.
- Universal binary (arm64 + x86_64), `LSMinimumSystemVersion` 11.0, bundle id `uk.co.danifullerton.coterminal`.
- First Mac release is `0.2.0`.
- Prefer few new dependencies: `libc` only, target-gated to unix.

## Review Focus

1. App launched from Finder (minimal `PATH`, no tty): `claude` must still be found. Pinned by the `env -0` parser test (Task 4) and manual acceptance from the `.app`.
2. Paths with spaces or non-ASCII in file links and the Finder Quick Action: must open the right folder. Pinned by `url_to_path`/`path_to_url` round-trip tests (Task 3) and quoting test for the workflow script (Task 6).
3. Windows drive-letter and backslash paths after the shared-code edit: must behave as before. Pinned by Windows-case tests in Task 3 that run on macOS.
4. Login shell that prints banners or hangs in `-lic`: startup must not block or adopt garbage. Pinned by parser test with leading junk and a 3-second timeout (Task 4).
5. Option+letter shortcuts on macOS typing `å`/`π` into the prompt. Pinned by a `take_key` test with a non-matching `Text` event (Task 5).

---

### Task 1: Compile on macOS with Windows code gated

**Files:**
- Modify: `Cargo.toml`, `shell/Cargo.toml`, `shell/src/lib.rs`, `src/main.rs`, `src/fonts.rs`, `src/os.rs`, `src/instance.rs`, `src/session.rs`, `src/app.rs`, `src/view.rs`

**Interfaces produced (all platforms):**
- `os::left_down() -> bool`, `os::cursor() -> Option<(f32, f32)>` (physical pixels, top-left origin)
- `os::reveal(path: &Path, select: bool)` replaces every `explorer.exe` spawn
- `os::MOD: &str` = `"Ctrl"` on Windows, `"Cmd"` on macOS
- `instance::claim`, `instance::set_menu(on: bool) -> bool`, `instance::menu_registered() -> bool` unchanged signatures
- `session::close_with_app(child: &Child)` on all platforms; `session::kill_children()` on unix

- [ ] **Step 1:** Move `windows` under `[target.'cfg(windows)'.dependencies]` in both manifests; add `libc = "0.2"` under `[target.'cfg(unix)'.dependencies]`. Gate the whole body of `shell/src/lib.rs` with `#![cfg(windows)]`.
- [ ] **Step 2:** `main.rs`: `#[cfg(windows)] mod dwrite;`; `setup_style` uses the DirectWrite rasterizer only on Windows, otherwise the existing `Gamma(0.72)` path. `fonts.rs`: `dwrite::set_faces` calls gated; `bundled()` returns the path on all platforms.
- [ ] **Step 3:** `os.rs`: keep the `user32` code under `cfg(windows)`. macOS: `CGEventSourceButtonState(1 /*HIDSystemState*/, 0)` and `CGEventCreate(null)` + `CGEventGetLocation` + `CFRelease`, linked with `#[link(name = "CoreGraphics", kind = "framework")]`. `cursor()` returns points multiplied by the main display's scale only if `app.rs::desktop_cursor` needs it: that function divides by `pixels_per_point`, so on macOS return points × `CGDisplayPixelsWide/CGDisplayBounds` ratio is wrong for mixed-DPI; instead add `os::cursor_points() -> Option<(f32,f32)>` semantics by making `desktop_cursor` skip the division on macOS. Add `reveal` (`open` / `open -R` on macOS; `explorer.exe` / `/select,` on Windows, same strings as today).
- [ ] **Step 4:** `instance.rs`: gate `reg`, `powershell`, `install_package`, `package_*`, `set_classic_menu`, `MENU_KEYS` and the Windows `claim` body. Unix `claim`: open the lock file, `libc::flock(fd, LOCK_EX | LOCK_NB) == 0`, forget the file. Temporary unix stubs for `set_menu`/`menu_registered` returning `false` (replaced in Task 6).
- [ ] **Step 5:** `session.rs`: unix `Command` gets `process_group(0)`; unix `close_with_app` records the pid in a `static Mutex<Vec<i32>>`; `kill_children()` sends `SIGTERM` to each `-pid`. Call it from `App`'s `on_exit` and from a `SIGINT`/`SIGTERM`/`SIGHUP` handler installed in `main` (handler kills groups then `_exit(0)`). Remove pids when a session's child is reaped or killed. `run_bash`: Windows unchanged; unix uses `$SHELL` (fallback `/bin/zsh`) with `-lc`.
- [ ] **Step 6:** Replace the four `explorer.exe` spawns (`app.rs:1270`, `view.rs:920,948,951`) with `os::reveal`.
- [ ] **Step 7:** Run `cargo build && cargo test`, then `cargo check --workspace --tests --target x86_64-pc-windows-msvc`. Expected: both succeed, no new warnings on the Windows target.
- [ ] **Step 8:** Commit: "Build on macOS; gate Windows-only code".

### Task 2: Fonts on macOS

**Files:** Modify `src/fonts.rs`; add `assets/CascadiaMono-Regular.ttf` only if no regular Cascadia is otherwise available (OFL; from the official microsoft/cascadia-code release).

- [ ] **Step 1: Test** `system_dirs_macos_cover_supplemental`: `font_dirs()` on macOS contains `/System/Library/Fonts`, `/System/Library/Fonts/Supplemental`, `/Library/Fonts` and `~/Library/Fonts`. `mac_name_maps_windows_faces`: `platform_file("consola.ttf") == "Menlo.ttc"`, `"segoeui.ttf" → "SFNS.ttf"`, `"seguisym.ttf" → "Apple Symbols.ttf"`, unknown names map to themselves.
- [ ] **Step 2:** Implement `font_dirs() -> Vec<PathBuf>` and `platform_file(&str) -> &str` (identity on Windows); `system()` uses both. Menlo is a `.ttc`: regular is face index 0, bold index 1 (`FontData.index`). On macOS `Font::Cascadia` loads bundled regular + bold.
- [ ] **Step 3:** `cargo test`, Windows check, run the app (`cargo run`) and screenshot the default theme and a Consolas theme; text must be legible with no tofu in UI chrome. Tune gamma or size only if clearly wrong.
- [ ] **Step 4:** Commit: "Load macOS system fonts".

### Task 3: Portable path helpers

**Files:** Create `src/paths.rs`; modify `src/view.rs:700-722,772,911-918`, `src/session.rs:1205-1208`, `src/main.rs` (mod).

**Interfaces produced:**
- `paths::is_absolute_at(bytes: &[u8], i: usize) -> bool` — drive-letter form `X:\` or `X:/` on any platform; additionally `/x` or `~/` when `cfg(unix)`.
- `paths::to_url(path: &Path, line: Option<&str>) -> String` — `file:///C:/a/b` for drive paths (as today), `file:///Users/a` for POSIX (three slashes total).
- `paths::from_url(url: &str) -> Option<(PathBuf, Option<usize>)>` — inverse; backslashes only for drive-letter paths.

- [ ] **Step 1: Tests** in `paths.rs`:
  - `drive_paths_detected_everywhere`: `C:\x`, `d:/x` true at 0; `C:x`, `1:\x` false.
  - `posix_paths_detected_on_unix` (`cfg(unix)`): `/Users/x`, `~/x` true; `/` alone and `//` false.
  - `windows_url_round_trip`: `to_url("C:\\a b\\c.rs", Some("12")) == "file:///C:/a b/c.rs#L12"` and `from_url` of that gives `C:\a b\c.rs`, `Some(12)`.
  - `posix_url_round_trip`: `to_url("/Users/dan/é x.rs", None) == "file:///Users/dan/é x.rs"`; `from_url` gives `/Users/dan/é x.rs`.
  - `from_url_rejects_non_file`: `https://x` → `None`.
- [ ] **Step 2:** Run `cargo test paths` — fails (module missing).
- [ ] **Step 3:** Implement; switch the four call sites to the helpers. `~/` expands with `dirs::home_dir()` where a `PathBuf` is built.
- [ ] **Step 4:** `cargo test`, Windows check. Then `grep -n -E "'\\\\\\\\'|\\.exe|b':'" src` and fix any remaining Windows-only assumption found in shared code the same way.
- [ ] **Step 5:** Commit: "Recognise POSIX paths in links, file viewer and image detection".

### Task 4: Login-shell environment on macOS

**Files:** Create `src/shellenv.rs`; modify `src/main.rs`.

**Interfaces produced:** `shellenv::parse(out: &[u8]) -> Vec<(OsString, OsString)>`; `shellenv::adopt()` (macOS only; no-op when stdin is a tty).

- [ ] **Step 1: Tests:** `parses_nul_separated`: `b"A=1\0B=x=y\0"` → `[("A","1"),("B","x=y")]`. `ignores_banner_before_marker`: output `b"welcome\n__COTERM__\0PATH=/a\0"` yields only `PATH=/a`. `empty_on_garbage`: `b"hello"` → empty.
- [ ] **Step 2:** Implement. `adopt()` runs `$SHELL -lic 'printf "__COTERM__\0"; env -0'` with stdin null and a 3-second timeout (kill on expiry), sets each variable with `std::env::set_var` before any thread starts, skipping `_`, `SHLVL`, `PWD`, `OLDPWD`. On failure or empty result, append `~/.local/bin:/opt/homebrew/bin:/usr/local/bin` to `PATH`. Called first thing in `main`.
- [ ] **Step 3:** `cargo test`, Windows check. Verify: `env -i HOME=$HOME SHELL=$SHELL target/debug/coterminal` starts a `claude` session.
- [ ] **Step 4:** Commit: "Adopt the login shell environment when launched from Finder".

### Task 5: Keyboard on macOS

**Files:** Modify `src/keys.rs`, `src/footer.rs:268,301,523,840-875`, `src/view.rs:235,580,584,679,683`, `src/app.rs:717-724,2947-2962`.

- [ ] **Step 1: Tests:** `keys.rs` `display_uses_platform_modifier`: `Chord::parse("Ctrl+Shift+D").to_string() == format!("{}+Shift+D", os::MOD)`; `ctrl_tab_label_stays_ctrl`: `Chord::parse("Ctrl+Tab").to_string() == "Ctrl+Tab"`; serialisation helper (whatever writes config) still emits `Ctrl+…`. `app.rs` `take_key_swallows_option_text`: events `[Key{P, alt}, Text("π")]` → after `take_key(P, alt)` no `Text` remains; `[Key{P, alt}, Text("x")]` typed by a different key press earlier in the frame is the accepted loss.
- [ ] **Step 2:** `Display` for `Chord` uses `os::MOD` except when key is `Tab`. If config writing uses `Display`, add `Chord::stored() -> String` that always writes `Ctrl` and use it there.
- [ ] **Step 3:** Replace hard-coded `Modifiers::CTRL`/`modifiers.ctrl`/`m.ctrl` with `COMMAND`/`.command` at the listed sites, except Ctrl+J (`footer.rs:523`), Ctrl+PageUp/PageDown and Ctrl+Tab which stay `ctrl`. Help table and hover texts use `os::MOD`.
- [ ] **Step 4:** `take_key`: when `pred` matched with `alt` held, also drop every `Text` event in the frame (macOS only).
- [ ] **Step 5:** Cmd+Q: confirm winit quits by default with no menu; if not, handle `Key::Q` + command → `ViewportCommand::Close` on the root (macOS only).
- [ ] **Step 6:** `cargo test`, Windows check. Commit: "Cmd shortcuts and labels on macOS".

### Task 6: Finder "Open in Coterminal"

**Files:** Create `src/finder.rs` (macOS only); modify `src/instance.rs`, `src/app.rs:1506-1516`.

**Interfaces produced:** `finder::script(exe: &Path) -> String`; `finder::install(exe: &Path) -> bool`; `finder::remove() -> bool`; `finder::installed_for(exe: &Path) -> bool`. `instance::set_menu`/`menu_registered` call these on macOS.

- [ ] **Step 1: Tests:** `script_quotes_exe`: `script("/Applications/My App's/Coterminal.app/Contents/MacOS/coterminal")` contains the path single-quoted with `'\''` escaping and `"$f"`; `installed_for_detects_moved_app`: install into a temp dir (function takes the services dir as a parameter internally), `installed_for(other_exe)` is false.
- [ ] **Step 2:** Implement. Bundle at `~/Library/Services/Open in Coterminal.workflow/Contents/` with `Info.plist` (`NSServices`: menu item "Open in Coterminal", `NSMessage` `runWorkflowAsService`, `NSRequiredContext` `NSApplicationIdentifier` `com.apple.finder`, `NSSendFileTypes` `public.folder`) and `document.wflow` (Automator "Run Shell Script" action, `/bin/zsh`, input as arguments, service input type `com.apple.Automator.fileSystemObject.folder`, application Finder). Script: `for f in "$@"; do '<exe>' "$f" >/dev/null 2>&1 & done`. After install/remove run `/System/Library/CoreServices/pbs -update`.
- [ ] **Step 3:** Settings: section title "Finder" and row "Finder menu" with text `"Open in Coterminal" under Quick Actions when you right-click a folder` on macOS; the Developer Mode note is `cfg(windows)`. Windows strings unchanged.
- [ ] **Step 4:** `cargo test`, Windows check. Manual: toggle on, confirm the bundle exists and `automator -i <folder> "~/Library/Services/Open in Coterminal.workflow"` opens the folder as a tab; check it appears in Finder's Quick Actions.
- [ ] **Step 5:** Commit: "Open in Coterminal from Finder".

### Task 7: Window behaviour pass

**Files:** `src/app.rs`, `src/main.rs` as needed.

- [ ] **Step 1:** Run the debug build and exercise: title-bar drag, edge resize, maximise/restore, minimise, close, split, drag pane between slots, detach tab to a window, drag pane across windows, drop back. Fix what fails on macOS behind `cfg(target_os = "macos")`; note anything unfixable in the README's macOS section.
- [ ] **Step 2:** `cargo test`, Windows check. Commit if anything changed.

### Task 8: Packaging

**Files:** Create `packaging/macos/Info.plist`, `packaging/macos/Coterminal.icns`, `packaging/macos/build.sh`; modify `.gitignore` (`/dist`).

- [ ] **Step 1:** Icon: `sips` + `iconutil` from `package/Assets/store.png` upscaled, or the largest image in `package/coterminal.ico`; commit the `.icns`.
- [ ] **Step 2:** `build.sh` (bash, `set -euo pipefail`): reads version from `Cargo.toml`; `cargo build --release --target aarch64-apple-darwin` and `x86_64-apple-darwin` with `MACOSX_DEPLOYMENT_TARGET=11.0`; `lipo -create`; assembles `dist/Coterminal.app` (plist with version substituted, icon, binary named `coterminal`); `codesign --force --deep -s -`; `hdiutil create` → `dist/Coterminal-<version>-macos-universal.dmg` containing the app and an `/Applications` symlink.
- [ ] **Step 3:** Run it. Verify: `lipo -archs` prints `x86_64 arm64`; `codesign --verify --deep` exits 0; mounting the dmg shows the app; `open dist/Coterminal.app` launches and the spec's acceptance steps 1–7 pass from the bundle.
- [ ] **Step 4:** Commit: "macOS app bundle and dmg build".

### Task 9: README, version and release

**Files:** Modify `README.md`, `Cargo.toml`, `Cargo.lock`; create `packaging/macos/release.sh`.

- [ ] **Step 1:** README: requirements "Windows 10/11 or macOS 11+"; macOS install section (download dmg, drag to Applications, first launch via System Settings → Privacy & Security → Open Anyway, or `xattr -dr com.apple.quarantine /Applications/Coterminal.app`); macOS build commands; shortcuts note (Cmd for Ctrl; Ctrl+Tab and Ctrl+J unchanged; Option for Alt); Finder Quick Action; "Releasing" section describing `release.sh`.
- [ ] **Step 2:** `release.sh <version>`: fails unless `<version>` equals `Cargo.toml`'s version and the tree is clean; runs `cargo test`, the Windows check, `build.sh`; tags `v<version>`, pushes the tag, `gh release create v<version> dist/*.dmg --title "Coterminal <version>" --notes-file <file or generated>`.
- [ ] **Step 3:** Bump version to `0.2.0`. Commit: "0.2.0: macOS support".
- [ ] **Step 4:** Merge `macos` into `master` (fast-forward), push `master` to `origin`, run `packaging/macos/release.sh 0.2.0` with notes stating: first macOS release, unsigned with the Gatekeeper steps, Windows binaries remain at v0.1.0.
- [ ] **Step 5:** Verify: `gh release view v0.2.0` lists the dmg; download it to the scratchpad, mount, and confirm the app inside launches.
