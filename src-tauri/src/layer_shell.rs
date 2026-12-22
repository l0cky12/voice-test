//! The few calls needed from the gtk-layer-shell C library. Its Rust crate is
//! unmaintained and can't be used with the gtk version Tauri uses.

use std::ffi::{CString, c_char, c_int};

use gtk::{
    ffi::GtkWindow,
    glib::{ffi::gboolean, translate::ToGlibPtr},
    prelude::IsA,
};

const LAYER_OVERLAY: c_int = 3;
const EDGE_LEFT: c_int = 0;
const EDGE_RIGHT: c_int = 1;
const EDGE_BOTTOM: c_int = 3;
const KEYBOARD_NONE: c_int = 0;

#[link(name = "gtk-layer-shell")]
unsafe extern "C" {
    fn gtk_layer_is_supported() -> gboolean;
    fn gtk_layer_init_for_window(window: *mut GtkWindow);
    fn gtk_layer_set_namespace(window: *mut GtkWindow, namespace: *const c_char);
    fn gtk_layer_set_layer(window: *mut GtkWindow, layer: c_int);
    fn gtk_layer_set_anchor(window: *mut GtkWindow, edge: c_int, anchored: gboolean);
    fn gtk_layer_set_keyboard_mode(window: *mut GtkWindow, mode: c_int);
}

/// Whether the desktop has layer-shell. GTK must be running already.
pub fn is_supported() -> bool {
    assert!(gtk::is_initialized_main_thread());
    // SAFETY: GTK is initialized and this is its thread.
    unsafe { gtk_layer_is_supported() != 0 }
}

/// Puts a window that was never shown above all others, along the bottom of
/// the focused monitor, where it can't take the keyboard.
pub fn place_at_bottom(window: &impl IsA<gtk::Window>, namespace: &str) {
    assert!(gtk::is_initialized_main_thread());
    let window: *mut GtkWindow = window.as_ref().to_glib_none().0;
    let namespace = CString::new(namespace).expect("the name has no NUL");
    // SAFETY: `window` is a live GtkWindow, this is GTK's thread, and the
    // library copies the namespace.
    unsafe {
        gtk_layer_init_for_window(window);
        gtk_layer_set_namespace(window, namespace.as_ptr());
        gtk_layer_set_layer(window, LAYER_OVERLAY);
        gtk_layer_set_keyboard_mode(window, KEYBOARD_NONE);
        for edge in [EDGE_LEFT, EDGE_RIGHT, EDGE_BOTTOM] {
            gtk_layer_set_anchor(window, edge, 1);
        }
    }
}
