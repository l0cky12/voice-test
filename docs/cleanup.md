# Cleaning up speech before typing it

A recommendation, measured on 23 and 24 December 2026. The spec hasn't changed yet.

## What to ship

1. **Plain code removes "um" and "uh". On by default.** It takes a few millionths of a second and changed none of 4,000 clean sentences.
2. **"Scratch that" removes the sentence before it. Off by default.** Leave out "never mind", "delete that" and "forget that".
3. **An optional 14 MB model removes "you know" and "I mean" when they're filler.** It only marks words to delete, and never writes text.
4. **Keep "like", "sort of" and "kind of".** No model tested could remove them without also removing real uses.

## Word list

Counts are from 1,460 public clips (133 minutes) put through the app's speech model. "Spoken" is the human transcript and "typed" is the speech model's text. "Filler" and "real" are marks made by people in the full transcripts of the same two collections, so they are larger.

**Always remove**

| Word | Language | Spoken | Typed | Example |
| --- | --- | --- | --- | --- |
| um | English | 231 | 194 | "Send it to, um, Sam." → "Send it to Sam." |
| uh | English | 654 | 480 | "Uh, the, uh, leave." → "The leave." |
| erm | English | not counted | 0 | "Yes, erm, I think so." |
| uhm, umm, ummm, uhh, uhhh, ehm | any | not counted | 0 | "Uhm, wait." → "Wait." |

This speech model only ever spelled them "um" and "uh". The others are there for other models.

**Remove only in context, with the model on**

| Phrase | Typed | Marked filler | Marked real | Filler | Real |
| --- | --- | --- | --- | --- | --- |
| you know | 160 | 1,594 | 203 | "It was, you know, a lot." | "Do you know her?" |
| I mean | 54 | 450 | 231 | "I mean, it works." | "That's what I mean." |

**Cancel phrases**

| Phrase | Ship | Why |
| --- | --- | --- |
| scratch that | yes, as a setting | 0 of 299 real uses cancelled |
| never mind | no | wrong in 21 of 123 natural recordings |
| delete that | no | wrong in 2 of 14 (one passage, twice) |
| forget that | no | wrong in 2 of 93 |

**Never remove**

| Word | Typed | Marked filler | Marked real | Why |
| --- | --- | --- | --- | --- |
| like | 237 | 636 | 2,096 | "I like it" |
| sort of | 23 | 131 | 171 | "a sort of bread" |
| kind of | 42 | 106 | 586 | "what kind of car" |
| well | 160 | 454 | 614 | "it went well" |
| so | 285 | 1,276 | 2,122 | "so I left" |
| actually, basically, right, okay | 24, 18, 43, 44 | | | they often carry meaning |
| oh, ah, ha, huh, hmm | 44, 3, 2, 1, 1 | | | they are reactions |
| uh-huh, mm-hmm, uh-oh | 8, not counted, 0 | | | they are answers; also kept when written "uh huh" |
| mm, ER, UM | 8, 0, 0 | | | "5 mm", "the ER", "the UM campus" |
| the German "um" | | | | "um acht Uhr"; "um", "uh" and "erm" go only when the speech model writes English alone |

Only English was tested. Get counts from real speech before adding words for another language. The capital and full stop of a removed word move to its neighbours, and leftover spaces go. One comma can stay behind: "We should, um, meet" becomes "We should, meet".

## Fillers

Scored against marks made by people, on recordings kept back from tuning. "One speaker" is one person acting out phone calls (DisfluencySpeech). "Meetings" has many speakers (AMI).

| Phrases | Filler removed, one speaker | Real removed | Filler removed, meetings | Real removed |
| --- | --- | --- | --- | --- |
| Plain code only | 0 of 93 | 0 of 71 | 0 of 235 | 0 of 431 |
| Rule: phrase between commas | 61 of 93 | 0 of 71 | 33 of 235 | 8 of 431 |
| **Plain code and the 14 MB model** | **75 of 93** | **1 of 71** | **44 of 235** | **17 of 431** |

