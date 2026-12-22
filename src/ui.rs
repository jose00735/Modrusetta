//! The window. Like the stone it is named after, it shows one text in three registers: the Fabric mod, and what each
//! converter reads in it.
use crate::{
    config::Config,
    engine::{self, Engine, Engines, Outcome, Verdict},
    horizon, jar, run,
};
use cpui::{Align, App, Appearance, Bitmap, Color, FileDialog, IconName, Options, Theme, Ui, Waker};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::Ordering,
        mpsc::{Receiver, Sender, channel},
    },
    time::Instant,
};

const RUST: u32 = 0xd9774a;

pub fn theme() -> Theme {
    let t = Theme::dark().with_accent(Color::hex(RUST)).with_font_size(14.0).with_radius(5.0);
    Theme {
        background: Color::hex(0x16181b),
        surface: Color::hex(0x1e2125),
        muted: Color::hex(0x282c31),
        foreground: Color::hex(0xe9e4d8),
        muted_foreground: Color::hex(0xa3a196),
        border: Color::hex(0x33383e),
        border_strong: Color::hex(0x4b5259),
        accent_foreground: Color::hex(0x1b0f08),
        ..t
    }
}

pub fn options() -> Options {
    let o = Options::new("Modrusetta")
        .size(1080, 760)
        .min_size(760, 520)
        .app_id("dev.jose00735.modrusetta")
        .theme(theme())
        .appearance(Appearance::Dark)
        .centered();
    match Bitmap::from_png(include_bytes!("../assets/icon-64.png")) {
        Ok(icon) => o.icon(icon),
        Err(_) => o,
    }
}

pub enum State {
    Waiting,
    Running { since: Instant, line: String },
    Done(Box<Outcome>),
}

/// One dropped mod.
pub struct Mod {
    pub path: PathBuf,
    pub info: Result<jar::ModInfo, String>,
    pub states: [State; 2],
    pub folder: Option<PathBuf>,
}

impl Mod {
    fn read(path: PathBuf) -> Self {
        Self { info: jar::read(&path), path, states: [State::Waiting, State::Waiting], folder: None }
    }

    fn title(&self) -> String {
        match &self.info {
            Ok(i) => i.name.clone(),
            Err(_) => self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        }
    }

    fn best(&self) -> Option<Verdict> {
        let rank = |v: Verdict| match v {
            Verdict::Ready => 0,
            Verdict::Partly => 1,
            Verdict::CodeOnly => 2,
            Verdict::Refused => 3,
            Verdict::Failed => 4,
        };
        self.states.iter().filter_map(|s| if let State::Done(o) = s { Some(o.verdict) } else { None }).min_by_key(|v| rank(*v))
    }
}

enum Message {
    Folder(PathBuf, Result<PathBuf, String>),
    Line(PathBuf, usize, String),
    Done(PathBuf, usize, Box<Outcome>),
    Idle,
}

pub struct Modrusetta {
    pub config: Config,
    pub engines: Engines,
    pub games: Vec<(PathBuf, String)>,
    pub mods: Vec<Mod>,
    pub open: usize,
    busy: Option<PathBuf>,
    stop: run::Stop,
    send: Sender<Message>,
    receive: Receiver<Message>,
    /// The result whose report is open, and whether its log shows instead.
    reading: Option<(usize, bool)>,
    /// Files that wait for the porter's terms to be answered.
    asked_terms: bool,
    note: Option<Result<String, String>>,
}

impl Modrusetta {
    pub fn new(files: Vec<PathBuf>) -> Self {
        let mut m = Self::with(Config::load(), Engines::find(), horizon::games());
        m.add(files);
        m
    }

    pub fn with(config: Config, engines: Engines, games: Vec<(PathBuf, String)>) -> Self {
        let (send, receive) = channel();
        Self {
            config,
            engines,
            games,
            mods: vec![],
            open: 0,
            busy: None,
            stop: run::Stop::default(),
            send,
            receive,
            reading: None,
            asked_terms: false,
            note: None,
        }
    }

