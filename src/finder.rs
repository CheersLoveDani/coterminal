//! "Open in Coterminal" when you right-click a folder in Finder.
//!
//! It is a Quick Action: a small Automator service in `~/Library/Services` that starts this
//! app on the folder. If the app is already running, the new process hands the folder over and
//! leaves (see `instance`), so the folder opens as a tab in the window you already have.
use std::path::{Path, PathBuf};

const BUNDLE: &str = "Open in Coterminal.workflow";

const INFO: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>NSServices</key>
	<array>
		<dict>
			<key>NSBackgroundColorName</key>
			<string>background</string>
			<key>NSIconName</key>
			<string>NSActionTemplate</string>
			<key>NSMenuItem</key>
			<dict>
				<key>default</key>
				<string>Open in Coterminal</string>
			</dict>
			<key>NSMessage</key>
			<string>runWorkflowAsService</string>
			<key>NSRequiredContext</key>
			<dict>
				<key>NSApplicationIdentifier</key>
				<string>com.apple.finder</string>
			</dict>
			<key>NSSendFileTypes</key>
			<array>
				<string>public.folder</string>
			</array>
		</dict>
	</array>
</dict>
</plist>
"#;

/// An Automator workflow with one "Run Shell Script" step that gets the folders as arguments.
/// `@SCRIPT@` is the script, XML-escaped.
const WORKFLOW: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>AMApplicationBuild</key>
	<string>523</string>
	<key>AMApplicationVersion</key>
	<string>2.10</string>
	<key>AMDocumentVersion</key>
	<string>2</string>
	<key>actions</key>
	<array>
		<dict>
			<key>action</key>
			<dict>
				<key>AMAccepts</key>
				<dict>
					<key>Container</key>
					<string>List</string>
					<key>Optional</key>
					<true/>
					<key>Types</key>
					<array>
						<string>com.apple.cocoa.string</string>
					</array>
				</dict>
				<key>AMActionVersion</key>
				<string>2.0.3</string>
				<key>AMApplication</key>
				<array>
					<string>Automator</string>
				</array>
				<key>AMParameterProperties</key>
				<dict>
					<key>COMMAND_STRING</key>
					<dict/>
					<key>CheckedForUserDefaultShell</key>
					<dict/>
					<key>inputMethod</key>
					<dict/>
					<key>shell</key>
					<dict/>
					<key>source</key>
					<dict/>
				</dict>
				<key>AMProvides</key>
				<dict>
					<key>Container</key>
					<string>List</string>
					<key>Types</key>
					<array>
						<string>com.apple.cocoa.string</string>
					</array>
				</dict>
				<key>ActionBundlePath</key>
				<string>/System/Library/Automator/Run Shell Script.action</string>
				<key>ActionName</key>
				<string>Run Shell Script</string>
				<key>ActionParameters</key>
				<dict>
					<key>COMMAND_STRING</key>
					<string>@SCRIPT@</string>
					<key>CheckedForUserDefaultShell</key>
					<true/>
					<key>inputMethod</key>
					<integer>1</integer>
					<key>shell</key>
					<string>/bin/zsh</string>
					<key>source</key>
					<string></string>
				</dict>
				<key>BundleIdentifier</key>
				<string>com.apple.RunShellScript</string>
				<key>CFBundleVersion</key>
				<string>2.0.3</string>
				<key>CanShowSelectedItemsWhenRun</key>
				<false/>
				<key>CanShowWhenRun</key>
				<true/>
				<key>Category</key>
				<array>
					<string>AMCategoryUtilities</string>
				</array>
				<key>Class Name</key>
				<string>RunShellScriptAction</string>
				<key>InputUUID</key>
				<string>6B0D8C1E-7A4F-4E0B-9C55-0E6C2A1D4F01</string>
				<key>Keywords</key>
				<array>
					<string>Shell</string>
					<string>Script</string>
					<string>Command</string>
					<string>Run</string>
					<string>Unix</string>
				</array>
				<key>OutputUUID</key>
				<string>6B0D8C1E-7A4F-4E0B-9C55-0E6C2A1D4F02</string>
				<key>UUID</key>
				<string>6B0D8C1E-7A4F-4E0B-9C55-0E6C2A1D4F03</string>
				<key>UnlocalizedApplications</key>
				<array>
					<string>Automator</string>
				</array>
				<key>arguments</key>
				<dict>
					<key>0</key>
					<dict>
						<key>default value</key>
						<integer>0</integer>
						<key>name</key>
						<string>inputMethod</string>
						<key>required</key>
						<string>0</string>
						<key>type</key>
						<string>0</string>
						<key>uuid</key>
						<string>0</string>
					</dict>
					<key>1</key>
					<dict>
						<key>default value</key>
						<false/>
						<key>name</key>
						<string>CheckedForUserDefaultShell</string>
						<key>required</key>
						<string>0</string>
						<key>type</key>
						<string>0</string>
						<key>uuid</key>
						<string>1</string>
					</dict>
					<key>2</key>
					<dict>
						<key>default value</key>
						<string></string>
						<key>name</key>
						<string>source</string>
						<key>required</key>
						<string>0</string>
						<key>type</key>
						<string>0</string>
						<key>uuid</key>
						<string>2</string>
					</dict>
					<key>3</key>
					<dict>
						<key>default value</key>
						<string></string>
						<key>name</key>
						<string>COMMAND_STRING</string>
						<key>required</key>
						<string>0</string>
						<key>type</key>
						<string>0</string>
						<key>uuid</key>
						<string>3</string>
					</dict>
					<key>4</key>
					<dict>
						<key>default value</key>
						<string>/bin/sh</string>
						<key>name</key>
						<string>shell</string>
						<key>required</key>
						<string>0</string>
						<key>type</key>
						<string>0</string>
						<key>uuid</key>
						<string>4</string>
					</dict>
				</dict>
				<key>isViewVisible</key>
				<integer>1</integer>
				<key>location</key>
				<string>309.000000:305.000000</string>
				<key>nibPath</key>
				<string>/System/Library/Automator/Run Shell Script.action/Contents/Resources/Base.lproj/main.nib</string>
			</dict>
			<key>isViewVisible</key>
			<integer>1</integer>
		</dict>
	</array>
	<key>connectors</key>
	<dict/>
	<key>workflowMetaData</key>
	<dict>
		<key>applicationBundleID</key>
		<string>com.apple.finder</string>
		<key>applicationBundleIDsByPath</key>
		<dict>
			<key>/System/Library/CoreServices/Finder.app</key>
			<string>com.apple.finder</string>
		</dict>
		<key>applicationPath</key>
		<string>/System/Library/CoreServices/Finder.app</string>
		<key>applicationPaths</key>
		<array>
			<string>/System/Library/CoreServices/Finder.app</string>
		</array>
		<key>inputTypeIdentifier</key>
		<string>com.apple.Automator.fileSystemObject.folder</string>
		<key>outputTypeIdentifier</key>
		<string>com.apple.Automator.nothing</string>
		<key>presentationMode</key>
		<integer>15</integer>
		<key>processesInput</key>
		<false/>
		<key>serviceApplicationBundleID</key>
		<string>com.apple.finder</string>
		<key>serviceApplicationPath</key>
		<string>/System/Library/CoreServices/Finder.app</string>
		<key>serviceInputTypeIdentifier</key>
		<string>com.apple.Automator.fileSystemObject.folder</string>
		<key>serviceOutputTypeIdentifier</key>
		<string>com.apple.Automator.nothing</string>
		<key>serviceProcessesInput</key>
		<false/>
		<key>systemImageName</key>
		<string>NSActionTemplate</string>
		<key>useAutomaticInputType</key>
		<false/>
		<key>workflowTypeIdentifier</key>
		<string>com.apple.Automator.servicesMenu</string>
	</dict>
