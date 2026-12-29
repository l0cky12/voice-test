"""Times each stage of a dictation, in milliseconds from the key press.

Dictates a short clip into a test window, and stops some seconds after its last
word. The graphics card slows down in between, as it does in real use:
    cargo build --release && python3 tests/speed/run.py [rounds] [seconds]
Uses the same fake sound system as `tests/speech/run.py`.
"""

import os
import socket
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).parent
sys.path[:0] = [str(HERE.parent / "speech"), str(HERE.parent / "typing")]
import importlib.util

spec = importlib.util.spec_from_file_location("speech", HERE.parent / "speech/run.py")
speech = importlib.util.module_from_spec(spec)
spec.loader.exec_module(speech)
# To time another build, such as an older one.
if other := os.environ.get("SPEED_APP"):
    sys.modules["run"].APP = Path(other)


CLIP_SECONDS = 4
# The model runs this often. A stop may have to wait for it, so the stops are
# spread over it.
MODEL_STEP = 0.32
START = ["pill asked", "drawn", "first sound", "model ready"]
STOP = ["closed", "fed", "words", "clean", "keys", "last keys", "first letter", "all letters", "hidden"]


def ask(app, command):
    """Straight to the socket, without the time the command line client takes."""
    with socket.socket(socket.AF_UNIX) as client:
        client.connect(str(Path(app.env["XDG_RUNTIME_DIR"]) / "voice-test.sock"))
        client.sendall(f"{command}\n".encode())
        return client.recv(200).decode().strip()


def marks(log, since):
    """The first time of each stage after `since`, and the last keys."""
    found = {}
    for line in Path(log).read_text().splitlines():
        if line.startswith("mark "):
            _, when, stage = line.split(" ", 2)
            if (after := (int(when) - since) / 1e6) >= 0:
                found.setdefault(stage, after)
                if stage == "keys":
                    found["last keys"] = after
    return found


def dictate(app, window, env, clip, log):
    window.ask("clear")
    pressed = time.time_ns()
    if ask(app, "toggle") != "listening":
        sys.exit("the app didn't start listening")
    time.sleep(0.6)
    start = marks(log, pressed)
    stay = "{ node.dont-fallback=true node.dont-reconnect=true }"
    subprocess.run(["pw-play", "--target", f"{speech.MICROPHONE}-feed", "-P", stay, clip], env=env, check=True)
    if speech.active_window() != window.address:
        sys.exit("stopped: the test window isn't the active one")
    stopped = time.time_ns()
    ask(app, "toggle")
    text, first, last = "", None, stopped
    while time.time_ns() < last + 700_000_000 or not first:
        if (now := window.ask("get")["text"]) != text:
            text, last = now, time.time_ns()
            first = first or last
        if time.time_ns() > stopped + 8_000_000_000:
            sys.exit(f"nothing typed: {ask(app, 'status')}")
        time.sleep(0.002)
    stop = marks(log, stopped)
    stop["first letter"], stop["all letters"] = (first - stopped) / 1e6, (last - stopped) / 1e6
    return start, stop, text


def report(title, stages, rounds):
    print(title)
    for stage in stages:
        times = [each[stage] for each in rounds if stage in each]
        if times:
            print(f"  {stage:13} {statistics.median(times):7.1f}  [{min(times):.1f}-{max(times):.1f}]  all: {' '.join(f'{time:.0f}' for time in times)}")


def main():
    rounds = int(sys.argv[1]) if len(sys.argv) > 1 else 5
    quiet = float(sys.argv[2]) if len(sys.argv) > 2 else 0.6
    idle = 1
    with tempfile.TemporaryDirectory() as directory, speech.sound_system() as env:
        log = f"{directory}/log"
        clips = [f"{directory}/{number}.wav" for number in range(rounds)]
        for number, clip in enumerate(clips):
            pad = f"apad=pad_dur={quiet + number * MODEL_STEP / rounds}"
            source = HERE.parent / "speech/clip.flac"
            command = ["ffmpeg", "-v", "error", "-t", str(CLIP_SECONDS), "-i", source, "-af", pad, clip]
            subprocess.run(command, check=True)
        with (
            open(log, "w") as stderr,
            speech.running_app(stderr, PIPEWIRE_RUNTIME_DIR=env["PIPEWIRE_RUNTIME_DIR"], VOICE_TEST_MARKS="1") as app,
            speech.text_window("wayland") as window,
        ):
            running = subprocess.check_output(["pgrep", "-n", "-x", "voice-test"], text=True).strip()
            print("timing", Path(f"/proc/{running}/exe").resolve())
            time.sleep(2)  # The model loads after the app answers.
            done = []
            for clip in clips:
                time.sleep(idle)
                done.append(dictate(app, window, env, clip, log))
            if keep := os.environ.get("SPEED_LOG"):
                Path(keep).write_text(Path(log).read_text())
    report("ms from the press that starts", START, [start for start, _, _ in done])
    report("ms from the press that stops", STOP, [stop for _, stop, _ in done])
    for text in sorted({text for _, _, text in done}):
        print(f"typed: {text!r}")


if __name__ == "__main__":
    sys.exit(main())