    /// The game folder mods go into.
    pub fn game(&self) -> Option<&Path> {
        self.config.game.as_deref().or_else(|| self.games.first().map(|g| g.0.as_path()))
    }

    fn accepted(&self) -> bool {
        self.config.porter_terms.as_deref() == Some(engine::PORTER_TERMS_VERSION)
    }

    /// Whether a converter is here and, for the porter, its terms are accepted. One never waits for the other.
    fn can_run(&self, e: Engine) -> bool {
        self.engines.has(e) && (e != Engine::Porter || self.accepted())
    }

    fn save(&mut self) {
        if let Err(e) = self.config.save() {
            self.note = Some(Err(format!("Settings weren't saved. {e}")));
        }
    }

    pub fn add(&mut self, files: Vec<PathBuf>) {
        for f in files {
            if let Some(i) = self.mods.iter().position(|m| m.path == f) {
                self.open = i;
                if self.busy.as_ref() != Some(&f) {
                    self.mods[i] = Mod::read(f);
                }
            } else {
                self.mods.push(Mod::read(f));
                self.open = self.mods.len() - 1;
            }
        }
    }

    /// Starts the next waiting mod, one at a time: both converters on it at once.
    fn start(&mut self, waker: &Waker) {
        if self.busy.is_some() {
            return;
        }
        let ready = Engine::ALL.map(|e| self.can_run(e));
        let next = self.mods.iter_mut().find_map(|m| {
            let id = m.info.as_ref().ok()?.id.clone();
            let waiting = ready.iter().zip(&m.states).any(|(ready, s)| *ready && matches!(s, State::Waiting));
            waiting.then_some((m, id))
        });
        let Some((m, id)) = next else { return };
        let mut jobs = Vec::new();
        for (i, e) in Engine::ALL.into_iter().enumerate() {
            if ready[i] && matches!(m.states[i], State::Waiting) {
                m.states[i] = State::Running { since: Instant::now(), line: String::new() };
                jobs.push((i, e));
            }
        }
        self.stop.store(false, Ordering::Relaxed);
        self.busy = Some(m.path.clone());
        let (jar, known, config, engines) = (m.path.clone(), m.folder.clone(), self.config.clone(), self.engines.clone());
        let (send, stop, waker) = (self.send.clone(), self.stop.clone(), waker.clone());
        std::thread::spawn(move || {
            let folder = known.map_or_else(|| engine::fresh_folder(&config.output, &id), Ok);
            let _ = send.send(Message::Folder(jar.clone(), folder.clone()));
            if let Ok(folder) = folder {
                std::thread::scope(|s| {
                    for (i, e) in jobs {
                        let (send, waker) = (send.clone(), waker.clone());
                        let (jar, folder, engines, stop, config) = (&jar, &folder, &engines, &stop, &config);
                        s.spawn(move || {
                            let line = |l: &str| {
                                let _ = send.send(Message::Line(jar.clone(), i, l.to_owned()));
                                waker.wake();
                            };
                            let job = engine::Job {
                                engines,
                                jar,
                                folder,
                                code_port: config.code_port,
                                accept_terms: config.porter_terms.is_some(),
                                stop,
                                on_line: &line,
                            };
                            let done = engine::convert(e, &job);
                            let _ = send.send(Message::Done(jar.clone(), i, Box::new(done)));
                            waker.wake();
                        });
                    }
                });
            }
            let _ = send.send(Message::Idle);
            waker.wake();
        });
    }

    fn receive(&mut self) {
        while let Ok(message) = self.receive.try_recv() {
            let of = |mods: &mut Vec<Mod>, p: &Path| mods.iter().position(|m| m.path == p);
            match message {
                Message::Folder(p, folder) => {
                    if let Some(i) = of(&mut self.mods, &p) {
                        match folder {
                            Ok(f) => self.mods[i].folder = Some(f),
                            Err(e) => {
                                self.mods[i].info = Err(format!("There's nowhere to save the result. {e}"));
                            }
                        }
                    }
                }
                Message::Line(p, e, text) => {
                    if let Some(i) = of(&mut self.mods, &p)
                        && let State::Running { line, .. } = &mut self.mods[i].states[e]
                        && !text.trim().is_empty()
                    {
                        *line = text;
                    }
                }
                Message::Done(p, e, o) => {
                    if let Some(i) = of(&mut self.mods, &p) {
                        self.mods[i].states[e] = State::Done(o);
                    }
                }
                Message::Idle => self.busy = None,
            }
        }
    }

