# Speech

Done means: A recorded 24 second clip shows words while it plays, the final text is typed within 1.5 seconds of the end, and a slow recheck types the live text instead.

## Size check

1. Could it break something unnoticed? Yes.
2. Does it touch private data or permissions? Yes.
3. Does it change several parts at once? Yes.
4. Is it hard to check in a minute? Yes.

Result: too big, split below. It handles the microphone and private speech, and timing is hard to judge by eye.

## Smaller issues

### 2a. Microphone and live words

Done means: The clip shows words in the pill while it plays, and no audio or spoken text is left on disk or in a log.

### 2b. Recheck

Done means: The clip's final text is typed within 1.5 seconds of the end.

### 2c. The 1 second rule

Done means: With a recheck slowed on purpose, the app types the live text.

## Decide before starting

If you switch windows while the app is typing, the rest of the text goes to the new window. 500 characters take about 1.5 seconds. Should it stop at the switch, or keep going like a normal keyboard?
