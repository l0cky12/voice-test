//! Turns text into keymaps and key presses, without touching the compositor.
//!
//! Characters the user's keymap already has keep their normal keys. The rest
//! are added on keys the keymap leaves unused.

use std::collections::HashMap;

use xkbcommon::xkb;

use crate::TypeError;

const FORMAT: xkb::KeymapFormat = xkb::KEYMAP_FORMAT_TEXT_V1;
const SHIFT: xkb::ModMask = 1;
/// xkb keycodes are evdev keycodes plus 8.
const EVDEV_OFFSET: u32 = 8;
const FIRST_KEY: u32 = 9;
/// X11 has no keycodes above this.
const LAST_KEY: u32 = 255;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    /// evdev keycode
    pub key: u32,
    pub shift: bool,
    /// Whether only the chunk's own keymap has this character.
    pub added: bool,
}

/// Key presses that share one keymap.
#[derive(Debug, PartialEq)]
pub struct Chunk {
    pub keymap: String,
    pub strokes: Vec<Stroke>,
}

pub fn plan(base: &str, text: &str) -> Result<Vec<Chunk>, TypeError> {
    let base = compile(base)?;
    let base_text = base.get_as_string(FORMAT);
    let ordinary = ordinary_keys(&base);
    let free = free_keys(&base);

    let mut chunks = Vec::new();
    let mut extra: HashMap<char, Stroke> = HashMap::new();
    let mut symbols = String::new();
    let mut strokes = Vec::new();

    for ch in text.chars().map(typeable) {
        if let Some(stroke) = ordinary.get(&ch).or_else(|| extra.get(&ch)) {
            strokes.push(*stroke);
            continue;
        }
        if extra.len() == free.len() && !extra.is_empty() {
            chunks.push(Chunk {
                keymap: with_symbols(&base_text, &symbols)?,
                strokes: std::mem::take(&mut strokes),
            });
            extra.clear();
            symbols.clear();
        }
        let (key, name) = free.get(extra.len()).ok_or(TypeError::NoFreeKey)?;
        let stroke = Stroke {
            key: key - EVDEV_OFFSET,
            shift: false,
            added: true,
        };
        symbols += &format!("key <{name}> {{ [ U{:04X} ] }};\n", ch as u32);
        extra.insert(ch, stroke);
        strokes.push(stroke);
    }
    if !strokes.is_empty() {
        chunks.push(Chunk {
            keymap: with_symbols(&base_text, &symbols)?,
            strokes,
        });
    }
    Ok(chunks)
}

/// Control characters become a space, because Return could send a message.
fn typeable(ch: char) -> char {
    if ch.is_control() { ' ' } else { ch }
}

