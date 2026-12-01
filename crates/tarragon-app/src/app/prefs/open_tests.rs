//! Tests of File, Open Folder and the cache folder Browse button. A fake
//! dialog answers, so no window opens; every frame is headless.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::Id;
use tarragon_db::settings::{SettingKey, SettingValue, Settings};
use tarragon_ui::prefs::Group;

use super::super::preview_tests::Rig;
use super::open::{HOME_ID, PICKER_ID, Shared};
use crate::app::{App, Startup};
use crate::logging::ring::LogRing;
use crate::picker::{Dialog, Picker};
use crate::thumbs::ExitWait;

/// How long a test waits for the dialog thread or an open before it fails.
const LIMIT: Duration = Duration::from_secs(10);

/// A dialog that answers at once with a fixed folder, or cancels.
struct FakeDialog(Option<PathBuf>);

impl Dialog for FakeDialog {
    fn pick(&self, _start: Option<&Path>) -> Option<PathBuf> {
        self.0.clone()
    }

    fn save_file(&self, _start: Option<&Path>, _file_name: &str) -> Option<PathBuf> {
        self.0.clone()
    }
}

/// Put a picker over a fake dialog into the context. The receiver gets one
/// signal each time the dialog has answered, so a test never guesses.
fn install(rig: &Rig, answer: Option<PathBuf>) -> Receiver<()> {
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let ctx = rig.ctx.clone();
    let picker = Picker::with_dialog(Box::new(FakeDialog(answer)), move || {
        let _ = tx.lock().expect("signal lock").send(());
        ctx.request_repaint();
    });
    let shared: Shared = Arc::new(Mutex::new(picker));
    rig.ctx
        .data_mut(|data| data.insert_temp(Id::new(PICKER_ID), shared));
    rx
}

/// Wait for the dialog answer, then draw the frame that takes it.
fn take_answer(rig: &mut Rig, answered: &Receiver<()>) {
    answered.recv_timeout(LIMIT).expect("the dialog answers");
    rig.frame(Vec::new());
}

