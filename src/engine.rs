//! The two converters, each run as its own program, and what came out of each.
use crate::{config, package, run};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

pub const TRANSLATOR_PAGE: &str = "https://github.com/merenotnoonereal/Horizon-Translator/releases/latest";
pub const PORTER_PAGE: &str = "https://github.com/KubePixel/horizon-mod-porter";
const LIMIT: Duration = Duration::from_secs(20 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Engine {
    Porter,
    Translator,
}

impl Engine {
    pub const ALL: [Self; 2] = [Self::Porter, Self::Translator];

    pub fn name(self) -> &'static str {
        match self {
            Self::Porter => "horizon-mod-porter",
            Self::Translator => "Horizon Translator",
        }
    }

    pub fn folder(self) -> &'static str {
        match self {
            Self::Porter => "porter",
            Self::Translator => "translator",
        }
    }
}

/// How far a conversion got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// A package Horizon loads, and nothing the converter knows of is missing.
    Ready,
    /// A package Horizon loads, without what the mod does in code.
    Partly,
    /// Rust to finish by hand: nothing to install.
    CodeOnly,
    /// The mod's licence doesn't allow it.
    Refused,
    Failed,
}

#[derive(Clone, Debug)]
pub struct Outcome {
    pub engine: Engine,
    pub verdict: Verdict,
    pub headline: String,
    /// What came across: a number and what it counts.
    pub carried: Vec<(usize, String)>,
    pub missing: Vec<String>,
    /// The mod's Horizon id and its installable file.
    pub package: Option<(String, PathBuf)>,
    pub folder: Option<PathBuf>,
    pub report: String,
    pub log: String,
    pub seconds: f32,
}

impl Outcome {
    fn failed(engine: Engine, headline: impl Into<String>, log: String) -> Self {
        Self {
            engine,
            verdict: Verdict::Failed,
            headline: headline.into(),
            carried: vec![],
            missing: vec![],
            package: None,
            folder: None,
            report: String::new(),
            log,
            seconds: 0.0,
        }
    }
}

fn env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

const EXE: &str = std::env::consts::EXE_SUFFIX;

/// Horizon Translator as its own installer lays it out: its jars, and the Java it ships.
#[derive(Clone, Debug, PartialEq)]
pub struct Translator {
    pub app: PathBuf,
    pub java: PathBuf,
}

/// Where the converters are on this computer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Engines {
    pub porter: Option<PathBuf>,
    pub translator: Option<Translator>,
}

impl Engines {
    pub fn find() -> Self {
        let porter = env("MODRUSETTA_PORTER")
            .into_iter()
            .chain(std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join("engines").join(format!("horizon-mod-porter{EXE}")))));
        let root = env("MODRUSETTA_TRANSLATOR").unwrap_or_else(|| config::local().join("Programs").join("Horizon Translator"));
        let (app, java) = [("app", "runtime"), ("lib/app", "lib/runtime")]
            .map(|(a, r)| (root.join(a), root.join(r).join("bin").join(format!("java{EXE}"))))
            .into_iter()
            .find(|(a, _)| a.join("horizon-port.jar").is_file())
            .unwrap_or_default();
        let java = env("MODRUSETTA_JAVA").unwrap_or(java);
        Self {
            porter: porter.into_iter().find(|p| p.is_file()),
            translator: (app.is_dir() && java.is_file()).then_some(Translator { app, java }),
        }
    }

    pub fn has(&self, e: Engine) -> bool {
        match e {
            Engine::Porter => self.porter.is_some(),
            Engine::Translator => self.translator.is_some(),
        }
    }
}

impl Translator {
    fn vineflower(&self) -> Option<PathBuf> {
        fs::read_dir(&self.app).ok()?.flatten().map(|e| e.path()).find(|p| {
            p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("vineflower-")) && p.extension().is_some_and(|e| e == "jar")
        })
    }
}

/// The porter's own terms, word for word, and the version its source gives them. People accept them in Modrusetta once
/// per version, and only then is the porter run with `--accept-terms`.
pub const PORTER_TERMS: &str = include_str!("../assets/porter-terms.txt");
pub const PORTER_TERMS_VERSION: &str = "2";

