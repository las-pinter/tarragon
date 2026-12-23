//! The copy of portable data.

use tarragon_core::entity::TagSource;
use tarragon_db::Database;
use tarragon_db::repository::{ThumbnailWrite, WriteBatch};
use tarragon_db::settings::{SettingKey, SettingValue, Settings};

use super::super::import::ImportError;
use super::*;

/// A portable folder with a tag, a favorite, a setting, a thumbnail, and a
/// canvas. `cache_dir` is the chosen thumbnail folder.
fn portable(home: &Home, cache_dir: Option<&Path>) -> PathBuf {
    let folder = home.dir.join("portable");
    let data = folder.join("data");
    let thumb = data.join("cache/u/a.jpg");
    fs::create_dir_all(data.join("cache/u")).expect("create the cache");
    fs::create_dir_all(data.join("canvases")).expect("create the canvases");
    fs::write(&thumb, "thumb").expect("write the thumbnail");
    fs::write(data.join("canvases/b.tcanvas"), "canvas").expect("write the canvas");
    fs::write(folder.join("tarragon"), "old program").expect("write the program");
    let db = Database::open(data.join("tarragon.db")).expect("open");
    db.initialize().expect("create the schema");
    let link = |path: &Path| Some(path.to_string_lossy().into_owned());
    db.apply_writes(&WriteBatch {
        rows: vec![ThumbnailWrite {
            path: "/pics/a.png".to_owned(),
            mtime: 1,
            size: 2,
            width: 3,
            height: 4,
            cache_uuid: "u".to_owned(),
            thumbnail_cache_path: link(&thumb),
            preview_cache_path: None,
            full_cache_path: None,
            last_accessed: 5,
        }],
        ..WriteBatch::default()
    })
    .expect("write the row");
    let tag = db.ensure_tag("castle", TagSource::User).expect("a tag");
    db.add_tags_to_files_batch(&["/pics/a.png".to_owned()], &[tag])
        .expect("tag the file");
    db.add_favorite("/pics", None, 0).expect("a favorite");
    let settings = Settings::new(&db);
    settings
        .set(SettingKey::MaxMultiPreview, SettingValue::Int(7))
        .expect("a setting");
    if let Some(dir) = cache_dir {
        let text = SettingValue::Text(dir.to_string_lossy().into_owned());
        settings.set(SettingKey::CacheDir, text).expect("the cache");
    }
    folder
}

/// The setting in the copied database.
fn copied_setting(home: &Home, key: SettingKey) -> SettingValue {
    let db = Database::open(home.places.db()).expect("open the copy");
    Settings::new(&db).get(key).expect("read")
}

#[test]
fn an_import_copies_everything_and_leaves_the_source_as_it_was() {
    let home = Home::new();
    let folder = portable(&home, None);
    let before = snapshot(&folder);

    let done = home.install("1.0.0", Some(&folder)).expect("install");

    assert_eq!(snapshot(&folder), before);
    assert_eq!(done.imported.expect("an import").files, 3);
    let root = &home.places.data_root;
    let db = Database::open(home.places.db()).expect("open the copy");
    let paths = ["/pics/a.png".to_owned()];
    let tags = db.tags_for_files(&paths).expect("read the tags");
    assert_eq!(tags["/pics/a.png"][0].name, "castle");
    assert_eq!(db.list_favorites().expect("favorites")[0].path, "/pics");
    let row = db.thumbnail("/pics/a.png").expect("read").expect("a row");
    let thumb = PathBuf::from(row.thumbnail_cache_path.expect("a link"));
    assert_eq!(thumb, root.join("cache/u/a.jpg"));
    assert_eq!(fs::read_to_string(thumb).expect("read"), "thumb");
    let canvas = fs::read_to_string(root.join("canvases/b.tcanvas"));
    assert_eq!(canvas.expect("read the canvas"), "canvas");
    drop(db);
    assert_eq!(
        copied_setting(&home, SettingKey::MaxMultiPreview),
        SettingValue::Int(7)
    );
}

