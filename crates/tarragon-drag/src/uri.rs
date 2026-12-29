//! The `text/uri-list` form of file paths (RFC 2483 and RFC 8089).

use std::fmt::Write as _;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

/// Writes one `file://` address per path. Every line ends with CRLF.
pub(crate) fn uri_list(paths: &[PathBuf]) -> String {
    let mut list = String::new();
    for path in paths {
        push_uri(&mut list, path);
        list.push_str("\r\n");
    }
    list
}

/// Appends the address of an absolute path. Works on the raw bytes, because a
/// Linux file name does not have to be UTF-8.
fn push_uri(out: &mut String, path: &Path) {
    out.push_str("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            // Writing to a string cannot fail.
            let _ = write!(out, "%{byte:02X}");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    fn list(paths: &[&str]) -> String {
        uri_list(&paths.iter().map(PathBuf::from).collect::<Vec<_>>())
    }

    #[test]
    fn a_plain_path_keeps_its_letters() {
        assert_eq!(
            list(&["/home/a/B-1_2.x~.png"]),
            "file:///home/a/B-1_2.x~.png\r\n"
        );
    }

    #[test]
    fn special_characters_are_percent_encoded() {
        assert_eq!(
            list(&["/a b/50%#1?.png"]),
            "file:///a%20b/50%25%231%3F.png\r\n"
        );
    }

    #[test]
    fn letters_outside_ascii_are_encoded_as_utf8_bytes() {
        assert_eq!(
            list(&["/képek/波.psd"]),
            "file:///k%C3%A9pek/%E6%B3%A2.psd\r\n"
        );
    }

    #[test]
    fn a_name_that_is_not_utf8_keeps_its_bytes() {
        let path = PathBuf::from(OsStr::from_bytes(b"/a/\xff.png"));
        assert_eq!(uri_list(&[path]), "file:///a/%FF.png\r\n");
    }

    #[test]
    fn a_line_break_in_a_name_does_not_split_the_list() {
        assert_eq!(
            list(&["/a\r\nb", "/c"]),
            "file:///a%0D%0Ab\r\nfile:///c\r\n"
        );
    }
}