fn compile(keymap: &str) -> Result<xkb::Keymap, TypeError> {
    let mut context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    // Its error messages quote keymap lines, which hold the characters typed.
    context.set_log_level(xkb::LogLevel::Critical);
    xkb::Keymap::new_from_string(
        &context,
        keymap.to_owned(),
        FORMAT,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .ok_or(TypeError::Keymap)
}

fn ordinary_keys(keymap: &xkb::Keymap) -> HashMap<char, Stroke> {
    let mut keys = HashMap::new();
    let mut state = xkb::State::new(keymap);
    for shift in [false, true] {
        state.update_mask(if shift { SHIFT } else { 0 }, 0, 0, 0, 0, 0);
        for key in (FIRST_KEY..=LAST_KEY).filter(|key| is_main_block(*key)) {
            let ch = char::from_u32(state.key_get_utf32(key.into()));
            if let Some(ch) = ch.filter(|ch| !ch.is_control()) {
                keys.entry(ch).or_insert(Stroke {
                    key: key - EVDEV_OFFSET,
                    shift,
                    added: false,
                });
            }
        }
    }
    keys
}

/// The keypad starts at 79. It types digits only while Num Lock is on.
fn is_main_block(key: u32) -> bool {
    key < 79
}

fn free_keys(keymap: &xkb::Keymap) -> Vec<(u32, String)> {
    (FIRST_KEY..=LAST_KEY)
        .rev()
        .filter(|key| keymap.num_layouts_for_key((*key).into()) == 0)
        .filter_map(|key| Some((key, keymap.key_get_name(key.into())?.to_owned())))
        .collect()
}

/// Adds lines to the end of `xkb_symbols`, which xkbcommon always writes as
/// the last section of a keymap.
fn with_symbols(keymap: &str, symbols: &str) -> Result<String, TypeError> {
    let keymap_end = keymap.rfind('}').ok_or(TypeError::Keymap)?;
    let symbols_end = keymap[..keymap_end].rfind('}').ok_or(TypeError::Keymap)?;
    let (before, after) = keymap.split_at(symbols_end);
    let extended = format!("{before}{symbols}{after}");
    compile(&extended)?;
    Ok(extended)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keymap(layout: &str, variant: &str) -> String {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        xkb::Keymap::new_from_names(
            &context,
            "",
            "",
            layout,
            variant,
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("xkeyboard-config is installed")
        .get_as_string(FORMAT)
    }

    /// What an app that receives these key presses would read.
    fn received(chunks: &[Chunk]) -> String {
        let mut text = String::new();
        for chunk in chunks {
            let mut state = xkb::State::new(&compile(&chunk.keymap).unwrap());
            for stroke in &chunk.strokes {
                state.update_mask(if stroke.shift { SHIFT } else { 0 }, 0, 0, 0, 0, 0);
                text += &state.key_get_utf8((stroke.key + EVDEV_OFFSET).into());
            }
        }
        text
    }

    /// `count` different characters that no Latin layout has.
    fn unusual(count: u32) -> String {
        (0..count)
            .map(|i| char::from_u32(0x4E00 + i).unwrap())
            .collect()
    }

    #[test]
    fn text_arrives_exactly_on_different_layouts() {
        let text =
            "QA abc 123 $1,204.50 café Straße ¿qué? “it’s” 20 °C € Привет 日本語 🙂 ~`^'\"\\<>|";
        for (layout, variant) in [("us", ""), ("us", "intl"), ("de", ""), ("fr", "")] {
            let chunks = plan(&keymap(layout, variant), text).unwrap();
            assert_eq!(received(&chunks), text, "{layout} {variant}");
        }
    }

    #[test]
    fn ordinary_letters_keep_their_normal_keys() {
        const KEY_Q: u32 = 16;
        let chunks = plan(&keymap("us", ""), "éqQ").unwrap();
        let q = Stroke {
            key: KEY_Q,
            shift: false,
            added: false,
        };
        assert!(chunks[0].strokes[0].added);
        assert_eq!(chunks[0].strokes[1..], [q, Stroke { shift: true, ..q }]);
    }

    #[test]
    fn more_unusual_characters_than_free_keys_still_arrive() {
        let text = unusual(600);
        let chunks = plan(&keymap("us", ""), &text).unwrap();
        assert!(chunks.len() > 1);
        assert_eq!(received(&chunks), text);
    }

    #[test]
    fn control_characters_become_spaces() {
        let chunks = plan(&keymap("us", ""), "a\nb\tc\r\u{1b}\u{7f}\u{85}d").unwrap();
        assert_eq!(received(&chunks), "a b c    d");
    }

    #[test]
    fn odd_code_points_are_not_an_error() {
        let text = "\u{fdd0}\u{ffff}\u{10ffff}\u{200d}\u{301}\u{2028}";
        assert_eq!(received(&plan(&keymap("us", ""), text).unwrap()), text);
    }

    #[test]
    fn empty_text_needs_no_keys() {
        assert_eq!(plan(&keymap("us", ""), ""), Ok(vec![]));
    }

    #[test]
    fn broken_keymap_is_an_error() {
        assert_eq!(plan("not a keymap", "a"), Err(TypeError::Keymap));
    }

    #[test]
    fn keymap_without_free_keys_is_an_error_only_when_one_is_needed() {
        let full = plan(&keymap("us", ""), &unusual(600)).unwrap();
        let full = &full[0].keymap;
        assert_eq!(received(&plan(full, "abc").unwrap()), "abc");
        assert_eq!(plan(full, "é"), Err(TypeError::NoFreeKey));
    }
}
