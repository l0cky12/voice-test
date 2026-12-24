"""Checks that typing stops when the text could go to the wrong place.

It locks the screen, so it only runs in a Hyprland session nested in another:
    cargo build --release --workspace --bins --examples
    python3 tests/typing/stops.py [rounds]
"""

import json
import os
import subprocess
import sys
import tempfile
from contextlib import ExitStack, contextmanager
from pathlib import Path

from run import HERE, ROOT, TEXTS, TIMEOUT, Window, active_window, hyprctl, running_app, text_window, wait_for

HOLD_CTRL = ROOT / "target/release/examples/hold"
TEXT = "The quick brown fox jumps over 13 lazy dogs. " * 40

PANEL_OPEN = "failed: A launcher or panel is open, so typing stopped."
ERRORS = {
    None: "failed: No window is active, so nothing was typed.",
    "lock": "failed: The screen is locked, so typing stopped.",
    "launcher": PANEL_OPEN,
    "panel": PANEL_OPEN,
    "window": "failed: You switched windows, so typing stopped.",
    "key": "failed: You pressed a key, so typing stopped.",
}


def layer_is_open(kind):
    return f'"test-{kind}"' in json.dumps(hyprctl("layers"))


@contextmanager
def blocker(kind):
    """Yields a function that opens the blocker, and one that returns the text it got."""
    if kind == "key":
        yield lambda: subprocess.run([HOLD_CTRL], check=True, timeout=TIMEOUT), lambda: ""
        return
    if kind == "window":
        with ExitStack() as windows:
            opened = []
            yield (
                lambda: opened.append(windows.enter_context(text_window("wayland"))),
                lambda: opened[0].ask("get")["text"],
            )
        return

    env = os.environ | {"GDK_BACKEND": "wayland", "GTK_IM_MODULE": "gtk-im-context-simple"}
    command = [sys.executable, HERE / "blocker.py", kind]
    process = subprocess.Popen(command, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    blocked = Window(process)
    is_open = (lambda: hyprctl("locked")["locked"]) if kind == "lock" else (lambda: layer_is_open(kind))

    def open_blocker():
        blocked.ask("open")
        wait_for(f"the {kind} to open", is_open)

    try:
        blocked.ask("get")
        try:
            yield open_blocker, lambda: blocked.ask("get")["text"]
        finally:
            # Killing it would leave the screen locked.
            blocked.ask("close")
            wait_for(f"the {kind} to close", lambda: not is_open())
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


def blocked_before(app, kind):
    with text_window("wayland") as window, blocker(kind) as (open_it, leaked_text):
        open_it()
        dictate(app)
        status = outcome(app)
        typed, leaked = window.ask("get")["text"], leaked_text()
    return status == ERRORS[kind] and not typed and not leaked, typed, leaked


def blocked_partway(app, kind):
    with text_window("wayland") as window, blocker(kind) as (open_it, leaked_text):
        dictate(app)
        wait_for("the first letters", lambda: window.ask("get")["text"])
        open_it()
        status = outcome(app)
        typed, leaked = window.ask("get")["text"], leaked_text()
    # The check and the letter are two steps, so one letter can slip in between.
    stopped = typed and TEXT.startswith(typed + leaked) and len(leaked) <= 1 and typed + leaked != TEXT
    return status == ERRORS[kind] and stopped, typed, leaked


def no_window(app, kind):
    wait_for("the last window to close", lambda: not active_window())
    dictate(app)
    return outcome(app) == ERRORS[kind], "", ""


CASES = [
    ("no window", no_window, None),
    ("lock screen before", blocked_before, "lock"),
    ("launcher before", blocked_before, "launcher"),
    ("panel before", blocked_before, "panel"),
    ("lock screen partway", blocked_partway, "lock"),
    ("launcher partway", blocked_partway, "launcher"),
    ("panel partway", blocked_partway, "panel"),
    ("another window partway", blocked_partway, "window"),
    ("Ctrl partway", blocked_partway, "key"),
]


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
                for name, case, kind in CASES:
                    ok, typed, leaked = case(app, kind)
                    passed += bool(ok)
                    print(f"{name}: {'ok' if ok else 'WRONG'}, typed {len(typed)}, leaked {leaked!r}", flush=True)
    total = rounds * len(CASES)
    print(f"{passed} of {total} stopped safely")
    return passed != total


if __name__ == "__main__":
    sys.exit(main())
