# Dictation app spec

The owner agreed to these decisions on 2026-12-22, and to the cleanup ones on 2026-12-24. Ask before changing one.
The look is in [mockup.html](mockup.html). Open it in a browser to see the live demo. Its transcripts are made up. On 2026-12-23 the owner asked for the pill to stop showing what you say, which the mockup still does. The same day they asked for the text to go to the window that was active when you stopped, even if you've moved on, and without the clipboard.

## What it does

A desktop dictation app. You press a shortcut, talk, and press it again. The text lands in the app you were using when you stopped, and you can work in another window meanwhile. Speech is turned into text on the computer, never online.

1. The shortcut opens a small dark pill at the bottom of the screen with a waveform.
2. The pill says what the app is doing, such as "Listening…" or "Typing…". It never shows what you say.
3. After you stop, a second model rechecks the audio if this computer can handle it.
4. The app types the final text into the window that was active when you stopped, then offers Undo.

Settings:
- Change the shortcut inside the app. Press once to start and again to stop is the default. Hold to talk is an option.
- Review before typing: off by default.
- Recheck the audio when I stop: on when the Best model is in use.
- Remove "um" and "uh": on by default. Plain code does it.
- "Scratch that" removes what was said before it: off by default. With a cleanup model, the model chooses how much goes. Without one, the last sentence goes.
- Cleanup model: off by default. Pick one from a short list of tested models. It removes "you know" and "I mean" when they're filler, and turns "Friday, no, Saturday" into "Saturday".
- Cleanup only removes words. It never adds, rewords or reorders them. If the model fails or takes more than 250 ms, the app types the text without its changes. [cleanup.md](cleanup.md) has the measurements.

Rules:
- Skip the recheck when the app expects it to take more than 1 second. Work that out from the speed measured on this computer. Type the live text instead.
- Undo removes only the text the app just typed. If the focused window has changed or the user has typed since, do nothing and say why.
- Never save audio. Never write what the user said to a log.
- Use the network only to download models and the model list.

## Models

Every speech model runs through transcribe.cpp. The cleanup model runs through ONNX Runtime, in a process of its own. Sizes are for the Q8_0 files. Errors are wrong words per 100 on LibriSpeech, which is clean audiobook speech, so a real microphone will do worse.

| Choice | Model ID | Size | Errors | License |
|---|---|---|---|---|
| Light | `moonshine-streaming-medium` | 295 MB | 2.16 | MIT |
| Balanced | `parakeet-unified-en-0.6b` | 731 MB | 1.6 | NVIDIA Open Model License |
| Best | Balanced while you talk, plus `cohere-transcribe-2.0` for the recheck | 731 MB + 2,352 MB | 1.37 after the recheck | adds Apache-2.0 |

- Best shows its full download, about 3.1 GB, less any part already on disk.
- `cohere-transcribe-2.0` can't stream, so it can only do the recheck. `cohere-transcribe-2.0-nano` (528 MB) is worth measuring as a lighter recheck.
- The full list includes `moonshine-streaming-tiny` (50 MB, 4.52 errors) for very weak computers. For other languages it includes `nemotron-3.5-asr-streaming-0.6b` (751 MB, 32 languages, streams), `parakeet-tdt-0.6b-v3` (739 MB, 25 languages) and `whisper-large-v3-turbo` (886 MB, 100 languages).
- A model without the `streaming` capability only starts when you stop, so a long dictation takes longer. Say so in the list.
- Files are at `huggingface.co/handy-computer/<model ID>-gguf`, named `<model ID>-Q8_0.gguf`.
- Each transcribe.cpp release has a `catalog.db` with sizes, languages, licenses, capabilities and speeds. Build the model list from it. It has no NVIDIA speeds, so measure on the computer itself.

First launch checks memory, graphics card and free disk space, recommends one choice and downloads it in one click. Downloads show progress, can be cancelled, resume after a dropped connection and are checked before use. Switching models never needs a command line, a reinstall or a restart. The app shows each model's own license.

## History

Text only, on this computer, deleted after 30 days. It has search, copy, pause, delete one and delete all. First launch asks whether to turn it on. The history screen tells the user to pause it before dictating private information, such as anything about students.

## Look

- Follow the mockup: the pill, a plain main window with Audio, Models, Cleanup, History and Shortcut, light and dark. Audio and Cleanup aren't in the mockup. Audio has the microphone, its level, the output device and a sound test. Cleanup has the three cleanup settings.
- The pill is dark in both modes and never takes keyboard focus. Clicks go through it to the window below, except on a button it shows.
- With no speech model, the pill shows an "Add a model" button for 8 seconds. If the model didn't load, the button says "Open Models". Both open the Models page.
- Bundle the font. Don't load it from the internet.
- Respect the system's reduced motion setting. Everything works from the keyboard.

## How it's built

