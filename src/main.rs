#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use modrusetta::{engine, run, ui};

/// `modrusetta --convert <mod.jar> <folder> [--accept-porter-terms]`: both converters without the window, for tests.
fn convert(args: &[String]) -> i32 {
    let [jar, output, rest @ ..] = args else {
        eprintln!("modrusetta --convert <mod.jar> <folder> [--accept-porter-terms]");
        return 2;
    };
    let output = std::path::absolute(output).unwrap_or_else(|_| output.into());
    let jar = std::path::absolute(jar).unwrap_or_else(|_| jar.into());
    let mut text = String::new();
    let mut good = false;
    let engines = engine::Engines::find();
    match modrusetta::jar::read(&jar).and_then(|info| Ok((engine::fresh_folder(&output, &info.id)?, info))) {
        Err(e) => text += &format!("{}: {e}\n", jar.display()),
        Ok((folder, info)) => {
            text += &format!("{} {} ({})\n", info.name, info.version, info.license);
            for e in engine::Engine::ALL {
                let o = engine::convert(
                    e,
                    &engine::Job {
                        engines: &engines,
                        jar: &jar,
                        folder: &folder,
                        code_port: true,
                        accept_terms: rest.iter().any(|a| a == "--accept-porter-terms"),
                        stop: &run::Stop::default(),
                        on_line: &|_| {},
                    },
                );
                text += &format!("{}: {:?} in {:.1} s. {}\n", e.name(), o.verdict, o.seconds, o.headline);
                for (n, what) in &o.carried {
                    text += &format!("  {n} {what}\n");
                }
                for m in &o.missing {
                    text += &format!("  missing: {m}\n");
                }
                if o.verdict == engine::Verdict::Failed {
                    text += &o.log;
                }
                if let Some((id, p)) = &o.package {
                    good = true;
                    text += &format!("  {id}: {}\n", p.display());
                }
            }
        }
    }
    print!("{text}");
    // A windowed program on Windows has no console to print to.
    let _ = std::fs::create_dir_all(&output);
    let _ = std::fs::write(output.join("result.txt"), text);
    i32::from(!good)
}

fn main() -> Result<(), cpui::Error> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--convert") {
        std::process::exit(convert(&args[1..]));
    }
    // Files dropped on the program's icon, or opened with it.
    let files = args.into_iter().filter(|a| !a.starts_with('-')).map(Into::into).collect();
    cpui::run(ui::options(), ui::Modrusetta::new(files))
}
