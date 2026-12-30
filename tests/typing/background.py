"""Dictates into one window while a robot user works in another, and compares both.

It presses keys and switches windows, so it only runs in a Hyprland session
nested in another:
    cargo build --release --workspace --bins --examples
    python3 tests/typing/background.py [case]
"""

import json
import signal
import subprocess
import sys
import tempfile
import time
from contextlib import contextmanager
from pathlib import Path

from run import PRESS_GAP, TEXTS, TIMEOUT, active_window, hyprctl, running_app, text_window, wait_for
from stops import DONE, PRESS, dictate, outcome, stays_still, wait_for_text

PLAIN = "The quick brown fox jumps over 13 lazy dogs. " * 40
UNUSUAL = "Café “it’s” 20 °C, Straße, Привет 日本語 🙂 and plain words. " * 20
LONG = "The quick brown fox jumps over 13 lazy dogs. " * 560
NEXT = "This is the next dictation."
# Seconds until typing that waits says so, but isn't stuck yet, and until it is.
WAITING = 1.2
STUCK = 3
# Letters on evdev keys 16 to 25, tapped one after the other.
ROW = "qwertyuiop"


@contextmanager
def app_with(*texts):
    with tempfile.TemporaryDirectory() as directory:
        texts_file = Path(directory) / "texts.json"
        texts_file.write_text(json.dumps(texts))
        with running_app(**{TEXTS: str(texts_file)}) as app:
            yield app


@contextmanager
def user_typing(shift=False):
    """A user who types until the block ends. Yields a list that gets their text."""
    words = [word for key in range(16, 26) for word in (f"+{key}", "wait=20", f"-{key}", "wait=20")]
    before, after = (["+42", "mods=1"], ["-42", "mods=0"]) if shift else ([], [])
    row = ROW.upper() if shift else ROW
    typed = []
    robot = subprocess.Popen([PRESS, *before, *words * 5, *after])
    try:
        yield typed
        if robot.wait(TIMEOUT) == 0:
            typed.append(row * 5)
    finally:
        robot.kill()


def dispatch(action):
    subprocess.run(["hyprctl", "dispatch", action], check=True, capture_output=True, timeout=TIMEOUT)


def focus(window):
    dispatch(f'hl.dsp.focus({{ window = "address:{window.address}" }})')
    wait_for("the window to be active", lambda: active_window() == window.address)


def compare(window, text, name):
    got = window.text_after(text)
    if got == text:
        return []
    same = next((i for i, (a, b) in enumerate(zip(got, text)) if a != b), min(len(got), len(text)))
    return [f"{name}: {len(got)} of {len(text)} letters, wrong from {same}: {got[same:same + 30]!r}"]


def while_typing(text, users_backend="wayland", workspace=None, shift=False):
    """The user moves to a new window right after the stop, and types there."""
    with app_with(text) as app, text_window("wayland") as window:
        dictate(app)
        if workspace:
            dispatch(f'hl.dsp.focus({{ workspace = "{workspace}" }})')
        with text_window(users_backend) as users:
            with user_typing(shift) as typed:
                pass
            status = outcome(app)
            problems = [] if status == DONE else [status]
            return problems + compare(window, text, "target") + compare(users, "".join(typed), "user")


def x11_waits():
    """An XWayland window only gets keys while it's active."""
    with app_with(PLAIN) as app, text_window("x11") as window:
        dictate(app)
        wait_for_text(window)
        with text_window("x11") as users:
            held = stays_still(app, window)
            problems = [] if held and held != PLAIN else ["it didn't wait"]
            problems += compare(users, "", "user")
            focus(window)
            status = outcome(app)
            problems += [] if status == DONE else [status]
            return problems + compare(window, PLAIN, "target")


def long_text():
    with app_with(LONG) as app, text_window("wayland") as window, text_window("wayland") as users:
        focus(window)
        dictate(app)
        focus(users)
        start = time.monotonic()
        while app.ask("status") == "typing" and time.monotonic() < start + 120:
            time.sleep(0.1)
        print(f"  {len(LONG)} letters in {time.monotonic() - start:.0f} s")
        return compare(window, LONG, "target") + compare(users, "", "user")