    fn look_again(&mut self) {
        self.engines = Engines::find();
        self.games = horizon::games();
    }

    fn header(&mut self, ui: &mut Ui<'_>) {
        let t = ui.theme();
        ui.row().w_fill().px(20).py(12).gap(12).bg(t.surface).children(|ui| {
            mark(ui, 26.0);
            ui.heading("Modrusetta");
            ui.spacer();
            if self.games.is_empty() && self.config.game.is_none() {
                ui.icon(IconName::Info).text_color(t.warning);
                ui.text("Horizon's game folder wasn't found").muted();
                if ui.button("Choose…").small().clicked() {
                    ui.show_file_dialog("game", FileDialog::open_folder().title("Horizon's game folder (it holds options.txt)"));
                }
            } else {
                ui.text("Install into").muted();
                let mut choices: Vec<(PathBuf, String)> = self.games.clone();
                if let Some(g) = &self.config.game
                    && !choices.iter().any(|c| c.0 == *g)
                {
                    choices.push((g.clone(), g.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
                }
                let mut now = self.game().map(Path::to_owned).unwrap_or_default();
                if ui.select(&mut now, &choices).w(190).aria_label("Horizon instance").changed() {
                    self.config.game = Some(now);
                    self.save();
                }
            }
            if ui.button("Settings").icon(IconName::Settings).ghost().clicked() {
                self.look_again();
                ui.open_dialog("settings");
            }
        });
        ui.separator();
    }

    fn sidebar(&mut self, ui: &mut Ui<'_>) {
        let mut remove = None;
        ui.column().w(232).h_fill().p(12).gap(8).children(|ui| {
            if ui.button("Add mods…").icon(IconName::Plus).w_fill().clicked() {
                pick(ui);
            }
            let mut open = self.open;
            ui.scroll().fill().gap(2).children(|ui| {
                for (i, m) in self.mods.iter().enumerate() {
                    let running = m.states.iter().any(|s| matches!(s, State::Running { .. }));
                    let (icon, badge) = match (&m.info, running, m.best()) {
                        (Err(_), ..) => (IconName::Close, "can't use"),
                        (_, true, _) => (IconName::Refresh, "converting"),
                        (_, _, Some(Verdict::Ready | Verdict::Partly)) => (IconName::Check, "try it"),
                        (_, _, Some(Verdict::CodeOnly)) => (IconName::FileCode, "code only"),
                        (_, _, Some(_)) => (IconName::Close, "failed"),
                        _ => (IconName::File, "waiting"),
                    };
                    ui.key(&m.path, |ui| {
                        ui.sidebar_item(&mut open, i, m.title()).icon(icon).badge(badge);
                    });
                }
            });
            if open != self.open {
                self.open = open;
                self.note = None;
            }
            if self.busy.is_none() && !self.mods.is_empty() && ui.button("Remove from list").ghost().small().clicked() {
                remove = Some(self.open);
            }
        });
        if let Some(i) = remove {
            self.mods.remove(i);
            self.open = i.min(self.mods.len().saturating_sub(1));
            self.note = None;
        }
    }
}

fn pick(ui: &mut Ui<'_>) {
    ui.show_file_dialog("mods", FileDialog::open_files().title("Fabric mods").filter("Fabric mods", &["jar"]));
}

/// Three lines of different scripts on a slab.
fn mark(ui: &mut Ui<'_>, size: f32) {
    ui.canvas(size, size).paint(|p| {
        let u = p.size().0 / 26.0;
        let (rust, pale) = (p.theme().accent, p.theme().muted_foreground);
        p.rounded(cpui::Rect::new(0.0, 0.0, 26.0 * u, 26.0 * u), 4.0 * u, p.theme().muted);
        for (y, color, marks) in [(6.0, rust, [3.0, 8.0, 5.0]), (12.0, pale, [6.0, 3.0, 7.0]), (18.0, pale, [4.0, 6.0, 6.0])] {
            let mut x = 4.0;
            for w in marks {
                p.rounded(cpui::Rect::new(x * u, y * u, w * u, 2.4 * u), 1.0 * u, color);
                x += w + 1.0;
            }
        }
    });
}

fn hint(ui: &mut Ui<'_>, hovering: bool) {
    let t = ui.theme();
    ui.column().fill().p(28).children(|ui| {
        let edge = if hovering { t.accent } else { t.border_strong };
        let fill = if hovering { t.background.mix(t.accent, 0.10) } else { t.background };
        ui.column().fill().center().gap(14).bg(fill).border(1.5, edge).border_dashed().rounded(8).children(|ui| {
            mark(ui, 64.0);
            ui.title(if hovering { "Drop to convert" } else { "Drop Fabric mods here" });
            ui.column().max_w(460).items_center().gap(4).children(|ui| {
                ui.text("Two converters read each .jar. You see what each one gets across, and install what Horizon can load.")
                    .muted()
                    .text_align(Align::Center);
            });
            if ui.button("Choose .jar files…").primary().large().clicked() {
                pick(ui);
            }
        });
    });
}

/// Text wrapped by hand for a terminal, as whole paragraphs: indented lines carry on the one above.
fn unwrap(text: &str) -> String {
    text.trim_end().lines().fold(String::new(), |mut out, l| {
        if l.starts_with("   ") {
            out.push(' ');
        } else if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(l.trim());
        out
    })
}

fn open_path(target: &std::ffi::OsStr) -> Result<(), String> {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program).arg(target).spawn().map(drop).map_err(|e| format!("{program}: {e}"))
}

fn verdict(ui: &mut Ui<'_>, v: Verdict) {
    match v {
        Verdict::Ready => drop(ui.badge("Ready to try").success().response()),
        Verdict::Partly => drop(ui.badge("Partly converted").success().response()),
        Verdict::CodeOnly => drop(ui.badge("Code only").warning().response()),
        Verdict::Refused => drop(ui.badge("Licence says no").warning().response()),
        Verdict::Failed => drop(ui.badge("Failed").danger().response()),
    }
}

impl Modrusetta {
    /// The mod itself: the stone's first register.
    fn original(&self, ui: &mut Ui<'_>, m: &Mod, info: &jar::ModInfo) {
        register(ui, "Fabric", "The original", |ui| {
            ui.row().w_fill().gap(10).items_baseline().children(|ui| {
                ui.title(&info.name).truncate();
                ui.text(&info.version).muted();
            });
            if !info.description.is_empty() {
                let short: String = info.description.chars().take(220).collect();
                ui.text(short).muted();
            }
            ui.flow().w_fill().gap(18).children(|ui| {
                let or = |s: &str, none: &str| {
                    if s.is_empty() { none.to_owned() } else { s.to_owned() }
                };
                for (name, value) in [
                    ("Minecraft", or(&info.minecraft, "not stated")),
                    ("Licence", or(&info.license, "not stated")),
                    ("Java classes", info.classes.to_string()),
                ] {
                    ui.row().gap(6).children(|ui| {
                        ui.text(name).muted();
                        ui.text(value);
                    });
                }
            });
            if info.all_rights_reserved() {
                let warning = ui.theme().warning;
                ui.text("All rights reserved: keep any conversion to yourself, and ask the author before sharing it.").text_color(warning);
            }
            let _ = m;
        });
    }

