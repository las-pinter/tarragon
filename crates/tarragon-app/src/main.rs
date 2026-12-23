//! Binary entry point for the tarragon image browser.

// A non-test build is a GUI program on Windows, so no console window opens
// beside the app. Tests keep the console subsystem so nextest reads their
// output.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod app;
mod app_names;
#[allow(
    dead_code,
    reason = "rename, duplicate, delete, save, and the autosave timer have no caller yet"
)]
mod canvas;
mod cli;
mod clipboard;
mod colorflag;
#[cfg(test)]
mod colorflag_tests;
mod colortags;
mod crashcard;
mod data_dir;
mod editor;
mod feed;
mod fileops;
mod filtering;
mod folder_counts;
mod framelog;
#[cfg(target_os = "linux")]
mod install;
mod instance;
mod links;
mod logging;
mod logview;
mod maintenance;
mod perflog;
mod picker;
mod pipeline;
mod prefs;
mod preview_feed;
mod preview_loader;
mod preview_source;
#[cfg(target_os = "linux")]
mod process;
mod run;
mod sidebar;
mod storewatch;
mod sysfonts;
mod tags;
#[cfg(test)]
mod test_ui;
mod thumbs;
mod update;
mod window;

use std::process::ExitCode;
use std::sync::Arc;

use app::{App, Startup};

fn main() -> ExitCode {
    perflog::mark_main_start();
    let folder = match read_command_line() {
        Ok(folder) => folder,
        Err(code) => return code,
    };

    // The offset lookup must run before any other thread starts.
    let offset = logging::local_offset();
    let override_db = std::env::var_os("TARRAGON_DB");
    let db_path = match data_dir::db_path(override_db.clone()) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("tarragon: {error}");
            return ExitCode::FAILURE;
        }
    };

    // A second start must not roll the running instance's log, so the guard
    // comes before the log file.
    let location = data_dir::log_location(override_db);
    if let Ok(found) = &location {
        logging::install_panic_hook(found.crash_dir.clone());
    }
    let outcome = logging::with_stderr(offset, || {
        let outcome = instance::acquire(&db_path, folder.as_deref());
        log_start(&outcome);
        outcome
    });
    let mut unguarded = None;
    let guard = match outcome {
        instance::Outcome::Primary(guard) => Some(Arc::new(guard)),
        // A second start ends here, before it touches the log or the database.
        instance::Outcome::Forwarded => return ExitCode::SUCCESS,
        // Started from a launcher, the user sees no stderr, so say it in a
        // message box. Without one (no zenity on Linux) the stderr line stays.
        instance::Outcome::Unanswered(_) => {
            show_unanswered_message();
            return ExitCode::FAILURE;
        }
        instance::Outcome::Unguarded(reason) => {
            unguarded = Some(reason);
            None
        }
    };

    // Logging is best effort: a missing location only means no file log.
    let logging = logging::init(location.as_ref().ok().map(|l| l.log_file.as_path()), offset);
    if let Err(error) = &location {
        tracing::warn!("no log file or crash reports: {error}");
    }
    // Said on stderr above; say it again where the file and the Log panel see it.
    if let Some(reason) = unguarded {
        tracing::warn!("starting without a single-instance guard: {reason}");
    }

    // The guard stays alive here until the window closes.
    let exit_wait = thumbs::ExitWait::default();
    let (perf_log, frame_run) = perflog::from_env();
    let restart = update::Restart::default();
    let updater = update::Updater {
        source: update::Source::from_env(),
        #[cfg(target_os = "linux")]
        places: update::apply::installed_here(),
        #[cfg(target_os = "linux")]
        db: db_path.clone(),
        restart: restart.clone(),
    };
    let open = || {
        App::open(
            &db_path,
            logging.ring.clone(),
            logging.control.clone(),
            guard.clone(),
            Startup {
                folder: folder.clone(),
                // A test hook: the smoke test closes the window when the grid is done.
                close_when_loaded: std::env::var_os("TARRAGON_CLOSE_WHEN_LOADED").is_some(),
                exit_wait: exit_wait.clone(),
                crash_dir: location.as_ref().ok().map(|l| l.crash_dir.clone()),
                perf_log: perf_log.clone(),
                frame_run,
            },
        )
        .map(|app| app.with_updater(updater.clone()))
    };
    // Open once first, so a bad database ends the start before any window.
    let first = match open() {
        Ok(app) => app,
        Err(error) => {
            report(logging.installed, &format!("cannot start: {error}"));
            return ExitCode::FAILURE;
        }
    };
    tracing::info!("tarragon {} started", env!("CARGO_PKG_VERSION"));
    // A failed wgpu try drops its app while the pipeline may still be
    // stopping; the glow app must not open the same database meanwhile.
    let outcome = run::run(first, &open, &|| exit_wait.wait());
    // The window is gone; let the render threads finish and store their rows.
    exit_wait.wait();
    match outcome {
        Ok(()) => {
            // The new process takes the guard itself.
            drop(guard);
            // It also replaces this one without an end, so the last log lines
            // are written now.
            drop(logging);
            restart.take().map_or(ExitCode::SUCCESS, start_again)
        }
        Err(error) => {
            report(logging.installed, &error.to_string());
            ExitCode::FAILURE
        }
    }
}

