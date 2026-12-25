# Models

Done means: Starting with no models, one click downloads the recommended one and dictation works without a restart. A download cut off halfway resumes, and a damaged file is refused.

## Size check

1. Could it break something unnoticed? Yes.
2. Does it touch private data or permissions? No.
3. Does it change several parts at once? Yes.
4. Is it hard to check in a minute? Yes.

Result: too big, split below. A bad file or a cleanup model that changes a word could go unnoticed.

## Smaller issues

### 3a. Downloads

Done means: A download cut off halfway resumes, and a damaged file is refused.

### 3b. Hardware check and recommendation

Done means: With no models, one click gets the recommended one and dictation works without a restart.

### 3c. Models screen and switching

Done means: After switching from Light to Balanced, the next dictation uses Balanced without a restart.

Status: partly built. The Models page shows the model in use, adds a model file from this computer, switches and removes models. The next dictation uses the new model without a restart. The Light, Balanced and Best choices wait for downloads (3a).

### 3d. Optional cleanup

Done means: In 20 test cases where the cleanup model changes a real word, the app keeps the original every time. Propose the model first.

Status: built with one model, which comes with the app. The model only chooses words to remove, so it can't change a word. It can remove one that should stay. [cleanup.md](../cleanup.md) has the numbers. Downloading other cleanup models waits for 3a.