These rows include "like", "sort of" and "kind of", which the model never removed. In meetings, "I mean" is weak: 2 of 28 fillers removed and 7 of 39 real uses lost. Some of those "real" uses read like filler, but the score follows the human marks. Plain code removed every marked "um" and "uh" in both sets, 613 of 613, and 33 more in the meetings that nobody had marked.

Language models that pick words to delete, on the tuning transcripts:

| Model | Filler removed, one speaker / meetings | Real removed, one speaker / meetings / clean text |
| --- | --- | --- |
| Gemma 3 1B | 55 of 162 / 151 of 254 | 27% / 51% / 16% |
| Llama 3.2 1B | 132 of 162 / 170 of 254 | 80% / 64% / 44% |
| Qwen3 0.6B | 160 of 162 / 242 of 254 | 97% / 96% / 71% |
| Qwen3 1.7B | 157 of 162 / 250 of 254 | 97% / 97% / 86% |
| Qwen3 4B | 162 of 162 / 243 of 254 | 94% / 92% / 50% |

Asked for a yes or no on each phrase, with a cut-off strict enough to protect real words, they removed 0 to 2 fillers on the held-back set.

**Clean sentences.** Plain code, with "scratch that" on, changed 0 of 4,000 (95% range 0 to 0.10%). The model changed 10 (0.25%, range 0.14 to 0.46%), all "you know" or "I mean". On another 48,396 sentences, plain code changed 28, each with a typed "um" or similar, and the model changed 0.

## Time and size

All from the owner's computer: Ryzen 9 5900X, RTX 3070, RX 6400. Times are middle / 95th percentile, after loading.

| | Download | Memory | Load | First answer | Short text | Medium text | Long text |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Plain code | 0 | 0 | 0 | | 0.002 / 0.004 ms | | 0.17 / 0.24 ms (1,700 words) |
| **14 MB model**, processor | 14 MB | 64 MB | 97 ms | 2.4 ms | 1.9 / 1.9 ms | 5.0 / 7.0 ms | 14 / 21 ms |
| Gemma 3 1B, RTX 3070 | 806 MB | 1,190 MB | 1.4 s | 270 ms | 55 / 88 ms | 81 / 163 ms | 206 / 367 ms |
| Gemma 3 1B, processor | 806 MB | 1,423 MB | 0.6 s | 1,194 ms | 177 / 246 ms | 432 / 504 ms | 1,458 / 2,121 ms |
| Qwen3 1.7B, RTX 3070 | 1,107 MB | 2,685 MB | 2.8 s | 247 ms | 36 / 80 ms | 81 / 138 ms | 288 / 446 ms |
| Qwen3 1.7B, processor | 1,107 MB | 3,191 MB | 1.0 s | 1,400 ms | 191 / 338 ms | 597 / 879 ms | 2,449 / 2,705 ms |
| Qwen3 4B, RTX 3070 | 2,497 MB | 3,974 MB | 4.3 s | 303 ms | 53 / 108 ms | 129 / 193 ms | 455 / 665 ms |

Short, medium and long are 10, 60 and 240 words for the language models, and 15, 82 and 252 word pieces for the 14 MB model. The 14 MB model wasn't tried on a graphics card.

In a real window, the 24 second clip was typed 1.29 seconds after it ended with everything on (4 runs, 1.28 to 1.30, no wrong words). In an earlier comparison of 6 runs each, on and off both took about 1.28 seconds. The limit is 1.5.

## "Scratch that"

It counts when each side has a sentence end or a pause of at least 0.4 seconds.

