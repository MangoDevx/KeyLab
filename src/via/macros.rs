//! VIA dynamic macros: the on-device byte format and VIA's text syntax.
//!
//! Text syntax (same as the VIA app):
//! * plain characters are typed as-is (`\{` types a literal brace)
//! * `{KC_A}` taps a key, `{KC_LCTL,KC_C}` presses a chord
//! * `{+KC_LSFT}` / `{-KC_LSFT}` hold / release a key
//! * `{250}` waits 250 ms (protocol 11+)

use anyhow::{Result, bail};

use super::keycodes;

const PREFIX: u8 = 0x01;
const TAP: u8 = 0x01;
const DOWN: u8 = 0x02;
const UP: u8 = 0x03;
const DELAY: u8 = 0x04;
const DELAY_TERMINATOR: u8 = b'|';
/// Delays longer than this are rejected, matching VIA.
pub const MAX_DELAY_MS: u32 = 9999;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MacroAction {
    Tap(u8),
    Down(u8),
    Up(u8),
    Delay(u32),
    Text(String),
}

pub type Macro = Vec<MacroAction>;

/// Decodes the device macro buffer into `count` macros.
pub fn decode(bytes: &[u8], count: usize, protocol: u16) -> Vec<Macro> {
    let mut macros = Vec::with_capacity(count);
    let mut current = Vec::new();
    let mut i = 0;
    let push_char = |current: &mut Macro, b: u8| match current.last_mut() {
        Some(MacroAction::Text(s)) => s.push(b as char),
        _ => current.push(MacroAction::Text((b as char).to_string())),
    };
    while i < bytes.len() && macros.len() < count {
        let b = bytes[i];
        if b == 0 {
            macros.push(std::mem::take(&mut current));
        } else if protocol >= 11 && b == PREFIX {
            i += 1;
            match bytes.get(i).copied() {
                Some(TAP) | Some(DOWN) | Some(UP) => {
                    let action = bytes[i];
                    i += 1;
                    let kc = bytes.get(i).copied().unwrap_or(0);
                    current.push(match action {
                        TAP => MacroAction::Tap(kc),
                        DOWN => MacroAction::Down(kc),
                        _ => MacroAction::Up(kc),
                    });
                }
                Some(DELAY) => {
                    let mut digits = String::new();
                    i += 1;
                    while i < bytes.len() && bytes[i] != DELAY_TERMINATOR {
                        digits.push(bytes[i] as char);
                        i += 1;
                    }
                    current.push(MacroAction::Delay(digits.parse().unwrap_or(0)));
                }
                _ => {}
            }
        } else if protocol < 11 && (TAP..=UP).contains(&b) {
            i += 1;
            let kc = bytes.get(i).copied().unwrap_or(0);
            current.push(match b {
                TAP => MacroAction::Tap(kc),
                DOWN => MacroAction::Down(kc),
                _ => MacroAction::Up(kc),
            });
        } else {
            push_char(&mut current, b);
        }
        i += 1;
    }
    while macros.len() < count {
        macros.push(Vec::new());
    }
    macros
}

/// Encodes macros into the device buffer format.
pub fn encode(macros: &[Macro], protocol: u16) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for m in macros {
        for action in m {
            match action {
                MacroAction::Tap(kc) | MacroAction::Down(kc) | MacroAction::Up(kc) => {
                    let code = match action {
                        MacroAction::Tap(_) => TAP,
                        MacroAction::Down(_) => DOWN,
                        _ => UP,
                    };
                    if protocol >= 11 {
                        out.push(PREFIX);
                    }
                    out.extend([code, *kc]);
                }
                MacroAction::Delay(ms) => {
                    if protocol < 11 {
                        bail!("Delays need VIA protocol 11 or newer (keyboard has {protocol})");
                    }
                    out.extend([PREFIX, DELAY]);
                    out.extend(ms.min(&MAX_DELAY_MS).to_string().bytes());
                    out.push(DELAY_TERMINATOR);
                }
                MacroAction::Text(s) => {
                    for ch in s.chars() {
                        if !(ch.is_ascii_graphic() || ch == ' ' || ch == '\n' || ch == '\t') {
                            bail!("Macros can only type ASCII characters, found '{ch}'");
                        }
                        out.push(ch as u8);
                    }
                }
            }
        }
        out.push(0);
    }
    Ok(out)
}

