use std::path::PathBuf;

use super::*;

/// A temporary folder that removes itself on drop.
pub(super) struct TempDir(pub(super) PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A database with the given `(extension, template)` rows.
pub(super) fn db_with(rows: &[(&str, &str)]) -> (TempDir, Database) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "tarragon-app-editor-{}-{id}",
        tarragon_core::testing::run_tag()
    ));
    std::fs::create_dir_all(&dir).expect("create the temp dir");
    let dir = TempDir(dir);
    let db = Database::open(dir.0.join("t.db")).expect("open");
    db.initialize().expect("initialize");
    for (extension, template) in rows {
        db.upsert_editor_association(extension, template)
            .expect("upsert");
    }
    (dir, db)
}

fn os(items: &[&str]) -> Vec<OsString> {
    items.iter().map(OsString::from).collect()
}

#[test]
fn extension_template_keeps_spaces_and_ignores_case() {
    let (_dir, db) = db_with(&[("psd", "krita \"{file}\"")]);
    let launch = resolve(&db, Path::new("/a/b c/x.PSD")).expect("resolve");
    assert_eq!(launch.program, OsString::from("krita"));
    assert_eq!(launch.args, os(&["/a/b c/x.PSD"]));
}

#[test]
fn fallback_template_serves_other_extensions() {
    let (_dir, db) = db_with(&[("*", "gimp --new {file}")]);
    let launch = resolve(&db, Path::new("/a/x.png")).expect("resolve");
    assert_eq!(launch.program, OsString::from("gimp"));
    assert_eq!(launch.args, os(&["--new", "/a/x.png"]));
}

#[test]
fn extension_template_beats_fallback() {
    let (_dir, db) = db_with(&[("*", "gimp {file}"), ("psd", "krita {file}")]);
    let launch = resolve(&db, Path::new("/a/x.psd")).expect("resolve");
    assert_eq!(launch.program, OsString::from("krita"));
}

#[test]
fn template_without_placeholder_gets_path_last() {
    let (_dir, db) = db_with(&[("png", "viewer")]);
    let launch = resolve(&db, Path::new("/a/x.png")).expect("resolve");
    assert_eq!(launch.program, OsString::from("viewer"));
    assert_eq!(launch.args, os(&["/a/x.png"]));
}

#[test]
fn placeholder_inside_an_argument_is_replaced() {
    let (_dir, db) = db_with(&[("png", "ed --open={file} -v")]);
    let launch = resolve(&db, Path::new("/a/x.png")).expect("resolve");
    assert_eq!(launch.args, os(&["--open=/a/x.png", "-v"]));
}

#[cfg(unix)]
#[test]
fn a_name_that_is_not_text_reaches_an_argument_unchanged() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let (_dir, db) = db_with(&[("png", "ed --open={file}+{file}")]);
    let path = Path::new(OsStr::from_bytes(b"/a/x\xff.png"));
    let launch = resolve(&db, path).expect("resolve");
    let want = OsString::from_vec(b"--open=/a/x\xff.png+/a/x\xff.png".to_vec());
    assert_eq!(launch.args, [want]);
}

#[cfg(target_os = "linux")]
#[test]
fn no_template_gives_the_system_opener() {
    let (_dir, db) = db_with(&[]);
    let launch = resolve(&db, Path::new("/a/x.png")).expect("resolve");
    assert_eq!(launch.program, OsString::from("xdg-open"));
    assert_eq!(launch.args, os(&["/a/x.png"]));
}

#[cfg(target_os = "windows")]
#[test]
fn the_windows_opener_passes_the_path_to_explorer_with_no_shell() {
    let (_dir, db) = db_with(&[]);
    let path = Path::new(r"C:\a\b&calc.png");
    let launch = resolve(&db, path).expect("resolve");
    assert_eq!(launch.program, OsString::from("explorer.exe"));
    assert_eq!(launch.args, vec![path.as_os_str().to_owned()]);
}

