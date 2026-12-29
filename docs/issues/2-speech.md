# Speech

Done means: The text of a recorded 24 second clip is typed within 1.5 seconds of the end, the pill never shows it, and a slow recheck types the live text instead.

## Size check

1. Could it break something unnoticed? Yes.
2. Does it touch private data or permissions? Yes.
3. Does it change several parts at once? Yes.
4. Is it hard to check in a minute? Yes.

Result: too big, split below. It handles the microphone and private speech, and timing is hard to judge by eye.

## Smaller issues

### 2a. Microphone and live text

Done means: The clip is turned into text while it plays, the pill doesn't show it, and no audio or spoken text is left on disk or in a log.

Status: built. `python3 tests/speech/run.py` plays a 23 second LibriSpeech clip into a fake microphone, reads the typed text out of a window, and checks that 10 seconds of silence types nothing.

Known limits:

- The pill's "Add a model" and "Open Models" buttons work only with the mouse, because the pill never takes keyboard focus. From the keyboard, run `voice-test settings` or open it from the app launcher.
- Quiet speech under a loud fan can count as silence. The app then says "No speech heard" and types nothing.
- A microphone that sends complete silence between words, such as one with a noise gate, is reported as maybe muted if nobody speaks.
- The typing takes about 3 ms per letter, so a dictation much longer than the clip takes longer than 1.5 seconds to type.
- If the model stops partway through a very long dictation, the app shows an error and doesn't type the part it had.
- The first dictation after a graphics driver update is slower to get ready, because the driver prepares the model again. That took about 5 seconds on the RTX 3070.
- While all 24 processor threads were busy, live text on the RTX 3070 lagged by up to 0.7 seconds more. On the processor alone, the text didn't keep up at all.
- Live text can lose a dollar sign, the space before a number or the last full stop. The same model got these right when it read the whole recording at once, so the recheck in 2b could fix them.
- One test run on the RTX 3070 crashed inside NVIDIA's driver while three copies of the model ran at once. It didn't happen with one copy.

### 2b. Recheck

Done means: The clip's final text is typed within 1.5 seconds of the end.

### 2c. The 1 second rule

Done means: With a recheck slowed on purpose, the app types the live text.

## Measurements

Made on 2026-12-22 on the owner's computer with `parakeet-unified-en-0.6b-Q8_0`.

### Wrong words

Four LibriSpeech clips, 197 words, compared with their published transcripts. The other rows are `whisper-cli` on the same audio.

| | Wrong words |
|---|---|
| The app, with Parakeet | 1 (0.5%) |
| `whisper-cli`, base.en | 3 (1.5%) |
| `whisper-cli`, small.en | 1 (0.5%) |
| `whisper-cli`, medium | 2 (1.0%) |

Every model missed the same rare name, "Kaffar". These are clear recordings of people reading books, so expect more wrong words in everyday speech.

On 2026-12-23 the owner read a 30 second script with made-up names, times and amounts into a FIFINE desk microphone. The recording was kept in memory and then deleted.

| | Wrong against the script, 63 words | Wrong against the spoken words, 59 words |
|---|---|---|
| The app, with Parakeet | 17 (27%) | 3 (5%) |
| `whisper-cli`, base.en | 15 (24%) | 4 (7%) |
| `whisper-cli`, small.en | 26 (41%) | 3 (5%) |
| `whisper-cli`, medium | 11 (17%) | 3 (5%) |

The first column is high for two reasons. The owner changed the last sentence while reading, and all four transcripts agree on the change. The models also write numbers in different ways, such as "315" for "3:15" or "eight zero six seven" for "8067". The second column uses the words all four transcripts agree on, ignores "um", and treats those ways of writing a number as equal. Nobody checked those words by listening. All four models misspelled the made-up name "Priya Nakamura".

The second column also forgives three mistakes the app made: "$350 posters" for "350 posters", "1,204.50" without its dollar sign, and "extension29" without a space. The app typed the same text in 3 of 3 runs, 1.15 to 1.19 seconds after the end.

The owner then dictated a 12 word sentence of their own and confirmed the typed text on the first try. It was typed 0.59 seconds after they pressed Stop.

### Processor or graphics card

A 23 second clip, 5 runs each, alternating. Middle value in milliseconds, with the range in brackets.

| | Processor | RTX 3070 | RX 6400 |
|---|---|---|---|
| Load the model | 150 [145-156] | 332 [321-350] | 383 [370-403] |
| First word, from the start of the clip | 2172 | 2110 | 2152 |
| Stop to final text | 297 [289-310] | 42 [41-44] | 99 [98-112] |
| Slowest step, with the app's piece size | 223 | 45 | 88 |

Both cards are faster after loading, and they keep up when the processor is busy. So the app uses Vulkan, and the processor if that fails.

### Piece size

Parakeet turns sound into words in pieces. It hears one piece plus some sound after it before it shows the words. Four LibriSpeech clips, 197 words. The delay is from the end of a word until it shows, without computing time.

| Piece + sound after it (ms) | Wrong words | Middle delay (ms) | 95% within (ms) |
|---|---|---|---|
| 1040 + 1040 | 0.5% | 1440 | 2000 |
| 1040 + 560 | 0.5% | 960 | 1520 |
| 560 + 560 | 0.5% | 800 | 1040 |
| 560 + 400 | 1.0% | 640 | 880 |
| 320 + 560 | 0.5% | 640 | 800 |
| **320 + 320** | **0.5%** | **400** | **560** |
| 160 + 560 | 0.5% | 560 | 720 |
| 160 + 400 | 1.0% | 400 | 560 |
| 160 + 240 | 1.0% | 240 | 480 |
| 80 + 400 | 1.0% | 400 | 560 |
| 80 + 240 | 1.0% | 240 | 400 |

0.5% is one word and 1.0% is two, so the sizes hardly differ in errors. The app uses the fastest one with a single wrong word.

### Time from the key to the text

Made on 2026-12-29 with an 11 word clip and a fake microphone, 6 runs each, with the stops spread over the model's 320 ms cycle. Middle value in milliseconds, with the range in brackets.

| | Before | Text ready early |
|---|---|---|
| Shortcut's command reaches the app | 51 [37-205] | 1.3 [0.8-2.8] |
| All typed, stopped 0.6 to 0.9 s after the last word | 110 [105-216] | 18 [18-18] |
| All typed, stopped 0.25 to 0.5 s after the last word | 132 [128-205] | 77 [25-171] |

The last step of the model took about 85 ms, twice as long as in the table above. The graphics card slows down while someone talks, because the model only uses it in short bursts.

### cpal or PipeWire

Five rounds each with fake microphones. Both recorded the chosen microphone every time and noticed it going away within 21 ms. PipeWire won because cpal didn't list virtual microphones, such as noise removers, and mixed output devices into its list. Pulling out a real USB plug wasn't tested.

### Silence

Ten seconds each. The fan, room and click sounds are generated, not recorded.

| Sound | Time over -50 dB | Speech found by Silero VAD |
|---|---|---|
| Dead silence | 0 s | 0 s |
| Quiet room | 0 s | 0 s |
| Fan | 10 s | 0 s |
| Loud fan | 10 s | 0 s |
| Key clicks | 2.8 s | 0 s |
| Normal speech | 10 s | 9.9 s |
| Quiet speech | 4 s | 9.5 s |
| Quiet speech under a fan | 10 s | 0 s, so it's missed |

No loudness limit tells a fan from quiet speech, so the app uses Silero VAD.
