"""Dictates each text into a Wayland and an XWayland window and compares exactly.

Runs the release build in the Hyprland session its environment names:
    cargo build --release && python3 tests/typing/run.py [texts.json]
"""

import json
import os
import select
import subprocess
import sys
import tempfile
import time
import tomllib
from contextlib import contextmanager
from pathlib import Path

HERE = Path(__file__).parent
ROOT = HERE.parent.parent
NAME = tomllib.loads((ROOT / "src-tauri/Cargo.toml").read_text())["package"]["name"]
APP = ROOT / "target/release" / NAME
BACKENDS = {"wayland": "GdkWaylandDisplay", "x11": "X11Display"}
TEXTS = f"{NAME.upper().replace('-', '_')}_TEXTS"
TIMEOUT = 15
SETTLE = 2
# Longer than `REACTION_TIME` in the app.
PRESS_GAP = 0.7


def wait_for(what, check):
    deadline = time.monotonic() + TIMEOUT
    while time.monotonic() < deadline:
        if result := check():
            return result
        time.sleep(0.02)
    sys.exit(f"timed out waiting for {what}")


def hyprctl(query):
    output = subprocess.check_output(["hyprctl", "-j", query], text=True, timeout=TIMEOUT)
    return json.loads(output)


def active_window(pid=None):
    """The active window's address, or None if `pid` is given and doesn't own it."""
    window = hyprctl("activewindow")
    if pid in (None, window.get("pid")):
        return window.get("address")


def pill_on_screen():
    return any(
        layer["namespace"] == NAME and layer["w"] > 0 and layer["h"] > 0
        for monitor in hyprctl("layers").values()
        for level in monitor["levels"].values()
        for layer in level
    )


class App:
    def __init__(self, env):
        self.env = env

    def ask(self, command):
        reply = subprocess.run([APP, command], env=self.env, capture_output=True, text=True, timeout=TIMEOUT)
        return reply.stdout.strip()

    def start(self):
        """Starts a dictation. The app ignores presses too soon after the last one."""
        for _ in range(3):
            if self.ask("toggle") == "listening":
                return
            time.sleep(PRESS_GAP)
        sys.exit(f"the app didn't start listening: {self.ask('status')}")

    def dictate(self, target):
        """One dictation. Returns whether the pill was on screen for it."""
        self.start()
        wait_for("the pill", pill_on_screen)
        if active_window() != target:
            sys.exit("stopped: the test window isn't the active one, and typing would go elsewhere")
        if self.ask("toggle") != "typing":
            sys.exit("the app didn't start typing")
        # A short text can be done by now, and then the pill is gone too.
        shown = pill_on_screen() or self.ask("status") != "typing"
        wait_for("typing to finish", lambda: self.ask("status") != "typing")
        return shown


@contextmanager
def running_app(stderr=None, **extra):
    """Starts a copy with its own socket and settings, so other running copies don't matter."""
    runtime = Path(os.environ["XDG_RUNTIME_DIR"])
    with tempfile.TemporaryDirectory() as directory:
        (Path(directory) / "hypr").symlink_to(runtime / "hypr")
        env = os.environ | {
            "XDG_RUNTIME_DIR": directory,
            "XDG_CONFIG_HOME": directory,
            "XDG_DATA_HOME": directory,
            "WAYLAND_DISPLAY": str(runtime / os.environ["WAYLAND_DISPLAY"]),
        } | extra
        process = subprocess.Popen([APP], env=env, stderr=stderr)
        try:
            app = App(env)
            wait_for("the app", lambda: app.ask("status") == "idle")
            yield app
            app.ask("quit")
            process.wait(TIMEOUT)
        finally:
            process.kill()


class Window:
    def __init__(self, process):
        self.process = process
        self.address = None

    def ask(self, command):
        self.process.stdin.write(command + "\n")
        self.process.stdin.flush()
        if not select.select([self.process.stdout], [], [], TIMEOUT)[0]:
            sys.exit("the test window stopped answering")
        return json.loads(self.process.stdout.readline())


    def text_after(self, text):
        """The window's text, once it's `text` or has had time to be."""
        deadline = time.monotonic() + SETTLE
        while (got := self.ask("get")["text"]) != text and time.monotonic() < deadline:
            time.sleep(0.02)
        return got


@contextmanager
def text_window(backend):
    # Without this, an input method on the machine could change what arrives.
    env = os.environ | {"GDK_BACKEND": backend, "GTK_IM_MODULE": "gtk-im-context-simple"}
    command = [sys.executable, HERE / "window.py"]
    process = subprocess.Popen(command, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    try:
        window = Window(process)
        window.address = wait_for(
            f"the {backend} window to have focus",
            lambda: window.ask("get")["focused"] and active_window(process.pid),
        )
        if window.ask("get")["backend"] != BACKENDS[backend]:
            sys.exit(f"the window didn't open with {backend}")
        yield window
    finally:
        process.kill()


def check(app, window, text):
    """Dictates one text and returns what went wrong."""
    losses = window.ask("clear")["focus_losses"]
    shown = app.dictate(window.address)
    got = window.text_after(text)
    after = window.ask("get")
    problems = []
    if got != text:
        problems.append(f"expected {text!r}, got {got!r}")
    if not shown:
        problems.append("the pill wasn't on screen")
    if after["focus_losses"] != losses or not after["focused"]:
        problems.append("the window lost focus")
    if active_window() != window.address:
        problems.append("the active window changed")
    return problems, after["focus_losses"] - losses


def main():
    texts_file = Path(sys.argv[1]) if len(sys.argv) > 1 else HERE / "texts.json"
    texts = json.loads(texts_file.read_text())
    matches = focus_losses = 0
    with running_app(**{TEXTS: str(texts_file.resolve())}) as app:
        for backend in BACKENDS:
            with text_window(backend) as window:
                for number, text in enumerate(texts, 1):
                    problems, losses = check(app, window, text)
                    matches += not problems
                    focus_losses += losses
                    print(f"{backend} {number}: {'; '.join(problems) or 'match'}", flush=True)
    total = len(BACKENDS) * len(texts)
    print(f"focus losses: {focus_losses}")
    print(f"{matches} of {total} match")
    return matches != total


if __name__ == "__main__":
    sys.exit(main())