- Tauri 2 with a Rust core and a web front end.
- The `transcribe-cpp` Rust crate, 0.6.0 when this was written. CPU and Vulkan ship by default. The NVIDIA CUDA build is about 258 MB, so leave it out unless measurements show it's worth it. `patches/` adds one function to it, `Stream::preview`, which gives the text that stopping now would give. The app uses it to have the text ready before the key is pressed.
- Sound goes through PipeWire directly, with the `pipewire` crate. The numbers behind this and the next two choices are in [issue 2](issues/2-speech.md#measurements).
- Models run on the graphics card through Vulkan, and on the processor if that fails.
- Silero VAD, a 1 MB model that ships with the app, decides whether anyone spoke.
- MIT licensed. Use a placeholder name, kept in one place so it's easy to change.
- Hyprland and KDE get full support. GNOME gets limited support because it doesn't allow the overlay type the pill uses. Windows comes after this spec, and macOS later.
- Installs from the AUR, an AppImage and a `.deb`.

### Building

On Arch, building needs these packages besides Rust, GTK 3, WebKitGTK 4.1 and gtk-layer-shell: `clang cmake pipewire shaderc spirv-headers vulkan-headers vulkan-icd-loader`.

    scripts/get-engine.sh                # once, and after a change in patches/
    cargo build --release
    target/release/voice-test settings   # opens the settings window
    scripts/add-launcher.sh              # adds it to the app launcher

Tests, in a Hyprland session you aren't typing in:

    cargo test
    python3 tests/typing/run.py
    python3 tests/typing/presses.py      # presses the shortcut again right after a dictation
    python3 tests/speech/run.py          # plays a clip into a fake microphone, silently
    python3 tests/speed/run.py           # times each stage of a dictation

These two press keys and lock the screen, so they only run in a Hyprland session nested in another:

    cargo build --release --workspace --bins --examples
    python3 tests/typing/stops.py
    python3 tests/typing/background.py

### Known traps

- Don't use `wtype`. On Hyprland it can type wrong characters into XWayland windows, and there are reports of the same in native windows when the text has many different characters. It's the main suspect for the owner's current dictation tool typing random letters and numbers. That was never reproduced, so don't treat it as proven.
- Hyprland ignores shortcuts that apps suggest. Ask, then write a small separate shortcut file. Support both Lua and `.conf` Hyprland setups. The owner's is Lua.
- If the user is still holding Super or Ctrl when the app types, the text can trigger desktop shortcuts. See the comment at the top of `~/.config/hypr/conf/keybindings.lua`.
- If the app pastes through the clipboard, put back what was there before.
- Tauri windows can have display glitches on Linux.

### Code to learn from

[Handy](https://github.com/cjpais/Handy) is an MIT app with the same Tauri and transcribe.cpp base. Read it for solutions. Don't fork it or copy its look. If you copy code, keep its license notice.
- Pill: `src-tauri/src/overlay.rs`, which uses `gtk-layer-shell`
- Typing: `src-tauri/src/clipboard.rs`, `src-tauri/src/input.rs`
- Downloads: `src-tauri/src/managers/model/download.rs`
- Model list: `src-tauri/src/catalog/`, `scripts/sync-catalog.ts`

For live text, see `bindings/rust/transcribe-cpp/examples/streaming.rs` in [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp).

## The owner's computer

Arch Linux, Hyprland 0.57, PipeWire, Ryzen 9 5900X, 62 GB RAM, RTX 3070 8 GB and a second AMD card.

Super+R runs the owner's script, `~/.config/hypr/scripts/voice-dictation`. It runs this app's installed `~/.local/bin/voice-test-toggle`, then `voice-test toggle`, and the older Hyprvoice where neither is there. `voice-test-toggle` does the same as `voice-test toggle`, without the time it takes to load the app's libraries. `voice-test.service` starts the app at login. Rebuilding doesn't update the installed copy. When a window, a launcher or the lock screen has kept the text from being typed for about 2 seconds, a press drops the rest of it and starts a new dictation. `journalctl --user -u voice-test` shows what each press did and how each dictation ended, but never what was said. Leave the script and the rest of `~/.config/hypr` alone. The finished app must spot a shortcut that's taken and ask before taking it over.

## Steps

Do them in order. Finish and prove one before starting the next.

### 1. Pill and typing, no speech yet

A test shortcut shows the pill, then types fixed test text into the focused window. This comes first because it's the part most likely to fail.

Done means: a test types 20 texts, including `QA abc 123`, `3:15`, `$1,204.50`, accented letters and one of 500 characters, into a native Wayland window and an XWayland window, and all 40 results match exactly. The pill never takes focus.

### 2. Speech

Microphone, live text, recheck, the 1 second rule. Until downloads exist, the user adds a model file in the settings window.

Done means: the text of a recorded 24 second clip is typed within 1.5 seconds of the end, and the pill never shows it. The old setup took 3.3 seconds to transcribe a clip that long. A second test with a slow recheck types the live text instead.

### 3. Models

Hardware check, recommendation, downloads, the Models screen, switching, and the optional cleanup model.

Done means: starting with no models, one click downloads the recommended one and dictation works without a restart. A download cut off halfway resumes, and a damaged file is refused.

### 4. The rest of the app

First launch, shortcut setting and conflict check, hold to talk, review before typing, undo, history.

Done means: changing the shortcut in the app works right away, and picking one that's taken shows a warning. In a test database, a 31 day old entry is deleted, a 29 day old entry stays, and nothing is saved while history is paused.

### 5. Other desktops and installing

KDE, GNOME's limits, the packages, the README and license notices.

Done means: each package installs on a clean virtual machine or container and opens. Dictation works on KDE. On GNOME, dictation works and the README lists what doesn't.
