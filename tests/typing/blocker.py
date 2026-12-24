"""Takes the keyboard on "open" and gives it back on "close".

argv: launcher, panel or lock. It answers each line on stdin with its state as
JSON. A launcher takes the keyboard at once, and a panel only when clicked.
"""

import json
import sys
from ctypes import CDLL

CDLL("libgtk4-layer-shell.so")  # Has to load before GTK does.
import gi

gi.require_version("Gdk", "4.0")
gi.require_version("Gtk", "4.0")
gi.require_version("Gtk4LayerShell", "1.0")
gi.require_version("Gtk4SessionLock", "1.0")
from gi.repository import Gdk, GLib, Gtk
from gi.repository import Gtk4LayerShell as Layer
from gi.repository import Gtk4SessionLock as SessionLock

kind = sys.argv[1]
Gtk.init()
loop = GLib.MainLoop()
display = Gdk.Display.get_default()
entry = Gtk.Entry()
window = Gtk.Window(child=entry, default_width=400, default_height=60)
lock = SessionLock.Instance.new()


def open_blocker():
    if kind == "lock":
        lock.lock()
        lock.assign_window_to_monitor(window, display.get_monitors()[0])
        window.present()
        entry.grab_focus()
        return
    Layer.init_for_window(window)
    Layer.set_namespace(window, f"test-{kind}")
    Layer.set_anchor(window, Layer.Edge.TOP, True)
    if kind == "launcher":
        Layer.set_layer(window, Layer.Layer.OVERLAY)
        Layer.set_keyboard_mode(window, Layer.KeyboardMode.EXCLUSIVE)
    else:
        Layer.set_layer(window, Layer.Layer.BOTTOM)
        Layer.set_keyboard_mode(window, Layer.KeyboardMode.ON_DEMAND)
    window.present()


def close_blocker():
    if kind == "lock":
        # Hyprland can take 5 s to confirm a lock, and unlocking before that does nothing.
        while not lock.is_locked():
            loop.get_context().iteration(True)
        lock.unlock()
    else:
        window.destroy()
    display.sync()


def answer(*_):
    line = sys.stdin.readline().strip()
    if not line:
        loop.quit()
        return False
    if line == "open":
        open_blocker()
    if line == "close":
        close_blocker()
    print(json.dumps({"text": entry.get_text()}) + "\n", end="", flush=True)
    return True


GLib.io_add_watch(sys.stdin, GLib.IO_IN | GLib.IO_HUP, answer)
loop.run()
