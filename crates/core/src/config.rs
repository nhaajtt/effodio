//! Where Effodio keeps its things, and the settings the app and its helpers share.

use crate::crawler::Root;
use crate::rules::Custom;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The app's identifier: its data folder is named by it, which is also where the uninstaller looks when asked to
/// delete the application data.
pub const IDENTIFIER: &str = "app.effodio.search";

/// `%LOCALAPPDATA%\app.effodio.search` (or `$EFFODIO_HOME`): the index, the model, the settings, the thumbnails.
pub fn home() -> PathBuf {
    if let Some(chosen) = std::env::var_os("EFFODIO_HOME") {
        return PathBuf::from(chosen);
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join(IDENTIFIER)
}

pub fn index_file() -> PathBuf {
    home().join("index.db")
}

pub fn models_folder() -> PathBuf {
    std::env::var_os("EFFODIO_MODELS").map(PathBuf::from).unwrap_or_else(|| home().join("Models"))
}

pub fn config_file() -> PathBuf {
    home().join("config.json")
}

pub fn speed_file() -> PathBuf {
    home().join("speed.json")
}

pub fn cache_folder() -> PathBuf {
    home().join("Cache")
}

fn yes() -> bool {
    true
}

fn default_hotkey() -> String {
    "Ctrl+Shift+Space".into()
}

fn default_device() -> String {
    "auto".into()
}

fn default_theme() -> String {
    "system".into()
}

fn default_accent() -> String {
    "gold".into()
}

fn default_language() -> String {
    "en".into()
}

fn default_port() -> u16 {
    47_600
}

/// The local search door for other tools. Off unless switched on; it listens on this computer only and wants the
/// token with every request.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Door {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub token: String,
    /// When the token was made, in seconds since 1970 (0 for one made before this was written down).
    #[serde(default)]
    pub token_made: u64,
}

impl Door {
    /// How long a token works.
    pub const TOKEN_DAYS: u64 = 90;

    /// The token has been in use for longer than it may be.
    pub fn expired(&self, now: u64) -> bool {
        self.token_made != 0 && now > self.token_made + Door::TOKEN_DAYS * 86_400
    }
}

impl Default for Door {
    fn default() -> Door {
        Door { enabled: false, port: default_port(), token: String::new(), token_made: 0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Config {
    /// The folders to search.
    #[serde(default)]
    pub roots: Vec<Root>,
    #[serde(default)]
    pub rules: CustomRules,
    /// Read the text in pictures and scans.
    #[serde(default = "yes")]
    pub ocr: bool,
    /// Look in the files for private data lying open (card numbers, keys, passwords) and list where.
    #[serde(default = "yes")]
    pub exposed: bool,
    /// `auto` (what the speed check found faster), `cpu` or `gpu`.
    #[serde(default = "default_device")]
    pub device: String,
    #[serde(default = "default_hotkey")]
    pub hotkey: String,
    /// `system`, `light` or `dark`.
    #[serde(default = "default_theme")]
    pub theme: String,
    /// `gold`, `navy` or `violet`.
    #[serde(default = "default_accent")]
    pub accent: String,
    /// `auto`, `en` or `vi`.
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default)]
    pub autostart: bool,
    /// Index only while the computer is plugged in.
    #[serde(default)]
    pub only_on_power: bool,
    #[serde(default)]
    pub paused: bool,
    /// The first-launch setup is done.
    #[serde(default)]
    pub setup_done: bool,
    /// Find the faces in photos, so people can be searched for by name. Off until someone turns it on.
    #[serde(default)]
    pub faces: bool,
    /// Ask the website now and then whether there is a newer version (the question carries nothing about you).
    #[serde(default = "yes")]
    pub updates: bool,
    /// Listen to recordings and videos, so the words said in them can be searched for. Needs the speech kit.
    #[serde(default)]
    pub speech: bool,
    #[serde(default)]
    pub door: Door,
}

/// `rules::Custom`, under a name that reads well in the settings file.
pub type CustomRules = Custom;

impl Default for Config {
    fn default() -> Config {
        serde_json::from_str("{}").expect("every field has a default")
    }
}

impl Config {
    /// The settings in `file`: the defaults when there's no file yet, an error when there is one that can't be read.
    pub fn read_from(file: &Path) -> Result<Config> {
        match std::fs::read(file) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(error) => Err(error).with_context(|| format!("can't read {}", file.display())),
            Ok(bytes) => {
                // A file written under the vault is opened with Windows; one from before is plain JSON.
                let json = match crate::vault::unseal(&bytes) {
                    Some(opened) => {
                        opened.with_context(|| format!("{} can't be opened by this user", file.display()))?
                    }
                    None => bytes,
                };
                serde_json::from_slice(&json).with_context(|| format!("{} is damaged", file.display()))
            }
        }
    }

