//! Updates and rollbacks of an installed copy.

use std::fmt::Write as _;
use std::fs;
use std::io::{Cursor, Write as _};
use std::path::Path;

use ring::digest::{SHA256, digest};
use tarragon_db::Database;
use zip::write::{SimpleFileOptions, ZipWriter};

use super::super::apply::{is_skipped, parse_checksum, roll_back, update};
use super::super::command::{rollback_text, update_to_latest};
use super::*;
use crate::install::InstallError;
use crate::install::backup::backup_path;
use crate::install::tests::Home;

pub(crate) const NEW: &str = "1.1.0";
const TOP: &str = "tarragon-1.1.0-linux-x86_64-portable";

/// A program that prints `text`.
fn program(text: &str) -> String {
    format!("#!/bin/sh\necho '{text}'\n")
}

/// A release archive with `program` and entries that must not be unpacked.
pub(super) fn archive(program: &str) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    let entries = [
        (format!("{TOP}/tarragon"), program),
        (format!("{TOP}/LICENSE"), "license"),
        (format!("{TOP}/data/tarragon.db"), "foreign data"),
        (format!("{TOP}/../../escaped"), "escaped"),
        ("tarragon".to_owned(), "wrong place"),
    ];
    for (name, text) in entries {
        zip.start_file(name, options).expect("start an entry");
        zip.write_all(text.as_bytes()).expect("write an entry");
    }
    zip.finish().expect("finish the archive").into_inner()
}

pub(super) fn checksum_line(bytes: &[u8]) -> String {
    let mut line = String::new();
    for byte in digest(&SHA256, bytes).as_ref() {
        write!(line, "{byte:02x}").expect("write to a string");
    }
    line + &format!("  {TOP}.zip\n")
}

/// A server whose latest release is damaged.
pub(crate) fn damaged_release() -> Source {
    let bytes = archive(&program("tarragon 1.1.0"));
    release(Answer::whole(bytes), &checksum_line(b"another file"))
}

/// A server with one archive and one checksum file.
pub(super) fn release(archive: Answer, checksum: &str) -> Source {
    let path = format!("/releases/download/v{NEW}/{TOP}.zip");
    let latest = format!(r#"{{"tag_name":"v{NEW}"}}"#);
    serve(HashMap::from([
        ("/releases/latest".to_owned(), Answer::whole(latest)),
        (format!("{path}.sha256"), Answer::whole(checksum)),
        (path, archive),
    ]))
}

/// A server whose latest release works.
pub(crate) fn good_release() -> Source {
    let bytes = archive(&program("tarragon 1.1.0"));
    let line = checksum_line(&bytes);
    release(Answer::whole(bytes), &line)
}

fn run_update(home: &Home, source: &Source) -> Result<(), UpdateError> {
    let version = NEW.parse().expect("a version");
    update(
        &home.places,
        source,
        version,
        &home.places.db(),
        &mut |_, _| {},
    )
}

/// The names in the folder of the versions, also the hidden ones.
fn kept(home: &Home) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(home.dir.join(".local/lib/tarragon/versions"))
        .expect("list the versions")
        .map(|entry| {
            let name = entry.expect("an entry").file_name();
            name.into_string().expect("a plain name")
        })
        .collect();
    names.sort();
    names
}

/// The update must fail and leave version 1.0.0 as it was.
fn refused(source: &Source) -> UpdateError {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    let error = run_update(&home, source).expect_err("must refuse");
    assert_eq!(home.active_text(), "1.0.0");
    assert_eq!(kept(&home), ["1.0.0"]);
    error
}

#[test]
fn an_update_makes_the_new_version_active_and_keeps_the_old_one() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    let version = NEW.parse().expect("a version");
    let mut seen = Vec::new();
    update(
        &home.places,
        &good_release(),
        version,
        &home.places.db(),
        &mut |done, total| seen.push((done, total)),
    )
    .expect("update");

    assert_eq!(home.active_text(), program("tarragon 1.1.0"));
    assert_eq!(kept(&home), ["1.0.0", "1.1.0"]);
    let dir = home.dir.join(".local/lib/tarragon/versions/1.1.0");
    assert!(dir.join("LICENSE").is_file());
    assert!(!dir.join("data").exists());
    let (done, total) = *seen.last().expect("progress");
    assert!(done > 0);
    assert_eq!(Some(done), total);
}

