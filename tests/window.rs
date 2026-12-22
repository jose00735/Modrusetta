//! The window, driven as a person would, without opening one.
use cpui_test::{Harness, Role, Setup};
use modrusetta::{
    config::Config,
    engine::{Engine, Engines, Outcome, PORTER_TERMS_VERSION, Translator, Verdict},
    jar::ModInfo,
    ui::{Mod, Modrusetta, State, theme},
};
use std::path::{Path, PathBuf};

struct Scratch(PathBuf);
impl Scratch {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("modrusetta-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("horizon")).unwrap();
        Self(d)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn app(dir: &Path, engines: Engines) -> Modrusetta {
    let config = Config { game: None, output: dir.join("out"), porter_terms: Some(PORTER_TERMS_VERSION.into()), code_port: true };
    Modrusetta::with(config, engines, vec![(dir.join("horizon"), "Horizon".into())])
}

fn both() -> Engines {
    // Never started here: the mods shown are already converted.
    Engines { porter: Some("porter".into()), translator: Some(Translator { app: "app".into(), java: "java".into() }) }
}

fn show(app: Modrusetta) -> Harness<Modrusetta> {
    Harness::with(Setup::new().size(1080, 760).theme(theme()), app)
}

/// Writes what the window shows, to look at: `MODRUSETTA_SHOTS=<folder> cargo test`.
fn shot(h: &Harness<Modrusetta>, name: &str) {
    if let Some(dir) = std::env::var_os("MODRUSETTA_SHOTS") {
        std::fs::create_dir_all(&dir).unwrap();
        let shot = h.snapshot();
        let rgba: Vec<u8> = shot.pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
        let file = std::fs::File::create(Path::new(&dir).join(format!("{name}.png"))).unwrap();
        let mut png = png::Encoder::new(file, shot.width, shot.height);
        png.set_color(png::ColorType::Rgba);
        png.write_header().unwrap().write_image_data(&rgba).unwrap();
    }
}

fn converted(dir: &Path) -> Mod {
    let package = dir.join("farmland_plus.hmod");
    std::fs::write(&package, b"package").unwrap();
    let outcome = |engine, verdict, headline: &str, carried: &[(usize, &str)], missing: &[&str], package| {
        State::Done(Box::new(Outcome {
            engine,
            verdict,
            headline: headline.into(),
            carried: carried.iter().map(|(n, s)| (*n, (*s).to_owned())).collect(),
            missing: missing.iter().map(|s| (*s).to_owned()).collect(),
            package,
            folder: Some(dir.to_owned()),
            report: "# Porting Farmland Plus\n\nWhat was carried and what is left.\n".repeat(40),
            log: "converted".into(),
            seconds: 2.4,
        }))
    };
    Mod {
        path: dir.join("farmland-plus.jar"),
        info: Ok(ModInfo {
            id: "farmland_plus".into(),
            name: "Farmland Plus".into(),
            version: "2.3.1+26.3".into(),
            minecraft: ">=26.3".into(),
            license: "MIT".into(),
            description: "New crops, planters and irrigation blocks, with a sprinkler that waters what it can reach.".into(),
            classes: 84,
            mixins: 1,
        }),
        states: [
            outcome(
                Engine::Porter,
                Verdict::Partly,
                "You can try it, but what the mod does in Java code is missing.",
                &[(18, "blocks"), (26, "items"), (41, "recipes"), (18, "loot tables"), (63, "textures")],
                &[
                    "2 block entities (Sprinkler, Planter)",
                    "1 menu (PlanterMenu)",
                    "3 game events it reacts to",
                    "5 Mixins",
                    "worldgen written in Java",
                ],
                Some(("farmland_plus".into(), package)),
            ),
            outcome(
                Engine::Translator,
                Verdict::CodeOnly,
                "Rust code only, for finishing by hand. It targets the mod format from before Horizon launcher 0.2.70.",
                &[(6, "game hooks in use"), (112, "of 301 Java methods in Rust")],
                &["5 mixins are written commented out (notes in todo/)", "189 of 301 Java methods aren't translated"],
                None,
            ),
        ],
        folder: Some(dir.to_owned()),
    }
}

#[test]
fn an_empty_window_asks_for_mods() {
    let d = Scratch::new("empty");
    let h = show(app(&d.0, both()));
    h.get(Role::Button, "Choose .jar files…");
    shot(&h, "empty");
}

#[test]
fn a_mod_is_installed_and_removed() {
    let d = Scratch::new("install");
    let mut a = app(&d.0, both());
    a.mods.push(converted(&d.0));
    let mut h = show(a);
    shot(&h, "converted");
    h.click(Role::Button, "Install in Horizon");
    let list = d.0.join("horizon/horizon-mods.txt");
    assert_eq!(std::fs::read_to_string(&list).unwrap(), "mod.farmland_plus:true\n");
    assert!(d.0.join("horizon/horizon-mods/farmland_plus.hmod").is_file());
    shot(&h, "installed");
    h.click(Role::Button, "Remove from Horizon");
    assert_eq!(std::fs::read_to_string(&list).unwrap(), "");
    assert!(!d.0.join("horizon/horizon-mods/farmland_plus.hmod").exists());
    h.get(Role::Button, "Install in Horizon");
}

#[test]
fn reports_and_settings_open() {
    let d = Scratch::new("dialogs");
    let mut a = app(&d.0, both());
    a.mods.push(converted(&d.0));
    let mut h = show(a);
    let first = h.all(Role::Button).into_iter().find(|b| b.name() == Some("Report")).unwrap();
    h.click_at(first.center());
    shot(&h, "report");
    h.click(Role::Button, "Close");
    h.click(Role::Button, "Settings");
    shot(&h, "settings");
    h.get(Role::Switch, "Convert the Java code too");
}

#[test]
fn the_porter_waits_for_its_terms() {
    let d = Scratch::new("terms");
    let mut a = app(&d.0, Engines { translator: None, ..both() });
    a.config.porter_terms = None;
    let mut m = converted(&d.0);
    m.states = [State::Waiting, State::Waiting];
    a.mods.push(m);
    let mut h = show(a);
    shot(&h, "terms");
    h.click(Role::Button, "Not now");
    assert!(h.app.config.porter_terms.is_none());
    assert!(h.app.mods[0].states.iter().all(|s| matches!(s, State::Waiting)));
    h.get(Role::Button, "Read the terms");
}

#[test]
fn a_file_that_is_not_a_fabric_mod_says_so() {
    let d = Scratch::new("wrong");
    let f = d.0.join("notes.jar");
    std::fs::write(&f, b"hello").unwrap();
    let mut a = app(&d.0, Engines::default());
    a.add(vec![f]);
    let h = show(a);
    h.get(Role::Label, "It isn't a .jar file.");
    shot(&h, "wrong");
}

/// Drops the test mod and waits for both converters. Needs them installed and the fixture built, so it is asked for by name:
/// `cargo test -- --ignored`.
#[test]
#[ignore = "runs both converters"]
fn a_dropped_mod_is_converted_by_both() {
    let d = Scratch::new("real");
    let mut h = show(app(&d.0, Engines::find()));
    h.ctx.input.dropped = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixture/build/rosetta-fixture.jar")];
    h.frame();
    for _ in 0..600 {
        if h.app.mods[0].states.iter().all(|s| matches!(s, State::Done(_))) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        h.frame();
    }
    shot(&h, "real");
    let verdicts: Vec<_> = h.app.mods[0].states.iter().map(|s| if let State::Done(o) = s { Some(o.verdict) } else { None }).collect();
    assert_eq!(verdicts, [Some(Verdict::Partly), Some(Verdict::CodeOnly)]);
    h.click(Role::Button, "Install in Horizon");
    assert!(d.0.join("horizon/horizon-mods/rosetta_fixture.hmod").is_file());
}
