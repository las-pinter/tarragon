//! Tests that the app looks for a new version, tells about it, and installs
//! it. The server runs on this computer and every frame is headless.

use std::collections::HashMap;

use tarragon_ui::update_bar::UpdateNotice;

use super::preview_tests::Rig;
use super::updates::{LAST_CHECK_KEY, LATEST_KEY, LOOK_INTERVAL, now};
use super::*;
use crate::install::tests::Home;
use crate::update::apply::roll_back;
use crate::update::tests::apply::{NEW, damaged_release, good_release};
use crate::update::tests::{Answer, serve};
use crate::update::{Next, RELEASES_PAGE, Restart, Source, Updater};

/// How long the update thread may take.
const LIMIT: Duration = Duration::from_secs(20);

/// An app with a home folder. The copy is installed when `installed` is set.
struct Copy {
    rig: Rig,
    home: Home,
    restart: Restart,
}

impl Copy {
    fn new(source: Source, installed: bool) -> Self {
        let home = Home::new();
        if installed {
            home.install("0.0.1", None).expect("install");
        }
        let restart = Restart::default();
        let mut rig = Rig::new(&[], &[], 9);
        rig.app.updates.updater = Some(Updater {
            source,
            places: installed.then(|| home.places.clone()),
            db: home.places.db(),
            restart: restart.clone(),
        });
        Self { rig, home, restart }
    }

    /// Draw frames until the update thread ended and was heard.
    fn settle(&mut self) {
        let end = Instant::now() + LIMIT;
        self.rig.frame(Vec::new());
        while self.rig.app.updates.working() {
            assert!(Instant::now() < end, "the update thread did not end");
            std::thread::sleep(Duration::from_millis(5));
            self.rig.frame(Vec::new());
        }
    }

    fn notice(&self) -> Option<UpdateNotice> {
        self.rig.app.shell.update_notice().cloned()
    }

    /// Click the text `want`, then let the work it started end.
    fn press(&mut self, want: &str) {
        self.rig.click(want, false);
        self.settle();
    }

    /// The line on the Updates page of the Preferences.
    fn status(&mut self) -> String {
        self.open_updates_page();
        let (texts, _) = self.rig.frame(Vec::new());
        let button = texts.iter().position(|text| text == "Check now");
        texts[button.expect("the button") + 1].clone()
    }

    fn open_updates_page(&mut self) {
        let values = crate::prefs::load(&self.rig.app.db);
        let prefs = self.rig.app.shell.prefs_mut();
        prefs.open(values, String::new());
        prefs.show_group(tarragon_ui::prefs::Group::Updates);
        for _ in 0..4 {
            self.rig.frame(Vec::new());
        }
    }

    fn last_check(&self) -> Option<String> {
        self.rig.app.db.setting(LAST_CHECK_KEY).expect("read")
    }

    /// Store that a check named `version` a minute ago.
    fn remember(&self, version: &str) {
        self.set_last_check(now() - 60);
        let db = &self.rig.app.db;
        db.set_setting(LATEST_KEY, version).expect("write");
    }

    /// Let the time pass after which an open window considers a check.
    fn pass_look_interval(&mut self) {
        self.rig.app.updates.next_look = None;
        self.settle();
    }

    /// Whether the next look asks for a frame at once.
    fn look_asks_for_a_frame(&mut self) -> bool {
        self.rig.app.updates.next_look = None;
        let delays = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = delays.clone();
        self.rig.ctx.set_request_repaint_callback(move |info| {
            seen.lock().expect("lock").push(info.delay);
        });
        self.rig.frame(Vec::new());
        let delays = delays.lock().expect("lock");
        delays.contains(&Duration::ZERO)
    }

    /// Draw the first frames, which still animate and ask for the next one at
    /// once.
    fn end_animations(&mut self) {
        for _ in 0..50 {
            self.rig.frame(Vec::new());
        }
    }

    fn set_source(&mut self, source: Source) {
        let updater = self.rig.app.updates.updater.as_mut();
        updater.expect("an updater").source = source;
    }

    fn turn_daily_check_off(&self) {
        Settings::new(&self.rig.app.db)
            .set(SettingKey::UpdateCheck, SettingValue::Bool(false))
            .expect("turn it off");
    }

