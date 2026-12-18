use crate::catalog::RunnerProfile;
use crate::config::Config;
use crate::state::AppState;
use crate::util;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tokio::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn kill_tree(pid: u32) {
    let _ = std::process::Command::new("taskkill")
        .args(["/F", "/T", "/PID", &pid.to_string()])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn process_alive(pid: u32) -> bool {
    let out = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match out {
        Ok(o) => String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()),
        Err(_) => false,
    }
}

fn is_script(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
        .unwrap_or(false)
}

/// Fills the argument template. `{console}` is the preset name runners like
/// VODKA expect on the command line (`series-s` / `series-x`).
fn expand_args(p: &RunnerProfile, cfg: &Config) -> Vec<String> {
    let console = if cfg.console_mode.eq_ignore_ascii_case("s") {
        "series-s"
    } else {
        "series-x"
    };
    let mut template = p.launch.args.clone();
    template = template
        .replace("{game_exe}", &cfg.game_exe)
        .replace("{game_dir}", &cfg.game_dir)
        .replace("{console}", console);
    if !cfg.extra_args.trim().is_empty() {
        template.push(' ');
        template.push_str(&cfg.extra_args);
    }
    util::split_args(&template)
}

/// VODKA ships its own GUI launcher. Starting it lets the user use its
/// settings, runtime installer and Play button; packages without it fall
/// back to the direct `vodka.exe run` path.
pub fn own_launcher(p: &RunnerProfile, dir: &Path) -> bool {
    p.id == "vodka" && dir.join("vodka-launcher.exe").is_file()
}

/// Packages like larp read their game folder from game-dir.txt: the
/// `series-*.cmd` wrappers do, and so do exe launchers flagged with
/// `gameDirFile` (larp-more-better's `larp-launcher.exe --play` resolves the
/// title from it).
fn writes_game_dir(p: &RunnerProfile, exe: &Path) -> bool {
    is_script(exe) || p.launch.game_dir_file
}

/// Points an exe-entry fork at the console preset the user chose. Returns true
/// when `options.ini` was written; `.cmd` entries take the console on their
/// command line and are left alone.
pub fn write_console(dir: &Path, p: &RunnerProfile, console_mode: &str) -> bool {
    if !p.launch.console_ini {
        return false;
    }
    let options = dir.join("options.ini");
    if !options.is_file() {
        return false;
    }
    let value = if console_mode.eq_ignore_ascii_case("s") {
        "series-s"
    } else {
        "series-x"
    };
    let Ok(text) = std::fs::read_to_string(&options) else {
        return false;
    };
    let (next, _) = crate::util::set_ini_value(&text, "console", value);
    next != text && crate::util::atomic_write(&options, next.as_bytes()).is_ok()
}

fn launch_entry(p: &RunnerProfile, cfg: &Config, dir: &Path) -> (String, bool) {
    if own_launcher(p, dir) {
        return ("vodka-launcher.exe".to_string(), true);
    }
    (p.entry_point(&cfg.console_mode).to_string(), false)
}

