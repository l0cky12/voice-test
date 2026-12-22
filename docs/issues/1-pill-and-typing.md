# Pill and typing, no speech yet

Done means: A test types 20 texts into a native Wayland window and an XWayland window, all 40 results match exactly, and the pill never takes keyboard focus.

## Size check

1. Could it break something unnoticed? Yes.
2. Does it touch private data or permissions? No.
3. Does it change several parts at once? Yes.
4. Is it hard to check in a minute? No.

Result: big. A rare wrong letter is easy to miss. This covers the pill, the typing and the shortcut.

## When it stops typing

The app checks before every letter. It stops and shows an error if:

- no window is active
- the screen is locked
- a launcher or a panel that can take the keyboard is open
- you switch windows
- you press a key after typing has started

If you're still holding a key when typing should start, it waits up to 5 seconds for you to let go.

## Known limits

- The check and the letter are two steps. If you press Ctrl in the moment between them, one letter can act as a shortcut: Ctrl+W may close a tab, for example. This happened in about 6 of 100 Ctrl presses during typing. The app stops right after it.
- In that same moment, one letter can also land in a launcher or window that just opened. This happened in 5 of 142 tries, and it was never more than one letter.
- If a menu from a bar or tray icon is open while it types, the whole text can go into the menu, and the app shows no error. Hyprland still reports your window as the active one and has no way to ask about menus.
- You can't dictate into a launcher's search box.
- Hyprland doesn't report keys on a keyboard that has `keybinds = false`, so the app doesn't notice those.
- With `misc.name_vk_after_proc` off (it's on by default), the app can't turn off desktop shortcuts for its own keyboard. Pressing Super in that same moment can then fire one.
- It only types in Hyprland for now. The other desktops come in step 5.
- If the screen locks while it types, the error shows for 3 seconds behind the lock screen, so you may miss it.
- The mic mute key and other keys with codes above 255 don't stop it. They can't change the text.
