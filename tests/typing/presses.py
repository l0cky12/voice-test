"""Presses the shortcut again right after a dictation, like someone who isn't sure
that the first press stopped it. That must not start a new recording.

Runs in the Hyprland session its environment names:
    cargo build --release && python3 tests/typing/presses.py [rounds]
"""

import json
import sys
import tempfile
import time
from pathlib import Path

from run import TEXTS, running_app, text_window, wait_for

TEXT = "The quick brown fox jumps over 13 lazy dogs."
# Seconds from the end of the dictation to the extra press.
TOO_SOON = [0, 0.1, 0.2, 0.3]
ON_PURPOSE = 0.7


def dictate(app, window):
    window.ask("clear")
    wait_for("the app to start listening", lambda: app.ask("toggle") == "listening")
    app.ask("toggle")
    wait_for("typing to finish", lambda: app.ask("status") != "typing")


def extra_press(app, window, pause):
    """Whether the app stays idle and the text is there once."""
    dictate(app, window)
    time.sleep(pause)
    app.ask("toggle")
    started = app.ask("status") == "listening"
    if started:
        app.ask("toggle")
        wait_for("typing to finish", lambda: app.ask("status") != "typing")
    return not started and window.text_after(TEXT) == TEXT


def next_dictation(app, window):
    dictate(app, window)
    time.sleep(ON_PURPOSE)
    started = app.ask("toggle") == "listening"
    app.ask("toggle")
    wait_for("typing to finish", lambda: app.ask("status") != "typing")
    return started


def main():
    rounds = int(sys.argv[1]) if len(sys.argv) > 1 else 1
    passed = []
    with tempfile.TemporaryDirectory() as directory:
        texts_file = Path(directory) / "texts.json"
        texts_file.write_text(json.dumps([TEXT]))
        with running_app(**{TEXTS: str(texts_file)}) as app, text_window("wayland") as window:
            for _ in range(rounds):
                for pause in TOO_SOON:
                    passed.append(extra_press(app, window, pause))
                    print(f"pressed again after {pause} s: {'ok' if passed[-1] else 'WRONG'}", flush=True)
                passed.append(next_dictation(app, window))
                print(f"next dictation after {ON_PURPOSE} s: {'ok' if passed[-1] else 'WRONG'}", flush=True)
    print(f"{sum(passed)} of {len(passed)} right")
    return not all(passed)


if __name__ == "__main__":
    sys.exit(main())
