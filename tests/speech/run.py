"""Plays a clip into a fake microphone and reads what the app types into a window.

Starts its own sound system with only fake devices, so it plays nothing out loud
and leaves the real microphones alone. Runs the release build in the Hyprland
session its environment names, with the model the app picks on its first start:
    cargo build --release && python3 tests/speech/run.py [clip transcript.txt]
"""

import array
import contextlib
import os
import random
import re
import signal
import subprocess
import sys
import tempfile
import time
import wave
from pathlib import Path

HERE = Path(__file__).parent
sys.path.insert(0, str(HERE.parent / "typing"))
from run import active_window, running_app, text_window, wait_for

MOST_WRONG = 0.05
MOST_SECONDS = 1.5
MICROPHONE = "test-microphone"
SETTLE = 0.5

PIPEWIRE = """
context.properties = { module.x11.bell = false module.jackdbus-detect = false module.portal = false module.rt = false }
context.objects = [ { factory = adapter args = {
    factory.name = support.null-audio-sink node.name = test-speakers media.class = Audio/Sink object.linger = true
} } ]
"""
WIREPLUMBER = """
wireplumber.profiles = { main = {
    hardware.audio = disabled hardware.bluetooth = disabled hardware.video-capture = disabled
} }
"""


@contextlib.contextmanager
def sound_system():
    with tempfile.TemporaryDirectory() as directory:
        for name, text in (("pipewire", PIPEWIRE), ("wireplumber", WIREPLUMBER)):
            folder = Path(directory) / name / f"{name}.conf.d"
            folder.mkdir(parents=True)
            (folder / "test.conf").write_text(text)
        env = os.environ | {
            "PIPEWIRE_RUNTIME_DIR": directory,
            "XDG_RUNTIME_DIR": directory,
            "XDG_CONFIG_HOME": directory,
            "XDG_STATE_HOME": directory,
        }
        env.pop("PIPEWIRE_REMOTE", None)
        commands = [
            ["pipewire"],
            ["dbus-run-session", "wireplumber"],
            [
                "pw-loopback",
                "--capture-props",
                f"{{ media.class=Audio/Sink node.name={MICROPHONE}-feed priority.session=1 }}",
                "--playback-props",
                f"{{ media.class=Audio/Source node.name={MICROPHONE} }}",
            ],
        ]
        ready = [Path(directory) / "pipewire-0", None, None]
        processes = []
        try:
            for command, file in zip(commands, ready):
                processes.append(
                    subprocess.Popen(command, env=env, stderr=subprocess.DEVNULL, start_new_session=True)
                )
                if file:
                    wait_for(command[0], file.exists)
            wait_for("the fake microphone", lambda: has_microphone(env))
            yield env
        finally:
            for process in reversed(processes):
                with contextlib.suppress(ProcessLookupError):
                    os.killpg(process.pid, signal.SIGTERM)
                process.wait()


def has_microphone(env):
    listed = subprocess.run(["pw-cli", "ls", "Node"], env=env, capture_output=True, text=True)
    return f'"{MICROPHONE}"' in listed.stdout


def dictate(app, window, env, sound):
    window.ask("clear")
    if app.ask("toggle") != "listening":
        sys.exit(f"the app didn't start listening: {app.ask('status')}")
    stay = "{ node.dont-fallback=true node.dont-reconnect=true }"
    subprocess.run(["pw-play", "--target", f"{MICROPHONE}-feed", "-P", stay, sound], env=env, check=True)
    ended = time.monotonic()
    if active_window() != window.address:
        sys.exit("stopped: the test window isn't the active one, and typing would go elsewhere")
    app.ask("toggle")
    status = wait_for("the text", lambda: (now := app.ask("status")) != "typing" and now)
    text, arrived = window.ask("get")["text"], time.monotonic()
    # A busy window can still have keys to read when the app is done.
    while time.monotonic() < arrived + SETTLE:
        time.sleep(0.02)
        if (now := window.ask("get")["text"]) != text:
            text, arrived = now, time.monotonic()
    return text, status, arrived - ended


def words(text):
    return re.sub(r"[^a-z0-9' ]", " ", text.lower()).split()


def wrong_words(expected, got):
    row = list(range(len(got) + 1))
    for count, word in enumerate(expected, 1):
        corner, row[0] = row[0], count
        for column, other in enumerate(got, 1):
            corner, row[column] = (
                row[column],
                min(row[column] + 1, row[column - 1] + 1, corner + (word != other)),
            )
    return row[-1]


def write_noise(file, level):
    noise = random.Random(1)
    samples = array.array("h", (round(noise.gauss(0, level)) for _ in range(160_000)))
    with wave.open(str(file), "wb") as sound:
        sound.setparams((1, 2, 16_000, 0, "NONE", ""))
        sound.writeframes(samples.tobytes())


def main():
    clip, transcript = sys.argv[1:] or (HERE / "clip.flac", HERE / "clip.txt")
    expected = words(Path(transcript).read_text())
    passed = []
    with (
        tempfile.TemporaryDirectory() as directory,
        sound_system() as env,
        running_app(PIPEWIRE_RUNTIME_DIR=env["PIPEWIRE_RUNTIME_DIR"]) as app,
        text_window("wayland") as window,
    ):
        typed, status, seconds = dictate(app, window, env, clip)
        wrong = wrong_words(expected, words(typed))
        passed.append(status == "idle" and wrong <= MOST_WRONG * len(expected) and seconds <= MOST_SECONDS)
        print(f"clip: {wrong} of {len(expected)} words wrong, typed {seconds:.2f} s after the end, {status}")
        print(f"  {typed}")
        for name, level in (("quiet room", 20), ("dead silence", 0)):
            sound = Path(directory) / "sound.wav"
            write_noise(sound, level)
            typed, status, _ = dictate(app, window, env, sound)
            passed.append(typed == "" and status.startswith("failed: No "))
            print(f"10 s of {name}: typed {typed!r}, {status}")
    print(f"{sum(passed)} of {len(passed)} passed")
    return not all(passed)


if __name__ == "__main__":
    sys.exit(main())