    fn set_last_check(&self, time: u64) {
        let text = time.to_string();
        let db = &self.rig.app.db;
        db.set_setting(LAST_CHECK_KEY, &text).expect("write");
    }
}

fn available(installs: bool) -> UpdateNotice {
    UpdateNotice::Available {
        version: NEW.to_owned(),
        installs,
    }
}

fn ready() -> UpdateNotice {
    UpdateNotice::Ready {
        version: NEW.to_owned(),
    }
}

/// A server that names `version` as the latest one and has no files.
fn naming(version: &str) -> Source {
    let json = format!(r#"{{"tag_name":"v{version}"}}"#);
    serve(HashMap::from([(
        "/releases/latest".to_owned(),
        Answer::whole(json),
    )]))
}

#[test]
fn a_new_version_is_offered_installed_on_a_click_and_started_on_another() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    assert_eq!(copy.notice(), Some(available(true)));
    assert_eq!(copy.home.active_text(), "0.0.1", "nothing without a click");

    copy.press("Update");
    assert_eq!(copy.notice(), Some(ready()));
    assert!(copy.home.active_text().contains("tarragon 1.1.0"));
    assert_eq!(copy.restart.take(), None, "no restart without a click");

    let folder = copy.home.dir.clone();
    copy.rig.app.shell.set_folder(Some(folder.clone()));
    copy.press("Restart now");
    let folder = Some(folder);
    assert_eq!(copy.restart.take(), Some(Next { folder }));
}

#[test]
fn a_failed_update_says_why_and_keeps_the_old_version() {
    let mut copy = Copy::new(damaged_release(), true);
    copy.settle();
    copy.press("Update");
    let Some(UpdateNotice::Failed { reason }) = copy.notice() else {
        panic!("no failure: {:?}", copy.notice());
    };
    assert!(reason.contains("checksum"), "{reason}");
    assert_eq!(copy.home.active_text(), "0.0.1");
}

#[test]
fn without_a_network_the_window_stays_silent_and_the_next_start_asks_again() {
    // Port 9 answers nobody.
    let source = Source::local("http://127.0.0.1:9").expect("a source");
    let mut copy = Copy::new(source, true);
    copy.settle();
    assert_eq!(copy.notice(), None);
    assert_eq!(copy.last_check(), None);
    let status = copy.status();
    assert!(
        status.starts_with("Cannot look for a new version"),
        "{status}"
    );
}

#[test]
fn the_switch_turns_the_daily_check_off_but_not_the_button() {
    let mut copy = Copy::new(good_release(), true);
    copy.turn_daily_check_off();
    copy.rig.frame(Vec::new());
    assert!(!copy.rig.app.updates.working(), "no request was made");
    assert_eq!(copy.last_check(), None);

    copy.open_updates_page();
    copy.press("Check now");
    assert_eq!(copy.notice(), Some(available(true)));
}

#[test]
fn a_portable_copy_offers_the_download_page() {
    use std::os::unix::fs::PermissionsExt;

    let mut copy = Copy::new(good_release(), false);
    // A stand-in `xdg-open`, so no real browser starts.
    let bin = copy.home.dir.join("bin");
    let out = copy.home.dir.join("opened.txt");
    let script = bin.join("xdg-open");
    std::fs::create_dir_all(&bin).expect("create the bin folder");
    let text = format!(
        "#!/bin/sh\necho \"$1\" > {0}.new\nmv {0}.new {0}\n",
        out.display()
    );
    std::fs::write(&script, text).expect("write the stand-in");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
        .expect("make it executable");
    let mut path = bin.into_os_string();
    path.push(":/usr/bin:/bin");
    copy.rig.app.opener_path = Some(path);

    copy.settle();
    assert_eq!(copy.notice(), Some(available(false)));
    copy.press("Open download page");
    let end = Instant::now() + LIMIT;
    while !out.exists() {
        assert!(Instant::now() < end, "the opener did not run");
        std::thread::sleep(Duration::from_millis(5));
    }
    let opened = std::fs::read_to_string(&out).expect("read");
    assert_eq!(opened.trim(), RELEASES_PAGE);
}