    fn converter(&self, ui: &mut Ui<'_>, m: &Mod, i: usize, act: &mut Option<Act>) {
        let e = Engine::ALL[i];
        let what = match e {
            Engine::Porter => "Content, plus a Rust project",
            Engine::Translator => "Java code into Rust",
        };
        register(ui, e.name(), what, |ui| match &m.states[i] {
            State::Waiting if !self.engines.has(e) => {
                ui.text(match e {
                    Engine::Translator => "Not installed. It's a separate free program with its own installer. Install it, then come back and press Check again.",
                    Engine::Porter => "Its program is missing from Modrusetta's folder. Install Modrusetta again.",
                });
                if e == Engine::Translator {
                    ui.row().gap(8).children(|ui| {
                        if ui.button("Open download page").icon(IconName::ExternalLink).outline().clicked() {
                            *act = Some(Act::Web(engine::TRANSLATOR_PAGE));
                        }
                        if ui.button("Check again").ghost().clicked() {
                            *act = Some(Act::Look);
                        }
                    });
                }
            }
            State::Waiting => {
                let ready = self.can_run(e);
                ui.text(if ready { "Waiting its turn." } else { "It converts once you accept its terms." }).muted();
                if !ready && ui.button("Read the terms").outline().small().clicked() {
                    *act = Some(Act::Terms);
                }
            }
            State::Running { since, line } => {
                ui.row().w_fill().gap(10).children(|ui| {
                    ui.spinner();
                    ui.text(format_args!("Converting, {} s", since.elapsed().as_secs()));
                    ui.spacer();
                    if ui.button("Stop").small().ghost().clicked() {
                        *act = Some(Act::Stop);
                    }
                });
                ui.text(line).mono().text_sm().muted().truncate();
                ui.request_repaint_after(std::time::Duration::from_secs(1));
            }
            State::Done(o) => self.outcome(ui, i, o, act),
        });
    }

