"""A plain text window. It answers each line on stdin with its state as JSON."""

import json
import sys

import gi

gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, GLib, Gtk

focus_losses = 0


def lost_focus(*_):
    global focus_losses
    focus_losses += 1


def answer(*_):
    line = sys.stdin.readline()
    if not line:
        Gtk.main_quit()
        return False
    if line.strip() == "clear":
        buffer.set_text("")
    state = {
        "backend": type(Gdk.Display.get_default()).__name__,
        "text": buffer.get_text(*buffer.get_bounds(), True),
        "focused": view.has_focus(),
        "focus_losses": focus_losses,
    }
    print(json.dumps(state) + "\n", end="", flush=True)
    return True


window = Gtk.Window(title="typing-test", default_width=700, default_height=300)
view = Gtk.TextView(wrap_mode=Gtk.WrapMode.WORD)
buffer = view.get_buffer()
view.connect("focus-out-event", lost_focus)
window.add(view)
window.connect("destroy", Gtk.main_quit)
window.show_all()
GLib.io_add_watch(sys.stdin, GLib.IO_IN | GLib.IO_HUP, answer)
Gtk.main()
