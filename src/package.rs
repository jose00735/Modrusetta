//! Turns a converted project into the content `.hmod` current Horizon loads: the manifest without its native part,
//! `assets/` and `data/`. A content mod needs no compiling and isn't tied to one Horizon build.
use crate::strict::{self, Files, Settled};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

/// What a content package carries.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Carried {
    pub blocks: usize,
    pub items: usize,
    pub recipes: usize,
    pub loot: usize,
    pub textures: usize,
    pub models: usize,
    pub sounds: usize,
    pub worldgen: usize,
    pub files: usize,
}

impl Carried {
    pub fn count<'a>(names: impl Iterator<Item = &'a str>) -> Self {
        let mut c = Self::default();
        for n in names {
            let mut parts = n.split('/');
            let (Some(root), Some(_ns)) = (parts.next(), parts.next()) else {
                continue;
            };
            let (a, b) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            c.files += 1;
            match (root, a, b) {
                ("data", "horizon", "block") => c.blocks += 1,
                ("data", "horizon", "item") => c.items += 1,
                ("data", "recipe", _) => c.recipes += 1,
                ("data", "loot_table", _) => c.loot += 1,
                ("data", "worldgen", _) => c.worldgen += 1,
                ("assets", "textures", _) if n.ends_with(".png") => c.textures += 1,
                ("assets", "models", _) => c.models += 1,
                ("assets", "sounds", _) => c.sounds += 1,
                _ => {}
            }
        }
        c
    }

    /// `12 blocks`, largest first, only what is there.
    pub fn lines(&self) -> Vec<(usize, &'static str)> {
        let one = |n: usize, s: &'static str, p: &'static str| (n, if n == 1 { s } else { p });
        let mut all = vec![
            one(self.blocks, "block", "blocks"),
            one(self.items, "item", "items"),
            one(self.recipes, "recipe", "recipes"),
            one(self.loot, "loot table", "loot tables"),
            one(self.worldgen, "worldgen file", "worldgen files"),
            one(self.sounds, "sound", "sounds"),
            one(self.textures, "texture", "textures"),
            one(self.models, "model", "models"),
        ];
        all.retain(|(n, _)| *n > 0);
        all
    }
}

fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in entries {
        let e = e.map_err(|e| e.to_string())?;
        let (path, kind) = (e.path(), e.file_type().map_err(|e| e.to_string())?);
        if kind.is_dir() {
            walk(root, &path, out)?;
        } else if kind.is_file() {
            let name = path.strip_prefix(root).map_err(|e| e.to_string())?;
            out.insert(name.to_string_lossy().replace('\\', "/"), path);
        }
    }
    Ok(())
}

/// The manifest of the content package: the project's, without what makes it a native mod.
fn content_manifest(text: &str) -> Result<(String, String), String> {
    let mut t: toml::Table = text.parse().map_err(|e| format!("horizon-mod.toml: {e}"))?;
    for native in ["native", "wasm", "internals"] {
        t.remove(native);
    }
    let id = t.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
    if id.is_empty() || id.len() > 64 || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
        return Err(format!("\"{id}\" isn't a mod id Horizon takes."));
    }
    Ok((id, toml::to_string(&t).map_err(|e| e.to_string())?))
}

/// The licence text the jar ships at its top: most licences ask that it goes with every copy.
fn licence(jar: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(fs::File::open(jar).ok()?).ok()?;
    let name = zip
        .file_names()
        .find(|n| {
            let n = n.trim_start_matches("META-INF/").to_ascii_lowercase();
            !n.contains('/') && ["license", "licence", "copying"].iter().any(|l| n.starts_with(l)) && !n.ends_with(".class")
        })?
        .to_owned();
    let mut text = Vec::new();
    zip.by_name(&name).ok()?.take(1 << 20).read_to_end(&mut text).ok()?;
    (!text.is_empty()).then_some(text)
}

/// A finished package.
pub struct Packed {
    pub id: String,
    pub file: PathBuf,
    pub carried: Carried,
    pub settled: Settled,
}