    fn outcome(&self, ui: &mut Ui<'_>, i: usize, o: &Outcome, act: &mut Option<Act>) {
        ui.row().w_fill().gap(10).children(|ui| {
            verdict(ui, o.verdict);
            ui.text(format_args!("{:.1} s", o.seconds)).text_sm().muted();
        });
        ui.text(&o.headline);
        if !o.carried.is_empty() {
            ui.flow().w_fill().gap_x(20).gap_y(4).children(|ui| {
                for (n, what) in &o.carried {
                    ui.row().gap(6).items_baseline().children(|ui| {
                        ui.heading(n);
                        ui.text(what).muted();
                    });
                }
            });
        }
        if !o.missing.is_empty() {
            ui.column().w_fill().gap(3).children(|ui| {
                ui.text("Didn't come across").muted();
                for m in o.missing.iter().take(4) {
                    ui.row().w_fill().gap(8).items_start().children(|ui| {
                        ui.text("–").muted();
                        ui.text(m);
                    });
                }
                if o.missing.len() > 4 {
                    ui.text(format_args!("and {} more, listed in the report", o.missing.len() - 4)).muted();
                }
            });
        }
        ui.row().w_fill().gap(8).pt(4).children(|ui| {
            if let (Some((id, file)), Some(game)) = (&o.package, self.game()) {
                if horizon::installed(game, id, file) {
                    let success = ui.theme().success;
                    ui.icon(IconName::Check).text_color(success);
                    ui.text("Installed");
                    if ui.button("Remove from Horizon").outline().clicked() {
                        *act = Some(Act::Remove(id.clone()));
                    }
                } else if ui.button("Install in Horizon").primary().clicked() {
                    *act = Some(Act::Install(id.clone(), file.clone()));
                }
            }
            if !o.report.is_empty() && ui.button("Report").outline().clicked() {
                *act = Some(Act::Read(i, false));
            }
            if !o.log.is_empty() && ui.button("Log").outline().clicked() {
                *act = Some(Act::Read(i, true));
            }
            if let Some(f) = &o.folder
                && ui.button("Open folder").ghost().clicked()
            {
                *act = Some(Act::Open(f.clone()));
            }
        });
    }

    fn stone(&mut self, ui: &mut Ui<'_>) {
        let Some(m) = self.mods.get(self.open) else {
            return;
        };
        let t = ui.theme();
        let mut act = None;
        ui.scroll().fill().p(20).gap(14).children(|ui| {
            match &self.note {
                Some(Ok(text)) => drop(ui.alert(text).success().response()),
                Some(Err(text)) => drop(ui.alert(text).danger().response()),
                None => {}
            }
            match &m.info {
                Err(why) => {
                    ui.title(m.title());
                    ui.text(why);
                }
                Ok(info) => {
                    ui.column().w_fill().bg(t.surface).border(1, t.border).rounded(8).children(|ui| {
                        self.original(ui, m, info);
                        for i in 0..Engine::ALL.len() {
                            ui.separator();
                            self.converter(ui, m, i, &mut act);
                        }
                    });
                }
            }
        });
        if let Some(act) = act {
            self.act(ui, act);
        }
    }

