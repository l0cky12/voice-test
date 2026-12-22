# Pill and typing, no speech yet

Done means: A test types 20 texts into a native Wayland window and an XWayland window, all 40 results match exactly, and the pill never takes keyboard focus.

## Size check

1. Could it break something unnoticed? Yes.
2. Does it touch private data or permissions? No.
3. Does it change several parts at once? Yes.
4. Is it hard to check in a minute? No.

Result: big. A rare wrong letter is easy to miss. This covers the pill, the typing and the shortcut.
