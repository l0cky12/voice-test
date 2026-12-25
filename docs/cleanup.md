# Cleaning up speech before typing it

What cleanup does and how well, measured on 23 and 24 December 2026.

## What it does

1. **Plain code removes "um" and "uh". On by default.** It takes a few millionths of a second and changed none of 4,000 clean sentences.
2. **An optional 14 MB model removes corrected words. Off by default.** "Meet me on Friday, no, Saturday" becomes "Meet me on Saturday". It also removes "you know" and "I mean" when they're filler. It only marks words to delete, and never writes text.
3. **"Scratch that" removes what was said before it. Off by default.** With the model on, the model decides how much goes. Without it, the last sentence goes. "Never mind", "delete that" and "forget that" do nothing.
4. **"Like", "sort of" and "kind of" stay.** No model tested could remove them without also removing real uses.

The Cleanup page has a list of tested models. It has one model today, "Small", because larger ones weren't better.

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

| Phrase | Filler removed, one speaker | Real removed | Filler removed, meetings | Real removed |
| --- | --- | --- | --- | --- |
| you know | 60 of 63 | 0 of 2 | 61 of 71 | 16 of 32 |
| I mean | 12 of 18 | 1 of 1 | 3 of 28 | 0 of 39 |

Some of the "you know" uses marked real read like filler, but the score follows the human marks. "I mean" goes only when a comma, full stop or other mark follows it. That rule came after the first look at these recordings: before it, 7 of 39 real uses in meetings were lost. Plain code removed every marked "um" and "uh" in both sets, 613 of 613, and 33 more in the meetings that nobody had marked.

Language models that pick words to delete, on the tuning transcripts:

| Model | Filler removed, one speaker / meetings | Real removed, one speaker / meetings / clean text |
| --- | --- | --- |
| Gemma 3 1B | 55 of 162 / 151 of 254 | 27% / 51% / 16% |
| Llama 3.2 1B | 132 of 162 / 170 of 254 | 80% / 64% / 44% |
| Qwen3 0.6B | 160 of 162 / 242 of 254 | 97% / 96% / 71% |
| Qwen3 1.7B | 157 of 162 / 250 of 254 | 97% / 97% / 86% |
| Qwen3 4B | 162 of 162 / 243 of 254 | 94% / 92% / 50% |

Asked for a yes or no on each phrase, with a cut-off strict enough to protect real words, they removed 0 to 2 fillers on the held-back set.

**Clean sentences.** Plain code, with "scratch that" on, changed 0 of 4,000 (95% range 0 to 0.10%). The model changed 10 (0.25%, range 0.14 to 0.46%). On another 48,396 sentences, plain code changed 28, each with a typed "um" or similar, and the model changed 5.

## Corrections

Code looks for a correcting phrase: no, wait, sorry, actually, correction, I mean, I meant, hang on, hold on, make that, or rather, let me rephrase, let me start over. The model then chooses how far back the correction reaches, or that nothing was corrected. It acts only when it's at least 98% sure. It isn't shown a greeting such as "Hey Sam," at the start, because one made it fix half as many corrections and harm four times as many real sentences.

The rules changed after some of these tests, so each table says which rules it measured.

Scored once, on sentences nobody had tuned on:

| Written test sentences | Right | Left as said | Wrong | Rules |
| --- | --- | --- | --- | --- |
| A correction inside a sentence | 117 of 150 | 27 | 6 | first |
| A correction inside a sentence, second set | 38 of 60 | 21 | 1 | second |
| A sentence that adds to the last one | 95 of 100 | | 5 | second |
| A correction after a full stop: "It's on Friday. No, Saturday." | 25 of 50 | 25 | 0 | third |
| The same, with other sentences before it | 24 of 30 | 6 | 0 | third |
| A new sentence after a full stop, which must stay | 75 of 80 | | 5 | third |
| "Scratch that", then new words for part of the sentence | 31 of 40 | 0 | 9 | third |
| "Scratch that", then a new sentence | 28 of 30 | 0 | 2 | third |

