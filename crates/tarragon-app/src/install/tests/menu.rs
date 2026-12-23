//! The menu entry, the icon, and the text after an install.

use std::cell::{Cell, RefCell};
use std::process::Command;

use super::super::command::install_text;
use super::super::desktop::{add, entry_text};
use super::*;

const OWN: &str = "tarragon.desktop";

/// Add the entry on a system where `folder_app` answers and `pin` runs when
/// an app is set for folders. Gives whether folders are offered and the entry.
fn add_with(
    home: &Home,
    folder_app: &dyn Fn() -> Option<String>,
    pin: &dyn Fn(&str),
) -> (bool, String) {
    let entry = entry_text(&home.places.link, true).expect("the entry");
    let tools = Tools {
        refresh: &|_| {},
        folder_app,
        set_folder_app: pin,
    };
    let offered = add(&home.places, &entry, &tools).expect("add the entry");
    let path = home.places.share.join("applications").join(OWN);
    (offered, fs::read_to_string(path).expect("read the entry"))
}

#[test]
fn the_entry_starts_the_link_and_offers_folders() {
    let home = Home::new();
    home.install("1.0.0", None).expect("install");
    let share = home.dir.join(".local/share");
    let entry = fs::read_to_string(share.join("applications").join(OWN)).expect("the entry");
    let exec = format!("Exec=\"{}\" %f\n", home.places.link.display());
    assert!(entry.contains(&exec), "{entry}");
    assert!(entry.contains("MimeType=inode/directory;\n"), "{entry}");
    assert!(
        share
            .join("icons/hicolor/scalable/apps/tarragon.svg")
            .is_file()
    );
}

#[test]
fn odd_characters_in_the_home_path_are_quoted() {
    let entry = entry_text(Path::new("/h/a b$c%d\"e/tarragon"), true).expect("the entry");
    assert!(
        entry.contains("Exec=\"/h/a b\\\\$c%%d\\\\\"e/tarragon\" %f\n"),
        "{entry}"
    );
    assert!(entry_text(Path::new("/h/a\nb/tarragon"), true).is_err());
}

/// The checker of the desktop entry format, where it is installed.
#[test]
fn the_format_checker_accepts_the_entry() {
    let home = Home::new();
    for (name, folders) in [("with.desktop", true), ("without.desktop", false)] {
        let file = home.dir.join(name);
        let text = entry_text(&home.places.link, folders).expect("the entry");
        fs::write(&file, text).expect("write the entry");
        let Ok(output) = Command::new("desktop-file-validate").arg(&file).output() else {
            return;
        };
        let said = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(output.status.success() && said.is_empty(), "{said}");
    }
}

#[test]
fn the_file_manager_from_before_stays_the_default() {
    let home = Home::new();
    // Without a choice of the user, the new entry wins until one is set.
    let asked = Cell::new(false);
    let set = RefCell::new(None);
    let folder_app = || {
        if !asked.replace(true) {
            return Some("files.desktop".to_owned());
        }
        Some(set.borrow().clone().unwrap_or_else(|| OWN.to_owned()))
    };
    let (offered, entry) = add_with(&home, &folder_app, &|id| {
        *set.borrow_mut() = Some(id.to_owned());
    });
    assert!(offered);
    assert_eq!(set.borrow().as_deref(), Some("files.desktop"));
    assert!(entry.contains("MimeType="), "{entry}");
}

#[test]
fn without_a_file_manager_the_entry_offers_no_folders() {
    let home = Home::new();
    let asked = Cell::new(false);
    let folder_app = || asked.replace(true).then(|| OWN.to_owned());
    let (offered, entry) = add_with(&home, &folder_app, &|_| panic!("nothing to set"));
    assert!(!offered);
    assert!(!entry.contains("MimeType="), "{entry}");
}

#[test]
fn a_user_who_chose_tarragon_for_folders_keeps_it() {
    let home = Home::new();
    let (offered, entry) = add_with(&home, &|| Some(OWN.to_owned()), &|_| {
        panic!("the choice was changed")
    });
    assert!(offered);
    assert!(entry.contains("MimeType="), "{entry}");
}

#[test]
fn the_text_warns_only_when_the_link_is_not_on_the_path() {
    let home = Home::new();
    let done = Installed {
        imported: None,
        opens_folders: true,
    };
    let bin = home.dir.join(".local/bin");
    let on = install_text(&home.places, "1.0.0", &done, Some(bin.as_os_str()));
    assert!(!on.contains("PATH"), "{on}");
    let off = install_text(&home.places, "1.0.0", &done, Some("/usr/bin".as_ref()));
    assert!(off.contains("is not on your PATH"), "{off}");
}
