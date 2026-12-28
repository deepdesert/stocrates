//! The `stocrates` command where a terminal finds it: a link to the program
//! inside the app. It is put in the folder of the investor's own that Claude
//! Code and Codex are installed in as well, so nobody has to type a password.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// The command's name.
pub const COMMAND: &str = "stocrates";
/// The folder for it, inside the investor's own.
pub const FOLDER: &str = ".local/bin";
/// How long a shell is given to start and answer.
const PATIENCE: Duration = Duration::from_secs(6);

/// What is found where the link belongs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    Nothing,
    /// The link to this program.
    Ours,
    /// A link to another copy of the app, or to one that is gone.
    Older,
    /// Something that is not the app's. It is left alone.
    Another,
}

/// Where the link belongs.
pub fn place(home: &Path) -> PathBuf {
    home.join(FOLDER).join(COMMAND)
}

pub fn look(link: &Path, program: &Path) -> Found {
    if link.symlink_metadata().is_err() {
        return Found::Nothing;
    }
    match std::fs::read_link(link) {
        Ok(target) if target == program => Found::Ours,
        Ok(target) if target.file_name() == Some(COMMAND.as_ref()) => Found::Older,
        _ => Found::Another,
    }
}

/// Whether the program is where it stays. An app that is opened right from the
/// disk image it came in is gone when the image is ejected, and the system may
/// run a fresh download from a place that it makes up for the occasion.
fn stays(program: &Path) -> bool {
    let image = program
        .strip_prefix("/Volumes")
        .is_ok_and(|rest| rest.to_string_lossy().starts_with("Stocrates"));
    !image && !program.iter().any(|part| part == "AppTranslocation")
}

/// Puts the link there. Nothing that is not the app's is replaced.
#[cfg(unix)]
pub fn put(link: &Path, program: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("The command could not be put there: {e}.");
    if !stays(program) {
        return Err(
            "Stocrates is still in its disk image. Drag it to Applications, \
                    open it from there and try again."
                .to_string(),
        );
    }
    match look(link, program) {
        Found::Ours => return Ok(()),
        Found::Another => {
            return Err(format!(
                "There is another program at {}. It was left as it is.",
                link.display()
            ));
        }
        Found::Older => std::fs::remove_file(link).map_err(failed)?,
        Found::Nothing => {}
    }
    if let Some(folder) = link.parent() {
        std::fs::create_dir_all(folder).map_err(failed)?;
    }
    std::os::unix::fs::symlink(program, link).map_err(failed)
}

/// Only macOS is built.
#[cfg(not(unix))]
pub fn put(_link: &Path, _program: &Path) -> Result<(), String> {
    Err("The command can only be put there on a Mac.".to_string())
}

/// Takes the link away. The program it leads to stays.
pub fn take_away(link: &Path, program: &Path) -> Result<(), String> {
    match look(link, program) {
        Found::Ours | Found::Older => std::fs::remove_file(link)
            .map_err(|e| format!("The command could not be taken away: {e}.")),
        Found::Nothing | Found::Another => Ok(()),
    }
}

/// Whether a terminal finds the command. An app that was opened from the Finder
/// does not have a terminal's PATH, so the investor's shell is asked. `None`
/// when it gives no answer.
pub async fn is_found(shell: &Path, link: &Path) -> Option<bool> {
    let asked = tokio::process::Command::new(shell)
        .args(["-lic", &format!("command -v {COMMAND}")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(PATIENCE, asked).await.ok()?.ok()?;
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    // What the shell's own files print comes before the answer.
    let last = said.lines().rfind(|line| !line.trim().is_empty());
    Some(last.is_some_and(|line| Path::new(line.trim()) == link))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_link_is_put_there_renewed_and_taken_away() {
        let home = tempfile::tempdir().unwrap();
        let link = place(home.path());
        let program = home.path().join("app/stocrates");
        assert_eq!(look(&link, &program), Found::Nothing);
        put(&link, &program).unwrap();
        assert_eq!(look(&link, &program), Found::Ours);
        put(&link, &program).unwrap();
        // The app was moved.
        let moved = home.path().join("elsewhere/stocrates");
        assert_eq!(look(&link, &moved), Found::Older);
        put(&link, &moved).unwrap();
        assert_eq!(look(&link, &moved), Found::Ours);
        take_away(&link, &moved).unwrap();
        assert_eq!(look(&link, &moved), Found::Nothing);
        take_away(&link, &moved).unwrap();
    }

    #[test]
    fn an_app_that_is_still_in_its_disk_image_gets_no_link() {
        let home = tempfile::tempdir().unwrap();
        let link = place(home.path());
        for passing in [
            "/Volumes/Stocrates/Stocrates.app/Contents/MacOS/stocrates",
            "/Volumes/Stocrates 1/Stocrates.app/Contents/MacOS/stocrates",
            "/private/var/folders/ab/cd/T/AppTranslocation/EF-01/d/Stocrates.app/Contents/MacOS/stocrates",
        ] {
            let why = put(&link, Path::new(passing)).unwrap_err();
            assert!(why.contains("Applications"), "{why}");
            assert_eq!(look(&link, Path::new(passing)), Found::Nothing);
        }
        // Apps can be kept on another disk.
        for lasting in [
            "/Applications/Stocrates.app/Contents/MacOS/stocrates",
            "/Volumes/Apps/Stocrates.app/Contents/MacOS/stocrates",
        ] {
            put(&link, Path::new(lasting)).unwrap();
            assert_eq!(look(&link, Path::new(lasting)), Found::Ours);
        }
    }

    #[test]
    fn what_is_not_the_apps_is_left_alone() {
        let home = tempfile::tempdir().unwrap();
        let link = place(home.path());
        let program = home.path().join("app/stocrates");
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::fs::write(&link, "somebody's").unwrap();
        assert_eq!(look(&link, &program), Found::Another);
        assert!(
            put(&link, &program)
                .unwrap_err()
                .contains("another program")
        );
        take_away(&link, &program).unwrap();
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "somebody's");
    }

    #[tokio::test]
    async fn the_shell_says_whether_the_command_is_found() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let link = place(home.path());
        let shell = |answer: &str| {
            let file = home.path().join("shell");
            let script = format!("#!/bin/sh\necho 'Welcome back'\n{answer}\n");
            std::fs::write(&file, script).unwrap();
            let run = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(&file, run).unwrap();
            file
        };
        let here = shell(&format!("echo {}", link.display()));
        assert_eq!(is_found(&here, &link).await, Some(true));
        let elsewhere = shell("echo /usr/local/bin/stocrates");
        assert_eq!(is_found(&elsewhere, &link).await, Some(false));
        assert_eq!(is_found(&shell("exit 1"), &link).await, Some(false));
        assert_eq!(is_found(Path::new("/nowhere/zsh"), &link).await, None);
    }
}
