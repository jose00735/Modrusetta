//! Runs a converter as its own process: output streamed line by line, no console window, can be stopped.
use std::{
    io::{BufRead, BufReader, Read},
    path::Path,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

pub struct Finished {
    pub code: Option<i32>,
    pub log: String,
    pub stopped: Option<&'static str>,
}

/// Set to stop a running conversion.
pub type Stop = Arc<AtomicBool>;

/// `cmd` without the console window Windows would flash up for a command line program.
pub fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

fn pump(from: impl Read + Send + 'static, to: mpsc::Sender<String>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut from = BufReader::new(from);
        let mut line = Vec::new();
        while matches!(from.read_until(b'\n', &mut line), Ok(n) if n > 0) {
            let text = String::from_utf8_lossy(&line).trim_end().to_owned();
            line.clear();
            if to.send(text).is_err() {
                return;
            }
        }
    })
}

pub fn run(cmd: &mut Command, dir: &Path, limit: Duration, stop: &Stop, on_line: &dyn Fn(&str)) -> Result<Finished, String> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    let mut child = quiet(cmd)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{program} didn't start: {e}"))?;
    let (send, lines) = mpsc::channel();
    let readers = [child.stdout.take().map(|o| pump(o, send.clone())), child.stderr.take().map(|e| pump(e, send))];
    let (started, mut log, mut stopped) = (Instant::now(), String::new(), None);
    loop {
        match lines.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                on_line(&line);
                log.push_str(&line);
                log.push('\n');
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            // Both pipes closed: the program is done.
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if stop.load(Ordering::Relaxed) {
            stopped = Some("Stopped.");
        } else if started.elapsed() > limit {
            stopped = Some("Took too long, so it was stopped.");
        }
        if stopped.is_some() {
            let _ = child.kill();
            break;
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if stopped.is_none() {
        for r in readers.into_iter().flatten() {
            let _ = r.join();
        }
    }
    Ok(Finished { code: status.code(), log, stopped })
}
