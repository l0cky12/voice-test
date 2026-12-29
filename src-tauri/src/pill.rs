//! The pill at the bottom of the screen. It never takes the keyboard, and takes
//! the mouse only on its button.

use std::sync::mpsc::{Receiver, channel};

use gtk::{
    cairo::{RectangleInt, Region},
    prelude::*,
};
use serde::Deserialize;
use serde_json::json;
use tauri::{App, WebviewUrl, WebviewWindow, WebviewWindowBuilder, webview::PageLoadEvent};

use crate::{NAME, dictation::Phase, layer_shell};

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
    /// ready to show messages.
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

    /// `button` is the label of a button that opens the Models page.
    pub fn show(&self, phase: Phase, message: &str, button: Option<&str>) {
        let (message, button) = (json!(message), json!(button));
        let script = format!("show('{phase}', {message}, {button})");
        self.report(self.window.eval(script));
        self.report(self.window.show());
        crate::marks::mark("pill asked");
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

/// Where the pill's button is, as parts of the window from 0 to 1. The page and
/// the window can count pixels differently.
#[derive(Deserialize)]
pub struct Button {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Button {
    fn region(&self, (width, height): (i32, i32)) -> Region {
        let scale = |part: f64, whole: i32| (part * f64::from(whole)).round() as i32;
        Region::create_rectangle(&RectangleInt::new(
            scale(self.x, width),
            scale(self.y, height),
            scale(self.width, width),
            scale(self.height, height),
        ))
    }
}

/// The page calls this when its button comes, goes or moves. Clicks anywhere
/// else go to the window below.
#[tauri::command]
pub fn set_button(window: WebviewWindow, button: Option<Button>) -> Result<(), String> {
    let surface = window.gtk_window().map_err(|error| error.to_string())?;
    let region = button.map_or_else(Region::create, |button| button.region(surface.size()));
    surface.input_shape_combine_region(Some(&region));
    Ok(())
}

/// The page grows with the desktop's text size, so its window has to as well.
fn height_for_text_size(surface: &impl IsA<gtk::Widget>) -> i32 {
    let dpi = surface.screen().map_or(NORMAL_DPI, |s| s.resolution());
    (HEIGHT * (dpi / NORMAL_DPI).max(1.0)).ceil() as i32
}
