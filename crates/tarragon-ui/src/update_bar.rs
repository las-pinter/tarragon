//! The bar below the top bar that tells about a new version.

use egui::{Align, Label, Layout, Margin, Panel, RichText, Ui};

use crate::theme::{panel_frame, points};
use crate::widgets::{primary_button_with_height, text_button};
use crate::{busy, tokens};

/// The height of the bar, in points.
const BAR_HEIGHT: f32 = 44.0;
/// The height of the main button, in points.
const BUTTON_HEIGHT: f32 = 30.0;
/// The width of the track while the size of the download is unknown.
const TRACK_WIDTH: f32 = 220.0;

/// What the bar tells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateNotice {
    /// A new version exists.
    Available {
        /// The new version.
        version: String,
        /// Whether this copy can install it. Else the bar offers the page.
        installs: bool,
    },
    /// The new version is on its way, with the share that is here when known.
    Working {
        /// The new version.
        version: String,
        /// The percentage of the download.
        percent: Option<u8>,
    },
    /// The new version is installed and runs from the next start.
    Ready {
        /// The new version.
        version: String,
    },
    /// The update did not work.
    Failed {
        /// Why.
        reason: String,
    },
}

/// A choice the user made on the bar. The caller acts on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateEvent {
    /// Download and install the new version.
    Install,
    /// Open the download page.
    OpenPage,
    /// Close the app and start the new version.
    Restart,
}

/// The state of the bar.
#[derive(Debug, Default)]
pub struct UpdateBar {
    notice: Option<UpdateNotice>,
    events: Vec<UpdateEvent>,
}

impl UpdateBar {
    /// Show `notice`, or hide the bar.
    pub fn set(&mut self, notice: Option<UpdateNotice>) {
        self.notice = notice;
    }

    /// What the bar tells now.
    #[must_use]
    pub fn notice(&self) -> Option<&UpdateNotice> {
        self.notice.as_ref()
    }

    /// Take the choices the user made since the last call.
    pub fn take_events(&mut self) -> Vec<UpdateEvent> {
        std::mem::take(&mut self.events)
    }

    /// Draw the bar when it has something to tell.
    pub(crate) fn show(&mut self, ui: &mut Ui) {
        let Some(notice) = &self.notice else {
            return;
        };
        let (text, action) = content(notice);
        let working = matches!(notice, UpdateNotice::Working { .. });
        let mut hide = false;
        Panel::top("tarragon-update")
            .exact_size(BAR_HEIGHT)
            .resizable(false)
            .show_separator_line(false)
            .frame(panel_frame(
                tokens::SURFACE_HOVER,
                Margin::symmetric(points(tokens::SPACING_M), 0),
            ))
            .show(ui, |ui| {
                // Right to left: the buttons keep their room, the text gives way.
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if working {
                        ui.allocate_ui(egui::vec2(TRACK_WIDTH, BUTTON_HEIGHT), |ui| {
                            busy::strip(ui, "");
                        });
                    } else {
                        hide = text_button(ui, "Later").clicked();
                    }
                    if let Some((label, event)) = action
                        && primary_button_with_height(ui, label, BUTTON_HEIGHT).clicked()
                    {
                        self.events.push(event);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let label = RichText::new(&text).color(tokens::TEXT_PRIMARY);
                        ui.add(Label::new(label).truncate()).on_hover_text(&text);
                    });
                });
            });
        if hide {
            self.notice = None;
            ui.ctx().request_repaint();
        }
    }
}

/// The text of the bar and its main button.
fn content(notice: &UpdateNotice) -> (String, Option<(&'static str, UpdateEvent)>) {
    match notice {
        UpdateNotice::Available { version, installs } => (
            format!("Tarragon {version} is available."),
            Some(if *installs {
                ("Update", UpdateEvent::Install)
            } else {
                ("Open download page", UpdateEvent::OpenPage)
            }),
        ),
        UpdateNotice::Working { version, percent } => {
            let share = percent.map_or(String::new(), |percent| format!(" {percent}%"));
            (format!("Installing Tarragon {version}...{share}"), None)
        }
        UpdateNotice::Ready { version } => (
            format!("Tarragon {version} is installed. It runs from the next start."),
            Some(("Restart now", UpdateEvent::Restart)),
        ),
        UpdateNotice::Failed { reason } => (
            format!("The update failed: {reason}"),
            Some(("Try again", UpdateEvent::Install)),
        ),
    }
}

#[cfg(test)]
mod tests;
