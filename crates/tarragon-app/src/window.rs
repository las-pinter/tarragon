//! The window start options, the maximized flag, and the raise-the-window commands.

use eframe::egui::{
    Context, IconData, UserAttentionType, ViewportBuilder, ViewportCommand, ViewportInfo,
};

use crate::instance::Guard;

/// The inner size of a window that is not maximized, in points.
const DEFAULT_SIZE: [f32; 2] = tarragon_ui::tokens::WINDOW_SIZE;

/// The id that ties the window to the desktop entry `tarragon.desktop`. Wayland
/// finds the icon of a window only through that entry.
pub const APP_ID: &str = "tarragon";

/// The window icon, drawn from `assets/icon.svg`.
const ICON_PNG: &[u8] = include_bytes!("../../../assets/icon.png");

/// The decoded window icon. An icon that does not decode is left out.
fn icon() -> Option<IconData> {
    let image = image::load_from_memory(ICON_PNG).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    Some(IconData {
        rgba: image.into_raw(),
        width,
        height,
    })
}

/// The maximized flag to keep after a frame. A minimized or full-screen window
/// reports a state that is not the user's choice, and a frame with no reading
/// (some platforms report only on the first frame) says nothing, so both keep
/// the old value.
pub fn maximized_from(info: &ViewportInfo, old: Option<bool>) -> Option<bool> {
    if info.minimized == Some(true) || info.fullscreen == Some(true) {
        return old;
    }
    info.maximized.or(old)
}

/// The viewport for a start. The size is always the default, so a window that
/// leaves the maximized state has a normal size to return to. The caller
/// centers it.
pub fn viewport_for(title: &str, maximized: bool) -> ViewportBuilder {
    let view = ViewportBuilder::default()
        .with_title(title)
        .with_app_id(APP_ID)
        .with_inner_size(DEFAULT_SIZE)
        .with_maximized(maximized);
    match icon() {
        Some(icon) => view.with_icon(icon),
        None => view,
    }
}

/// The commands that bring the window to the front for an activate request.
/// Wayland ignores focus, so the last command asks for user attention.
pub fn activate_commands(requested: bool) -> Vec<ViewportCommand> {
    if !requested {
        return Vec::new();
    }
    vec![
        ViewportCommand::Minimized(false),
        ViewportCommand::Visible(true),
        ViewportCommand::Focus,
        ViewportCommand::RequestUserAttention(UserAttentionType::Informational),
    ]
}

/// Raise the window when a second start asked for it.
pub fn raise_if_requested(ctx: &Context, guard: Option<&Guard>) {
    let requested = guard.is_some_and(Guard::take_activate_request);
    for command in activate_commands(requested) {
        ctx.send_viewport_cmd(command);
    }
}

#[cfg(test)]
mod tests;