#[test]
fn the_check_runs_once_a_day() {
    let day = 24 * 60 * 60;
    for (last, asks) in [
        (now() - 60, false),
        (now() - day - 60, true),
        // The clock went back.
        (now() + day, true),
    ] {
        let mut copy = Copy::new(good_release(), true);
        copy.set_last_check(last);
        copy.settle();
        assert_eq!(copy.notice().is_some(), asks, "{last}");
        assert_eq!(copy.last_check() != Some(last.to_string()), asks, "{last}");
    }
}

#[test]
fn the_latest_version_gives_no_bar() {
    for latest in [env!("CARGO_PKG_VERSION"), "0.0.1"] {
        let mut copy = Copy::new(naming(latest), true);
        copy.settle();
        assert_eq!(copy.notice(), None);
        assert_eq!(copy.status(), "This is the latest version.");
    }
}

#[test]
fn a_version_the_user_went_back_from_is_offered_only_on_request() {
    let mut copy = Copy::new(good_release(), true);
    copy.home.places.set_skipped(Some(NEW));
    copy.settle();
    assert_eq!(copy.notice(), None);

    copy.open_updates_page();
    copy.press("Check now");
    assert_eq!(copy.notice(), Some(available(true)));
}

#[test]
fn a_version_that_a_terminal_installed_offers_the_restart() {
    let mut copy = Copy::new(good_release(), true);
    copy.home.install(NEW, None).expect("install");
    copy.settle();
    assert_eq!(copy.notice(), Some(ready()));
}

#[test]
fn an_open_window_checks_again_after_a_day() {
    let mut copy = Copy::new(good_release(), true);
    copy.set_last_check(now() - 60);
    copy.settle();
    assert_eq!(copy.notice(), None);

    copy.set_last_check(now() - 24 * 60 * 60);
    copy.pass_look_interval();
    assert_eq!(copy.notice(), Some(available(true)));
}

#[test]
fn an_idle_window_wakes_up_for_the_next_look() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    let delays = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = delays.clone();
    copy.rig.ctx.set_request_repaint_callback(move |info| {
        seen.lock().expect("lock").push(info.delay);
    });
    // The first frames still animate and ask for the next one at once.
    for _ in 0..50 {
        copy.rig.frame(Vec::new());
    }
    let delays = delays.lock().expect("lock");
    let woken = |delay: &Duration| *delay <= LOOK_INTERVAL && *delay + LIMIT > LOOK_INTERVAL;
    assert!(delays.iter().any(woken), "{delays:?}");
}

#[test]
fn a_found_version_is_offered_at_the_next_start_without_a_new_check() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    let found = copy.rig.app.db.setting(LATEST_KEY).expect("read");
    assert_eq!(found.as_deref(), Some(NEW));

    // Port 9 answers nobody.
    let source = Source::local("http://127.0.0.1:9").expect("a source");
    let mut next = Copy::new(source, true);
    next.remember(NEW);
    next.settle();
    assert_eq!(next.notice(), Some(available(true)));
    // A check would have failed and said so here.
    assert_eq!(next.status(), format!("Tarragon {NEW} is available."));
}

#[test]
fn a_remembered_version_that_is_not_newer_gives_no_bar() {
    for version in [env!("CARGO_PKG_VERSION"), "0.0.1", "nonsense"] {
        let mut copy = Copy::new(good_release(), true);
        copy.remember(version);
        copy.settle();
        assert_eq!(copy.notice(), None, "{version}");
    }
}

#[test]
fn the_switch_also_hides_a_remembered_version() {
    let mut copy = Copy::new(good_release(), true);
    copy.remember(NEW);
    copy.turn_daily_check_off();
    copy.settle();
    assert_eq!(copy.notice(), None);
}

#[test]
fn later_hides_the_bar_until_the_user_asks_or_starts_again() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    copy.press("Later");
    copy.set_last_check(now() - 24 * 60 * 60);
    copy.pass_look_interval();
    assert_eq!(copy.notice(), None);

    copy.open_updates_page();
    copy.press("Check now");
    assert_eq!(copy.notice(), Some(available(true)));
}

