//! The update bar and the Updates page of the app: they look for a new version
//! once a day, and install it when the user asks for it.

use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui::{Context, ViewportCommand};
use tarragon_db::settings::{SettingKey, SettingValue, Settings};
use tarragon_ui::update_bar::{UpdateEvent, UpdateNotice};

use super::App;
use crate::editor;
use crate::update::{RELEASES_PAGE, UpdateError, Updater, Version};

/// The settings key of the last answered check, in seconds since 1970.
pub(super) const LAST_CHECK_KEY: &str = "update_last_check";
/// The time between two checks at the start, in seconds.
const CHECK_INTERVAL: u64 = 24 * 60 * 60;

/// What the update thread reports.
enum Message {
    /// The check ended.
    Checked(Result<Version, UpdateError>),
    /// This percentage of the download is here.
    Progress(Option<u8>),
    /// The update ended.
    Installed(Result<(), UpdateError>),
}

/// The look for a new version and its install.
#[derive(Default)]
pub(super) struct Updates {
    /// How this copy updates. Without it the app never looks.
    pub(super) updater: Option<Updater>,
    /// The reports of the running thread.
    inbox: Option<Receiver<Message>>,
    /// The version the bar offers.
    found: Option<Version>,
    /// Whether the user asked for the running check.
    asked: bool,
    /// Whether the check at the start was considered.
    started: bool,
}

impl Updates {
    /// Whether a check or an update runs.
    pub(super) fn working(&self) -> bool {
        self.inbox.is_some()
    }
}

impl App {
    /// Let the app look for new versions with `updater`.
    pub fn with_updater(mut self, updater: Updater) -> Self {
        self.updates.updater = Some(updater);
        self
    }

    /// Start the daily check, take the reports of the update thread, and act
    /// on the buttons of the bar.
    pub(super) fn apply_updates(&mut self, ctx: &Context) {
        if !self.updates.started {
            self.updates.started = true;
            // A measured or automatic run must not wait on a network.
            let quiet = self.close_when_loaded || self.perf.is_some();
            if !quiet && self.check_is_due() {
                self.check_for_update(ctx, false);
            }
        }
        while let Some(message) = self.next_message() {
            self.take_message(message);
            ctx.request_repaint();
        }
        for event in self.shell.take_update_events() {
            match event {
                UpdateEvent::Install => self.start_update(ctx),
                UpdateEvent::OpenPage => {
                    let page = Path::new(RELEASES_PAGE);
                    if let Err(error) = editor::open_with_system(page, self.opener_path.as_deref())
                    {
                        self.notice_failure("cannot open the download page", &error);
                    }
                }
                UpdateEvent::Restart => self.restart(ctx),
            }
        }
    }

    /// Whether the setting is on and the last answer is a day old. A clock
    /// that went back counts as due.
    fn check_is_due(&self) -> bool {
        let on = Settings::new(&self.db).get(SettingKey::UpdateCheck);
        if !matches!(on, Ok(SettingValue::Bool(true))) {
            return false;
        }
        let last = self
            .db
            .setting(LAST_CHECK_KEY)
            .ok()
            .flatten()
            .and_then(|text| text.parse::<u64>().ok());
        last.is_none_or(|last| {
            now()
                .checked_sub(last)
                .is_none_or(|age| age >= CHECK_INTERVAL)
        })
    }

    /// Ask for the latest version on a thread. `asked` says that the user
    /// pressed the button. One piece of update work runs at a time.
    pub(super) fn check_for_update(&mut self, ctx: &Context, asked: bool) {
        let Some(updater) = self.updates.updater.clone() else {
            return;
        };
        if self.updates.working() {
            return;
        }
        self.updates.asked = asked;
        self.set_update_status("Looking for a new version...");
        self.run_update_work(ctx, move |send| {
            send(Message::Checked(updater.source.latest()));
        });
    }

    /// Download and install the version the bar offers, on a thread.
    fn start_update(&mut self, ctx: &Context) {
        let (Some(updater), Some(version)) = (self.updates.updater.clone(), self.updates.found)
        else {
            return;
        };
        if self.updates.working() {
            return;
        }
        self.show_progress(version, None);
        self.run_update_work(ctx, move |send| {
            let mut shown = None;
            let done = updater.install(version, &mut |done, total| {
                let percent = percent(done, total);
                if percent != shown {
                    shown = percent;
                    send(Message::Progress(percent));
                }
            });
            send(Message::Installed(done));
        });
    }