/// Draw frames until `done` holds, or fail after [`LIMIT`].
fn frames_until(rig: &mut Rig, what: &str, done: impl Fn(&mut App) -> bool) {
    let end = Instant::now() + LIMIT;
    while !done(&mut rig.app) {
        assert!(Instant::now() < end, "{what}");
        rig.frame(Vec::new());
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Make a folder with one picture in it.
fn make_folder(path: &Path) {
    std::fs::create_dir_all(path).expect("make the folder");
    image::RgbaImage::new(8, 8)
        .save(path.join("a.png"))
        .expect("write a png");
}

/// Choose File, Open Folder.
fn choose_open_folder(rig: &mut Rig) {
    rig.click("File", false);
    rig.click("Open Folder...", false);
}

/// The text of `path` as the database stores it.
fn stored_text(path: &Path) -> String {
    tarragon_core::path_key::path_key(path)
}

fn roots_in_db(rig: &Rig) -> Vec<String> {
    rig.app.db.list_library_roots().expect("list the roots")
}

#[test]
fn a_folder_outside_home_is_stored_shown_and_opened() {
    let mut rig = Rig::new(&[], &[], 9);
    let art = rig.dir.0.join("art").join("sketches");
    make_folder(&art);
    // The temp folder can sit under the real home, so name a home that does not hold it.
    let home = rig.dir.0.join("elsewhere").join("home");
    rig.ctx
        .data_mut(|data| data.insert_temp(Id::new(HOME_ID), home));
    let answered = install(&rig, Some(art.clone()));
    choose_open_folder(&mut rig);
    take_answer(&mut rig, &answered);
    assert_eq!(roots_in_db(&rig), [stored_text(&art)]);
    assert!(rig.app.shell.sidebar_mut().roots().contains(&art));
    frames_until(&mut rig, "the folder never opened", |app| {
        app.shell.sidebar_mut().open_folder() == Some(art.as_path())
    });
    let shown = rig.app.shell.gallery_mut().folder().map(Path::to_path_buf);
    assert_eq!(shown, dunce::canonicalize(&art).ok());
}

#[test]
fn a_folder_under_home_adds_no_root() {
    let mut rig = Rig::new(&[], &[], 9);
    let home = rig.dir.0.join("home");
    let pics = home.join("pics");
    make_folder(&pics);
    rig.app.open_picked(&pics, Some(&home));
    assert_eq!(roots_in_db(&rig), Vec::<String>::new());
    frames_until(&mut rig, "the folder never opened", |app| {
        app.shell.sidebar_mut().open_folder() == Some(pics.as_path())
    });
}

#[test]
fn a_folder_under_a_saved_root_adds_nothing_and_opens() {
    let mut rig = Rig::new(&[], &[], 9);
    let art = rig.dir.0.join("art");
    let sub = art.join("sketches");
    make_folder(&sub);
    rig.app
        .db
        .add_library_root(&art.to_string_lossy())
        .expect("save the root");
    rig.app.open_picked(&sub, None);
    assert_eq!(roots_in_db(&rig), [stored_text(&art)]);
    frames_until(&mut rig, "the folder never opened", |app| {
        app.shell.sidebar_mut().open_folder() == Some(sub.as_path())
    });
}

#[test]
fn a_cancelled_open_folder_changes_nothing() {
    let mut rig = Rig::new(&[], &[], 9);
    let before = rig.app.shell.sidebar_mut().roots().to_vec();
    let answered = install(&rig, None);
    choose_open_folder(&mut rig);
    take_answer(&mut rig, &answered);
    assert_eq!(roots_in_db(&rig), Vec::<String>::new());
    assert_eq!(rig.app.shell.sidebar_mut().roots(), before);
    assert_eq!(rig.app.shell.sidebar_mut().open_folder(), None);
}

#[test]
fn the_saved_root_is_in_the_tree_after_a_restart() {
    let rig = Rig::new(&[], &[], 9);
    let art = rig.dir.0.join("art");
    std::fs::create_dir_all(&art).expect("make the root");
    rig.app
        .db
        .add_library_root(&art.to_string_lossy())
        .expect("save the root");
    let (_filter, control) = crate::logging::LogControl::new_filter();
    let startup = Startup {
        folder: None,
        close_when_loaded: false,
        exit_wait: ExitWait::default(),
        crash_dir: None,
        perf_log: None,
        frame_run: false,
    };
    let path = rig.dir.0.join("tarragon.db");
    let mut second = App::open(&path, LogRing::new(), control, None, startup).expect("reopen");
    assert!(second.shell.sidebar_mut().roots().contains(&art));
}

#[test]
fn the_cache_browse_answer_fills_the_field_and_saves_only_on_ok() {
    let mut rig = Rig::new(&[], &[], 9);
    let cache = rig.dir.0.join("cache");
    std::fs::create_dir_all(&cache).expect("make the folder");
    let values = crate::prefs::load(&rig.app.db);
    rig.app.shell.prefs_mut().open(values, "unknown".to_owned());
    rig.app.shell.prefs_mut().show_group(Group::Cache);
    for _ in 0..4 {
        rig.frame(Vec::new());
    }
    let answered = install(&rig, Some(cache.clone()));
    rig.click("Browse...", false);
    take_answer(&mut rig, &answered);
    let stored = |rig: &Rig| Settings::new(&rig.app.db).get(SettingKey::CacheDir);
    assert_eq!(stored(&rig).expect("read"), SettingValue::None);
    rig.click("Save", false);
    assert_eq!(
        stored(&rig).expect("read"),
        SettingValue::Text(cache.to_string_lossy().into_owned())
    );
}

#[test]
fn a_cancelled_cache_browse_leaves_the_field_alone() {
    let mut rig = Rig::new(&[], &[], 9);
    let values = crate::prefs::load(&rig.app.db);
    rig.app.shell.prefs_mut().open(values, "unknown".to_owned());
    rig.app.shell.prefs_mut().show_group(Group::Cache);
    for _ in 0..4 {
        rig.frame(Vec::new());
    }
    let answered = install(&rig, None);
    rig.click("Browse...", false);
    take_answer(&mut rig, &answered);
    rig.click("Save", false);
    let read = Settings::new(&rig.app.db).get(SettingKey::CacheDir);
    assert_eq!(read.expect("read"), SettingValue::None);
}

#[test]
fn the_export_dialog_answer_writes_the_png() {
    let mut rig = Rig::new(&[], &[], 9);
    rig.app.create_canvas(&rig.ctx);
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            canvas.items.push(tarragon_canvas::Item {
                transform: tarragon_canvas::Transform::new([0.0, 0.0], [40.0, 30.0]),
                locked: false,
                kind: tarragon_canvas::ItemKind::Rect {
                    ink: tarragon_canvas::Ink {
                        rgba: [255, 0, 0, 255],
                    },
                    width: 2.0,
                },
            });
        });
    }
    let destination = rig.dir.0.join("board.png");
    let answered = install(&rig, Some(destination.clone()));
    rig.app.begin_canvas_export(&rig.ctx, 1.0);
    take_answer(&mut rig, &answered);
    frames_until(&mut rig, "the export writes the PNG", |app| {
        destination.is_file() && app.shell.canvas().notice() == Some("Exported board.png")
    });
    let written = image::open(&destination).expect("the PNG decodes");
    assert!(written.width() >= 40 && written.height() >= 30);
}