| Phrase | Commands caught | Real uses cancelled, generated voices | Natural recordings cancelled |
| --- | --- | --- | --- |
| scratch that | 74 of 100 | 0 of 299 (0 to 1.3%) | 0 of 1 |
| never mind | 30 of 50 | 1 of 144 | 21 of 123 |
| delete that | 40 of 50 | 0 of 150 | 2 of 14 |
| forget that | 36 of 50 | 0 of 150 | 2 of 93 |

This is weaker evidence than real people. About 27 million words of public speech held four uses of "scratch that" and no real cancel command, so generated voices read out scripted commands and real uses found in writing.

It misses about one command in four, and then the words are typed as spoken. The language models caught 78 to 95 of 95 commands, but also cancelled 224 to 271 of 279 real uses.

| What it removes | Said mid-dictation, of 124 | No pause between sentences, of 59 | Pause inside the sentence, of 59 |
| --- | --- | --- | --- |
| **Last sentence** | 116 right, 8 lost wanted words | 21 right, 37 lost | 36 right, 4 lost, 19 left some behind |
| Since the last pause of 0.4 s | right only when every pause ends a sentence | 0 right | 0 right |

"Last sentence" goes wrong when the speech model leaves out the full stop between two sentences. A pause-only rule is worse because people pause inside sentences almost as often as between them: 42 against 54 pauses of 0.4 seconds or more in natural speech.

Said first, it removes only itself. Said twice in a row, it still removes one sentence. Misheard, the words are typed. It does nothing with a speech model that writes no capitals or full stops.

## Design choices

- **Clean after Stop.** Cleaning settled words during speech removed up to 24 of 675 phrases that the full text would keep. Cleaning after Stop costs about 5 to 20 ms.
- **Run the model in its own process.** A crash or hang there can't take the app down. transcribe.cpp and llama.cpp can't be linked together because 1,122 names clash. They work together when llama.cpp is a shared library, but the 14 MB model needs neither.
- **Skip the model after 250 ms.** Even 1,700 words take about 130 ms.
- **Broken models.** Eight faults were tried in a real window: killed, frozen, missing, a file that isn't a model, and four kinds of nonsense answer. A slow, crashing or endless answer was tried outside a window. The text always came out, without the model's changes. The one exception answers "delete everything", and it could only remove "you know".

Rejected: every language model, a larger tagger (no better), the `tract` runtime (slower, and it can't open the small file), and cleaning during speech.

## Known problems

- The 14 MB model was trained for this test, on public recordings. It isn't published, so nobody can download it yet.
- Its runtime adds about 30 MB to the app, which goes from 56 to 87 MB. I didn't check for other causes.
- Under heavy load, three test dictations took 2.3 to 3.1 seconds. Repeats on a quieter computer took 0.65 to 0.82 seconds, with and without a broken model.
- After the held-back "scratch that" test, a review found four mistakes in the rules, which are fixed. Replaying 3,725 clips changed one result, from cancelled to kept. The kept-back filler set had also been looked at once before the cut-off was chosen on other data.

## Spec changes to make after the answers

- Replace "Clean up punctuation and 'um' with a small language model: off by default" with the four points at the top. Punctuation cleanup goes, because the speech model already writes it.
- Keep the rule that nothing is reworded. The design can't break it, because it only deletes.
- "Every model runs through transcribe.cpp" becomes "every speech model".
- Add a Cleanup page to the main window, and crossed-out words to the pill.

## Sources

[DisfluencySpeech](https://huggingface.co/datasets/amaai-lab/DisfluencySpeech) (Apache 2.0), [AMI](https://groups.inf.ed.ac.uk/ami/corpus/) (CC BY 4.0), [People's Speech](https://huggingface.co/datasets/MLCommons/peoples_speech) (CC BY and CC BY-SA), [FineWeb](https://huggingface.co/datasets/HuggingFaceFW/fineweb) (ODC-BY). [Wispr Flow](https://docs.wisprflow.ai/articles/5373093536-how-do-i-use-smart-formatting-and-backtrack) uses a language model for this and lists wrongly deleted words as a known problem.