/// Replace this process with the installed version. Comes back only when that
/// fails.
#[cfg(target_os = "linux")]
fn start_again(next: update::Next) -> ExitCode {
    use std::os::unix::process::CommandExt;

    let error = match install::Places::from_env() {
        Ok(places) => std::process::Command::new(places.link())
            // A folder that is gone would end the new start.
            .args(next.folder.filter(|folder| folder.is_dir()))
            .exec()
            .to_string(),
        Err(error) => error.to_string(),
    };
    eprintln!("tarragon: cannot start again: {error}");
    ExitCode::FAILURE
}

/// Only an installed copy asks for a restart, and only Linux has one.
#[cfg(not(target_os = "linux"))]
fn start_again(_next: update::Next) -> ExitCode {
    ExitCode::SUCCESS
}

/// The folder to open at the start, or the exit code of a start that ends
/// here. Flags return before any I/O, so they never touch the data directory.
fn read_command_line() -> Result<Option<std::path::PathBuf>, ExitCode> {
    let usage_error = |text: String| {
        eprint!("{text}");
        ExitCode::from(2)
    };
    match cli::parse(std::env::args_os().skip(1)) {
        cli::Command::Run(None) => Ok(None),
        // A bad folder ends the start here, before any window or database.
        cli::Command::Run(Some(folder)) => {
            cli::check_folder(&folder).map(Some).map_err(usage_error)
        }
        cli::Command::Version => {
            println!("{}", cli::version_text());
            Err(ExitCode::SUCCESS)
        }
        cli::Command::Help => {
            print!("{}", cli::help_text());
            Err(ExitCode::SUCCESS)
        }
        #[cfg(target_os = "linux")]
        cli::Command::Install { import } => {
            Err(finish(|| install::command::run_install(import.as_deref())))
        }
        #[cfg(target_os = "linux")]
        cli::Command::Update { rollback } => Err(finish(if rollback {
            update::command::run_rollback
        } else {
            update::command::run_update
        })),
        #[cfg(target_os = "linux")]
        cli::Command::Uninstall => Err(finish(install::command::run_uninstall)),
        #[cfg(target_os = "linux")]
        cli::Command::MissingFolder(flag) => Err(usage_error(cli::missing_folder_text(&flag))),
        cli::Command::Unknown(arg) => Err(usage_error(cli::error_text(&arg))),
    }
}

/// Run a terminal command with its warnings on stderr, print the outcome, and
/// give the exit code.
#[cfg(target_os = "linux")]
fn finish(command: impl FnOnce() -> Result<String, String>) -> ExitCode {
    match logging::with_stderr(logging::local_offset(), command) {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(text) => {
            eprint!("{text}");
            ExitCode::FAILURE
        }
    }
}

/// Tell the user about a fatal error.
fn report(logger_installed: bool, message: &str) {
    if logger_installed {
        tracing::error!("{message}");
    } else {
        // No logger is running, so stderr is the only way to tell the user.
        eprintln!("tarragon: {message}");
    }
}

/// Log what the single-instance check found.
fn log_start(outcome: &instance::Outcome) {
    match outcome {
        instance::Outcome::Forwarded => {
            tracing::info!("another instance is running; handed this start to it");
        }
        instance::Outcome::Unanswered(reason) => {
            tracing::error!("another instance is running but does not answer: {reason}");
        }
        instance::Outcome::Unguarded(reason) => {
            tracing::warn!("starting without a single-instance guard: {reason}");
        }
        instance::Outcome::Primary(_) => {}
    }
}

/// Tell the user that the running instance does not answer.
fn show_unanswered_message() {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("Tarragon")
        .set_description(
            "Tarragon is already running but does not respond. \
             Wait for it, or close it and start Tarragon again.",
        )
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}