The shipped rules, on the same sentences after they had been seen:

| Written test sentences | Right | Left as said | Wrong |
| --- | --- | --- | --- |
| A correction inside a sentence | 108 of 150 | 39 | 3 |
| Real uses of these phrases | 192 of 200 | | 8 |
| A new sentence after a full stop, which must stay | 76 of 80 | | 4 |
| "Scratch that", then new words for part of the sentence | 36 of 40 | 0 | 4 |
| "Scratch that", then a new sentence | 27 of 30 | 0 | 3 |

The shipped rules differ from the third in two ways. "Just so you know" keeps its "you know", and "Scratch that. I mean Monday." replaces only the day.

- **Most misses are safe.** More than one correction in four stays as said, and more when the speech model writes a full stop before the correction.
- **Real words lost.** Of the 80 new sentences that must stay, three lost only "I mean" and one lost more: "Tomorrow we will paint the bedroom. Hold on, the paint has not arrived." became "Tomorrow we will paint the paint has not arrived."
- **A finished sentence stays**, except after "scratch that", "let me rephrase" or "let me start over". So "I'll call Bob. Actually, I'll call Ann." is typed as said. Before this rule, 13 of 100 sentences that add something, such as "Send Bob the file. Wait, send him the link too.", went wrong.
- **Recorded speech.** On 29 recorded corrections, 18 came out right, 11 stayed as said and none lost a wanted word. With "scratch that" on, 20 came out right. The first rules got 22 and 24. The finished sentence rule costs the difference, because the speech model often writes a full stop before "Sorry". One person read the corrections out, and an AI wrote them.
- **Known mistakes.** "Make the heading blue, actually dark green" becomes "Make the dark green". "A dozen eggs, make that two dozen" becomes "a two dozen". "Scratch that. Make that four." removes the whole sentence before it.

An AI wrote the test sentences and their right answers. No public recording of people correcting dictation was found.

Larger models on the tuning sentences, with earlier rules:

| Model | Corrections right, of 50 | "Scratch that" right, of 20 | Real uses harmed, of 80 |
| --- | --- | --- | --- |
| **14 MB** | 39 | 14 | 3 |
| 33 MB | 37 | 12 | 4 |
| 66 MB | 42 | 13 | 5 |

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

Dictations longer than 120 words go to the model in overlapping parts. The middle time was 15 ms for 560 words, 33 ms for 1,120, 72 ms for 2,240 and 132 ms for 4,480, over 12 runs each. At 4,480 words, 1 run passed the 250 ms limit, and the text was typed without the model's changes.

Short, medium and long are 10, 60 and 240 words for the language models, and 15, 82 and 252 word pieces for the 14 MB model. The 14 MB model wasn't tried on a graphics card.

In a real window, the 24 second clip was typed 1.25 seconds after it ended with everything on (four runs, 1.23 to 1.28). An earlier build took 1.28 with everything off (the middle of five runs). The limit is 1.5. Those builds typed more slowly than the app does now. One run since then, with the default settings, took 0.41 seconds. I haven't timed everything on since.

## "Scratch that"

It counts when each side has a sentence end or a pause of at least 0.4 seconds.

| Phrase | Commands caught | Real uses cancelled, generated voices | Natural recordings cancelled |
| --- | --- | --- | --- |
| scratch that | 76 of 100 | 0 of 299 (0 to 1.3%), 1 with the model | 0 of 1 |
| never mind | 30 of 50 | 1 of 144 | 21 of 123 |
| delete that | 40 of 50 | 0 of 150 | 2 of 14 |
| forget that | 36 of 50 | 0 of 150 | 2 of 93 |

This is weaker evidence than real people. About 27 million words of public speech held four uses of "scratch that" and no real cancel command, so generated voices read out scripted commands and real uses found in writing.

It misses about one command in four, and then the words are typed as spoken. The language models caught 78 to 95 of 95 commands, but also cancelled 224 to 271 of 279 real uses.