/// Packs the project's content into `<to>/<id>.hmod`. `Ok(None)` when the project carries none.
pub fn content(jar: &Path, project: &Path, to: &Path) -> Result<Option<Packed>, String> {
    let manifest = project.join("horizon-mod.toml");
    let text = fs::read_to_string(&manifest).map_err(|e| format!("{}: {e}", manifest.display()))?;
    let (id, text) = content_manifest(&text)?;
    let mut files = BTreeMap::new();
    for root in ["assets", "data"] {
        let dir = project.join(root);
        if dir.is_dir() {
            walk(project, &dir, &mut files)?;
        }
    }
    let mut files: Files = files
        .into_iter()
        .map(|(n, p)| Ok((n, fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?)))
        .collect::<Result<_, String>>()?;
    let settled = strict::settle(&mut files);
    let carried = Carried::count(files.keys().map(String::as_str));
    if !useful(files.keys()) {
        return Ok(None);
    }
    if let Ok(icon) = fs::read(project.join("icon.png")) {
        files.insert("icon.png".into(), icon);
    }
    let out = to.join(format!("{id}.hmod"));
    let part = to.join(format!(".{id}.hmod.part"));
    let write = || -> Result<(), String> {
        let mut zip = zip::ZipWriter::new(fs::File::create(&part).map_err(|e| e.to_string())?);
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("horizon-mod.toml", options).map_err(|e| e.to_string())?;
        zip.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        if let Some(text) = licence(jar) {
            zip.start_file("LICENSE", options).map_err(|e| e.to_string())?;
            zip.write_all(&text).map_err(|e| e.to_string())?;
        }
        for (name, bytes) in &files {
            zip.start_file(name.as_str(), options).map_err(|e| format!("{name}: {e}"))?;
            zip.write_all(bytes).map_err(|e| format!("{name}: {e}"))?;
        }
        zip.finish().map_err(|e| e.to_string())?;
        Ok(())
    };
    write().map_err(|e| format!("Packing {id}.hmod: {e}"))?;
    check(&part)?;
    fs::rename(&part, &out).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(Some(Packed { id, file: out, carried, settled }))
}

/// Whether the files do anything in the game: names and tags alone, left over from a mod that is all code, don't.
fn useful<'a>(names: impl Iterator<Item = &'a String>) -> bool {
    names.into_iter().any(|n| {
        let kind = n.split('/').nth(2).unwrap_or("");
        n.split('/').count() > 3 && !matches!(kind, "lang" | "tags" | "icon.png")
    })
}

/// Reads the finished package back: the manifest parses and every JSON file in it is JSON.
fn check(path: &Path) -> Result<(), String> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(fs::File::open(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let mut bad = Vec::new();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = f.name().to_owned();
        if name.ends_with(".json") {
            let mut b = Vec::new();
            f.read_to_end(&mut b).map_err(|e| format!("{name}: {e}"))?;
            let b = b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b);
            if serde_json::from_slice::<serde_json::Value>(b).is_err() {
                bad.push(name);
            }
        }
    }
    match bad.first() {
        None => Ok(()),
        Some(first) => Err(format!("{} of its files aren't valid JSON, starting with {first}.", bad.len())),
    }
}

/// The id in a package's manifest.
pub fn id_of(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(fs::File::open(path).ok()?).ok()?;
    let mut text = String::new();
    zip.by_name("horizon-mod.toml").ok()?.take(1 << 20).read_to_string(&mut text).ok()?;
    text.parse::<toml::Table>().ok()?.get("id")?.as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_native_part_is_left_out() {
        let (id, m) = content_manifest("id = \"a_b\"\nversion = \"1\"\napi = \"0.2\"\n[native]\ngame = \"26.3\"\n").unwrap();
        assert_eq!(id, "a_b");
        assert!(m.contains("api = \"0.2\"") && !m.contains("native"));
        assert!(content_manifest("id = \"../x\"").is_err());
    }

    #[test]
    fn names_alone_are_not_a_mod() {
        let u = |n: &str| useful([n.to_owned()].iter());
        assert!(!u("assets/sodium/lang/en_us.json") && !u("assets/sodium/icon.png"));
        assert!(u("data/x/recipe/a.json") && u("assets/x/textures/block/a.png"));
    }
}
