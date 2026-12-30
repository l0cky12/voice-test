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

from run import PRESS_GAP, TEXTS, active_window, running_app, text_window, wait_for

TEXT = "The quick brown fox jumps over 13 lazy dogs."
# Seconds before each extra press, from the end of the dictation.
TOO_SOON = [[0], [0.1], [0.2], [0.25] * 5]


def dictate(app, window):
    window.ask("clear")
    app.start()
    if active_window() != window.address:
        sys.exit("stopped: the test window isn't the active one, and typing would go elsewhere")
    app.ask("toggle")
    wait_for("typing to finish", lambda: app.ask("status") != "typing")


def extra_presses(app, window, pauses):
    """Whether the app stays idle and the text is there once."""
    dictate(app, window)
    for pause in pauses:
        time.sleep(pause)
        if app.ask("toggle") == "listening":
            app.ask("toggle")
            wait_for("typing to finish", lambda: app.ask("status") != "typing")
            return False
    return window.text_after(TEXT) == TEXT


def next_dictation(app, window):
    dictate(app, window)
    time.sleep(PRESS_GAP)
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
                for pauses in TOO_SOON:
                    passed.append(extra_presses(app, window, pauses))
                    print(f"pressed again after {pauses} s: {'ok' if passed[-1] else 'WRONG'}", flush=True)
                passed.append(next_dictation(app, window))
                print(f"next dictation after {PRESS_GAP} s: {'ok' if passed[-1] else 'WRONG'}", flush=True)
    print(f"{sum(passed)} of {len(passed)} right")
    return not all(passed)


if __name__ == "__main__":
    sys.exit(main())
