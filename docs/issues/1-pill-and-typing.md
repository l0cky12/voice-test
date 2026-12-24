# Pill and typing, no speech yet

Done means: A test types 20 texts into a native Wayland window and an XWayland window, all 40 results match exactly, and the pill never takes keyboard focus.

## Size check

1. Could it break something unnoticed? Yes.
2. Does it touch private data or permissions? No.
3. Does it change several parts at once? Yes.
4. Is it hard to check in a minute? No.

Result: big. A rare wrong letter is easy to miss. This covers the pill, the typing and the shortcut.

## Where the text goes

The app remembers the window that is active when you stop talking, and types into that one. You can work in another window or on another workspace meanwhile. It never uses the clipboard.

Hyprland hands each key to the remembered window and then gives the keyboard back to yours. The app sends up to 10 keys at a time, about 700 a second, and slows down when either window falls behind. Hyprland closes an app that falls too far behind.

## When it waits

It continues by itself afterwards, and the pill says what it's waiting for. It waits while:

- the screen is locked
- a launcher is open
- you hold a key and no other window takes it. In another window you can type as usual, and the app types between your key presses.
- your window is an older X11 one (it runs through XWayland) and you're in another window. Hyprland can only type into those while they're active.
- a window is too busy to keep up

## When it stops typing

It stops and shows an error if:

- no window is active, or the screen is locked, when you stop talking
- the window is closed
- you press a key in the window it types into. Super and Alt are fine, because they switch windows.

## Known limits

- It remembers the window, not the box in it. If you click another box or tab in that window, the rest goes there.
- The window you work in loses the keyboard for a split second at every letter. Typing there still arrives exactly, but web pages notice: a menu on a page may close, for example.
- When you switch from one X11 window to another while it types, a letter or two can get lost or land in the other window. This happened in 2 of 33 switches: one letter was lost in the first, and in the second one was lost and one landed in the other window.
- Chromium browsers leave out characters that your keyboard layout doesn't have, such as `é` or `“`. This was so before typing in the background too.
- You can't start another dictation while one is typing or waiting.
- If the window closes, the rest of the text is gone.
- You can't dictate into a launcher's search box.
- It only types in Hyprland for now. The other desktops come in step 5.
- The mic mute key and other keys with codes above 255 don't stop it. They can't change the text.