pub async fn launch(
    app: &AppHandle,
    st: &AppState,
    p: &RunnerProfile,
    cfg: &Config,
) -> Result<u32, String> {
    if let Some(pid) = st.pid_of(&p.id) {
        if process_alive(pid) {
            return Err(format!("{} is already running (PID {pid}).", p.name));
        }
        st.set_pid(&p.id, None);
    }
    if st.is_busy(&p.id) {
        return Err("Wait for the current install/build to finish first.".to_string());
    }

    // Once the 7952987A store is shared, two writers mean interleaved saves.
    if crate::shared::linked(st) {
        for other in crate::shared::FAMILY {
            if other == p.id {
                continue;
            }
            if let Some(pid) = st.pid_of(other) {
                if process_alive(pid) {
                    return Err(format!(
                        "{other} is still running. Both runners share one save store now — stop it before starting {}.",
                        p.name
                    ));
                }
            }
        }
        if let Some(image) = crate::shared::running_image() {
            return Err(format!(
                "{image} is already running. Both runners share one save store now — close it first."
            ));
        }
    }

    let dir = st.install_dir(&p.id);
    let (entry, own_launcher) = launch_entry(p, cfg, &dir);
    if entry.is_empty() {
        return Err(format!("{} has no entry point configured.", p.name));
    }
    let exe = dir.join(&entry);
    if !exe.exists() {
        return Err(format!(
            "{} is not installed yet ({} is missing). Click Install first.",
            p.name, entry
        ));
    }
    // A fork like VODKA ships an empty zip and fetches its D3D12/DLSS/SDL3
    // runtimes on demand; starting without them crashes inside the title.
    // Its own launcher is where those runtimes get installed, so it opens
    // even when they are still missing.
    if !own_launcher && !p.runtimes.requires.is_empty() {
        let missing: Vec<&str> = p
            .runtimes
            .requires
            .iter()
            .map(String::as_str)
            .filter(|file| !dir.join(file).is_file())
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "{} is missing its runtime files ({}). Open this runner's menu → Install runtimes, then play.",
                p.name,
                missing.join(", ")
            ));
        }
    }

    // A fork that refuses links cannot start with a linked save folder: its own
    // launcher fails on any reparse point inside its install. Replace an earlier
    // build's junction with a real copy before starting it.
    if let Err(e) = crate::shared::heal_link(&dir, &p.id) {
        st.emit_log(
            app,
            &p.id,
            &format!("warning: could not replace the linked save folder: {e}"),
            "launcher",
        );
    }

    if !cfg.game_dir.is_empty() && !Path::new(&cfg.game_dir).is_dir() {
        return Err(format!("Game folder not found: {}", cfg.game_dir));
    }
    if !cfg.game_exe.is_empty() && !Path::new(&cfg.game_exe).is_file() {
        return Err(format!("Game executable not found: {}", cfg.game_exe));
    }

    // Packages like larp read their game folder from game-dir.txt. Writing it here
    // means the user never has to run configure.cmd.
    if writes_game_dir(p, &exe) && !cfg.game_dir.is_empty() {
        let marker = dir.join("game-dir.txt");
        let value = cfg.game_dir.trim_end_matches(['\\', '/']);
        // A normal text file: UTF-8, no BOM, one line. larp reads the first line.
        if let Err(e) = std::fs::write(&marker, format!("{value}\r\n")) {
            st.emit_log(app, &p.id, &format!("Could not write game-dir.txt: {e}"), "launcher");
        }
    }

    // An exe-entry fork (larp-more-better) takes the console preset from
    // options.ini: write the user's Series S/X choice before every start.
    if write_console(&dir, p, &cfg.console_mode) {
        st.emit_log(
            app,
            &p.id,
            &format!(
                "options.ini: console = series-{}",
                if cfg.console_mode.eq_ignore_ascii_case("s") {
                    "s"
                } else {
                    "x"
                }
            ),
            "launcher",
        );
    }

    // The GUI launcher takes no command line; it starts the title itself.
    let args = if own_launcher {
        Vec::new()
    } else {
        expand_args(p, cfg)
    };

    let script = is_script(&exe);
    let mut cmd = if script {
        let mut c = Command::new("cmd.exe");
        c.arg("/C").arg(&exe);
        c
    } else {
        Command::new(&exe)
    };

    let log_path = st.logs_dir().join(format!("game-{}.log", p.id));
    if let Some(parent) = log_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // Redirect straight to a file. A pipe would let a slow UI reader block the
    // game's own logging threads once the small pipe buffer fills up.
    let out = std::fs::File::create(&log_path).map_err(|e| format!("create log: {e}"))?;
    let err = out.try_clone().map_err(|e| e.to_string())?;

    cmd.args(&args)
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .creation_flags(CREATE_NO_WINDOW);

    for row in &p.env {
        cmd.env(&row.name, &row.value);
    }
    for row in &cfg.env_overrides {
        cmd.env(&row.name, &row.value);
    }
    if !cfg.game_dir.is_empty() {
        cmd.env("LARP_GAME_DIR", &cfg.game_dir);
    }
    // Portable forks read their folders from the environment, so point them at
    // the install: that keeps their caches on the runner's drive instead of
    // %LOCALAPPDATA% on C:.
    let portable = match p.id.as_str() {
        "vodka" => Some(vec![("LARP_DATA_DIR", "data"), ("LARP_CACHE_DIR", "cache")]),
        // Without LARP_CACHE_DIR larp-more-better picks the shared
        // %LOCALAPPDATA%\larp-epoch3-frontier\cache-v06 (frontier/v06.rs:214),
        // which is several gigabytes on the system drive.
        "larp-more-better" => Some(vec![("LARP_CACHE_DIR", "cache-v06")]),
        _ => None,
    };
    if let Some(pairs) = portable {
        for (name, sub) in pairs {
            let path = dir.join(sub);
            let overridden = cfg
                .env_overrides
                .iter()
                .chain(p.env.iter())
                .any(|row| row.name.eq_ignore_ascii_case(name));
            if overridden {
                continue;
            }
            // Create the folder before pointing the runner at it. A VODKA with
            // no `cache\` beside it silently falls back to
            // %LOCALAPPDATA%\larp\cache, which is how the system drive grew.
            if std::fs::create_dir_all(&path).is_ok() {
                cmd.env(name, &path);
            }
        }
    }

    if crate::shared::linked(st) {
        match crate::shared::backup_saves(st) {
            Ok(path) => st.emit_log(
                app,
                &p.id,
                &format!("Saves snapshotted at {}", path.display()),
                "launcher",
            ),
            Err(error) => st.emit_log(
                app,
                &p.id,
                &format!("warning: could not snapshot saves: {error}"),
                "launcher",
            ),
        }
    }

    st.emit_log(app, &p.id, &format!("Starting {}", exe.display()), "launcher");
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", exe.display()))?;
    let pid = child.id().ok_or("The runner did not report a process id.")?;
    let launched_at = std::time::SystemTime::now();

    st.set_pid(&p.id, Some(pid));
    st.announce(app, &p.id, "running");
    st.emit_log(app, &p.id, &format!("Runner started (PID {pid})."), "launcher");
    st.launcher_log(&format!("launch {} pid={pid} entry={entry}", p.id));

    let app = app.clone();
    let id = p.id.clone();
    let runner_name = p.name.clone();
    tokio::spawn(async move {
        let mut position: u64 = 0;
        let mut carry = String::new();
        loop {
            tokio::select! {
                status = child.wait() => {
                    tail(&app, &id, &log_path, &mut position, &mut carry, true);
                    let code = status.map(|s| s.code().unwrap_or(-1)).unwrap_or(-1);
                    if let Some(st) = app.try_state::<AppState>() {
                        st.set_pid(&id, None);
                        st.emit_log(
                            &app,
                            &id,
                            &format!("Runner exited with code {code} (0x{:08X}).", code as u32),
                            "launcher",
                        );
                        // A deliberate Stop is not a crash.
                        if code != 0 && !st.take_stopped(&id) {
                            // The package writes the game's real output to logs\play.log.
                            // Ignore a stale file from an earlier run: it would report
                            // yesterday's failure against today's exit code.
                            let package_log = st.install_dir(&id).join("logs").join("play.log");
                            let fresh = std::fs::metadata(&package_log)
                                .and_then(|meta| meta.modified())
                                .map(|modified| {
                                    modified
                                        + Duration::from_secs(5)
                                        >= launched_at
                                })
                                .unwrap_or(false);
                            let mut log_tail = if fresh {
                                crate::crash::read_tail(&package_log, 120)
                            } else {
                                Vec::new()
                            };
                            if log_tail.is_empty() {
                                log_tail = crate::crash::read_tail(&log_path, 120);
                            }
                            let mut report = crate::crash::analyze(&id, &runner_name, code as i64, log_tail);
                            if let Some(path) = crate::crash::write_report(&st, &mut report) {
                                report.report_path = path;
                            }
                            st.launcher_log(&format!(
                                "crash id={id} code={} title={}",
                                report.code_hex, report.title
                            ));
                            st.emit_log(&app, &id, &format!("Crash: {}", report.title), "launcher");
                            let _ = app.emit("crash", report);
                        }
                        st.announce(&app, &id, "idle");
                    }
                    break;
                }
                _ = tokio::time::sleep(Duration::from_millis(140)) => {
                    tail(&app, &id, &log_path, &mut position, &mut carry, false);
                }
            }
        }
    });

    Ok(pid)
}