fn kc_name(kc: u8) -> String {
    keycodes::short_name(kc as u16)
        .map(str::to_string)
        .unwrap_or_else(|| format!("0x{kc:02X}"))
}

/// Renders a macro in VIA text syntax, folding down/up pairs into taps and chords.
pub fn to_text(m: &Macro) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < m.len() {
        // Chord: Down a, Down b, ..., Up ..., Up b, Up a (symmetric nesting).
        let downs: Vec<u8> = m[i..]
            .iter()
            .map_while(|a| match a {
                MacroAction::Down(k) => Some(*k),
                _ => None,
            })
            .collect();
        if !downs.is_empty() {
            let n = downs.len();
            let ups_match = m.len() >= i + 2 * n
                && downs
                    .iter()
                    .rev()
                    .zip(&m[i + n..i + 2 * n])
                    .all(|(d, a)| *a == MacroAction::Up(*d));
            if ups_match {
                let names: Vec<String> = downs.iter().map(|k| kc_name(*k)).collect();
                out.push_str(&format!("{{{}}}", names.join(",")));
                i += 2 * n;
                continue;
            }
        }
        match &m[i] {
            MacroAction::Tap(k) => out.push_str(&format!("{{{}}}", kc_name(*k))),
            MacroAction::Down(k) => out.push_str(&format!("{{+{}}}", kc_name(*k))),
            MacroAction::Up(k) => out.push_str(&format!("{{-{}}}", kc_name(*k))),
            MacroAction::Delay(ms) => out.push_str(&format!("{{{ms}}}")),
            MacroAction::Text(s) => out.push_str(&s.replace('{', "\\{")),
        }
        i += 1;
    }
    out
}

fn basic_keycode(name: &str) -> Result<u8> {
    match keycodes::parse(name, &[]) {
        Some(code) if code <= 0xFF => Ok(code as u8),
        Some(_) => bail!("'{name}' is not a basic keycode; macros can only use basic keys"),
        None => bail!("Unknown keycode '{name}'"),
    }
}

/// Parses VIA text syntax into actions.
pub fn from_text(text: &str) -> Result<Macro> {
    let mut out: Macro = Vec::new();
    let mut chars = text.chars().peekable();
    let mut literal = String::new();
    let flush = |literal: &mut String, out: &mut Macro| {
        if !literal.is_empty() {
            out.push(MacroAction::Text(std::mem::take(literal)));
        }
    };
    while let Some(ch) = chars.next() {
        match ch {
            '\\' if chars.peek() == Some(&'{') => {
                chars.next();
                literal.push('{');
            }
            '{' => {
                flush(&mut literal, &mut out);
                let mut block = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some(c) => block.push(c),
                        None => bail!("A '{{' block is not closed. Are you missing a '}}'?"),
                    }
                }
                let block: String = block.chars().filter(|c| !c.is_whitespace()).collect();
                if block.is_empty() {
                    bail!("Empty {{}} blocks are not allowed; use \\{{}} to type braces");
                }
                if block.chars().all(|c| c.is_ascii_digit()) {
                    let ms: u32 = block.parse()?;
                    if ms > MAX_DELAY_MS {
                        bail!("Delay {ms} is too long; use {MAX_DELAY_MS} ms or less");
                    }
                    out.push(MacroAction::Delay(ms));
                } else if let Some(name) = block.strip_prefix('+') {
                    out.push(MacroAction::Down(basic_keycode(name)?));
                } else if let Some(name) = block.strip_prefix('-') {
                    out.push(MacroAction::Up(basic_keycode(name)?));
                } else {
                    let keys = block
                        .split(',')
                        .filter(|s| !s.is_empty())
                        .map(basic_keycode)
                        .collect::<Result<Vec<_>>>()?;
                    if keys.len() == 1 {
                        out.push(MacroAction::Tap(keys[0]));
                    } else {
                        out.extend(keys.iter().map(|k| MacroAction::Down(*k)));
                        out.extend(keys.iter().rev().map(|k| MacroAction::Up(*k)));
                    }
                }
            }
            c => literal.push(c),
        }
    }
    flush(&mut literal, &mut out);
    Ok(out)
}

