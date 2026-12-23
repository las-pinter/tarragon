//! The version folders, the link, and the uninstall.

use std::os::unix::fs::MetadataExt;

use tarragon_db::Database;

use super::super::PREVIOUS;
use super::super::backup::backup_path;
use super::*;

#[test]
fn an_install_and_uninstall_leave_only_the_user_data() {
    let home = Home::new();
    let data = home.places.data_root.clone();
    fs::create_dir_all(&data).expect("create the data folder");
    fs::write(data.join("tarragon.db"), "tags").expect("write the data");

    home.install("1.0.0", None).expect("install");
    assert_eq!(home.active_text(), "1.0.0");
    let version = home.dir.join(".local/lib/tarragon/versions/1.0.0");
    assert!(version.join("LICENSE").is_file());
    assert!(!version.join("data").exists());

    home.uninstall().expect("uninstall");
    let files: Vec<PathBuf> = snapshot(&home.dir)
        .into_iter()
        .filter(|(path, (bytes, _))| bytes.is_some() && !path.starts_with(home.dir.join("run")))
        .map(|(path, _)| path)
        .collect();
    assert_eq!(files, vec![data.join("tarragon.db")]);
    assert!(!home.dir.join(".local/lib/tarragon").exists());
}

#[test]
fn a_second_version_keeps_only_the_one_before() {
    let home = Home::new();
    for version in ["1.0.0", "1.1.0", "1.2.0"] {
        home.install(version, None).expect("install");
        assert_eq!(home.active_text(), version);
    }
    let mut kept: Vec<_> = fs::read_dir(home.places.versions())
        .expect("list the versions")
        .map(|entry| entry.expect("an entry").file_name())
        .collect();
    kept.sort();
    assert_eq!(kept, ["1.1.0", "1.2.0"]);
    assert_eq!(home.places.previous().as_deref(), Some("1.1.0"));
}

#[test]
fn the_same_version_installs_again_and_keeps_the_previous_one() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    home.install("1.1.0", None).expect("install");
    fs::remove_file(home.places.program("1.1.0")).expect("damage the program");
    home.install("1.1.0", None).expect("install again");
    assert_eq!(home.active_text(), "1.1.0");
    assert_eq!(home.places.previous().as_deref(), Some("1.0.0"));
}

#[test]
fn the_installed_program_can_repair_its_own_install() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    fs::remove_file(&home.places.link).expect("remove the link");
    let own = home.places.version_dir("1.0.0");
    let inode = || {
        fs::metadata(own.join("tarragon"))
            .expect("the program")
            .ino()
    };
    let before = inode();
    quiet(|tools| {
        install(&home.places, &own, "1.0.0", None, tools, &|db| {
            hold_under(db, &home.dir.join("run"))
        })
    })
    .expect("install from the installed folder");
    assert_eq!(home.active_text(), "1.0.0");
    assert_eq!(inode(), before, "the active program was replaced");
}

#[test]
fn a_foreign_program_in_the_link_place_is_kept() {
    let home = Home::new();
    let link = home.places.link.clone();
    fs::create_dir_all(link.parent().expect("a folder")).expect("create the bin folder");
    fs::write(&link, "mine").expect("write a program");
    let error = home.install("1.0.0", None).expect_err("must refuse");
    assert!(matches!(error, InstallError::LinkTaken(_)), "{error}");
    assert_eq!(fs::read_to_string(&link).expect("read"), "mine");
    assert!(!home.places.lib.exists());
}

#[test]
fn installing_another_version_copies_the_database_first() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    let db = home.places.db();
    fs::create_dir_all(home.places.data_root()).expect("create the data folder");
    let open = Database::open(&db).expect("open the database");
    open.initialize().expect("create the tables");
    open.set_setting("probe", "before").expect("write");
    let probe = || {
        let copy = Database::open(backup_path(&db)).expect("open the copy");
        copy.setting("probe").expect("read")
    };

    home.install("1.1.0", None).expect("install the next one");
    assert_eq!(probe().as_deref(), Some("before"));

    // A repair of the same version keeps the copy from before the change.
    open.set_setting("probe", "after").expect("write");
    home.install("1.1.0", None).expect("install again");
    assert_eq!(probe().as_deref(), Some("before"));
}

#[test]
fn a_switch_that_fails_keeps_the_active_version() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    home.install("1.1.0", None).expect("install");
    // A folder in the place of the state file makes its write fail.
    let previous = home.places.lib.join(PREVIOUS);
    fs::remove_file(&previous).expect("remove the state file");
    fs::create_dir(&previous).expect("block the state file");
    home.places.switch_to("1.0.0").expect_err("must fail");
    assert_eq!(home.active_text(), "1.1.0");
    let bin = home.places.link.parent().expect("a folder");
    assert_eq!(fs::read_dir(bin).expect("list").count(), 1);
}

#[test]
fn a_failed_copy_leaves_the_active_version() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    let empty = home.dir.join("empty");
    fs::create_dir(&empty).expect("create a folder");
    let result = quiet(|tools| {
        install(&home.places, &empty, "1.1.0", None, tools, &|db| {
            hold_under(db, &home.dir.join("run"))
        })
    });
    assert!(result.is_err());
    assert_eq!(home.active_text(), "1.0.0");
    assert!(!home.places.version_dir("1.1.0").exists());
}

#[test]
fn an_install_waits_for_no_other_install() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    let _held = home.places.lock().expect("hold the lock");
    let error = home.install("1.1.0", None).expect_err("must refuse");
    assert!(matches!(error, InstallError::Busy), "{error}");
}

#[test]
fn uninstall_refuses_while_the_app_runs() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    fs::create_dir_all(&home.places.data_root).expect("create the data folder");
    let running = hold_under(&home.places.db(), &home.dir.join("run")).expect("start");
    let error = home.uninstall().expect_err("must refuse");
    assert!(error.to_string().contains("close Tarragon"), "{error}");
    assert_eq!(home.active_text(), "1.0.0");
    drop(running);
    home.uninstall().expect("uninstall");
}

#[test]
fn uninstall_without_an_install_says_so() {
    let home = Home::new();
    let error = home.uninstall().expect_err("must refuse");
    assert!(matches!(error, InstallError::NotInstalled(_)), "{error}");
}

#[test]
fn a_relative_or_missing_home_is_refused() {
    for home in [None, Some("relative".into()), Some("".into())] {
        assert!(Places::from_values(home, None).is_err());
    }
}