</dict>
</plist>
"#;

/// The shell script the service runs: start the app on each folder and do not wait for it.
fn script(exe: &Path) -> String {
    let exe = exe.to_string_lossy().replace('\'', r"'\''");
    format!("for f in \"$@\"; do\n\tnohup '{exe}' \"$f\" >/dev/null 2>&1 &\ndone\n")
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn workflow(exe: &Path) -> String {
    WORKFLOW.replace("@SCRIPT@", &xml(&script(exe)))
}

fn install_in(services: &Path, exe: &Path) -> bool {
    let contents = services.join(BUNDLE).join("Contents");
    std::fs::create_dir_all(&contents).is_ok()
        && std::fs::write(contents.join("Info.plist"), INFO).is_ok()
        && std::fs::write(contents.join("document.wflow"), workflow(exe)).is_ok()
}

fn remove_in(services: &Path) -> bool {
    let bundle = services.join(BUNDLE);
    !bundle.exists() || std::fs::remove_dir_all(bundle).is_ok()
}

/// Is the service there, and does it start the app at `exe`?
fn installed_in(services: &Path, exe: &Path) -> bool {
    std::fs::read_to_string(services.join(BUNDLE).join("Contents/document.wflow")).is_ok_and(|found| found == workflow(exe))
}

/// Will the app still be at `exe` later? Not when macOS is running it from a disk image or
/// from the random read-only place it puts a freshly downloaded app.
fn lasting(exe: &Path) -> bool {
    !exe.starts_with("/Volumes") && !exe.components().any(|c| c.as_os_str() == "AppTranslocation")
}

fn services() -> Option<PathBuf> {
    Some(dirs::home_dir()?.join("Library/Services"))
}

/// Tell the system the list of services changed, so the entry appears or goes without a logout.
fn refresh() {
    let _ = std::process::Command::new("/System/Library/CoreServices/pbs").arg("-update").status();
}

/// Is "Open in Coterminal" in Finder's menu, pointing at this copy of the app?
pub fn installed() -> bool {
    matches!((services(), std::env::current_exe()), (Some(dir), Ok(exe)) if installed_in(&dir, &exe))
}

/// Add or remove the Finder entry. Returns whether it worked.
pub fn set(on: bool) -> bool {
    let (Some(dir), Ok(exe)) = (services(), std::env::current_exe()) else { return false };
    let ok = if on { lasting(&exe) && install_in(&dir, &exe) } else { remove_in(&dir) };
    refresh();
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("coterminal-finder-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn script_runs_the_app_on_each_folder() {
        let script = script(Path::new("/Applications/Coterminal.app/Contents/MacOS/coterminal"));
        assert!(script.contains("for f in \"$@\""));
        assert!(script.contains("'/Applications/Coterminal.app/Contents/MacOS/coterminal' \"$f\""));
    }

    #[test]
    fn script_quotes_awkward_app_paths() {
        let script = script(Path::new("/Users/x/My App's & Co/coterminal"));
        assert!(script.contains(r#"'/Users/x/My App'\''s & Co/coterminal' "$f""#), "{script}");
    }

    #[test]
    fn install_writes_a_service_for_this_app() {
        let (services, exe) = (temp(), Path::new("/Applications/Coterminal.app/Contents/MacOS/coterminal"));
        assert!(!installed_in(&services, exe));
        assert!(install_in(&services, exe));
        let contents = services.join(BUNDLE).join("Contents");
        assert!(contents.join("Info.plist").is_file());
        assert!(contents.join("document.wflow").is_file());
        assert!(installed_in(&services, exe));
        std::fs::remove_dir_all(services).unwrap();
    }

    #[test]
    fn a_service_for_a_moved_app_does_not_count() {
        let services = temp();
        assert!(install_in(&services, Path::new("/old/coterminal")));
        assert!(!installed_in(&services, Path::new("/new/coterminal")));
        std::fs::remove_dir_all(services).unwrap();
    }

    #[test]
    fn an_app_run_from_a_disk_image_is_not_registered() {
        // macOS runs a quarantined app from a random read-only path that is gone after it quits.
        assert!(!lasting(Path::new("/private/var/folders/9l/x/T/AppTranslocation/1B2C/d/Coterminal.app/Contents/MacOS/coterminal")));
        assert!(!lasting(Path::new("/Volumes/Coterminal/Coterminal.app/Contents/MacOS/coterminal")));
        assert!(lasting(Path::new("/Applications/Coterminal.app/Contents/MacOS/coterminal")));
        assert!(lasting(Path::new("/Users/x/dev/coterminal/target/release/coterminal")));
    }

    #[test]
    fn remove_deletes_the_service() {
        let (services, exe) = (temp(), Path::new("/a/coterminal"));
        assert!(install_in(&services, exe));
        assert!(remove_in(&services));
        assert!(!services.join(BUNDLE).exists());
        assert!(!installed_in(&services, exe));
        // Removing what is not there is still a success.
        assert!(remove_in(&services));
        std::fs::remove_dir_all(services).unwrap();
    }

    #[test]
    fn the_workflow_is_well_formed_xml_for_awkward_paths() {
        let services = temp();
        assert!(install_in(&services, Path::new("/Users/x/A & B <c>/coterminal")));
        let wflow = std::fs::read_to_string(services.join(BUNDLE).join("Contents/document.wflow")).unwrap();
        assert!(wflow.contains("A &amp; B &lt;c&gt;"));
        assert!(!wflow.contains("A & B"));
        std::fs::remove_dir_all(services).unwrap();
    }
}
