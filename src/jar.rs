//! What a mod jar says about itself (`fabric.mod.json`), read without running anything in it.
use std::{io::Read, path::Path};

/// The most read of one metadata file: a jar is untrusted, and its sizes are its own claim.
const MOST: u64 = 1 << 20;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub minecraft: String,
    pub license: String,
    pub description: String,
    /// The jar's code: class files and how many of them are Mixins' configs.
    pub classes: usize,
    pub mixins: usize,
}

impl ModInfo {
    /// Whether the licence reads as one that keeps every right.
    pub fn all_rights_reserved(&self) -> bool {
        let l = self.license.to_lowercase();
        l.contains("all rights reserved") || l.contains("all-rights-reserved") || l == "arr"
    }
}

/// Reads a Fabric mod's metadata, or says why this file isn't one.
pub fn read(path: &Path) -> Result<ModInfo, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("It can't be opened: {e}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| "It isn't a .jar file.".to_owned())?;
    let mut text = String::new();
    if zip.index_for_name("fabric.mod.json").is_none() {
        let has = |n: &str| zip.index_for_name(n).is_some();
        return Err(if has("META-INF/neoforge.mods.toml") || has("META-INF/mods.toml") {
            "It's a Forge or NeoForge mod. Download the Fabric version.".into()
        } else if has("horizon-mod.toml") {
            "It's already a Horizon mod. Install it from the launcher.".into()
        } else if has("quilt.mod.json") {
            "It's a Quilt mod. Download the Fabric version.".into()
        } else {
            "It has no fabric.mod.json, so it isn't a Fabric mod.".into()
        });
    }
    let file = zip.by_name("fabric.mod.json").map_err(|e| e.to_string())?;
    file.take(MOST).read_to_string(&mut text).map_err(|e| format!("Its fabric.mod.json can't be read: {e}"))?;
    let json = parse(&text)?;
    let s = |k: &str| json[k].as_str().unwrap_or_default().trim().to_owned();
    let list = |v: &serde_json::Value| match v {
        serde_json::Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" or "),
        serde_json::Value::String(s) => s.clone(),
        _ => String::new(),
    };
    let id = s("id");
    if id.is_empty() {
        return Err("Its fabric.mod.json has no mod id.".into());
    }
    let classes = zip.file_names().filter(|n| n.ends_with(".class")).count();
    Ok(ModInfo {
        name: Some(s("name")).filter(|n| !n.is_empty()).unwrap_or_else(|| id.clone()),
        version: s("version"),
        minecraft: list(&json["depends"]["minecraft"]),
        license: list(&json["license"]),
        description: s("description"),
        classes,
        mixins: json["mixins"].as_array().map_or(0, Vec::len),
        id,
    })
}

/// Fabric reads its JSON leniently: raw line breaks inside strings are common in real mods.
fn parse(text: &str) -> Result<serde_json::Value, String> {
    let text = text.trim_start_matches('\u{feff}');
    serde_json::from_str(text)
        .or_else(|_| {
            let flat: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
            serde_json::from_str(&flat)
        })
        .map_err(|e| format!("Its fabric.mod.json isn't valid JSON: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_line_breaks_are_read() {
        let v = parse("{\"id\":\"a\",\"description\":\"one\ntwo\"}").unwrap();
        assert_eq!(v["description"], "one two");
    }

    #[test]
    fn reserved_licences_are_spotted() {
        let l = |s: &str| ModInfo { license: s.into(), ..Default::default() }.all_rights_reserved();
        assert!(l("All Rights Reserved") && l("ARR") && l("LicenseRef-All-Rights-Reserved"));
        assert!(!l("MIT") && !l(""));
    }
}