#[test]
fn a_second_export_is_refused_while_the_dialog_waits() {
    let mut rig = Rig::new(&[], &[], 9);
    rig.app.create_canvas(&rig.ctx);
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            canvas.items.push(tarragon_canvas::Item {
                transform: tarragon_canvas::Transform::new([0.0, 0.0], [40.0, 30.0]),
                locked: false,
                kind: tarragon_canvas::ItemKind::Rect {
                    ink: tarragon_canvas::Ink {
                        rgba: [255, 0, 0, 255],
                    },
                    width: 2.0,
                },
            });
        });
    }
    let destination = rig.dir.0.join("once.png");
    let answered = install(&rig, Some(destination.clone()));
    rig.app.begin_canvas_export(&rig.ctx, 1.0);
    assert!(rig.app.canvas_export_pending.is_some());
    rig.app.begin_canvas_export(&rig.ctx, 2.0);
    assert_eq!(
        rig.app.shell.canvas().notice(),
        Some("An export is already running")
    );
    // The first request still owns the dialog answer.
    take_answer(&mut rig, &answered);
    frames_until(&mut rig, "the export writes the PNG", |app| {
        destination.is_file() && app.shell.canvas().notice() == Some("Exported once.png")
    });
}

#[test]
fn a_cancelled_export_clears_the_pending_plan_and_the_notice() {
    let mut rig = Rig::new(&[], &[], 9);
    rig.app.create_canvas(&rig.ctx);
    {
        let open = rig.app.canvas.as_mut().expect("the canvas opens");
        open.document.edit(|canvas| {
            canvas.items.push(tarragon_canvas::Item {
                transform: tarragon_canvas::Transform::new([0.0, 0.0], [40.0, 30.0]),
                locked: false,
                kind: tarragon_canvas::ItemKind::Rect {
                    ink: tarragon_canvas::Ink {
                        rgba: [255, 0, 0, 255],
                    },
                    width: 2.0,
                },
            });
        });
    }
    let answered = install(&rig, None);
    rig.app.begin_canvas_export(&rig.ctx, 1.0);
    assert!(rig.app.canvas_export_pending.is_some());
    // A second request leaves its refusal in the notice line; the cancel
    // takes it down with the pending plan.
    rig.app.begin_canvas_export(&rig.ctx, 2.0);
    assert_eq!(
        rig.app.shell.canvas().notice(),
        Some("An export is already running")
    );
    take_answer(&mut rig, &answered);
    assert!(rig.app.canvas_export_pending.is_none());
    assert!(rig.app.canvas_export.is_none());
    assert_eq!(rig.app.shell.canvas().notice(), None);
}

#[test]
fn a_cancelled_relink_clears_the_pending_item_and_the_notice() {
    use crate::picker::Purpose;

    let mut rig = Rig::new(&[], &[], 9);
    // A cancelled relink must not leave the stale notice from a bad pick.
    rig.app
        .shell
        .canvas_mut()
        .set_notice(Some("That file cannot be shown".to_owned()));
    rig.app.canvas_relink = Some((0, "/refs/gone.png".to_owned()));
    let answered = install(&rig, None);
    assert!(
        super::open::ask_dialog(&rig.ctx, Purpose::CanvasRelink, None),
        "the dialog starts"
    );
    take_answer(&mut rig, &answered);
    assert_eq!(rig.app.canvas_relink, None, "the pending item is cleared");
    assert_eq!(
        rig.app.shell.canvas().notice(),
        None,
        "the notice is cleared"
    );
}