    /// Run `work` on a thread that reports to the inbox and wakes the window.
    fn run_update_work(
        &mut self,
        ctx: &Context,
        work: impl FnOnce(&dyn Fn(Message)) + Send + 'static,
    ) {
        let (sender, inbox): (Sender<Message>, _) = channel();
        let ctx = ctx.clone();
        let thread = std::thread::Builder::new()
            .name("update".to_owned())
            .spawn(move || {
                work(&|message| {
                    // The app is gone when nobody listens.
                    let _ = sender.send(message);
                    ctx.request_repaint();
                });
                // The end of the thread must be seen too.
                drop(sender);
                ctx.request_repaint();
            });
        match thread {
            Ok(_) => self.updates.inbox = Some(inbox),
            Err(error) => {
                tracing::warn!("cannot start the update thread: {error}");
                self.fail_update(&error.to_string());
            }
        }
    }

    /// The next report. The inbox closes when the thread ended.
    fn next_message(&mut self) -> Option<Message> {
        match self.updates.inbox.as_ref()?.try_recv() {
            Ok(message) => Some(message),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.updates.inbox = None;
                // Every thread reports its end first, unless it panicked.
                if let Some(UpdateNotice::Working { .. }) = self.shell.update_notice() {
                    self.fail_update("it stopped with an error");
                }
                None
            }
        }
    }

    /// Show what the update thread reports.
    fn take_message(&mut self, message: Message) {
        match message {
            Message::Checked(Ok(latest)) => {
                if let Err(error) = self.db.set_setting(LAST_CHECK_KEY, &now().to_string()) {
                    tracing::warn!("cannot save the time of the update check: {error}");
                }
                self.show_latest(latest);
            }
            Message::Checked(Err(error)) => {
                // Often there is just no network, so the bar stays silent.
                tracing::info!("cannot look for a new version: {error}");
                self.set_update_status(&format!("Cannot look for a new version: {error}"));
            }
            Message::Progress(percent) => {
                if let Some(version) = self.updates.found {
                    self.show_progress(version, percent);
                }
            }
            Message::Installed(Ok(())) => {
                if let Some(version) = self.updates.found {
                    tracing::info!("tarragon {version} is installed");
                    self.show_ready(version);
                }
            }
            Message::Installed(Err(error)) => {
                tracing::warn!("the update failed: {error}");
                self.fail_update(&error.to_string());
            }
        }
    }

    /// Compare `latest` with this program and tell the user about a newer one.
    fn show_latest(&mut self, latest: Version) {
        let Some(updater) = &self.updates.updater else {
            return;
        };
        if Version::own().is_none_or(|own| latest <= own) {
            self.set_update_status("This is the latest version.");
        } else if updater.active().is_some_and(|active| active >= latest) {
            // Another window or a terminal installed it already.
            self.show_ready(latest);
        } else if updater.skips(latest) && !self.updates.asked {
            self.set_update_status(&format!("Tarragon {latest} is available."));
        } else {
            let installs = updater.installs();
            self.updates.found = Some(latest);
            self.set_update_status(&format!("Tarragon {latest} is available."));
            self.shell.set_update_notice(Some(UpdateNotice::Available {
                version: latest.to_string(),
                installs,
            }));
        }
    }

    fn show_progress(&mut self, version: Version, percent: Option<u8>) {
        self.set_update_status(&format!("Installing Tarragon {version}..."));
        self.shell.set_update_notice(Some(UpdateNotice::Working {
            version: version.to_string(),
            percent,
        }));
    }

    fn show_ready(&mut self, version: Version) {
        self.set_update_status(&format!(
            "Tarragon {version} is installed. It runs from the next start."
        ));
        self.shell.set_update_notice(Some(UpdateNotice::Ready {
            version: version.to_string(),
        }));
    }

    fn fail_update(&mut self, reason: &str) {
        self.set_update_status(&format!("The update failed: {reason}"));
        self.shell.set_update_notice(Some(UpdateNotice::Failed {
            reason: reason.to_owned(),
        }));
    }

    fn set_update_status(&mut self, text: &str) {
        self.shell.prefs_mut().set_update_status(text.to_owned());
    }

    /// Close the window and ask `main` to start the installed version with the
    /// folder that is open now. An unsaved canvas that cannot be written keeps
    /// the app open.
    fn restart(&mut self, ctx: &Context) {
        if !self.flush_canvas_save(ctx) {
            return;
        }
        if let Some(updater) = &self.updates.updater {
            let folder = self.shell.gallery().folder().map(Path::to_path_buf);
            updater.restart.request(folder);
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}

/// The seconds since 1970.
pub(super) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The share of `total` that `done` is, when the total is known.
fn percent(done: u64, total: Option<u64>) -> Option<u8> {
    let total = total.filter(|total| *total > 0)?;
    u8::try_from(done.saturating_mul(100) / total)
        .ok()
        .map(|percent| percent.min(100))
}