    /// The settings, or the defaults if they can't be read, so the app still starts. A damaged file is kept beside
    /// it (`config.json.unreadable`) before anything can save over it.
    pub fn load_from(file: &Path) -> Config {
        // Another part of Effodio may be sealing or saving the file at this very moment, and Windows then refuses the
        // read for a few milliseconds: a file is damaged only if it stays unreadable.
        let mut read = Config::read_from(file);
        for _ in 0..10 {
            if read.is_ok() || !file.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            read = Config::read_from(file);
        }
        read.unwrap_or_else(|_| {
            let _ = std::fs::copy(file, file.with_extension("json.unreadable"));
            Config::default()
        })
    }

    /// As `read_from`, for the settings file. Whatever forgets files that aren't chosen any more must use this: the
    /// defaults choose no folders, and acting on them would empty the index.
    pub fn read() -> Result<Config> {
        Config::read_from(&config_file())
    }

    pub fn load() -> Config {
        Config::load_from(&config_file())
    }

    /// Written to a temporary file first, so a crash never leaves half a settings file.
    pub fn save_to(&self, file: &Path) -> Result<()> {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let temporary = file.with_extension("json.tmp");
        let json = serde_json::to_vec_pretty(self)?;
        // Folder names and the door's token are private: with the vault open they are written wrapped for this user.
        let bytes = if crate::vault::active() { crate::vault::seal(&json)? } else { json };
        std::fs::write(&temporary, bytes)?;
        std::fs::rename(&temporary, file)?;
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&config_file())
    }

    pub fn root_paths(&self) -> Vec<PathBuf> {
        self.roots.iter().map(|root| root.path.clone()).collect()
    }
}

/// What the speed check measured on this computer: seconds per input on the device it chose.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Speed {
    /// `cpu` or `gpu`.
    pub device: String,
    pub image: f64,
    pub screenshot: f64,
    pub passage: f64,
    pub sound: f64,
    /// The graphics card's name, when one was tried.
    #[serde(default)]
    pub gpu_name: Option<String>,
    /// How closely the graphics card's vectors agreed with the processor's (cosine).
    #[serde(default)]
    pub agreement: Option<f64>,
    #[serde(default)]
    pub cpu_image: Option<f64>,
    #[serde(default)]
    pub gpu_image: Option<f64>,
}

impl Speed {
    pub fn load() -> Option<Speed> {
        serde_json::from_slice(&std::fs::read(speed_file()).ok()?).ok()
    }

    /// A guess for a computer that hasn't been measured: a mid-range processor.
    pub fn guess() -> Speed {
        Speed {
            device: "cpu".into(),
            image: 1.5,
            screenshot: 3.0,
            passage: 0.4,
            sound: 3.0,
            gpu_name: None,
            agreement: None,
            cpu_image: None,
            gpu_image: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_door_token_expires_after_ninety_days() {
        let door = Door { token: "t".repeat(64), token_made: 1_000_000, ..Door::default() };
        assert!(!door.expired(1_000_000 + 89 * 86_400));
        assert!(door.expired(1_000_000 + 91 * 86_400));
        // One made before the time was written down is stamped when next saved, not refused.
        assert!(!Door { token_made: 0, ..door }.expired(u64::MAX));
    }

    #[test]
    fn settings_round_trip_and_fill_in_defaults() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("config.json");
        std::fs::write(&file, r#"{"roots":[{"path":"C:\\Users\\me\\Pictures"}],"accent":"navy"}"#).unwrap();
        let mut config = Config::load_from(&file);
        assert_eq!(config.roots.len(), 1);
        assert_eq!((config.accent.as_str(), config.hotkey.as_str(), config.ocr), ("navy", "Ctrl+Shift+Space", true));
        assert!(!config.door.enabled);
        config.rules.skip_folders.push("Private".into());
        config.save_to(&file).unwrap();
        assert_eq!(Config::load_from(&file), config);
        // A broken file falls back to the defaults rather than stopping the app, and is kept; reading it strictly
        // says it's broken, so nothing acts on the defaults' empty list of folders.
        std::fs::write(&file, "{ not json").unwrap();
        assert!(Config::read_from(&file).is_err());
        assert_eq!(Config::load_from(&file), Config::default());
        assert_eq!(std::fs::read_to_string(file.with_extension("json.unreadable")).unwrap(), "{ not json");
        assert_eq!(Config::read_from(&folder.path().join("none.json")).unwrap(), Config::default());
    }
}