#[cfg(target_os = "linux")]
#[test]
fn blank_template_gives_the_system_opener() {
    let (_dir, db) = db_with(&[("png", "   "), ("*", "")]);
    let launch = resolve(&db, Path::new("/a/x.png")).expect("resolve");
    assert_eq!(launch.program, OsString::from("xdg-open"));
}

#[test]
fn blank_extension_template_falls_through_to_fallback() {
    let (_dir, db) = db_with(&[("png", " "), ("*", "gimp")]);
    let launch = resolve(&db, Path::new("/a/x.png")).expect("resolve");
    assert_eq!(launch.program, OsString::from("gimp"));
}

#[test]
fn file_without_extension_uses_only_the_fallback() {
    let (_dir, db) = db_with(&[("png", "viewer"), ("*", "gimp")]);
    let launch = resolve(&db, Path::new("/a/README")).expect("resolve");
    assert_eq!(launch.program, OsString::from("gimp"));
}

#[test]
fn empty_program_after_split_is_ignored() {
    let (_dir, db) = db_with(&[("png", "\"\" {file}"), ("*", "gimp")]);
    let launch = resolve(&db, Path::new("/a/x.png")).expect("resolve");
    assert_eq!(launch.program, OsString::from("gimp"));
}

#[test]
fn split_handles_quotes_and_white_space() {
    assert_eq!(split_template("  a  \"b c\" d\te "), ["a", "b c", "d", "e"]);
    assert_eq!(split_template("x\"y z\"w"), ["xy zw"]);
    assert_eq!(split_template("a \"\" b"), ["a", "", "b"]);
    assert_eq!(split_template(" \t ").len(), 0);
}

#[test]
fn split_keeps_the_rest_of_an_unclosed_quote() {
    assert_eq!(split_template("a \"b c d"), ["a", "b c d"]);
}

#[test]
fn placeholder_in_the_program_part_does_not_count() {
    let (_dir, db) = db_with(&[("png", "{file}x viewer")]);
    let launch = resolve(&db, Path::new("/a/x.png")).expect("resolve");
    assert_eq!(launch.program, OsString::from("{file}x"));
    assert_eq!(launch.args, os(&["viewer", "/a/x.png"]));
}