How much it removes, on 192 generated recordings kept back from tuning:

| Who decides | Right | Lost wanted words | Left some behind |
| --- | --- | --- | --- |
| **The model**, first rules, scored once | 181 | 7 | 4 |
| **The model**, shipped rules | 180 | 6 | 6 |
| Last sentence, scored with the first rules | 131 | 53 | 8 |
| Last sentence, scored with the shipped rules | 128 | 44 | 20 |

The model's choice counts when it's at least 70% sure. Otherwise the last sentence goes. That cut-off was set after the first test, and 50% and 85% did about as well. In written sentences, 47 of 60 came out right, 10 stayed as said and 3 were wrong.

"Last sentence" goes wrong when the speech model leaves out the full stop between two sentences. Going back to the last pause is worse, because people pause inside sentences almost as often as between them: 42 against 54 pauses of 0.4 seconds or more in natural speech.

Said first, it removes only itself. Said twice in a row, it still removes one sentence. Misheard, the words are typed. It does nothing with a speech model that writes no capitals or full stops.

## Design choices

- **Clean after Stop.** Cleaning settled words during speech removed up to 24 of 675 phrases that the full text would keep. Cleaning after Stop costs about 5 to 20 ms.
- **Run the model in its own process.** A crash or hang there can't take the app down. transcribe.cpp and llama.cpp can't be linked together because 1,122 names clash. They work together when llama.cpp is a shared library, but the 14 MB model needs neither.
- **Skip the model after 250 ms.** The app then stops the model and types the text. The whole wait was 251 ms.
- **Broken models.** Eight faults were tried in a real window: killed, frozen, missing, a file that isn't a model, and four kinds of nonsense answer. A slow, crashing or endless answer was tried outside a window. The text always came out, without the model's changes. A model that answers "delete everything" can delete wanted words when a correcting phrase is in the text. In the test it lost the first sentence. The app's own model is part of the app, so this takes a damaged file.

Rejected: every language model, larger taggers (no better), a retrained small one (more harm to real sentences), the `tract` runtime (slower, and it can't open the small file), and cleaning during speech.

## Known problems

- The 14 MB model was trained for this test, on public recordings. It comes with the app, so nothing is downloaded.
- Its runtime adds about 30 MB to the app, which goes from 56 to 87 MB. I didn't check for other causes.
- On an overloaded computer, dictation is slow. While other programs kept it busy, short dictations took 2.3 to 5.5 seconds and one 24 second clip took 14.8. The model gets at most 250 ms of that. On a quiet computer, 32 short dictations took 0.61 to 0.94 seconds, with a working, broken or missing model. All of these were measured before typing got faster.
- The model learned corrections from ordinary sentences changed by code, not from people correcting themselves.
- After the held-back "scratch that" test, a review found four mistakes in the rules, which are fixed. Replaying 3,725 clips changed one result, from cancelled to kept. A second review found four more in the correction rules, and later checks found four others: a greeting, "It went well. Actually,", "Just so you know" and "Scratch that. I mean". All are fixed. The kept-back filler set had also been looked at once before the cut-off was chosen on other data.

## Sources

[DisfluencySpeech](https://huggingface.co/datasets/amaai-lab/DisfluencySpeech) (Apache 2.0), [AMI](https://groups.inf.ed.ac.uk/ami/corpus/) (CC BY 4.0), [People's Speech](https://huggingface.co/datasets/MLCommons/peoples_speech) (CC BY and CC BY-SA), [FineWeb](https://huggingface.co/datasets/HuggingFaceFW/fineweb) (ODC-BY), [Self-Correction Sentences](https://huggingface.co/datasets/Hebrish/Self-Correction-Sentences) (CC BY 4.0). [Wispr Flow](https://docs.wisprflow.ai/articles/5373093536-how-do-i-use-smart-formatting-and-backtrack) uses a language model for this and lists wrongly deleted words as a known problem.
