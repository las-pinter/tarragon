//! The shell object that carries the files.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf, Prefix};

use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_NONE, ReleaseStgMedium};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, CFSTR_LOGICALPERFORMEDDROPEFFECT, ILCreateFromPathW, ILFree,
    SHCreateShellItemArrayFromIDLists,
};
use windows::core::HSTRING;

use crate::{DragError, setup};

/// The shell's name for one file.
struct Item(*const ITEMIDLIST);

impl Item {
    #[expect(unsafe_code, reason = "a system call")]
    fn new(path: &Path) -> Result<Self, DragError> {
        let name = HSTRING::from(shell_path(path).as_os_str());
        // SAFETY: `name` ends with a zero and lives until the call returns.
        let item = unsafe { ILCreateFromPathW(&name) };
        if item.is_null() {
            return Err(setup(format!("the shell cannot use {}", path.display())));
        }
        Ok(Self(item))
    }
}

impl Drop for Item {
    #[expect(unsafe_code, reason = "a system call")]
    fn drop(&mut self) {
        // SAFETY: `new` made the list, and nothing else frees it.
        unsafe { ILFree(Some(self.0)) };
    }
}

/// Makes the same object that a file manager drags.
#[expect(unsafe_code, reason = "system calls")]
pub(super) fn files(paths: &[PathBuf]) -> Result<IDataObject, DragError> {
    let items = paths
        .iter()
        .map(|path| Item::new(path))
        .collect::<Result<Vec<_>, _>>()?;
    let list: Vec<_> = items.iter().map(|item| item.0).collect();
    // SAFETY: the array wants lists that start at the desktop, as `Item` makes
    // them, so the files may be in different folders. It copies the lists,
    // which live until the end of this function.
    unsafe {
        SHCreateShellItemArrayFromIDLists(&list)
            .and_then(|array| array.BindToHandler(None, &BHID_DataObject))
    }
    .map_err(setup)
}

/// Writes `path` the way the shell reads it: with backslashes and without the
/// `\\?\` prefix.
fn shell_path(path: &Path) -> PathBuf {
    let mut plain = OsString::new();
    let mut parts = path.components().peekable();
    if let Some(Component::Prefix(prefix)) = parts.peek() {
        match prefix.kind() {
            Prefix::VerbatimDisk(letter) => {
                plain.push(char::from(letter).to_string());
                plain.push(":");
            }
            Prefix::VerbatimUNC(server, share) => {
                plain.push(r"\\");
                plain.push(server);
                plain.push(r"\");
                plain.push(share);
            }
            _ => plain.push(prefix.as_os_str()),
        }
        parts.next();
    }
    let mut plain = PathBuf::from(plain);
    plain.extend(parts);
    plain
}

/// What the target says it did, when it moved the files itself.
#[expect(unsafe_code, reason = "system calls")]
pub(super) fn logical_effect(data: &IDataObject) -> DROPEFFECT {
    // SAFETY: the name is a constant that ends with a zero.
    let format = unsafe { RegisterClipboardFormatW(CFSTR_LOGICALPERFORMEDDROPEFFECT) };
    let Ok(format) = u16::try_from(format) else {
        return DROPEFFECT_NONE;
    };
    let wanted = FORMATETC {
        cfFormat: format,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0.cast_unsigned(),
    };
    // SAFETY: `wanted` lives until the call returns. On success the medium
    // holds global memory, as asked for. It is read only while it is locked
    // and only when it is long enough, and it is released once.
    unsafe {
        let Ok(mut medium) = data.GetData(&raw const wanted) else {
            return DROPEFFECT_NONE;
        };
        let memory = medium.u.hGlobal;
        let mut effect = DROPEFFECT_NONE;
        if GlobalSize(memory) >= size_of::<u32>() {
            let start = GlobalLock(memory).cast::<u32>();
            if !start.is_null() {
                effect = DROPEFFECT(start.read_unaligned());
                // The result is an error also when the lock count is zero.
                let _ = GlobalUnlock(memory);
            }
        }
        ReleaseStgMedium(&raw mut medium);
        effect
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(path: &str) -> String {
        shell_path(Path::new(path)).to_str().unwrap().to_owned()
    }

    #[test]
    fn a_plain_path_stays_the_same() {
        assert_eq!(shown(r"C:\art\cat 1.png"), r"C:\art\cat 1.png");
    }

    #[test]
    fn slashes_become_backslashes() {
        assert_eq!(shown("C:/art/cat.png"), r"C:\art\cat.png");
    }

    #[test]
    fn a_verbatim_path_loses_its_prefix() {
        assert_eq!(shown(r"\\?\C:\art\cat.png"), r"C:\art\cat.png");
    }

    #[test]
    fn a_verbatim_network_path_becomes_a_plain_one() {
        assert_eq!(
            shown(r"\\?\UNC\server\share\cat.png"),
            r"\\server\share\cat.png"
        );
    }

    #[test]
    fn a_plain_network_path_stays_the_same() {
        assert_eq!(shown(r"\\server\share\cat.png"), r"\\server\share\cat.png");
    }
}