    fn act(&mut self, ui: &mut Ui<'_>, act: Act) {
        let game = self.game().map(Path::to_owned);
        match act {
            Act::Install(id, file) => {
                if let Some(g) = game {
                    self.note = Some(
                        horizon::install(&g, &id, &file)
                            .map(|()| "Installed and turned on. Restart Horizon to load it, and try it in a new world first.".into()),
                    );
                }
            }
            Act::Remove(id) => {
                if let Some(g) = game {
                    self.note = Some(horizon::remove(&g, &id).map(|()| "Removed from Horizon. Restart it for the change to show.".into()));
                }
            }
            Act::Read(i, log) => {
                self.reading = Some((i, log));
                ui.open_dialog("report");
            }
            Act::Open(p) => self.note = open_path(p.as_os_str()).err().map(Err),
            Act::Web(url) => self.note = open_path(url.as_ref()).err().map(Err),
            Act::Look => self.look_again(),
            Act::Stop => self.stop.store(true, Ordering::Relaxed),
            Act::Terms => ui.open_dialog("terms"),
        }
    }

    fn report(&mut self, ui: &mut Ui<'_>) {
        let Some((i, log)) = self.reading else { return };
        let Some(State::Done(o)) = self.mods.get(self.open).map(|m| &m.states[i]) else {
            return;
        };
        let title = format!("{} {}", o.engine.name(), if log { "log" } else { "report" });
        // A long report is cut here, not in its file.
        let text = if log { &o.log } else { &o.report };
        let end = text.char_indices().nth(60_000).map_or(text.len(), |c| c.0);
        ui.sheet("report").title(title).size(720).children(|ui| {
            ui.scroll().fill().children(|ui| {
                ui.text(&text[..end]).mono().text_sm().selectable();
                if end < text.len() {
                    ui.text("The rest is in the result's folder.").muted();
                }
            });
            ui.row().w_fill().gap(8).justify_end().children(|ui| {
                if ui.button("Copy").outline().clicked() {
                    ui.copy_text(text);
                }
                if ui.button("Close").primary().clicked() {
                    ui.close_dialog("report");
                }
            });
        });
    }

    fn terms(&mut self, ui: &mut Ui<'_>) {
        let mut accept = false;
        ui.dialog("terms").title("horizon-mod-porter's terms").children(|ui| {
            ui.text("It's a separate project, and asks everyone who uses it to accept these once.");
            ui.scroll().w_fill().max_h(300).p(12).bg_muted().rounded_md().children(|ui| {
                ui.text(unwrap(engine::PORTER_TERMS)).text_sm().selectable();
            });
            ui.text("Point 2 is about routes you add to the porter's own source table. Modrusetta doesn't ship or change that table, so converting here adds none.").muted();
            ui.row().w_fill().gap(8).justify_end().children(|ui| {
                if ui.button("Not now").outline().clicked() {
                    ui.close_dialog("terms");
                }
                if ui.button("Accept and convert").primary().clicked() {
                    accept = true;
                    ui.close_dialog("terms");
                }
            });
        });
        if accept {
            self.config.porter_terms = Some(engine::PORTER_TERMS_VERSION.into());
            self.save();
        }
    }