#[test]
fn a_withdrawn_release_takes_its_bar_away() {
    let mut copy = Copy::new(naming(env!("CARGO_PKG_VERSION")), true);
    copy.remember(NEW);
    copy.set_last_check(now() - 24 * 60 * 60);
    copy.settle();
    assert_eq!(copy.notice(), None);
}

#[test]
fn a_withdrawn_release_takes_the_bar_of_its_failed_update_away() {
    let mut copy = Copy::new(damaged_release(), true);
    copy.settle();
    copy.press("Update");
    copy.set_source(naming(env!("CARGO_PKG_VERSION")));
    copy.set_last_check(now() - 24 * 60 * 60);
    copy.pass_look_interval();
    assert_eq!(copy.notice(), None);
}

#[test]
fn an_open_bar_offers_the_restart_after_a_terminal_installed_the_version() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    assert_eq!(copy.notice(), Some(available(true)));

    copy.home.install(NEW, None).expect("install");
    copy.pass_look_interval();
    assert_eq!(copy.notice(), Some(ready()));
}

#[test]
fn the_updates_page_keeps_the_reason_of_a_failed_update() {
    let mut copy = Copy::new(damaged_release(), true);
    copy.settle();
    copy.press("Update");
    // Port 9 answers nobody.
    let silent = Source::local("http://127.0.0.1:9").expect("a source");
    for source in [damaged_release(), silent] {
        copy.set_source(source);
        copy.set_last_check(now() - 24 * 60 * 60);
        copy.pass_look_interval();
        let status = copy.status();
        assert!(status.starts_with("The update failed"), "{status}");
    }
}

#[test]
fn check_now_replaces_the_reason_of_a_failed_update() {
    let mut copy = Copy::new(damaged_release(), true);
    copy.settle();
    copy.press("Update");
    copy.open_updates_page();
    copy.press("Check now");
    assert_eq!(copy.status(), format!("Tarragon {NEW} is available."));
}

#[test]
fn check_now_without_an_answer_replaces_the_reason_of_a_failed_update() {
    let mut copy = Copy::new(damaged_release(), true);
    copy.settle();
    copy.press("Update");
    // Port 9 answers nobody.
    copy.set_source(Source::local("http://127.0.0.1:9").expect("a source"));
    copy.open_updates_page();
    copy.press("Check now");
    let status = copy.status();
    assert!(
        status.starts_with("Cannot look for a new version"),
        "{status}"
    );
}

#[test]
fn a_newer_release_replaces_the_reason_of_a_failed_update() {
    let mut copy = Copy::new(damaged_release(), true);
    copy.settle();
    copy.press("Update");
    copy.set_source(naming("1.2.0"));
    copy.set_last_check(now() - 24 * 60 * 60);
    copy.pass_look_interval();
    assert_eq!(copy.status(), "Tarragon 1.2.0 is available.");
}

#[test]
fn a_version_the_user_went_back_from_keeps_the_reason_of_its_failed_update() {
    let mut copy = Copy::new(damaged_release(), true);
    copy.home.places.set_skipped(Some(NEW));
    copy.settle();
    let ctx = copy.rig.ctx.clone();
    copy.rig.app.check_for_update(&ctx, true);
    copy.settle();
    copy.press("Update");
    assert!(matches!(copy.notice(), Some(UpdateNotice::Failed { .. })));
    copy.pass_look_interval();
    let status = copy.status();
    assert!(status.starts_with("The update failed"), "{status}");
}

#[test]
fn without_the_daily_check_an_open_bar_still_offers_the_restart() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    copy.turn_daily_check_off();
    copy.home.install(NEW, None).expect("install");
    copy.pass_look_interval();
    assert_eq!(copy.notice(), Some(ready()));
}

#[test]
fn the_restart_offer_names_the_version_that_a_terminal_installed() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    assert_eq!(copy.notice(), Some(available(true)));
    // Published after the check that found the offered version.
    copy.home.install("1.2.0", None).expect("install");
    copy.pass_look_interval();
    let version = "1.2.0".to_owned();
    assert_eq!(copy.notice(), Some(UpdateNotice::Ready { version }));
    assert!(copy.status().starts_with("Tarragon 1.2.0 is installed."));
}