/// A folder for this conversion that isn't there yet, so an earlier result someone may have edited is never replaced.
pub fn fresh_folder(output: &Path, id: &str) -> Result<PathBuf, String> {
    let id: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || "-_".contains(c) { c } else { '_' }).take(64).collect();
    fs::create_dir_all(output).map_err(|e| format!("{}: {e}", output.display()))?;
    for n in 1..1000 {
        let dir = output.join(if n == 1 { id.clone() } else { format!("{id}-{n}") });
        match fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    Err(format!("{} is full of conversions of {id}.", output.display()))
}

pub struct Job<'a> {
    pub engines: &'a Engines,
    pub jar: &'a Path,
    pub folder: &'a Path,
    pub code_port: bool,
    pub accept_terms: bool,
    pub stop: &'a run::Stop,
    pub on_line: &'a dyn Fn(&str),
}

pub fn convert(engine: Engine, job: &Job) -> Outcome {
    let started = Instant::now();
    let mut out = match engine {
        Engine::Porter => porter(job),
        Engine::Translator => translator(job),
    }
    .unwrap_or_else(|e| Outcome::failed(engine, e, String::new()));
    out.seconds = started.elapsed().as_secs_f32();
    let _ = fs::create_dir_all(job.folder.join("logs"));
    let _ = fs::write(job.folder.join("logs").join(format!("{}.txt", engine.folder())), &out.log);
    out
}

fn porter(job: &Job) -> Result<Outcome, String> {
    let me = Engine::Porter;
    let exe = job.engines.porter.as_ref().ok_or("horizon-mod-porter is missing. Install Modrusetta again.")?;
    if !job.accept_terms {
        return Err("Accept horizon-mod-porter's terms to use it.".into());
    }
    let to = job.folder.join(me.folder());
    let java = job.engines.translator.as_ref();
    let convert = |code: bool| {
        let mut cmd = Command::new(exe);
        cmd.args(["convert", "--accept-terms", "--loader", "fabric", "--force", "--out"]).arg(&to).arg(job.jar);
        if code {
            cmd.args(["--decompile", "--translate"]);
            if let Some(v) = java.and_then(Translator::vineflower) {
                cmd.arg("--vineflower").arg(v);
            }
        }
        // It finds `java` on the PATH: Horizon Translator's own Java saves installing another.
        if let Some(bin) = java.and_then(|j| j.java.parent()) {
            let old = std::env::var_os("PATH").unwrap_or_default();
            if let Ok(path) = std::env::join_paths(std::iter::once(bin.to_owned()).chain(std::env::split_paths(&old))) {
                cmd.env("PATH", path);
            }
        }
        run::run(&mut cmd, job.folder, LIMIT, job.stop, job.on_line)
    };
    let mut done = convert(job.code_port)?;
    if done.code != Some(0) && done.stopped.is_none() && job.code_port {
        // Decompiling needs Java and sometimes the network; the content doesn't.
        (job.on_line)("The code port failed; converting the content alone.");
        let first = done.log;
        done = convert(false)?;
        done.log = format!("{first}\n--- again, content only ---\n{}", done.log);
    }
    if let Some(why) = done.stopped {
        return Ok(Outcome::failed(me, why, done.log));
    }
    let project = fs::read_dir(&to).into_iter().flatten().flatten().map(|e| e.path()).find(|p| p.join("horizon-mod.toml").is_file());
    let (Some(0), Some(project)) = (done.code, project) else {
        let why = last_error(&done.log).unwrap_or("The converter stopped without a result.");
        return Ok(Outcome::failed(me, why, done.log.clone()));
    };
    let report = fs::read_to_string(project.join("PORTING.md")).unwrap_or_default();
    let mut missing = bullets(section(&report, "Not carried").unwrap_or(""));
    // Below them it lists the files it set aside, one bullet each.
    let all = missing.len();
    missing.retain(|m| !m.starts_with("outside/"));
    if missing.len() < all {
        missing.push("files made for other mods, or that Horizon refuses (named in the report)".into());
    }
    let whole = report.contains("verdict on the jar alone: **Works**");
    let mut o = Outcome {
        engine: me,
        verdict: Verdict::CodeOnly,
        headline: "Nothing to install: this mod is all code. The Rust project is a starting point for porting it by hand.".into(),
        carried: vec![],
        missing,
        package: None,
        folder: Some(project.clone()),
        report,
        log: done.log,
        seconds: 0.0,
    };
    match package::content(job.jar, &project, job.folder) {
        Ok(Some(package::Packed { id, file, carried, settled })) => {
            o.carried = carried.lines().into_iter().map(|(n, s)| (n, s.to_owned())).collect();
            o.package = Some((id, file));
            let left_out = settled.dropped.len() - settled.plain_drops;
            if left_out > 0 {
                let s = if left_out == 1 { "file that needs" } else { "files that need" };
                o.missing.insert(0, format!("{left_out} {s} the mod's code, left out so your worlds still open"));
            }
            if settled.plain_drops > 0 {
                let s = if settled.plain_drops == 1 { "block has" } else { "blocks have" };
                o.missing.push(format!("{} {s} special drops, and drop themselves instead", settled.plain_drops));
            }
            if !settled.dropped.is_empty() {
                let list: String = settled.dropped.iter().map(|(n, why)| format!("- {n}: {why}\n")).collect();
                o.report =
                    format!("# Left out by Modrusetta\n\nHorizon doesn't open a world when one of these is wrong.\n\n{list}\n{}", o.report);
                let _ = fs::write(job.folder.join("left-out.md"), list);
            }
            (o.verdict, o.headline) = if whole && settled.dropped.is_empty() {
                (Verdict::Ready, "Ready to try. The mod is all content, and all of it came across.".into())
            } else {
                (Verdict::Partly, "You can try it, but what the mod does in Java code is missing.".into())
            };
            if carried.worldgen > 0 {
                o.headline += " It changes world generation, which can't be fully checked here: if a world won't open, remove the mod.";
            }
        }
        Ok(None) => {}
        Err(e) => {
            o.verdict = Verdict::Failed;
            o.headline = format!("It converted, but the package isn't valid. {e}");
        }
    }
    Ok(o)
}

