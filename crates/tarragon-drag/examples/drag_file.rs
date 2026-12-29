//! A window that drags the files named on the command line into other
//! applications. It prints the result of each drag.
//!
//! ```sh
//! cargo run -p tarragon-drag --example drag_file -- picture.png
//! ```

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};

use eframe::egui;
use tarragon_drag::{DragError, DragEvent, DragId, DragImage, DragSource};

/// An orange square with a clear lower right corner, 64 points wide.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a small positive size"
)]
fn picture(scale: f32) -> Result<DragImage, DragError> {
    let edge = (64.0 * scale).round() as u32;
    let rgba = (0..edge * edge)
        .flat_map(|index| {
            let clear = index % edge >= edge / 2 && index / edge >= edge / 2;
            if clear { [0; 4] } else { [230, 120, 20, 255] }
        })
        .collect();
    DragImage::new(edge, edge, scale, (12, 12), rgba)
}

struct Example {
    files: Vec<PathBuf>,
    source: Option<DragSource>,
    events: Receiver<(DragId, DragEvent)>,
    status: String,
    pointer: egui::Pos2,
    /// The drag that holds the pointer.
    drag: Option<DragId>,
    clicks: u32,
}

impl Example {
    #[expect(unsafe_code, reason = "the drag source needs a promise about its end")]
    fn new(cc: &eframe::CreationContext<'_>, files: Vec<PathBuf>) -> Self {
        tarragon_ui::install(&cc.egui_ctx);
        let (sender, events) = mpsc::channel();
        let ctx = cc.egui_ctx.clone();
        let source = cc.winit_window().map(|window| {
            let on_event = move |id, event| {
                // The receiver is gone only while the window closes.
                let _ = sender.send((id, event));
                ctx.request_repaint();
            };
            // SAFETY: only this app holds the source. It drops it in
            // `on_exit`, or together with itself, and eframe drops the app
            // before the event loop.
            unsafe { DragSource::new(Arc::clone(window), on_event) }
        });
        let (source, status) = match source {
            Some(Ok(source)) => (Some(source), "ready".to_owned()),
            Some(Err(error)) => (None, error.to_string()),
            None => (None, "there is no window".to_owned()),
        };
        println!("{status}");
        Self {
            files,
            source,
            events,
            status,
            pointer: egui::Pos2::ZERO,
            drag: None,
            clicks: 0,
        }
    }
}

impl eframe::App for Example {
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        while let Ok((id, event)) = self.events.try_recv() {
            self.status = format!("{id:?}: {event:?}");
            println!("{}", self.status);
            if self.drag.take_if(|drag| *drag == id).is_none() {
                // The first event has already released the button. It may be
                // down again now.
                continue;
            }
            // The compositor took the pointer, so egui never saw the release.
            input.events.push(egui::Event::PointerButton {
                pos: self.pointer,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            });
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        if let Some(pointer) = ui.input(|input| input.pointer.latest_pos()) {
            self.pointer = pointer;
        }
        egui::CentralPanel::default().show(ui, |ui| {
            let size = egui::vec2(ui.available_width(), 200.0);
            let (rect, area) = ui.allocate_exact_size(size, egui::Sense::drag());
            ui.painter()
                .rect_filled(rect, 4.0, ui.visuals().extreme_bg_color);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Drag from here into another application",
                egui::FontId::proportional(18.0),
                ui.visuals().text_color(),
            );
            if area.drag_started_by(egui::PointerButton::Primary)
                && let Some(source) = &self.source
            {
                let image = picture(ui.pixels_per_point());
                match image.and_then(|image| source.start(&self.files, Some(image))) {
                    Ok(id) => self.drag = Some(id),
                    Err(error) => {
                        self.status = error.to_string();
                        println!("{}", self.status);
                    }
                }
            }
            if ui
                .button(format!("Clicked {} times", self.clicks))
                .clicked()
            {
                self.clicks += 1;
                println!("click {}", self.clicks);
            }
            ui.label(&self.status);
            for file in &self.files {
                ui.label(file.display().to_string());
            }
        });
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.source = None;
        println!("stopped");
    }
}

fn main() -> ExitCode {
    let mut files = Vec::new();
    for name in std::env::args_os().skip(1) {
        match std::fs::canonicalize(&name) {
            Ok(path) => files.push(path),
            Err(error) => {
                eprintln!("cannot find {}: {error}", name.display());
                return ExitCode::from(2);
            }
        }
    }
    if files.is_empty() {
        eprintln!("usage: drag_file FILE...");
        return ExitCode::from(2);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([520.0, 360.0]),
        ..Default::default()
    };
    let result = eframe::run_native(
        "tarragon-drag-file",
        options,
        Box::new(|cc| Ok(Box::new(Example::new(cc, files)))),
    );
    if let Err(error) = result {
        eprintln!("cannot run the window: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
