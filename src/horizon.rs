//! Horizon on this computer: its game folders, and putting a content mod in one.
use crate::{config, package};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const MODS: &str = "horizon-mods";
const LIST: &str = "horizon-mods.txt";

/// Horizon's game folders: its own, then one per instance.
pub fn games() -> Vec<(PathBuf, String)> {
    let home = std::env::var_os("HORIZON_HOME").filter(|h| !h.is_empty()).map_or_else(|| config::data().join("horizon"), PathBuf::from);
    games_in(&home)
}

fn games_in(home: &Path) -> Vec<(PathBuf, String)> {
    let mut all = Vec::new();
    if home.is_dir() {
        all.push((home.to_owned(), "Horizon".to_owned()));
    }
    let mut own: Vec<_> = fs::read_dir(home.join("instances"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| (e.path(), e.file_name().to_string_lossy().into_owned()))
        // A Java instance has mods/ and no Horizon files; its jars don't need converting.
        .filter(|(p, _)| p.join(MODS).is_dir() || p.join("options.txt").is_file() && !p.join("mods").is_dir())
        .collect();
    own.sort();
    all.extend(own);
    all
}

fn line_id(line: &str) -> Option<&str> {
    line.trim().strip_prefix("mod.")?.split_once(':').map(|(id, _)| id.trim())
}

/// `horizon-mods.txt` with one mod turned on, or its line taken out. Every other line is kept as it is.
fn with_mod(text: &str, id: &str, on: bool) -> String {
    let mut out: Vec<String> = text.lines().filter(|l| line_id(l) != Some(id)).map(str::to_owned).collect();
    if on {
        out.push(format!("mod.{id}:true"));
    }
    out.iter().map(|l| format!("{l}\n")).collect()
}

fn set(game: &Path, id: &str, on: bool) -> Result<(), String> {
    let file = game.join(LIST);
    let old = match fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    let part = game.join(".horizon-mods.txt.part");
    fs::write(&part, with_mod(&old, id, on)).and_then(|()| fs::rename(&part, &file)).map_err(|e| format!("{}: {e}", file.display()))
}

fn slot(game: &Path, id: &str) -> PathBuf {
    game.join(MODS).join(format!("{id}.hmod"))
}

/// Whether this exact package is in the game folder.
pub fn installed(game: &Path, id: &str, package: &Path) -> bool {
    let same = |a: &Path, b: &Path| Some(fs::read(a).ok()? == fs::read(b).ok()?);
    same(&slot(game, id), package).unwrap_or(false)
}

/// Copies the package into `horizon-mods/` and turns it on. Refuses when another copy of the mod is there.
pub fn install(game: &Path, id: &str, package: &Path) -> Result<(), String> {
    if !game.is_dir() {
        return Err(format!("{} isn't there. Start Horizon once, or choose its game folder in Settings.", game.display()));
    }
    let to = slot(game, id);
    for dir in [MODS, "horizon-native-mods"] {
        for e in fs::read_dir(game.join(dir)).into_iter().flatten().flatten() {
            let p = e.path();
            let theirs = if p.is_dir() { Some(e.file_name().to_string_lossy().into_owned()) } else { package::id_of(&p) };
            if p != to && theirs.as_deref() == Some(id) {
                return Err(format!(
                    "Another copy of {id} is already installed ({dir}/{}). Remove it in the launcher first.",
                    e.file_name().to_string_lossy()
                ));
            }
        }
    }
    let err = |e: std::io::Error| format!("{}: {e}", to.display());
    fs::create_dir_all(game.join(MODS)).map_err(err)?;
    let part = game.join(MODS).join(format!(".{id}.part"));
    fs::copy(package, &part).and_then(|_| fs::rename(&part, &to)).map_err(err)?;
    set(game, id, true)
}

/// Takes the mod out again and turns it off.
pub fn remove(game: &Path, id: &str) -> Result<(), String> {
    let f = slot(game, id);
    if f.exists() {
        fs::remove_file(&f).map_err(|e| format!("{}: {e}. Close Horizon and try again.", f.display()))?;
    }
    set(game, id, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_lines_are_kept() {
        let old = "mod.zoom:true\nkey.zoom.zoom:key.keyboard.z\nmod.zoom_plus:false\nmod.a:false\n";
        assert_eq!(with_mod(old, "a", true), "mod.zoom:true\nkey.zoom.zoom:key.keyboard.z\nmod.zoom_plus:false\nmod.a:true\n");
        assert_eq!(with_mod(old, "zoom", false), "key.zoom.zoom:key.keyboard.z\nmod.zoom_plus:false\nmod.a:false\n");
    }
}
