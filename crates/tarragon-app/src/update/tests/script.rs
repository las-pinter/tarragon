//! `install.sh` against a server on this computer. The program in the release
//! is a script that writes down how it was started.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use super::apply::{archive, checksum_line, damaged_release, release};
use super::*;
use crate::install::tests::Home;

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../install.sh");
/// Prints its version or its help, or keeps its arguments in the home folder.
const PROGRAM: &str = r#"#!/bin/sh
case "$1" in
--version) echo 'tarragon 1.1.0' ;;
--help) echo 'tarragon install [--import FOLDER]' ;;
*) printf '%s\n' "$@" >"$HOME/args" ;;
esac
"#;

fn recording_release() -> Source {
    let bytes = archive(PROGRAM);
    let line = checksum_line(&bytes);
    release(Answer::whole(bytes), &line)
}

/// Run `command` with the home folder and the server of the test.
fn run(command: &mut Command, home: &Home, source: &Source, typed: &str) -> Output {
    let server = source
        .download
        .strip_suffix("/releases/download")
        .expect("the server address");
    let work = home.dir.join("tmp");
    fs::create_dir_all(&work).expect("create the temporary folder");
    let mut child = command
        .env("HOME", &home.dir)
        .env("TMPDIR", &work)
        .env("TARRAGON_UPDATE_URL", server)
        .env_remove("XDG_DATA_HOME")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the script");
    let mut stdin = child.stdin.take().expect("the input");
    // A script that ends early closes its input.
    let _ = stdin.write_all(typed.as_bytes());
    drop(stdin);
    let output = child.wait_with_output().expect("the output");
    assert_eq!(fs::read_dir(&work).expect("list").count(), 0, "leftovers");
    output
}

/// Run the script without a terminal, also when the tests have one.
fn without_terminal(home: &Home, source: &Source, args: &[&Path]) -> Output {
    let mut command = Command::new("setsid");
    command.args(["--wait", "sh", SCRIPT]).args(args);
    run(&mut command, home, source, "")
}

/// Pipe the script into a shell on a new terminal, and type `typed` there.
fn on_terminal(home: &Home, source: &Source, typed: &str) -> Output {
    let mut command = Command::new("script");
    command
        .args(["-qec", "cat \"$SCRIPT_FILE\" | sh", "/dev/null"])
        .env("SCRIPT_FILE", SCRIPT)
        .env("SHELL", "/bin/sh");
    run(&mut command, home, source, typed)
}

/// The arguments the program was started with.
fn started_with(home: &Home) -> Option<Vec<String>> {
    let text = fs::read_to_string(home.dir.join("args")).ok()?;
    Some(text.lines().map(str::to_owned).collect())
}

fn portable(home: &Home) -> PathBuf {
    let folder = home.dir.join("my portable");
    fs::create_dir_all(folder.join("data")).expect("create the folder");
    fs::write(folder.join("data/tarragon.db"), "").expect("write a database");
    folder
}

#[test]
fn the_script_installs_without_a_question_when_there_is_no_terminal() {
    let home = Home::new();
    let output = without_terminal(&home, &recording_release(), &[]);
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(!said.contains("portable copy"), "{said}");
    assert_eq!(started_with(&home).expect("started"), ["install"]);
}

#[test]
fn the_script_hands_its_arguments_to_the_install() {
    let home = Home::new();
    let args = [Path::new("--import"), Path::new("/some where")];
    let output = without_terminal(&home, &recording_release(), &args);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        started_with(&home).expect("started"),
        ["install", "--import", "/some where"]
    );
}

#[test]
fn the_script_refuses_a_damaged_download() {
    let home = Home::new();
    let output = without_terminal(&home, &damaged_release(), &[]);
    assert_eq!(output.status.code(), Some(1));
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(said.contains("its checksum is wrong"), "{said}");
    assert_eq!(started_with(&home), None);
}

#[test]
fn the_script_refuses_a_release_without_the_install_command() {
    let bytes = archive(&PROGRAM.replace("tarragon install", "tarragon"));
    let line = checksum_line(&bytes);
    let home = Home::new();
    let output = without_terminal(&home, &release(Answer::whole(bytes), &line), &[]);
    assert_eq!(output.status.code(), Some(1));
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(said.contains("1.1.0 has no installer yet"), "{said}");
    assert_eq!(started_with(&home), None);
}

#[test]
fn the_script_asks_for_a_portable_copy_until_the_folder_has_data() {
    let home = Home::new();
    let folder = portable(&home);
    let output = on_terminal(&home, &recording_release(), "/nowhere\n~/my portable\n");
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(output.status.success(), "{said}");
    assert!(said.contains("/nowhere has no data/tarragon.db"), "{said}");
    assert_eq!(
        started_with(&home).expect("started"),
        [
            "install",
            "--import",
            folder.to_str().expect("a plain path")
        ]
    );
}

#[test]
fn an_empty_answer_installs_without_an_import() {
    let home = Home::new();
    let output = on_terminal(&home, &recording_release(), "\n");
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(said.contains("portable copy"), "{said}");
    assert_eq!(started_with(&home).expect("started"), ["install"]);
}

#[test]
fn the_script_does_not_ask_when_there_is_data() {
    let home = Home::new();
    fs::create_dir_all(home.places.data_root()).expect("create the data folder");
    fs::write(home.places.db(), "").expect("write a database");
    let output = on_terminal(&home, &recording_release(), "");
    let said = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(!said.contains("portable copy"), "{said}");
    assert_eq!(started_with(&home).expect("started"), ["install"]);
}