#[test]
fn the_new_program_installs_its_own_menu_entry_after_an_update() {
    // It keeps its first argument beside itself.
    let text = "#!/bin/sh\necho \"$1\" >\"$0.started\"\necho 'tarragon 1.1.0'\n";
    let bytes = archive(text);
    let line = checksum_line(&bytes);
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    run_update(&home, &release(Answer::whole(bytes), &line)).expect("update");
    let started = home.places.program(NEW).with_extension("started");
    assert_eq!(fs::read_to_string(started).expect("read"), "install\n");
}

#[test]
fn a_program_that_cannot_write_its_menu_entry_is_still_updated() {
    let bytes = archive("#!/bin/sh\n[ \"$1\" = --version ] || exit 1\necho 'tarragon 1.1.0'\n");
    let line = checksum_line(&bytes);
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    run_update(&home, &release(Answer::whole(bytes), &line)).expect("update");
    assert_eq!(home.places.active().as_deref(), Some(NEW));
}

#[test]
fn the_terminal_update_needs_an_installed_copy() {
    let home = Home::new();
    let error = update_to_latest(&home.places, &good_release(), &home.places.db())
        .expect_err("must refuse");
    assert!(matches!(error, UpdateError::Portable), "{error}");
}

#[test]
fn the_terminal_update_says_what_it_did() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    let source = good_release();
    let run = || update_to_latest(&home.places, &source, &home.places.db()).expect("update");
    assert_eq!(
        run(),
        "Tarragon 1.1.0 is installed. A running Tarragon changes at its next start.\n"
    );
    assert_eq!(run(), "Tarragon 1.1.0 is the latest version.\n");
}

#[test]
fn a_wrong_checksum_leaves_the_old_version_active() {
    let error = refused(&damaged_release());
    assert!(matches!(error, UpdateError::Checksum), "{error}");
}

#[test]
fn a_cut_download_leaves_the_old_version_active() {
    let mut bytes = archive(&program("tarragon 1.1.0"));
    let line = checksum_line(&bytes);
    let promised = bytes.len();
    bytes.truncate(promised / 2);
    let error = refused(&release(
        Answer {
            body: bytes,
            promised,
        },
        &line,
    ));
    assert!(matches!(error, UpdateError::Net(_)), "{error}");
}

#[test]
fn a_program_that_does_not_start_leaves_the_old_version_active() {
    let broken = [
        "\u{7f}ELF but not really".to_owned(),
        "#!/bin/sh\nexit 1\n".to_owned(),
        "#!/bin/sh\necho 'tarragon 1.1.0'\nexit 1\n".to_owned(),
        program("tarragon 1.0.0"),
    ];
    for text in broken {
        let bytes = archive(&text);
        let line = checksum_line(&bytes);
        let error = refused(&release(Answer::whole(bytes), &line));
        assert!(matches!(error, UpdateError::Start(_)), "{text}: {error}");
    }
}

#[test]
fn a_missing_release_leaves_the_old_version_active() {
    let error = refused(&serve(HashMap::new()));
    assert!(matches!(error, UpdateError::Net(_)), "{error}");
}

#[test]
fn a_portable_copy_is_not_updated() {
    let home = Home::new();
    let error = run_update(&home, &good_release()).expect_err("must refuse");
    assert!(matches!(error, UpdateError::Install(_)), "{error}");
    assert!(!home.dir.join(".local").exists());
}

#[test]
fn two_updates_do_not_run_together() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    let _lock = home.places.lock().expect("the lock");
    let error = run_update(&home, &good_release()).expect_err("must refuse");
    assert_eq!(error.to_string(), "another install or update is running");
}

#[test]
fn the_database_is_copied_while_the_app_has_it_open() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    let db = home.places.db();
    fs::create_dir_all(db.parent().expect("a folder")).expect("create the data folder");
    let open = Database::open(&db).expect("open the database");
    open.initialize().expect("create the tables");
    open.set_setting("probe", "before").expect("write");

    run_update(&home, &good_release()).expect("update");
    open.set_setting("probe", "after").expect("write");

    let copy = Database::open(backup_path(&db)).expect("open the copy");
    assert_eq!(
        copy.setting("probe").expect("read").as_deref(),
        Some("before")
    );
}