fn translator(job: &Job) -> Result<Outcome, String> {
    let me = Engine::Translator;
    let t = job.engines.translator.as_ref().ok_or("Horizon Translator isn't installed.")?;
    let (to, work) = (job.folder.join(me.folder()), job.folder.join(".translator-work"));
    fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let jars = std::iter::once(t.app.join("horizon-port.jar")).chain(t.vineflower());
    let mut decompiled = std::ffi::OsString::from("-Dhorizonport.srcdir=");
    decompiled.push(&work);
    let mut cmd = Command::new(&t.java);
    // The options its own app runs it with.
    cmd.args(["-Dstdout.encoding=UTF-8", "-Dstderr.encoding=UTF-8", "-Dhorizonport.inprocess=true"])
        .arg(decompiled)
        .arg("-cp")
        .arg(std::env::join_paths(jars).map_err(|e| e.to_string())?)
        .args(["horizonport.Main", "port"])
        .arg(job.jar)
        .arg("--horizon-src")
        .arg(t.app.join("horizon-src.zip"))
        .arg("--mappings")
        .arg(t.app.join("mappings").join("horizon-mappings.json"))
        .arg("--out")
        .arg(&to);
    let done = run::run(&mut cmd, job.folder, LIMIT, job.stop, job.on_line);
    // The decompiled Java is the author's work and was only needed for the conversion.
    let _ = fs::remove_dir_all(&work);
    let done = done?;
    if let Some(why) = done.stopped {
        return Ok(Outcome::failed(me, why, done.log));
    }
    if done.code == Some(3) {
        return Ok(Outcome {
            verdict: Verdict::Refused,
            report: done.log.clone(),
            ..Outcome::failed(me, "It won't convert this mod, because the licence doesn't clearly allow it.", done.log)
        });
    }
    let porting = to.join("PORTING.md");
    if done.code != Some(0) || !porting.is_file() {
        let why = last_error(&done.log).unwrap_or("The converter stopped without a result.");
        return Ok(Outcome::failed(me, why, done.log.clone()));
    }
    let mut report = fs::read_to_string(&porting).unwrap_or_default();
    let full = fs::read_dir(&to).into_iter().flatten().flatten().any(|e| e.path().extension().is_some_and(|x| x == "hnmod"));
    let missing = bullets(section(&report, "## Ready to use?").unwrap_or(""));
    let mut carried = Vec::new();
    if let Some((on, _)) = numbers(&done.log, " injections on") {
        carried.push((on, "game hooks in use".to_owned()));
    }
    if let Some((done, all)) = translated(&report) {
        carried.push((done, format!("of {all} Java methods in Rust")));
    }
    if let Ok(t) = fs::read_to_string(to.join("report").join("translation.md")) {
        report = format!("{report}\n\n{t}");
    }
    Ok(Outcome {
        engine: me,
        verdict: Verdict::CodeOnly,
        headline: if full {
            "All of the code converted, but to the old .hnmod format, which Horizon launcher 0.2.70 and later doesn't load.".into()
        } else {
            "Rust code only, for finishing by hand. It targets the mod format from before Horizon launcher 0.2.70.".into()
        },
        carried,
        missing,
        package: None,
        folder: Some(to),
        report,
        log: done.log,
        seconds: 0.0,
    })
}

