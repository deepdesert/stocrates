//! The keys that the investor has with data sources. On a Mac they are in the
//! keychain, and otherwise in a file that only its owner can read. A key is
//! never shown again, written to the log or given to an AI program.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use stocrates_core::DataSource;
use stocrates_core::failure::Failure;
use stocrates_core::paths::Paths;
use stocrates_core::settings::Settings;

/// The name under which the keychain lists them.
const SERVICE: &str = "Stocrates";
/// The system's own program for the keychain. A key that this program put there
/// can be read with it after an update of the app. One that the app put there
/// itself would have the Mac ask for a password after every build.
const SECURITY: &str = "/usr/bin/security";

#[derive(Debug, Clone)]
enum Place {
    /// The investor's own keychain, or for the tests one in a file.
    Keychain(Option<PathBuf>),
    File(Paths),
}

/// Where the keys are kept.
#[derive(Debug, Clone)]
pub struct Keys(Place);

/// A key as it was typed or pasted, without the space around it. `None` when it
/// cannot be one.
pub(super) fn clean(typed: &str) -> Option<String> {
    let key = typed.trim();
    let fits = (1..=200).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_graphic());
    fits.then(|| key.to_string())
}

impl Keys {
    pub fn of(settings: &Settings, paths: &Paths) -> Self {
        Self(if settings.keychain {
            Place::Keychain(None)
        } else {
            Place::File(paths.clone())
        })
    }

    pub fn in_keychain(&self) -> bool {
        matches!(self.0, Place::Keychain(_))
    }

    pub fn read(&self, source: DataSource) -> Option<String> {
        match &self.0 {
            Place::Keychain(file) => {
                let words = ["find-generic-password", "-w"];
                let out = keychain(&words, source, file.as_ref()).output().ok()?;
                let said = String::from_utf8(out.stdout).ok()?;
                clean(&said).filter(|_| out.status.success())
            }
            Place::File(paths) => stored(paths).remove(&source),
        }
    }

    pub fn save(&self, source: DataSource, key: &str) -> Result<(), Failure> {
        match &self.0 {
            Place::Keychain(file) => {
                // The line goes in over the standard input, because every program
                // on the Mac can read another's command line.
                let hex: String = key.bytes().map(|b| format!("{b:02x}")).collect();
                let mut line = format!(
                    "add-generic-password -U -s {SERVICE} -a {} -X {hex}",
                    source.as_str()
                );
                if let Some(file) = file {
                    line.push_str(&format!(" \"{}\"", file.display()));
                }
                line.push('\n');
                let run = || -> std::io::Result<()> {
                    let mut program = Command::new(SECURITY)
                        .arg("-i")
                        .stdin(Stdio::piped())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()?;
                    if let Some(mut input) = program.stdin.take() {
                        input.write_all(line.as_bytes())?;
                    }
                    program.wait().map(|_| ())
                };
                run().map_err(|e| Failure::storage(format!("the keychain: {e}")))?;
                // Told this way, the program does not say whether it worked.
                if self.read(source).as_deref() == Some(key) {
                    Ok(())
                } else {
                    Err(Failure::storage("the keychain did not take the key"))
                }
            }
            Place::File(paths) => {
                let mut keys = stored(paths);
                keys.insert(source, key.to_string());
                write(paths, &keys)
            }
        }
    }

    /// Takes a key away. One that is not there is no failure.
    pub fn remove(&self, source: DataSource) -> Result<(), Failure> {
        match &self.0 {
            Place::Keychain(file) => {
                let words = ["delete-generic-password"];
                keychain(&words, source, file.as_ref())
                    .output()
                    .map_err(|e| Failure::storage(format!("the keychain: {e}")))?;
                if self.read(source).is_some() {
                    return Err(Failure::storage("the keychain did not let the key go"));
                }
                Ok(())
            }
            Place::File(paths) => {
                let mut keys = stored(paths);
                if keys.remove(&source).is_none() {
                    return Ok(());
                }
                write(paths, &keys)
            }
        }
    }
}

/// A question to the keychain about the key of a source.
fn keychain(words: &[&str], source: DataSource, file: Option<&PathBuf>) -> Command {
    let mut command = Command::new(SECURITY);
    command
        .arg(words[0])
        .args(["-s", SERVICE, "-a", source.as_str()])
        .args(&words[1..])
        .args(file)
        .stdin(Stdio::null());
    command
}

fn stored(paths: &Paths) -> BTreeMap<DataSource, String> {
    std::fs::read(paths.keys_file())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write(paths: &Paths, keys: &BTreeMap<DataSource, String>) -> Result<(), Failure> {
    let json = serde_json::to_vec_pretty(keys).map_err(|e| Failure::storage(e.to_string()))?;
    paths.write_file(&paths.keys_file(), &json)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Saves, replaces and removes a key.
    fn goes_round(keys: &Keys) {
        assert_eq!(keys.read(DataSource::Tiingo), None);
        keys.remove(DataSource::Tiingo).unwrap();
        for key in ["0123456789abcdef", r#"odd'"\$(key)"#] {
            keys.save(DataSource::Tiingo, key).unwrap();
            assert_eq!(keys.read(DataSource::Tiingo).as_deref(), Some(key));
        }
        keys.remove(DataSource::Tiingo).unwrap();
        assert_eq!(keys.read(DataSource::Tiingo), None);
    }

    #[test]
    fn a_key_in_a_file_can_be_read_by_its_owner_only() {
        let root = tempfile::tempdir().unwrap();
        let paths = Paths::under(root.path());
        let keys = Keys::of(&Settings::default(), &paths);
        assert!(!keys.in_keychain());
        goes_round(&keys);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            keys.save(DataSource::Tiingo, "a-key").unwrap();
            let mode = std::fs::metadata(paths.keys_file()).unwrap().permissions();
            assert_eq!(mode.mode() & 0o777, 0o600);
        }
    }

    /// A keychain of the test's own, in a file. The investor's is not touched.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_key_goes_into_the_keychain_and_comes_back() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("test.keychain-db");
        let security = |words: &[&str]| {
            let ran = Command::new(SECURITY).args(words).arg(&file).output();
            assert!(ran.unwrap().status.success(), "{words:?}");
        };
        security(&["create-keychain", "-p", "a password"]);
        goes_round(&Keys(Place::Keychain(Some(file.clone()))));
        security(&["delete-keychain"]);
    }

    #[test]
    fn what_cannot_be_a_key_is_not_taken_for_one() {
        assert_eq!(clean(" abc123\n").as_deref(), Some("abc123"));
        assert_eq!(clean("a b"), None);
        assert_eq!(clean("  "), None);
        assert_eq!(clean("schl\u{fc}ssel"), None);
        assert_eq!(clean(&"x".repeat(201)), None);
    }
}