#[test]
fn a_rollback_returns_to_the_old_version_and_skips_the_new_one() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    run_update(&home, &good_release()).expect("update");
    let new: Version = NEW.parse().expect("a version");
    assert!(!is_skipped(&home.places, new));

    assert_eq!(roll_back(&home.places).expect("roll back"), "1.0.0");
    assert_eq!(home.active_text(), "1.0.0");
    assert!(is_skipped(&home.places, new));
    assert!(!is_skipped(
        &home.places,
        "1.2.0".parse().expect("a version")
    ));

    run_update(&home, &good_release()).expect("update again");
    assert!(!is_skipped(&home.places, new));
}

/// Put a script of the user in the place of the link.
fn replace_link(home: &Home) {
    fs::remove_file(home.places.link()).expect("remove the link");
    fs::write(home.places.link(), "mine").expect("write a script");
}

#[test]
fn an_update_keeps_a_foreign_program_in_the_link_place() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    replace_link(&home);
    let error = run_update(&home, &good_release()).expect_err("must refuse");
    assert!(
        matches!(error, UpdateError::Install(InstallError::LinkTaken(_))),
        "{error}"
    );
    assert_eq!(home.active_text(), "mine");
}

#[test]
fn a_rollback_keeps_a_foreign_program_in_the_link_place() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    home.install("1.1.0", None).expect("install");
    replace_link(&home);
    let error = roll_back(&home.places).expect_err("must refuse");
    assert!(
        matches!(error, UpdateError::Install(InstallError::LinkTaken(_))),
        "{error}"
    );
    assert_eq!(home.active_text(), "mine");
}

#[test]
fn a_late_update_changes_nothing_when_that_version_or_a_later_one_is_active() {
    for active in [NEW, "1.2.0"] {
        let home = Home::new();
        home.install(active, None).expect("install");
        let backup = backup_path(&home.places.db());
        fs::create_dir_all(home.places.data_root()).expect("create the data folder");
        Database::open(home.places.db()).expect("create the database");
        run_update(&home, &good_release()).expect("nothing to do");
        assert_eq!(home.active_text(), active);
        assert!(!backup.exists());
    }
}

#[test]
fn a_killed_download_goes_with_the_next_update() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    let left = home
        .places
        .scratch("download")
        .with_file_name(".download-1");
    fs::write(&left, "half").expect("write a leftover");
    run_update(&home, &good_release()).expect("update");
    assert_eq!(kept(&home), ["1.0.0", "1.1.0"]);
}

#[test]
fn a_rollback_without_a_previous_version_is_refused() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    let error = roll_back(&home.places).expect_err("must refuse");
    assert!(matches!(error, UpdateError::NoPrevious), "{error}");
    assert_eq!(home.active_text(), "1.0.0");
}

#[test]
fn an_uninstall_after_a_rollback_leaves_no_program_files() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    run_update(&home, &good_release()).expect("update");
    roll_back(&home.places).expect("roll back");
    home.uninstall().expect("uninstall");
    assert!(!home.dir.join(".local/lib/tarragon").exists());
}

#[test]
fn only_a_program_below_the_installed_versions_updates_itself() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    let program = home.dir.join(".local/lib/tarragon/versions/1.0.0/tarragon");
    assert!(home.places.runs(&program));
    assert!(!home.places.runs(&home.dir.join("tarragon")));
    fs::remove_file(home.dir.join(".local/lib/tarragon/installed")).expect("remove the marker");
    assert!(!home.places.runs(&program));
}

#[test]
fn a_checksum_line_must_name_the_archive() {
    // The published SHA-256 example for "abc" (FIPS 180-2).
    let hex = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let abc = digest(&SHA256, b"abc");
    for good in [format!("{hex}  a.zip\n"), format!("{hex} *a.zip")] {
        assert_eq!(
            parse_checksum(&good, "a.zip").as_deref(),
            Some(abc.as_ref())
        );
    }
    for bad in [
        String::new(),
        hex.to_owned(),
        format!("{hex}  b.zip"),
        format!("{}  a.zip", &hex[1..]),
        format!("{}  a.zip", hex.replace('b', "g")),
        format!("{}  a.zip", "é".repeat(32)),
    ] {
        assert_eq!(parse_checksum(&bad, "a.zip"), None, "{bad}");
    }
}

#[test]
fn the_rollback_text_names_the_database_copy_only_when_there_is_one() {
    let home = Home::new();
    let backup = home.dir.join("copy.db");
    let named = |path: &Path| rollback_text("1.0.0", path).contains("copy.db");
    assert!(!named(&backup));
    fs::write(&backup, "copy").expect("write");
    assert!(named(&backup));
}
