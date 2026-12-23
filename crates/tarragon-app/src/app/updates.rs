//! The update bar and the Updates page of the app: they look for a new version
//! once a day, or every hour until a check gets an answer, and install it when
//! the user asks for it.

use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui::{Context, ViewportCommand};
use tarragon_db::settings::{SettingKey, SettingValue, Settings};
use tarragon_ui::update_bar::{UpdateEvent, UpdateNotice};

use super::App;
use crate::editor;
use crate::update::{RELEASES_PAGE, UpdateError, Updater, Version};

/// The settings key of the last answered check, in seconds since 1970.
pub(super) const LAST_CHECK_KEY: &str = "update_last_check";
/// The settings key of the version the last answered check named.
pub(super) const LATEST_KEY: &str = "update_latest";
/// The time between two answered checks, in seconds.
const CHECK_INTERVAL: u64 = 24 * 60 * 60;
/// How often an open window considers a check. A check that got no answer is
/// repeated after this time.
pub(super) const LOOK_INTERVAL: Duration = Duration::from_hours(1);

/// What the Updates page says while a check runs.
const LOOKING: &str = "Looking for a new version...";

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
    /// The version the bar told about last. It stays when the user hides the bar.
    found: Option<Version>,
    /// Whether the user asked for the running check.
    asked: bool,
    /// Whether the Updates page says why the update failed.
    failed: bool,
    /// The version the next start ran when the app looked last, or the one the
    /// restart offer named since.
    active: Option<Version>,
    /// The version the restart offer named last. It stays when the user hides
    /// the bar.
    restart_to: Option<Version>,
    /// Whether a rollback, and not the user, took the restart offer away.
    rolled_back: bool,
    /// When to consider a check again. Without it the next frame does.
    pub(super) next_look: Option<Instant>,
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

    /// Run the daily check, take the reports of the update thread, and act
    /// on the buttons of the bar.
    pub(super) fn apply_updates(&mut self, ctx: &Context) {
        self.look_for_update(ctx);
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

    /// At the start and then once per [`LOOK_INTERVAL`], tell about the version
    /// an earlier check found, and start the daily check when it is due.
    fn look_for_update(&mut self, ctx: &Context) {
        // A measured or automatic run must not wait on a network.
        if self.updates.updater.is_none() || self.close_when_loaded || self.perf.is_some() {
            return;
        }
        let now = Instant::now();
        if let Some(next) = self.updates.next_look
            && now < next
        {
            // A window that nobody touches draws no frame by itself.
            ctx.request_repaint_after(next - now);
            return;
        }
        self.updates.next_look = Some(now + LOOK_INTERVAL);
        ctx.request_repaint_after(LOOK_INTERVAL);
        if self.follow_installed_version() {
            // This frame has drawn the bar already.
            ctx.request_repaint();
        }
        let on = Settings::new(&self.db).get(SettingKey::UpdateCheck);
        if self.updates.working() || !matches!(on, Ok(SettingValue::Bool(true))) {
            return;
        }
        if let Some(latest) = self.remembered_version() {
            self.show_latest(latest, false);
            // This frame has drawn the bar already.
            ctx.request_repaint();
        }
        if self.check_is_due() {
            self.check_for_update(ctx, false);
        }
    }

    /// The version an earlier check named, when it is newer than this program.
    fn remembered_version(&self) -> Option<Version> {
        let latest = self.db.setting(LATEST_KEY).ok().flatten()?.parse().ok()?;
        Version::own().filter(|own| latest > *own).map(|_| latest)
    }

    /// The version the next start runs.
    fn active_version(&self) -> Option<Version> {
        self.updates.updater.as_ref().and_then(Updater::active)
    }

    /// Bring the bar and the Updates page in step with an install or a rollback
    /// that another window or a terminal made. Gives whether there was one.
    fn follow_installed_version(&mut self) -> bool {
        let notice = self.shell.update_notice();
        // An update that runs here reports its own end.
        if matches!(notice, Some(UpdateNotice::Working { .. })) {
            return false;
        }
        let (visible, ready) = (
            notice.is_some(),
            matches!(notice, Some(UpdateNotice::Ready { .. })),
        );
        let Some(active) = self.active_version() else {
            return false;
        };
        let before = self.updates.active.replace(active);
        let offered = self.updates.found.filter(|_| self.bar_offers_version());
        if offered.is_some_and(|offered| offered > active) {
            // The offer still holds.
            return false;
        }
        // An offer of an installed version is out of date, also when the
        // version changed back and forth since the last look.
        if offered.is_none() && before.is_none_or(|before| before == active) {
            return false;
        }
        if Version::own().is_some_and(|own| active > own) {
            self.set_ready_status(active);
            if visible || self.updates.rolled_back {
                self.show_ready(active);
            }
        } else {
            self.set_check_status(&format!("Tarragon {active} runs from the next start."));
            if ready {
                self.set_bar(None);
                self.updates.rolled_back = true;
            }
        }
        true
    }

    /// Whether the last answer is a day old. A clock that went back counts as
    /// due.
    fn check_is_due(&self) -> bool {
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
        if asked {
            self.updates.failed = false;
        }
        if self.updates.working() {
            let installs = matches!(
                self.shell.update_notice(),
                Some(UpdateNotice::Working { .. })
            );
            if asked && !installs {
                // The running check then answers the user.
                self.updates.asked = true;
                self.set_check_status(LOOKING);
            }
            return;
        }
        self.updates.asked = asked;
        self.set_check_status(LOOKING);
        self.run_update_work(ctx, move |send| {
            send(Message::Checked(updater.source.latest()));
        });
    }

    /// Download and install the version the bar offers, on a thread.
    pub(super) fn start_update(&mut self, ctx: &Context) {
        let (Some(updater), Some(version)) = (self.updates.updater.clone(), self.updates.found)
        else {
            return;
        };
        if let Some(UpdateNotice::Working { .. }) = self.shell.update_notice() {
            return;
        }
        // A check that still runs loses its inbox here, so the click counts.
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
                let (time, version) = (now().to_string(), latest.to_string());
                let answer = [(LAST_CHECK_KEY, &*time), (LATEST_KEY, &*version)];
                if let Err(error) = self.db.set_settings(&answer) {
                    tracing::warn!("cannot save the answer of the update check: {error}");
                }
                self.show_latest(latest, self.updates.asked);
            }
            Message::Checked(Err(error)) => {
                // Often there is just no network, so the bar stays silent.
                tracing::info!("cannot look for a new version: {error}");
                self.set_check_status(&format!("Cannot look for a new version: {error}"));
            }
            Message::Progress(percent) => {
                if let Some(version) = self.updates.found {
                    self.show_progress(version, percent);
                }
            }
            Message::Installed(Ok(())) => {
                // A terminal may have installed a newer one than the bar offered.
                self.updates.active = self.active_version();
                if let Some(version) = self.updates.active.or(self.updates.found) {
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
    /// Unless the user `asked`, the bar tells about each version once, so a
    /// hidden bar stays hidden until the next start.
    fn show_latest(&mut self, latest: Version, asked: bool) {
        let Some(updater) = &self.updates.updater else {
            return;
        };
        if Version::own().is_none_or(|own| latest <= own) {
            self.set_update_status("This is the latest version.");
            if self.bar_offers_version() {
                // That release was withdrawn.
                self.updates.found = None;
                self.set_bar(None);
            }
        } else if let Some(active) = self.active_version().filter(|active| *active >= latest) {
            // Another window or a terminal installed it already.
            self.set_ready_status(active);
            // A bar that offers a withdrawn release has to change.
            let hidden =
                !asked && !self.bar_offers_version() && self.updates.restart_to == Some(active);
            if self.is_news(latest, asked) && !hidden {
                self.show_ready(active);
            }
        } else if updater.skips(latest) && !asked {
            self.set_check_status(&format!("Tarragon {latest} is available."));
        } else {
            let installs = updater.installs();
            if self.is_news(latest, asked) {
                self.updates.failed = false;
                self.set_bar(Some(UpdateNotice::Available {
                    version: latest.to_string(),
                    installs,
                }));
            }
            self.set_check_status(&format!("Tarragon {latest} is available."));
        }
    }

    /// Whether the bar offers a version that is not installed yet.
    fn bar_offers_version(&self) -> bool {
        matches!(
            self.shell.update_notice(),
            Some(UpdateNotice::Available { .. } | UpdateNotice::Failed { .. })
        )
    }

    /// Whether the bar must tell about `latest`, which it then has done.
    fn is_news(&mut self, latest: Version, asked: bool) -> bool {
        self.updates.found.replace(latest) != Some(latest) || asked
    }

    fn show_progress(&mut self, version: Version, percent: Option<u8>) {
        self.set_update_status(&format!("Installing Tarragon {version}..."));
        self.set_bar(Some(UpdateNotice::Working {
            version: version.to_string(),
            percent,
        }));
    }

    fn set_ready_status(&mut self, version: Version) {
        self.set_update_status(&format!(
            "Tarragon {version} is installed. It runs from the next start."
        ));
    }

    fn show_ready(&mut self, version: Version) {
        self.set_ready_status(version);
        self.updates.active = Some(version);
        self.updates.restart_to = Some(version);
        self.set_bar(Some(UpdateNotice::Ready {
            version: version.to_string(),
        }));
    }

    fn fail_update(&mut self, reason: &str) {
        self.set_update_status(&format!("The update failed: {reason}"));
        self.set_bar(Some(UpdateNotice::Failed {
            reason: reason.to_owned(),
        }));
        self.updates.failed = true;
    }

    /// Change the bar. An offer that a rollback took away before no longer
    /// comes back then.
    fn set_bar(&mut self, notice: Option<UpdateNotice>) {
        self.updates.rolled_back = false;
        self.shell.set_update_notice(notice);
    }

    /// Show the state of a check, but keep the reason of a failed update.
    fn set_check_status(&mut self, text: &str) {
        if !self.updates.failed {
            self.set_update_status(text);
        }
    }

    fn set_update_status(&mut self, text: &str) {
        self.updates.failed = false;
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