    fn settings(&mut self, ui: &mut Ui<'_>) {
        let mut save = false;
        let mut act = None;
        let game = self.game().map(|g| g.display().to_string());
        ui.dialog("settings").title("Settings").children(|ui| {
            let folder = |ui: &mut Ui<'_>, name: &str, about: &str, now: &str, key: &'static str, title: &str| {
                ui.column().w_fill().gap(4).children(|ui| {
                    ui.text(name);
                    ui.text(about).text_sm().muted();
                    ui.row().w_fill().gap(8).children(|ui| {
                        ui.text(now).mono().text_sm().truncate();
                        ui.spacer();
                        if ui.button("Change…").aria_label(format_args!("Change {name}")).small().clicked() {
                            ui.show_file_dialog(key, FileDialog::open_folder().title(title));
                        }
                    });
                });
            };
            folder(ui, "Horizon game folder", "The one that holds options.txt. Mods are installed here.", game.as_deref().unwrap_or("Not found"), "game", "Horizon's game folder");
            folder(ui, "Converted mods", "Every conversion is kept in its own folder here.", &self.config.output.display().to_string(), "output", "Folder for converted mods");
            ui.separator();
            ui.column().w_fill().gap(4).children(|ui| {
                save |= ui.switch(&mut self.config.code_port, "Convert the Java code too").changed();
                ui.text("Adds a Rust project with the mod's code partly translated, for finishing the port by hand. Turn it off to convert content only, which is faster.").text_sm().muted();
            });
            ui.separator();
            ui.column().w_fill().gap(6).children(|ui| {
                ui.text("Converters");
                for (e, url) in [(Engine::Porter, engine::PORTER_PAGE), (Engine::Translator, engine::TRANSLATOR_PAGE)] {
                    ui.row().w_fill().gap(8).children(|ui| {
                        ui.text(e.name());
                        ui.text(if self.engines.has(e) { "installed" } else { "not installed" }).muted();
                        ui.spacer();
                        if ui.button("Website").aria_label(format_args!("{} website", e.name())).icon(IconName::ExternalLink).ghost().small().clicked() {
                            act = Some(Act::Web(url));
                        }
                    });
                }
            });
            ui.row().w_fill().justify_end().children(|ui| {
                if ui.button("Done").primary().clicked() {
                    ui.close_dialog("settings");
                }
            });
        });
        if save {
            self.save();
        }
        if let Some(a) = act {
            self.act(ui, a);
        }
    }

    fn picked(&mut self, ui: &mut Ui<'_>) {
        let files = ui.file_dialog_result("mods").map(<[_]>::to_vec).unwrap_or_default();
        let dropped = ui.dropped_files().to_vec();
        if !files.is_empty() || !dropped.is_empty() {
            self.note = None;
            self.add(files);
            self.add(dropped);
        }
        let one = |r: Option<&[PathBuf]>| r.and_then(|p| p.first()).cloned();
        if let Some(p) = one(ui.file_dialog_result("game")) {
            self.config.game = Some(p);
            self.save();
        }
        if let Some(p) = one(ui.file_dialog_result("output")) {
            self.config.output = p;
            self.save();
        }
    }
}

enum Act {
    Install(String, PathBuf),
    Remove(String),
    Read(usize, bool),
    Open(PathBuf),
    Web(&'static str),
    Look,
    Stop,
    Terms,
}

/// One of the stone's bands: whose reading it is on the left, the reading on the right.
fn register(ui: &mut Ui<'_>, name: &str, about: &str, reading: impl FnOnce(&mut Ui<'_>)) {
    ui.row().w_fill().items_start().p(20).gap(24).children(|ui| {
        ui.column().w(172).gap(2).children(|ui| {
            ui.text(name).font_bold();
            ui.text(about).text_sm().muted();
        });
        ui.column().w_fill().gap(10).children(reading);
    });
}

impl App for Modrusetta {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.picked(ui);
        self.receive();
        let waiting = self.mods.iter().any(|m| m.info.is_ok());
        if waiting && self.engines.porter.is_some() && !self.accepted() && !self.asked_terms {
            self.asked_terms = true;
            ui.open_dialog("terms");
        }
        let waker = ui.waker();
        self.start(&waker);
        self.header(ui);
        let hovering = ui.files_hovering();
        if self.mods.is_empty() || hovering {
            hint(ui, hovering);
        } else {
            ui.row().fill().items_stretch().children(|ui| {
                self.sidebar(ui);
                ui.vertical_separator();
                self.stone(ui);
            });
        }
        self.report(ui);
        self.terms(ui);
        self.settings(ui);
    }
}