/// The text after the line holding `heading`, up to the next heading or bold/plain paragraph that starts another list.
fn section<'a>(text: &'a str, heading: &str) -> Option<&'a str> {
    let start = text.lines().find(|l| l.starts_with(heading))?;
    let at = start.as_ptr() as usize - text.as_ptr() as usize + start.len();
    let rest = &text[at..];
    Some(rest.find("\n#").map_or(rest, |end| &rest[..end]))
}

/// The top-level bullets of a Markdown list, as plain text.
fn bullets(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| l.strip_prefix("- "))
        .map(|l| l.replace(['`', '*'], "").trim().trim_end_matches(['.', ':']).to_owned())
        .filter(|l| !l.is_empty())
        .collect()
}

/// The number right before `what`, and where it was found.
fn numbers(text: &str, what: &str) -> Option<(usize, usize)> {
    let at = text.find(what)?;
    let digits = text[..at].bytes().rev().take_while(u8::is_ascii_digit).count();
    Some((text[at - digits..at].parse().ok()?, at))
}

/// `Translated 3 of 5 methods`.
fn translated(report: &str) -> Option<(usize, usize)> {
    let rest = &report[report.find("Translated ")? + "Translated ".len()..];
    let mut words = rest.split_whitespace();
    let done = words.next()?.parse().ok()?;
    (words.next()? == "of").then_some(())?;
    Some((done, words.next()?.parse().ok()?))
}

fn last_error(log: &str) -> Option<&str> {
    log.lines().rev().find_map(|l| l.strip_prefix("error: ")).map(str::trim).filter(|l| !l.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_are_read() {
        let porter = "x\nNot carried (needs code or has no Horizon equivalent yet):\n\n- 1 game event it reacts to (Event)\n- `a` b.\n\n## Block\n- no\n";
        assert_eq!(bullets(section(porter, "Not carried").unwrap()), ["1 game event it reacts to (Event)", "a b"]);
        let t = "in `runtime.rs`: Translated 4 of 5 methods (1 more) and 1 of 3 static fields";
        assert_eq!(translated(t), Some((4, 5)));
        assert_eq!(numbers("Sneak 1.0: 12 injections on, 2", " injections on").map(|n| n.0), Some(12));
        assert_eq!(last_error("a\nerror: one\nerror: two\nb"), Some("two"));
    }

    #[test]
    fn earlier_results_are_kept() {
        let dir = std::env::temp_dir().join(format!("modrusetta-fresh-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert!(fresh_folder(&dir, "a/../b").unwrap().ends_with("a____b"));
        assert!(fresh_folder(&dir, "a/../b").unwrap().ends_with("a____b-2"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
