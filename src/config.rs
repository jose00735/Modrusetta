//! What Modrusetta remembers between runs.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The Horizon game folder mods go into (the one holding `options.txt`); `None` uses the first one found.
    pub game: Option<PathBuf>,
    /// Where converted mods are kept.
    pub output: PathBuf,
    /// The version of horizon-mod-porter's terms the person accepted here.
    pub porter_terms: Option<String>,
    /// Also decompile the mod and pre-translate its Java, for finishing the port by hand.
    pub code_port: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { game: None, output: documents().join("Modrusetta"), porter_terms: None, code_port: true }
    }
}

fn env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub fn home() -> PathBuf {
    env("USERPROFILE").or_else(|| env("HOME")).unwrap_or_else(std::env::temp_dir)
}

/// The per-user data folder programs share: `%APPDATA%`, or the XDG one.
pub fn data() -> PathBuf {
    if cfg!(windows) {
        env("APPDATA").unwrap_or_else(|| home().join("AppData/Roaming"))
    } else {
        env("XDG_DATA_HOME").unwrap_or_else(|| home().join(".local/share"))
    }
}

/// `%LOCALAPPDATA%` on Windows.
pub fn local() -> PathBuf {
    env("LOCALAPPDATA").unwrap_or_else(|| home().join("AppData/Local"))
}

fn documents() -> PathBuf {
    let d = home().join("Documents");
    if d.is_dir() { d } else { home() }
}

fn file() -> PathBuf {
    env("MODRUSETTA_HOME").unwrap_or_else(|| data().join("Modrusetta")).join("settings.json")
}

impl Config {
    pub fn load() -> Self {
        std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let f = file();
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        f.parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&f, text))
            .map_err(|e| format!("{}: {e}", f.display()))
    }
}
