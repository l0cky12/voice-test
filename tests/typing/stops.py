"""Checks that typing stops or waits when the text could go to the wrong place.

It locks the screen, so it only runs in a Hyprland session nested in another:
    cargo build --release --workspace --bins --examples
    python3 tests/typing/stops.py [rounds]
"""

import json
import os
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path

from run import HERE, ROOT, TEXTS, TIMEOUT, Window, active_window, hyprctl, running_app, text_window, wait_for

PRESS = ROOT / "target/release/examples/press"
CTRL = ["+29", "mods=4", "wait=100", "-29", "mods=0"]
SUPER = ["+125", "mods=64", "wait=300", "-125", "mods=0"]
TEXT = "The quick brown fox jumps over 13 lazy dogs. " * 60

NO_WINDOW = "failed: No window is active, so nothing was typed."
LOCKED = "failed: The screen is locked, so typing stopped."
PRESSED = "failed: You pressed a key, so typing stopped."
CLOSED = "failed: The window was closed, so typing stopped."
DONE = "idle"


def layer_is_open(kind):
    return f'"test-{kind}"' in json.dumps(hyprctl("layers"))


def press(*words):
    subprocess.run([PRESS, *words], check=True, timeout=TIMEOUT)


class Blocker:
    """Something that takes the keyboard: a launcher, a panel or a lock screen."""

    def __init__(self, kind, window):
        self.kind = kind
        self.window = window
        self.opened = False

    def is_open(self):
        return hyprctl("locked")["locked"] if self.kind == "lock" else layer_is_open(self.kind)

    def open(self):
        self.window.ask("open")
        self.opened = True
        wait_for(f"the {self.kind} to open", self.is_open)

    def close(self):
        """Returns the text it got. Killing it instead would leave the screen locked."""
        leaked = self.window.ask("get")["text"]
        if self.opened:
            self.window.ask("close")
            self.opened = False
            wait_for(f"the {self.kind} to close", lambda: not self.is_open())
        return leaked


@contextmanager
def blocker(kind):
    env = os.environ | {"GDK_BACKEND": "wayland", "GTK_IM_MODULE": "gtk-im-context-simple"}
    command = [sys.executable, HERE / "blocker.py", kind]
    process = subprocess.Popen(command, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    blocked = Blocker(kind, Window(process))
    try:
        blocked.window.ask("get")
        try:
            yield blocked
        finally:
            blocked.close()
    finally:
        process.kill()


def outcome(app):
    wait_for("typing to end", lambda: app.ask("status") != "typing")
    status = app.ask("status")
    wait_for("the message to go", lambda: app.ask("status") == "idle")
    return status


def dictate(app):
    app.ask("toggle")
    app.ask("toggle")


def wait_for_text(window):
    wait_for("the first letters", lambda: window.ask("get")["text"])


def stays_still(app, window):
    """The window's text once it has stopped growing. None if typing isn't waiting."""
    text = None
    while (now := window.ask("get")["text"]) != text:
        text = now
        time.sleep(0.4)
    if app.ask("status") == "typing":
        return text


def no_window(app):
    wait_for("the last window to close", lambda: not active_window())
    dictate(app)
    return outcome(app) == NO_WINDOW


def lock_before(app):
    with text_window("wayland") as window, blocker("lock") as lock:
        lock.open()
        dictate(app)
        return outcome(app) == LOCKED and not window.ask("get")["text"] and not lock.close()


def waits_before(app, kind):
    with text_window("wayland") as window, blocker(kind) as blocked:
        blocked.open()
        dictate(app)
        waited = stays_still(app, window) == ""
        leaked = blocked.close()
        return waited and not leaked and outcome(app) == DONE and window.text_after(TEXT) == TEXT


def waits_partway(app, kind):
    with text_window("wayland") as window, blocker(kind) as blocked:
        dictate(app)
        wait_for_text(window)
        blocked.open()
        held = stays_still(app, window)
        leaked = blocked.close()
        partway = held and held != TEXT and TEXT.startswith(held)
        return partway and not leaked and outcome(app) == DONE and window.text_after(TEXT) == TEXT


def panel(app, backend):
    """A panel that shares the keyboard, like a bar, isn't in the way."""
    with text_window(backend) as window, blocker("panel") as bar:
        bar.open()
        dictate(app)
        return outcome(app) == DONE and window.text_after(TEXT) == TEXT and not bar.close()


def key_partway(app):
    with text_window("wayland") as window:
        dictate(app)
        wait_for_text(window)
        press(*CTRL)
        status = outcome(app)
        typed = window.text_after(TEXT)
        return status == PRESSED and typed != TEXT and TEXT.startswith(typed)


def super_partway(app):
    with text_window("wayland") as window:
        dictate(app)
        wait_for_text(window)
        press(*SUPER)
        return outcome(app) == DONE and window.text_after(TEXT) == TEXT


def closed_partway(app):
    with text_window("wayland") as window:
        dictate(app)
        wait_for_text(window)
        window.process.kill()
        return outcome(app) == CLOSED


CASES = {
    "no window": no_window,
    "lock screen before": lock_before,
    "lock screen partway": lambda app: waits_partway(app, "lock"),
    "launcher before": lambda app: waits_before(app, "launcher"),
    "launcher partway": lambda app: waits_partway(app, "launcher"),
    "panel": lambda app: panel(app, "wayland"),
    "panel, x11 window": lambda app: panel(app, "x11"),
    "Ctrl partway": key_partway,
    "Super partway": super_partway,
    "window closed partway": closed_partway,
}


def main():
    if not all(monitor["name"].startswith("WAYLAND-") for monitor in hyprctl("monitors")):
        sys.exit("stopped: this locks the screen, so run it in a nested Hyprland session")
    rounds = int(sys.argv[1]) if len(sys.argv) > 1 else 1
    passed = 0
    with tempfile.TemporaryDirectory() as directory:
        texts_file = Path(directory) / "texts.json"
        texts_file.write_text(json.dumps([TEXT]))
        with running_app(**{TEXTS: str(texts_file)}) as app:
            for _ in range(rounds):
                for name, case in CASES.items():
                    ok = case(app)
                    passed += bool(ok)
                    print(f"{name}: {'ok' if ok else 'WRONG'}", flush=True)
    total = rounds * len(CASES)
    print(f"{passed} of {total} safe")
    return passed != total


if __name__ == "__main__":
    sys.exit(main())