#[test]
fn an_install_after_the_restart_offer_changes_the_version_it_names() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    copy.press("Update");
    assert_eq!(copy.notice(), Some(ready()));
    copy.home.install("1.2.0", None).expect("install");
    copy.pass_look_interval();
    let version = "1.2.0".to_owned();
    assert_eq!(copy.notice(), Some(UpdateNotice::Ready { version }));
}

#[test]
fn a_rollback_in_a_terminal_takes_the_restart_offer_away() {
    for daily_check in [true, false] {
        let mut copy = Copy::new(good_release(), true);
        copy.settle();
        copy.press("Update");
        assert_eq!(copy.notice(), Some(ready()));
        if !daily_check {
            copy.turn_daily_check_off();
        }
        roll_back(&copy.home.places).expect("roll back");
        copy.pass_look_interval();
        assert_eq!(copy.notice(), None, "{daily_check}");
        let status = copy.status();
        let want = if daily_check {
            "Tarragon 1.1.0 is available."
        } else {
            "Tarragon 0.0.1 runs from the next start."
        };
        assert_eq!(status, want);
    }
}

#[test]
fn a_reinstall_after_a_rollback_brings_the_restart_offer_back() {
    for daily_check in [true, false] {
        let mut copy = Copy::new(good_release(), true);
        copy.settle();
        copy.press("Update");
        if !daily_check {
            copy.turn_daily_check_off();
        }
        roll_back(&copy.home.places).expect("roll back");
        copy.pass_look_interval();
        assert_eq!(copy.notice(), None, "{daily_check}");
        copy.home.install(NEW, None).expect("install");
        copy.pass_look_interval();
        assert_eq!(copy.notice(), Some(ready()), "{daily_check}");
    }
}

#[test]
fn a_reinstall_keeps_a_bar_hidden_that_the_user_hid_after_the_rollback() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    copy.press("Update");
    roll_back(&copy.home.places).expect("roll back");
    copy.pass_look_interval();
    let ctx = copy.rig.ctx.clone();
    copy.rig.app.check_for_update(&ctx, true);
    copy.settle();
    assert_eq!(copy.notice(), Some(available(true)));
    copy.press("Later");
    copy.home.install(NEW, None).expect("install");
    copy.pass_look_interval();
    assert_eq!(copy.notice(), None);
}

#[test]
fn a_rollback_takes_away_the_restart_offer_that_check_now_made() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    copy.home.install(NEW, None).expect("install");
    let ctx = copy.rig.ctx.clone();
    copy.rig.app.check_for_update(&ctx, true);
    copy.settle();
    assert_eq!(copy.notice(), Some(ready()));
    roll_back(&copy.home.places).expect("roll back");
    copy.pass_look_interval();
    assert_eq!(copy.notice(), None);
}

#[test]
fn a_rollback_and_a_reinstall_between_two_looks_end_with_the_restart_offer() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    copy.press("Update");
    roll_back(&copy.home.places).expect("roll back");
    let ctx = copy.rig.ctx.clone();
    copy.rig.app.check_for_update(&ctx, true);
    copy.settle();
    assert_eq!(copy.notice(), Some(available(true)));
    copy.home.install(NEW, None).expect("install");
    copy.pass_look_interval();
    assert_eq!(copy.notice(), Some(ready()));
}

#[test]
fn a_hidden_restart_offer_stays_hidden_when_a_check_names_its_version() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    copy.home.install("1.2.0", None).expect("install");
    copy.pass_look_interval();
    copy.press("Later");
    assert_eq!(copy.notice(), None);
    copy.set_source(naming("1.2.0"));
    copy.set_last_check(0);
    copy.pass_look_interval();
    assert_eq!(copy.notice(), None);
}

#[test]
fn the_restart_offer_returns_when_a_newer_release_is_withdrawn() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    copy.press("Update");
    for (latest, want) in [
        (
            "1.2.0",
            UpdateNotice::Available {
                version: "1.2.0".to_owned(),
                installs: true,
            },
        ),
        (NEW, ready()),
    ] {
        copy.set_source(naming(latest));
        copy.set_last_check(0);
        copy.pass_look_interval();
        assert_eq!(copy.notice(), Some(want));
    }
}