/// Turns raw recorded key events into a tidy macro: unshifted printable taps become text,
/// adjacent delays merge and a trailing delay is dropped.
pub fn tidy_recording(raw: Macro) -> Macro {
    let mut merged: Macro = Vec::new();
    for action in raw {
        match (merged.last_mut(), &action) {
            (Some(MacroAction::Delay(a)), MacroAction::Delay(b)) => *a = (*a + b).min(MAX_DELAY_MS),
            (Some(MacroAction::Down(a)), MacroAction::Up(b)) if a == b => {
                let k = *a;
                *merged.last_mut().unwrap() = MacroAction::Tap(k);
            }
            _ => merged.push(action),
        }
    }
    if matches!(merged.last(), Some(MacroAction::Delay(_))) {
        merged.pop();
    }
    // Fold taps of printable keys into text when no modifier is held.
    let mut out: Macro = Vec::new();
    let mut held_mods = 0usize;
    for action in merged {
        match action {
            MacroAction::Down(k) if (0xE0..=0xE7).contains(&k) => {
                held_mods += 1;
                out.push(action);
            }
            MacroAction::Up(k) if (0xE0..=0xE7).contains(&k) => {
                held_mods = held_mods.saturating_sub(1);
                out.push(action);
            }
            MacroAction::Tap(k) if held_mods == 0 => match printable(k) {
                Some(c) => match out.last_mut() {
                    Some(MacroAction::Text(s)) => s.push(c),
                    _ => out.push(MacroAction::Text(c.to_string())),
                },
                None => out.push(action),
            },
            other => out.push(other),
        }
    }
    out
}

fn printable(kc: u8) -> Option<char> {
    Some(match kc {
        0x04..=0x1D => (b'a' + kc - 0x04) as char,
        0x1E..=0x26 => (b'1' + kc - 0x1E) as char,
        0x27 => '0',
        0x2C => ' ',
        0x2D => '-',
        0x2E => '=',
        0x2F => '[',
        0x30 => ']',
        0x31 => '\\',
        0x33 => ';',
        0x34 => '\'',
        0x35 => '`',
        0x36 => ',',
        0x37 => '.',
        0x38 => '/',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_round_trip() {
        let text = "Hello {KC_LCTL,KC_C}{100}{+KC_LSFT}x{-KC_LSFT}\\{done";
        let m = from_text(text).unwrap();
        assert_eq!(to_text(&m), text);
    }

    #[test]
    fn bytes_round_trip_v11() {
        let macros = vec![
            from_text("ab{KC_ENT}{50}").unwrap(),
            vec![],
            from_text("{KC_LCTL,KC_V}").unwrap(),
        ];
        let bytes = encode(&macros, 12).unwrap();
        assert_eq!(&bytes[..2], b"ab");
        assert_eq!(&bytes[2..5], &[1, 1, 0x28]);
        assert_eq!(&bytes[5..10], &[1, 4, b'5', b'0', b'|']);
        let mut padded = bytes.clone();
        padded.resize(64, 0);
        assert_eq!(decode(&padded, 3, 12), macros);
    }

    #[test]
    fn bytes_legacy() {
        let macros = vec![vec![MacroAction::Tap(0x04)]];
        let bytes = encode(&macros, 10).unwrap();
        assert_eq!(bytes, vec![1, 0x04, 0]);
        assert_eq!(decode(&bytes, 1, 10), macros);
        assert!(encode(&[vec![MacroAction::Delay(5)]], 10).is_err());
    }

    #[test]
    fn rejects_bad_input() {
        assert!(from_text("{KC_A").is_err());
        assert!(from_text("{}").is_err());
        assert!(from_text("{MO(1)}").is_err());
        assert!(from_text("{99999}").is_err());
    }

    #[test]
    fn tidy() {
        use MacroAction::*;
        let raw = vec![
            Down(0x04),
            Delay(10),
            Up(0x04),
            Delay(5),
            Down(0xE1),
            Down(0x05),
            Up(0x05),
            Up(0xE1),
            Delay(20),
        ];
        // Delays between down/up prevent folding: kept faithfully.
        let tidy = tidy_recording(raw);
        assert_eq!(tidy[0], Down(0x04));
        let raw = vec![Down(0x04), Up(0x04), Down(0x05), Up(0x05)];
        assert_eq!(tidy_recording(raw), vec![Text("ab".into())]);
    }
}
