//! The pill at the bottom of the screen. It never takes the keyboard or mouse.

use std::sync::mpsc::{Receiver, channel};

use gtk::{cairo::Region, prelude::*};
use serde_json::json;
use tauri::{App, WebviewUrl, WebviewWindow, WebviewWindowBuilder, webview::PageLoadEvent};

use crate::{NAME, dictation::Phase, layer_shell, speech::Words};

/// The pill is 54 tall and sits 40 above the screen edge. The rest is room for
/// its shadow. See `ui/pill.css`.
const HEIGHT: f64 = 120.0;
/// The screen resolution at which the page isn't enlarged.
const NORMAL_DPI: f64 = 96.0;

#[derive(Clone)]
pub struct Pill {
    window: WebviewWindow,
}

impl Pill {
    /// Creates the pill, hidden. The receiver gets a message once the page is
    /// ready to show words.
    pub fn create(app: &App) -> Result<(Self, Receiver<()>), Box<dyn std::error::Error>> {
        if !layer_shell::is_supported() {
            return Err("this desktop can't show the pill (no layer-shell support)".into());
        }
        let (loaded, on_loaded) = channel();
        let window = WebviewWindowBuilder::new(app, "pill", WebviewUrl::default())
            .title(NAME)
            .visible(false)
            .decorations(false)
            .transparent(true)
            .incognito(true)
            .on_page_load(move |_, page| {
                if page.event() == PageLoadEvent::Finished {
                    let _ = loaded.send(());
                }
            })
            .build()?;

        let surface = window.gtk_window()?;
        layer_shell::place_at_bottom(&surface, NAME);
        surface.set_size_request(-1, height_for_text_size(&surface));
        surface.input_shape_combine_region(Some(&Region::create()));
        Ok((Self { window }, on_loaded))
    }

    pub fn show(&self, phase: Phase, words: &Words) {
        let words = json!(words);
        self.report(self.window.eval(format!("show('{phase}', {words})")));
        self.report(self.window.show());
    }

    pub fn hide(&self) {
        self.report(self.window.hide());
    }

    fn report(&self, result: tauri::Result<()>) {
        if let Err(error) = result {
            eprintln!("{NAME}: pill: {error}");
        }
    }
}

/// The page grows with the desktop's text size, so its window has to as well.
fn height_for_text_size(surface: &impl IsA<gtk::Widget>) -> i32 {
    let dpi = surface.screen().map_or(NORMAL_DPI, |s| s.resolution());
    (HEIGHT * (dpi / NORMAL_DPI).max(1.0)).ceil() as i32
}