#[test]
fn spawn_of_a_missing_program_is_not_found() {
    let launch = Launch {
        program: "tarragon-no-such-editor".into(),
        args: vec![],
    };
    let error = spawn_with_path(&launch, None).expect_err("must fail");
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[test]
fn open_of_a_missing_program_names_it() {
    let (_dir, db) = db_with(&[("*", "tarragon-no-such-editor {file}")]);
    let error = open(&db, Path::new("/a/x.png")).expect_err("must fail");
    assert!(matches!(error, OpenError::Spawn { .. }));
    assert!(error.to_string().contains("tarragon-no-such-editor"));
}

/// Wait up to three seconds for `path` to hold a full line.
#[cfg(unix)]
pub(super) fn wait_for_text(path: &Path) -> Option<String> {
    for _ in 0..60 {
        if let Ok(text) = std::fs::read_to_string(path)
            && text.ends_with('\n')
        {
            return Some(text);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    None
}

#[cfg(unix)]
#[test]
fn spawn_returns_before_the_child_ends() {
    // The child waits for `release` (20 s at most), then writes `done`. A
    // spawn that waited for the child would return only after `done`.
    let (dir, _db) = db_with(&[]);
    let release = dir.0.join("release");
    let done = dir.0.join("done");
    let script =
        "i=0; while [ ! -e \"$1\" ] && [ $i -lt 400 ]; do sleep 0.05; i=$((i+1)); done; : > \"$2\"";
    let mut args = os(&["-c", script, "sh"]);
    args.push(release.clone().into_os_string());
    args.push(done.clone().into_os_string());
    let launch = Launch {
        program: "sh".into(),
        args,
    };
    spawn_with_path(&launch, None).expect("spawn");
    assert!(!done.exists(), "spawn waited for the child to end");
    std::fs::write(&release, b"").expect("release the child");
    assert!(
        (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            done.exists()
        }),
        "the released child ends"
    );
    let launch = Launch {
        program: "true".into(),
        args: vec![],
    };
    spawn_with_path(&launch, None).expect("spawn true");
}

#[cfg(unix)]
#[test]
fn open_runs_the_fallback_template() {
    let (dir, db) = db_with(&[]);
    let out = dir.0.join("out.txt");
    let template = format!("sh -c \"echo $0 > {}\" {{file}}", out.display());
    db.upsert_editor_association("*", &template)
        .expect("upsert");
    open(&db, Path::new("/a/x.png")).expect("open");
    assert_eq!(wait_for_text(&out).as_deref(), Some("/a/x.png\n"));
}

#[cfg(target_os = "linux")]
#[test]
fn open_without_template_runs_the_system_opener() {
    use std::os::unix::fs::PermissionsExt;

    let (dir, db) = db_with(&[]);
    let out = dir.0.join("arg.txt");
    let bin = dir.0.join("bin");
    std::fs::create_dir_all(&bin).expect("create bin");
    let script = bin.join("xdg-open");
    std::fs::write(
        &script,
        format!("#!/bin/sh\necho \"$1\" > {}\n", out.display()),
    )
    .expect("write script");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    open_with_path(&db, Path::new("/a/x.png"), Some(bin.as_os_str())).expect("open");
    assert_eq!(wait_for_text(&out).as_deref(), Some("/a/x.png\n"));
}

#[cfg(target_os = "linux")]
#[test]
fn the_file_manager_gets_the_folder_and_not_the_file() {
    use std::os::unix::fs::PermissionsExt;

    let (dir, _db) = db_with(&[]);
    let out = dir.0.join("arg.txt");
    let bin = dir.0.join("bin");
    std::fs::create_dir_all(&bin).expect("create bin");
    let script = bin.join("xdg-open");
    std::fs::write(
        &script,
        format!("#!/bin/sh\necho \"$1\" > {}\n", out.display()),
    )
    .expect("write script");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    open_folder_with_path(Path::new("/a/b/x.png"), Some(bin.as_os_str())).expect("open");
    assert_eq!(wait_for_text(&out).as_deref(), Some("/a/b\n"));
}

#[cfg(unix)]
#[test]
fn a_missing_file_manager_opener_is_a_spawn_error() {
    let (dir, _db) = db_with(&[]);
    let empty = dir.0.join("empty");
    std::fs::create_dir_all(&empty).expect("create the empty folder");
    let error = open_folder_with_path(Path::new("/a/b/x.png"), Some(empty.as_os_str()))
        .expect_err("must fail");
    assert!(matches!(error, OpenError::Spawn { .. }));
}

#[test]
fn files_row_gives_a_list_route_with_all_paths() {
    let (_dir, db) = db_with(&[("png", "gimp {files}")]);
    let route = resolve_route(&db, Path::new("/a/x.png")).expect("route");
    let Route::List { key, line } = route else {
        panic!("expected a list route");
    };
    assert_eq!(key, "gimp {files}");
    assert_eq!(line.list, ListKind::Many);
    assert!(!line.uri);
    let files: Vec<PathBuf> = ["/a/1.png", "/a/2.png", "/a/3.png"]
        .iter()
        .map(PathBuf::from)
        .collect();
    let launch = line.launch(&files);
    assert_eq!(launch.program, OsString::from("gimp"));
    assert_eq!(launch.args, os(&["/a/1.png", "/a/2.png", "/a/3.png"]));
}

#[test]
fn files_row_keeps_arguments_before_and_after_the_slot() {
    let (_dir, db) = db_with(&[("*", "ed --new {files} -v")]);
    let route = resolve_route(&db, Path::new("/a/x.png")).expect("route");
    let Route::List { line, .. } = route else {
        panic!("expected a list route");
    };
    let launch = line.launch(&[PathBuf::from("/a/1.png")]);
    assert_eq!(launch.args, os(&["--new", "/a/1.png", "-v"]));
}

#[test]
fn file_row_and_plain_row_stay_single_like_resolve() {
    for template in ["krita \"{file}\"", "viewer"] {
        let (_dir, db) = db_with(&[("psd", template)]);
        let path = Path::new("/a/b c/x.psd");
        let route = resolve_route(&db, path).expect("route");
        let expected = resolve(&db, path).expect("resolve");
        assert_eq!(route, Route::Single(expected), "template {template}");
    }
}

#[test]
fn files_inside_a_longer_argument_is_not_a_list_slot() {
    let (_dir, db) = db_with(&[("png", "ed --open={files}")]);
    let path = Path::new("/a/x.png");
    let route = resolve_route(&db, path).expect("route");
    let Route::Single(launch) = route else {
        panic!("expected a single route");
    };
    assert_eq!(launch.args, os(&["--open={files}", "/a/x.png"]));
    assert_eq!(launch, resolve(&db, path).expect("resolve"));
}

#[test]
fn file_and_files_together_give_a_single_route() {
    let (_dir, db) = db_with(&[("png", "ed {file} {files}")]);
    let route = resolve_route(&db, Path::new("/a/x.png")).expect("route");
    let Route::Single(launch) = route else {
        panic!("expected a single route");
    };
    assert_eq!(launch.args, os(&["/a/x.png", "{files}"]));
}

#[test]
fn extension_files_row_beats_the_fallback_row() {
    let (_dir, db) = db_with(&[("*", "gimp {file}"), ("psd", "krita {files}")]);
    let route = resolve_route(&db, Path::new("/a/x.PSD")).expect("route");
    assert!(matches!(route, Route::List { ref key, .. } if key == "krita {files}"));
    let route = resolve_route(&db, Path::new("/a/x.png")).expect("route");
    assert!(matches!(route, Route::Single(_)));
}

#[test]
fn fallback_files_row_serves_other_extensions() {
    let (_dir, db) = db_with(&[("psd", "krita {file}"), ("*", "gimp {files}")]);
    let route = resolve_route(&db, Path::new("/a/x.png")).expect("route");
    assert!(matches!(route, Route::List { ref key, .. } if key == "gimp {files}"));
}

#[test]
fn no_row_gives_the_system_opener_as_single() {
    let (_dir, db) = db_with(&[("png", "  ")]);
    let path = Path::new("/a/x.png");
    let route = resolve_route(&db, path).expect("route");
    assert_eq!(route, Route::Single(system_opener(path)));
}

#[test]
fn files_row_with_an_empty_program_is_ignored() {
    let (_dir, db) = db_with(&[("png", "\"\" {files}"), ("*", "gimp {files}")]);
    let route = resolve_route(&db, Path::new("/a/x.png")).expect("route");
    assert!(matches!(route, Route::List { ref key, .. } if key == "gimp {files}"));
}

#[test]
fn only_the_first_files_argument_is_the_slot() {
    let (_dir, db) = db_with(&[("png", "ed {files} {files}")]);
    let route = resolve_route(&db, Path::new("/a/x.png")).expect("route");
    let Route::List { line, .. } = route else {
        panic!("expected a list route");
    };
    assert_eq!(line.before.len(), 0);
    assert_eq!(line.after, ["{files}"]);
}

#[test]
fn quoted_wraps_the_argument_in_double_quotes() {
    assert_eq!(
        super::quoted(OsStr::new(r"C:\a,b.png")),
        OsString::from(r#""C:\a,b.png""#)
    );
}

#[test]
fn quoted_doubles_trailing_backslashes_so_the_quote_stays_closing() {
    assert_eq!(
        super::quoted(OsStr::new(r"C:\")),
        OsString::from(r#""C:\\""#)
    );
}