#[test]
fn an_install_replaces_the_reason_of_a_failed_update_whose_bar_is_hidden() {
    let mut copy = Copy::new(damaged_release(), true);
    copy.settle();
    copy.press("Update");
    copy.press("Later");
    copy.turn_daily_check_off();
    copy.home.install(NEW, None).expect("install");
    copy.pass_look_interval();
    assert_eq!(copy.notice(), None);
    let status = copy.status();
    assert!(
        status.starts_with("Tarragon 1.1.0 is installed."),
        "{status}"
    );
}

#[test]
fn a_click_on_update_after_a_newer_install_names_that_version() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    copy.home.install("1.2.0", None).expect("install");
    copy.press("Update");
    let version = "1.2.0".to_owned();
    assert_eq!(copy.notice(), Some(UpdateNotice::Ready { version }));
}

#[test]
fn the_updates_page_names_an_installed_version_whose_bar_is_hidden() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    copy.press("Later");
    copy.turn_daily_check_off();
    copy.home.install(NEW, None).expect("install");
    copy.pass_look_interval();
    assert_eq!(copy.notice(), None);
    let status = copy.status();
    assert!(
        status.starts_with("Tarragon 1.1.0 is installed."),
        "{status}"
    );
}

#[test]
fn the_answer_of_check_now_after_a_rollback_stays_on_the_updates_page() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    copy.press("Update");
    copy.turn_daily_check_off();
    roll_back(&copy.home.places).expect("roll back");
    let ctx = copy.rig.ctx.clone();
    copy.rig.app.check_for_update(&ctx, true);
    copy.settle();
    copy.pass_look_interval();
    assert_eq!(copy.notice(), Some(available(true)));
    assert_eq!(copy.status(), "Tarragon 1.1.0 is available.");
}

#[test]
fn an_install_of_an_older_version_keeps_the_offer_of_the_newer_one() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    copy.home.install("1.0.0", None).expect("install");
    copy.pass_look_interval();
    assert_eq!(copy.notice(), Some(available(true)));
    assert_eq!(copy.status(), "Tarragon 1.1.0 is available.");
}

#[test]
fn a_remembered_version_asks_for_a_frame_that_shows_it() {
    let mut copy = Copy::new(good_release(), true);
    copy.set_last_check(now() - 60);
    copy.end_animations();
    copy.remember(NEW);
    assert!(copy.look_asks_for_a_frame());
}

#[test]
fn an_install_from_a_terminal_asks_for_a_frame_that_shows_it() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    // The daily check asks for a frame too.
    copy.turn_daily_check_off();
    copy.end_animations();
    copy.home.install(NEW, None).expect("install");
    assert!(copy.look_asks_for_a_frame());
}

#[test]
fn check_now_counts_while_the_daily_check_runs() {
    let mut copy = Copy::new(good_release(), true);
    copy.settle();
    copy.press("Later");
    let ctx = copy.rig.ctx.clone();
    copy.rig.app.check_for_update(&ctx, false);
    copy.rig.app.check_for_update(&ctx, true);
    copy.settle();
    assert_eq!(copy.notice(), Some(available(true)));
}

#[test]
fn check_now_replaces_the_reason_of_a_failed_update_while_a_check_runs() {
    let mut copy = Copy::new(damaged_release(), true);
    copy.settle();
    copy.press("Update");
    // This server takes the request and never answers it.
    let server = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = server.local_addr().expect("an address");
    copy.set_source(Source::local(&format!("http://{address}")).expect("a source"));
    let ctx = copy.rig.ctx.clone();
    copy.rig.app.check_for_update(&ctx, false);
    copy.rig.app.check_for_update(&ctx, true);
    assert_eq!(copy.status(), "Looking for a new version...");
}

#[test]
fn a_click_on_update_counts_while_a_check_runs() {
    let mut copy = Copy::new(good_release(), true);
    copy.remember(NEW);
    copy.settle();
    let ctx = copy.rig.ctx.clone();
    copy.rig.app.check_for_update(&ctx, false);
    copy.rig.app.start_update(&ctx);
    copy.settle();
    assert_eq!(copy.notice(), Some(ready()));
}