fn tail(
    app: &AppHandle,
    id: &str,
    path: &Path,
    position: &mut u64,
    carry: &mut String,
    flush: bool,
) {
    let Ok(mut file) = std::fs::File::open(path) else {
        return;
    };
    if file.seek(SeekFrom::Start(*position)).is_err() {
        return;
    }
    let mut buf = Vec::new();
    if file.read_to_end(&mut buf).is_err() || buf.is_empty() {
        return;
    }
    *position += buf.len() as u64;
    carry.push_str(&String::from_utf8_lossy(&buf));

    let mut lines: Vec<String> = Vec::new();
    while let Some(idx) = carry.find('\n') {
        let line: String = carry.drain(..=idx).collect();
        let trimmed = line.trim_end().to_string();
        if !trimmed.is_empty() {
            lines.push(trimmed);
        }
    }
    if flush && !carry.trim().is_empty() {
        lines.push(carry.trim().to_string());
        carry.clear();
    }
    if lines.is_empty() {
        return;
    }
    if let Some(st) = app.try_state::<AppState>() {
        for line in lines {
            st.emit_log(app, id, &line, "game");
        }
    }
}

pub fn stop(st: &AppState, id: &str) -> Result<(), String> {
    let pid = st.pid_of(id).ok_or("The runner is not running.")?;
    st.mark_stopped(id);
    kill_tree(pid);
    st.set_pid(id, None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog;

    fn vodka() -> RunnerProfile {
        catalog::profiles()
            .into_iter()
            .find(|p| p.id == "vodka")
            .expect("vodka profile")
    }

    #[test]
    fn exe_entry_runners_get_the_console_from_options_ini() {
        let dir = std::env::temp_dir().join(format!("ll-console-ini-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("options.ini"), "frame_rate = menu\r\n").unwrap();

        // larp-more-better reads the console from options.ini because Play is an exe.
        let more = catalog::profiles()
            .into_iter()
            .find(|p| p.id == "larp-more-better")
            .unwrap();
        assert!(more.launch.console_ini);
        assert!(write_console(&dir, &more, "s"));
        assert!(std::fs::read_to_string(dir.join("options.ini"))
            .unwrap()
            .contains("console = series-s"));
        // Flipping back is a rewrite, not an append.
        assert!(write_console(&dir, &more, "x"));
        let text = std::fs::read_to_string(dir.join("options.ini")).unwrap();
        assert!(text.contains("console = series-x"));
        assert_eq!(text.matches("console =").count(), 1);

        // The .cmd-entry forks take the console on their command line; untouched.
        let larp = catalog::profiles()
            .into_iter()
            .find(|p| p.id == "larp-nvidia")
            .unwrap();
        assert!(!write_console(&dir, &larp, "s"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vodka_prefers_its_own_launcher_when_present() {
        let dir = std::env::temp_dir().join(format!("ll-vodka-launcher-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("vodka-launcher.exe"), b"x").unwrap();

        let (entry, delegated) = launch_entry(&vodka(), &Config::default(), &dir);
        assert_eq!(entry, "vodka-launcher.exe");
        assert!(delegated);

        // Packages without the GUI fall back to the CLI entry point.
        std::fs::remove_file(dir.join("vodka-launcher.exe")).unwrap();
        let (entry, delegated) = launch_entry(&vodka(), &Config::default(), &dir);
        assert_eq!(entry, "vodka.exe");
        assert!(!delegated);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn game_dir_txt_is_written_for_launchers_that_read_it() {
        let more = catalog::profiles()
            .into_iter()
            .find(|p| p.id == "larp-more-better")
            .expect("larp-more-better profile");
        // Its Play entry is larp-launcher.exe --play, which resolves the title
        // from game-dir.txt, so the file has to be written for an exe entry.
        assert!(writes_game_dir(&more, Path::new("larp-launcher.exe")));

        // Revictory takes the game on its command line and gets no file.
        let victory = catalog::profiles()
            .into_iter()
            .find(|p| p.id == "revictory")
            .expect("revictory profile");
        assert!(!writes_game_dir(&victory, Path::new("victory.exe")));
        // The series-*.cmd wrappers always read it, whatever the profile says.
        assert!(writes_game_dir(&victory, Path::new("series-x.cmd")));
    }

    #[test]
    fn vodka_args_follow_the_console_preset() {
        let mut cfg = Config::default();
        cfg.game_exe = "B:\\Games\\Grand Theft Auto VI\\game\\game_scarlett_master.exe".to_string();
        cfg.console_mode = "s".to_string();
        assert_eq!(
            expand_args(&vodka(), &cfg),
            vec![
                "run".to_string(),
                "B:\\Games\\Grand Theft Auto VI\\game\\game_scarlett_master.exe".to_string(),
                "--execute".to_string(),
                "--console".to_string(),
                "series-s".to_string(),
            ]
        );

        cfg.console_mode = "x".to_string();
        cfg.extra_args = "--verbose".to_string();
        let args = expand_args(&vodka(), &cfg);
        assert!(args.contains(&"series-x".to_string()));
        assert_eq!(args.last().unwrap(), "--verbose");
    }
}