def frozen(which):
    """An app that hangs for a while must survive, because Hyprland closes one that falls far behind."""
    text = LONG[:9000]
    with app_with(text) as app, text_window("wayland") as window, text_window("wayland") as users:
        focus(window)
        dictate(app)
        focus(users)
        wait_for_text(window)
        process = {"target": window, "user": users}[which].process
        process.send_signal(signal.SIGSTOP)
        time.sleep(6)
        process.send_signal(signal.SIGCONT)
        deadline = time.monotonic() + 60
        while app.ask("status") == "typing" and time.monotonic() < deadline:
            time.sleep(0.1)
        return compare(window, text, "target") + compare(users, "", "user")


def start_over(why):
    """A press while the text is stuck drops the rest of it and starts a new dictation."""
    backend = "x11" if why == "away" else "wayland"
    with app_with(LONG[:9000], NEXT) as app, text_window(backend) as window:
        dictate(app)
        wait_for_text(window)
        if why == "hangs":
            window.process.send_signal(signal.SIGSTOP)
        with text_window("wayland") as users:
            time.sleep(WAITING)
            if (reply := app.ask("toggle")) != "typing":
                return [f"a press after a short wait gave {reply}"]
            time.sleep(STUCK - WAITING)
            # The second press is what someone does who thinks the key is dead.
            replies = [app.ask("toggle"), app.ask("toggle")]
            time.sleep(PRESS_GAP)
            replies.append(app.ask("toggle"))
            if replies != ["listening", "listening", "typing"]:
                return [f"the presses gave {replies}"]
            status = outcome(app)
            problems = [] if status == DONE else [status]
            problems += compare(users, NEXT, "user")
            if why == "hangs":
                window.process.send_signal(signal.SIGCONT)
            before = window.ask("get")["text"] if why == "away" else None
            focus(window)
            time.sleep(1)
            early = window.ask("get")["text"]
            time.sleep(0.5)
            got = window.ask("get")["text"]
            if before not in (None, got) or got != early or not LONG[:8999].startswith(got):
                problems.append(f"the dropped text went on: {len(got)} letters, ending {got[-30:]!r}")
            return problems


def held_key():
    """Pressing the shortcut holds Super, so waiting for keys must not drop the text."""
    with app_with(PLAIN, NEXT) as app, text_window("wayland") as window:
        robot = subprocess.Popen([PRESS, "+125", "mods=64", "wait=5000", "-125", "mods=0"])
        try:
            dictate(app)
            time.sleep(STUCK)
            reply = app.ask("toggle")
            problems = [] if reply == "typing" else [f"the press gave {reply}"]
            robot.wait(TIMEOUT)
            status = outcome(app)
            problems += [] if status == DONE else [status]
            return problems + compare(window, PLAIN, "target")
        finally:
            robot.kill()


CASES = {
    "plain text": lambda: while_typing(PLAIN),
    "unusual characters": lambda: while_typing(UNUSUAL),
    "user holds Shift": lambda: while_typing(UNUSUAL, shift=True),
    "user in an x11 window": lambda: while_typing(UNUSUAL, users_backend="x11"),
    "user on another workspace": lambda: while_typing(UNUSUAL, workspace=2),
    "x11 window waits": x11_waits,
    "target hangs": lambda: frozen("target"),
    "user's window hangs": lambda: frozen("user"),
    "press while away": lambda: start_over("away"),
    "press while it hangs": lambda: start_over("hangs"),
    "press while a key is held": held_key,
    "long text": long_text,
}


def main():
    if not all(monitor["name"].startswith("WAYLAND-") for monitor in hyprctl("monitors")):
        sys.exit("stopped: this presses keys, so run it in a nested Hyprland session")
    names = sys.argv[1:] or list(CASES)
    wrong = 0
    for name in names:
        problems = CASES[name]()
        wrong += bool(problems)
        print(f"{name}: {'; '.join(problems) or 'match'}", flush=True)
        dispatch('hl.dsp.focus({ workspace = "1" })')
    print(f"{len(names) - wrong} of {len(names)} match")
    return wrong != 0


if __name__ == "__main__":
    sys.exit(main())
