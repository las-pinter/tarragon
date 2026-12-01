//! The Preferences window in the shell, and the menu choices that open it.

use super::Shell;
use crate::prefs::Prefs;

/// A menu choice that the app acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuEvent {
    /// The user chose File, Open Folder. The app asks for a folder.
    OpenFolder,
    /// The user chose Settings, Preferences. The app reads the settings and
    /// opens the window with `Shell::prefs_mut`.
    OpenPreferences,
    /// The user chose an export scale from the Canvases top bar.
    ExportCanvas(CanvasExportScale),
}

/// The scale choices of the Canvases "Export PNG" menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasExportScale {
    /// The board at scene scale.
    One,
    /// Twice the scene scale.
    Two,
    /// Four times the scene scale.
    Four,
}

impl CanvasExportScale {
    /// The number of image pixels per scene point.
    #[must_use]
    pub fn factor(self) -> f32 {
        match self {
            Self::One => 1.0,
            Self::Two => 2.0,
            Self::Four => 4.0,
        }
    }
}

impl Shell {
    /// Return the menu choices since the last call, and clear them.
    pub fn take_menu_events(&mut self) -> Vec<MenuEvent> {
        std::mem::take(&mut self.menu_events)
    }

    /// The Preferences window, for the app to open it and to read its events.
    pub fn prefs_mut(&mut self) -> &mut Prefs {
        &mut self.prefs
    }
}

#[cfg(test)]
mod tests;