/// A copy that ended in a crash keeps its last changes in the log file.
#[test]
fn changes_left_in_the_write_ahead_log_are_copied() {
    let home = Home::new();
    let folder = portable(&home, None);
    let data = folder.join("data");
    let open = Database::open(data.join("tarragon.db")).expect("open");
    open.add_favorite("/late", None, 1).expect("a late change");
    // The files as a crash leaves them: copied away while the log is open.
    let crashed = home.dir.join("crashed");
    fs::create_dir_all(crashed.join("data")).expect("create the folder");
    for name in ["tarragon.db", "tarragon.db-wal"] {
        fs::copy(data.join(name), crashed.join("data").join(name)).expect("copy");
    }
    drop(open);
    let before = snapshot(&crashed);

    home.install("1.0.0", Some(&crashed)).expect("install");

    assert_eq!(snapshot(&crashed), before);
    let db = Database::open(home.places.db()).expect("open the copy");
    let favorites = db.list_favorites().expect("favorites");
    assert!(favorites.iter().any(|favorite| favorite.path == "/late"));
}

#[test]
fn the_data_folder_itself_can_be_named() {
    let home = Home::new();
    let folder = portable(&home, None);
    home.install("1.0.0", Some(&folder.join("data")))
        .expect("install");
    assert!(home.places.db().is_file());
}

#[test]
fn existing_data_stops_the_import() {
    let home = Home::new();
    let folder = portable(&home, None);
    fs::create_dir_all(&home.places.data_root).expect("create the data folder");
    let own = home.places.db();
    fs::write(&own, "my tags").expect("write the data");
    let error = home
        .install("1.0.0", Some(&folder))
        .expect_err("must refuse");
    assert!(
        matches!(error, InstallError::Import(ImportError::TargetExists(_))),
        "{error}"
    );
    assert_eq!(fs::read_to_string(own).expect("read"), "my tags");
    assert!(!home.places.link.exists());
}

#[test]
fn a_running_source_stops_the_import() {
    let home = Home::new();
    let folder = portable(&home, None);
    let db = folder.join("data/tarragon.db");
    let _running = hold_under(&db, &home.dir.join("run")).expect("start the source");
    let error = home
        .install("1.0.0", Some(&folder))
        .expect_err("must refuse");
    assert!(error.to_string().contains("is running"), "{error}");
    assert!(!home.places.data_root.exists());
}

#[test]
fn a_folder_without_data_is_refused() {
    let home = Home::new();
    let folder = home.dir.join("other");
    fs::create_dir_all(folder.join("data")).expect("create a folder");
    let error = home
        .install("1.0.0", Some(&folder))
        .expect_err("must refuse");
    assert!(
        matches!(error, InstallError::Import(ImportError::NoData(_))),
        "{error}"
    );
}

#[test]
fn a_database_that_cannot_open_leaves_no_copy() {
    let home = Home::new();
    let folder = home.dir.join("broken");
    fs::create_dir_all(folder.join("data")).expect("create a folder");
    fs::write(folder.join("data/tarragon.db"), [7u8; 4096]).expect("write noise");
    home.install("1.0.0", Some(&folder))
        .expect_err("must refuse");
    let share = home.dir.join(".local/share");
    assert_eq!(fs::read_dir(share).expect("list").count(), 0);
}

#[test]
fn a_chosen_cache_inside_the_portable_data_moves_along() {
    let home = Home::new();
    let inside = home.dir.join("portable/data/thumbs");
    let folder = portable(&home, Some(&inside));
    let done = home.install("1.0.0", Some(&folder)).expect("install");
    assert_eq!(done.imported.expect("an import").shared_cache, None);
    let moved = home.places.data_root.join("thumbs");
    assert_eq!(
        copied_setting(&home, SettingKey::CacheDir),
        SettingValue::Text(moved.to_string_lossy().into_owned())
    );
}

#[test]
fn a_chosen_cache_elsewhere_stays_and_is_reported() {
    let home = Home::new();
    let outside = home.dir.join("big-disk");
    let folder = portable(&home, Some(&outside));
    let done = home.install("1.0.0", Some(&folder)).expect("install");
    let shared = done.imported.expect("an import").shared_cache;
    assert_eq!(shared.as_deref(), Some(outside.as_path()));
    assert_eq!(
        copied_setting(&home, SettingKey::CacheDir),
        SettingValue::Text(outside.to_string_lossy().into_owned())
    );
}

#[test]
fn a_killed_import_is_removed_by_the_next_install() {
    let home = Home::new();
    let share = home.places.share.clone();
    let killed = share.join(".tarragon-import-1");
    let other = share.join(".tarragon-import-notes");
    for folder in [&killed, &other] {
        fs::create_dir_all(folder).expect("create a folder");
        fs::write(folder.join("file"), "half").expect("write a file");
    }
    home.install("1.0.0", None).expect("install");
    assert!(!killed.exists());
    assert!(other.join("file").is_file());
}
