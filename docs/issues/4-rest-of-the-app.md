# The rest of the app

Done means: A new shortcut works right away and a taken one shows a warning. In a test database, a 31 day old entry is deleted, a 29 day old entry stays, and nothing is saved while history is paused.

## Size check

1. Could it break something unnoticed? Yes.
2. Does it touch private data or permissions? Yes.
3. Does it change several parts at once? Yes.
4. Is it hard to check in a minute? Yes.

Result: too big, split below. It stores and deletes private text, and undo could remove the wrong thing.

## Smaller issues

### 4a. Shortcut setting and hold to talk

Done means: A changed shortcut works right away in both modes, and a taken one shows a warning.

### 4b. Review before typing, and undo

Done means: With review on, nothing is typed until the user accepts. Undo removes only the app's text, or does nothing and says why if the user typed or changed windows.

### 4c. History

Done means: The 31 day, 29 day and paused checks above pass.

### 4d. First launch

Done means: A fresh test account is asked about history, and nothing is saved before it answers.
