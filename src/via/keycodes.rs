//! Keycode naming, labelling and parsing on top of `qmk_via_api`'s keycode tables.
//!
//! The numeric values and categories come from `qmk_via_api` (QMK 0.19+ / VIA protocol 12
//! keycodes). This module adds what a GUI needs: short labels for keycaps, and a parser for
//! QMK-style expressions such as `LT(1,KC_SPC)` or `LCTL(KC_C)` so users can type any keycode.

use std::collections::HashMap;
use std::sync::LazyLock;

use qmk_via_api::{
    Keycode, KeycodeCategory, QmkKeycode, QmkLayerOp, QmkModMask, encode_layer_mod,
    encode_layer_tap, encode_mod_combo, encode_mod_tap, encode_one_shot_mod, ranges,
};

/// A custom keycode declared by a keyboard definition (`customKeycodes`), mapped onto `QK_KB_n`.
#[derive(Debug, Clone)]
pub struct CustomKeycode {
    pub name: String,
    pub title: String,
    pub short_name: Option<String>,
}

/// Every keycode the crate knows, indexed by canonical name.
static NAME_TO_CODE: LazyLock<HashMap<String, u16>> = LazyLock::new(|| {
    let mut map = HashMap::new();
    for category in KeycodeCategory::ALL {
        for kc in category.keycodes() {
            map.insert(kc.as_ref().to_string(), *kc as u16);
        }
    }
    // Modifiers and a few others are not part of any picker category in the crate.
    for code in 0x00E0..=0x00E7u16 {
        if let Some(kc) = Keycode::from_u16(code) {
            map.insert(kc.as_ref().to_string(), code);
        }
    }
    for (alias, canonical) in ALIASES {
        if let Some(code) = map.get(*canonical).copied() {
            map.insert((*alias).to_string(), code);
        }
    }
    map
});

/// Common QMK short aliases (what VIA shows and what people type in macros).
const ALIASES: &[(&str, &str)] = &[
    ("KC_TRNS", "KC_TRANSPARENT"),
    ("_______", "KC_TRANSPARENT"),
    ("XXXXXXX", "KC_NO"),
    ("KC_ENT", "KC_ENTER"),
    ("KC_ESC", "KC_ESCAPE"),
    ("KC_BSPC", "KC_BACKSPACE"),
    ("KC_SPC", "KC_SPACE"),
    ("KC_MINS", "KC_MINUS"),
    ("KC_EQL", "KC_EQUAL"),
    ("KC_LBRC", "KC_LEFT_BRACKET"),
    ("KC_RBRC", "KC_RIGHT_BRACKET"),
    ("KC_BSLS", "KC_BACKSLASH"),
    ("KC_NUHS", "KC_NONUS_HASH"),
    ("KC_SCLN", "KC_SEMICOLON"),
    ("KC_QUOT", "KC_QUOTE"),
    ("KC_GRV", "KC_GRAVE"),
    ("KC_COMM", "KC_COMMA"),
    ("KC_SLSH", "KC_SLASH"),
    ("KC_CAPS", "KC_CAPS_LOCK"),
    ("KC_PSCR", "KC_PRINT_SCREEN"),
    ("KC_SCRL", "KC_SCROLL_LOCK"),
    ("KC_PAUS", "KC_PAUSE"),
    ("KC_INS", "KC_INSERT"),
    ("KC_PGUP", "KC_PAGE_UP"),
    ("KC_DEL", "KC_DELETE"),
    ("KC_PGDN", "KC_PAGE_DOWN"),
    ("KC_RGHT", "KC_RIGHT"),
    ("KC_NUM", "KC_NUM_LOCK"),
    ("KC_NUBS", "KC_NONUS_BACKSLASH"),
    ("KC_APP", "KC_APPLICATION"),
    ("KC_LCTL", "KC_LEFT_CTRL"),
    ("KC_LSFT", "KC_LEFT_SHIFT"),
    ("KC_LALT", "KC_LEFT_ALT"),
    ("KC_LGUI", "KC_LEFT_GUI"),
    ("KC_LCMD", "KC_LEFT_GUI"),
    ("KC_LWIN", "KC_LEFT_GUI"),
    ("KC_RCTL", "KC_RIGHT_CTRL"),
    ("KC_RSFT", "KC_RIGHT_SHIFT"),
    ("KC_RALT", "KC_RIGHT_ALT"),
    ("KC_RGUI", "KC_RIGHT_GUI"),
    ("KC_RCMD", "KC_RIGHT_GUI"),
    ("KC_RWIN", "KC_RIGHT_GUI"),
    ("KC_MUTE", "KC_AUDIO_MUTE"),
    ("KC_VOLU", "KC_AUDIO_VOL_UP"),
    ("KC_VOLD", "KC_AUDIO_VOL_DOWN"),
    ("KC_MNXT", "KC_MEDIA_NEXT_TRACK"),
    ("KC_MPRV", "KC_MEDIA_PREV_TRACK"),
    ("KC_MSTP", "KC_MEDIA_STOP"),
    ("KC_MPLY", "KC_MEDIA_PLAY_PAUSE"),
    ("KC_BRIU", "KC_BRIGHTNESS_UP"),
    ("KC_BRID", "KC_BRIGHTNESS_DOWN"),
    ("KC_PSLS", "KC_KP_SLASH"),
    ("KC_PAST", "KC_KP_ASTERISK"),
    ("KC_PMNS", "KC_KP_MINUS"),
    ("KC_PPLS", "KC_KP_PLUS"),
    ("KC_PENT", "KC_KP_ENTER"),
    ("KC_P1", "KC_KP_1"),
    ("KC_P2", "KC_KP_2"),
    ("KC_P3", "KC_KP_3"),
    ("KC_P4", "KC_KP_4"),
    ("KC_P5", "KC_KP_5"),
    ("KC_P6", "KC_KP_6"),
    ("KC_P7", "KC_KP_7"),
    ("KC_P8", "KC_KP_8"),
    ("KC_P9", "KC_KP_9"),
    ("KC_P0", "KC_KP_0"),
    ("KC_PDOT", "KC_KP_DOT"),
    ("KC_PEQL", "KC_KP_EQUAL"),
    ("QK_BOOT", "QK_BOOTLOADER"),
    ("QK_GESC", "QK_GRAVE_ESCAPE"),
    ("QK_RBT", "QK_REBOOT"),
    ("EE_CLR", "QK_CLEAR_EEPROM"),
    ("CW_TOGG", "QK_CAPS_WORD_TOGGLE"),
    ("QK_REP", "QK_REPEAT_KEY"),
    ("QK_AREP", "QK_ALT_REPEAT_KEY"),
    ("RGB_TOG", "QK_UNDERGLOW_TOGGLE"),
    ("RGB_MOD", "QK_UNDERGLOW_MODE_NEXT"),
    ("RGB_RMOD", "QK_UNDERGLOW_MODE_PREVIOUS"),
    ("RGB_HUI", "QK_UNDERGLOW_HUE_UP"),
    ("RGB_HUD", "QK_UNDERGLOW_HUE_DOWN"),
    ("RGB_SAI", "QK_UNDERGLOW_SATURATION_UP"),
    ("RGB_SAD", "QK_UNDERGLOW_SATURATION_DOWN"),
    ("RGB_VAI", "QK_UNDERGLOW_VALUE_UP"),
    ("RGB_VAD", "QK_UNDERGLOW_VALUE_DOWN"),
    ("RGB_SPI", "QK_UNDERGLOW_SPEED_UP"),
    ("RGB_SPD", "QK_UNDERGLOW_SPEED_DOWN"),
    ("RM_TOGG", "QK_RGB_MATRIX_TOGGLE"),
    ("RM_NEXT", "QK_RGB_MATRIX_MODE_NEXT"),
    ("RM_PREV", "QK_RGB_MATRIX_MODE_PREVIOUS"),
    ("RM_HUEU", "QK_RGB_MATRIX_HUE_UP"),
    ("RM_HUED", "QK_RGB_MATRIX_HUE_DOWN"),
    ("RM_SATU", "QK_RGB_MATRIX_SATURATION_UP"),
    ("RM_SATD", "QK_RGB_MATRIX_SATURATION_DOWN"),
    ("RM_VALU", "QK_RGB_MATRIX_VALUE_UP"),
    ("RM_VALD", "QK_RGB_MATRIX_VALUE_DOWN"),
    ("RM_SPDU", "QK_RGB_MATRIX_SPEED_UP"),
    ("RM_SPDD", "QK_RGB_MATRIX_SPEED_DOWN"),
    ("BL_TOGG", "QK_BACKLIGHT_TOGGLE"),
    ("BL_UP", "QK_BACKLIGHT_UP"),
    ("BL_DOWN", "QK_BACKLIGHT_DOWN"),
    ("BL_STEP", "QK_BACKLIGHT_STEP"),
    ("BL_BRTG", "QK_BACKLIGHT_TOGGLE_BREATHING"),
    ("MS_UP", "QK_MOUSE_CURSOR_UP"),
    ("MS_DOWN", "QK_MOUSE_CURSOR_DOWN"),
    ("MS_LEFT", "QK_MOUSE_CURSOR_LEFT"),
    ("MS_RGHT", "QK_MOUSE_CURSOR_RIGHT"),
    ("MS_BTN1", "QK_MOUSE_BUTTON_1"),
    ("MS_BTN2", "QK_MOUSE_BUTTON_2"),
    ("MS_BTN3", "QK_MOUSE_BUTTON_3"),
    ("MS_WHLU", "QK_MOUSE_WHEEL_UP"),
    ("MS_WHLD", "QK_MOUSE_WHEEL_DOWN"),
];

/// Canonical QMK name for a keycode value, if it has one.
pub fn name_of(code: u16) -> Option<&'static str> {
    static CODE_TO_NAME: LazyLock<HashMap<u16, &'static str>> = LazyLock::new(|| {
        let mut map = HashMap::new();
        for category in KeycodeCategory::ALL {
            for kc in category.keycodes() {
                map.insert(*kc as u16, kc.as_ref());
            }
        }
        for code in 0x00E0..=0x00E7u16 {
            if let Some(kc) = MODIFIER_KEYCODES.iter().find(|k| **k as u16 == code) {
                map.insert(code, kc.as_ref());
            }
        }
        map
    });
    CODE_TO_NAME.get(&code).copied()
}

/// The shortest common name for a keycode (`KC_LSFT` rather than `KC_LEFT_SHIFT`).
pub fn short_name(code: u16) -> Option<&'static str> {
    let canonical = name_of(code)?;
    Some(
        ALIASES
            .iter()
            .find(|(alias, c)| *c == canonical && alias.starts_with("KC_"))
            .map(|(alias, _)| *alias)
            .unwrap_or(canonical),
    )
}

static MODIFIER_KEYCODES: &[Keycode] = &[
    Keycode::KC_LEFT_CTRL,
    Keycode::KC_LEFT_SHIFT,
    Keycode::KC_LEFT_ALT,
    Keycode::KC_LEFT_GUI,
    Keycode::KC_RIGHT_CTRL,
    Keycode::KC_RIGHT_SHIFT,
    Keycode::KC_RIGHT_ALT,
    Keycode::KC_RIGHT_GUI,
];

/// Short label for a basic/named keycode, suited to a keycap.
fn named_label(name: &str) -> String {
    let fixed = match name {
        "KC_NO" => "",
        "KC_TRANSPARENT" => "▽",
        "KC_ENTER" => "Enter",
        "KC_ESCAPE" => "Esc",
        "KC_BACKSPACE" => "Bksp",
        "KC_TAB" => "Tab",
        "KC_SPACE" => "Space",
        "KC_MINUS" => "-",
        "KC_EQUAL" => "=",
        "KC_LEFT_BRACKET" => "[",
        "KC_RIGHT_BRACKET" => "]",
        "KC_BACKSLASH" => "\\",
        "KC_NONUS_HASH" => "#",
        "KC_SEMICOLON" => ";",
        "KC_QUOTE" => "'",
        "KC_GRAVE" => "`",
        "KC_COMMA" => ",",
        "KC_DOT" => ".",
        "KC_SLASH" => "/",
        "KC_CAPS_LOCK" => "Caps",
        "KC_PRINT_SCREEN" => "PrtSc",
        "KC_SCROLL_LOCK" => "ScrLk",
        "KC_PAUSE" => "Pause",
        "KC_INSERT" => "Ins",
        "KC_HOME" => "Home",
        "KC_PAGE_UP" => "PgUp",
        "KC_DELETE" => "Del",
        "KC_END" => "End",
        "KC_PAGE_DOWN" => "PgDn",
        "KC_RIGHT" => "→",
        "KC_LEFT" => "←",
        "KC_DOWN" => "↓",
        "KC_UP" => "↑",
        "KC_NUM_LOCK" => "NumLk",
        "KC_KP_SLASH" => "Num /",
        "KC_KP_ASTERISK" => "Num *",
        "KC_KP_MINUS" => "Num -",
        "KC_KP_PLUS" => "Num +",
        "KC_KP_ENTER" => "Num Ent",
        "KC_KP_DOT" => "Num .",
        "KC_KP_EQUAL" => "Num =",
        "KC_NONUS_BACKSLASH" => "ISO \\",
        "KC_APPLICATION" => "Menu",
        "KC_LEFT_CTRL" => "LCtrl",
        "KC_LEFT_SHIFT" => "LShift",
        "KC_LEFT_ALT" => "LAlt",
        "KC_LEFT_GUI" => "LWin",
        "KC_RIGHT_CTRL" => "RCtrl",
        "KC_RIGHT_SHIFT" => "RShift",
        "KC_RIGHT_ALT" => "RAlt",
        "KC_RIGHT_GUI" => "RWin",
        "KC_AUDIO_MUTE" => "Mute",
        "KC_AUDIO_VOL_UP" => "Vol +",
        "KC_AUDIO_VOL_DOWN" => "Vol -",
        "KC_MEDIA_NEXT_TRACK" => "Next",
        "KC_MEDIA_PREV_TRACK" => "Prev",
        "KC_MEDIA_STOP" => "Stop",
        "KC_MEDIA_PLAY_PAUSE" => "Play",
        "KC_BRIGHTNESS_UP" => "Bri +",
        "KC_BRIGHTNESS_DOWN" => "Bri -",
        "KC_CALCULATOR" => "Calc",
        "KC_MY_COMPUTER" => "PC",
        "KC_WWW_SEARCH" => "Search",
        "QK_BOOTLOADER" => "Reset",
        "QK_REBOOT" => "Reboot",
        "QK_CLEAR_EEPROM" => "Clr EE",
        "QK_GRAVE_ESCAPE" => "Esc `",
        "QK_CAPS_WORD_TOGGLE" => "CapsWd",
        "QK_REPEAT_KEY" => "Repeat",
        "QK_ALT_REPEAT_KEY" => "AltRep",
        "QK_UNDERGLOW_TOGGLE" | "QK_RGB_MATRIX_TOGGLE" => "RGB Tog",
        "QK_UNDERGLOW_MODE_NEXT" | "QK_RGB_MATRIX_MODE_NEXT" => "RGB Mode+",
        "QK_UNDERGLOW_MODE_PREVIOUS" | "QK_RGB_MATRIX_MODE_PREVIOUS" => "RGB Mode-",
        "QK_UNDERGLOW_HUE_UP" | "QK_RGB_MATRIX_HUE_UP" => "Hue +",
        "QK_UNDERGLOW_HUE_DOWN" | "QK_RGB_MATRIX_HUE_DOWN" => "Hue -",
        "QK_UNDERGLOW_SATURATION_UP" | "QK_RGB_MATRIX_SATURATION_UP" => "Sat +",
        "QK_UNDERGLOW_SATURATION_DOWN" | "QK_RGB_MATRIX_SATURATION_DOWN" => "Sat -",
        "QK_UNDERGLOW_VALUE_UP" | "QK_RGB_MATRIX_VALUE_UP" => "Bright +",
        "QK_UNDERGLOW_VALUE_DOWN" | "QK_RGB_MATRIX_VALUE_DOWN" => "Bright -",
        "QK_UNDERGLOW_SPEED_UP" | "QK_RGB_MATRIX_SPEED_UP" => "Speed +",
        "QK_UNDERGLOW_SPEED_DOWN" | "QK_RGB_MATRIX_SPEED_DOWN" => "Speed -",
        _ => "",
    };
    if !fixed.is_empty() || name == "KC_NO" {
        return fixed.to_string();
    }
    let stripped = name
        .strip_prefix("KC_KP_")
        .map(|s| format!("Num {s}"))
        .or_else(|| name.strip_prefix("KC_").map(str::to_string))
        .or_else(|| name.strip_prefix("QK_").map(str::to_string))
        .unwrap_or_else(|| name.to_string());
    title_case(&stripped)
}

fn title_case(s: &str) -> String {
    if s.len() <= 3 {
        return s.to_string();
    }
    s.split('_')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_string() + &c.as_str().to_lowercase(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn mods_label(mods: QmkModMask) -> String {
    let side = if mods.is_right() { "R" } else { "" };
    let mut parts = Vec::new();
    if mods.has_ctrl() {
        parts.push("Ctl");
    }
    if mods.has_shift() {
        parts.push("Sft");
    }
    if mods.has_alt() {
        parts.push("Alt");
    }
    if mods.has_gui() {
        parts.push("Win");
    }
    format!("{side}{}", parts.join("+"))
}

fn mods_expr(mods: QmkModMask) -> String {
    let side = if mods.is_right() { "R" } else { "L" };
    let mut parts = Vec::new();
    if mods.has_ctrl() {
        parts.push(format!("MOD_{side}CTL"));
    }
    if mods.has_shift() {
        parts.push(format!("MOD_{side}SFT"));
    }
    if mods.has_alt() {
        parts.push(format!("MOD_{side}ALT"));
    }
    if mods.has_gui() {
        parts.push(format!("MOD_{side}GUI"));
    }
    parts.join("|")
}

fn basic_label(code: u8) -> String {
    name_of(code as u16)
        .map(named_label)
        .unwrap_or_else(|| format!("0x{code:02X}"))
}

fn basic_expr(code: u8) -> String {
    name_of(code as u16)
        .map(str::to_string)
        .unwrap_or_else(|| format!("0x{code:02X}"))
}

/// Keycap label for any 16-bit keycode. `custom` are the definition's custom keycodes.
pub fn label(code: u16, custom: &[CustomKeycode]) -> String {
    match QmkKeycode::from_u16(code) {
        QmkKeycode::Keycode(kc) => named_label(kc.as_ref()),
        QmkKeycode::ModCombo { mods, keycode } => {
            format!("{}\n{}", mods_label(mods), basic_label(keycode))
        }
        QmkKeycode::ModTap { mods, keycode } => {
            format!("{}\n{} hold", basic_label(keycode), mods_label(mods))
        }
        QmkKeycode::LayerTap { layer, keycode } => {
            format!("{}\nLT{layer}", basic_label(keycode))
        }
        QmkKeycode::LayerMod { layer, mods } => format!("LM{layer}\n{}", mods_label(mods)),
        QmkKeycode::LayerOp { op, layer } => format!("{}({layer})", op.label()),
        QmkKeycode::OneShotMod(mods) => format!("OSM\n{}", mods_label(mods)),
        QmkKeycode::TapDance(n) => format!("TD({n})"),
        QmkKeycode::Macro(n) => format!("M{n}"),
        QmkKeycode::CustomKb(n) => custom
            .get(n as usize)
            .map(|c| c.short_name.clone().unwrap_or_else(|| c.name.clone()))
            .unwrap_or_else(|| format!("KB {n}")),
        QmkKeycode::CustomUser(n) => format!("USER {n}"),
        QmkKeycode::Raw(code) => format!("0x{code:04X}"),
    }
}

/// QMK expression for a keycode, the inverse of [`parse`].
pub fn expr(code: u16, custom: &[CustomKeycode]) -> String {
    match QmkKeycode::from_u16(code) {
        QmkKeycode::Keycode(kc) => kc.as_ref().to_string(),
        QmkKeycode::ModCombo { mods, keycode } => {
            let mut inner = basic_expr(keycode);
            let side = if mods.is_right() { "R" } else { "L" };
            for (has, m) in [
                (mods.has_gui(), "GUI"),
                (mods.has_alt(), "ALT"),
                (mods.has_shift(), "SFT"),
                (mods.has_ctrl(), "CTL"),
            ] {
                if has {
                    inner = format!("{side}{m}({inner})");
                }
            }
            inner
        }
        QmkKeycode::ModTap { mods, keycode } => {
            format!("MT({},{})", mods_expr(mods), basic_expr(keycode))
        }
        QmkKeycode::LayerTap { layer, keycode } => format!("LT({layer},{})", basic_expr(keycode)),
        QmkKeycode::LayerMod { layer, mods } => format!("LM({layer},{})", mods_expr(mods)),
        QmkKeycode::LayerOp { op, layer } => format!("{}({layer})", op.label()),
        QmkKeycode::OneShotMod(mods) => format!("OSM({})", mods_expr(mods)),
        QmkKeycode::TapDance(n) => format!("TD({n})"),
        QmkKeycode::Macro(n) => format!("MACRO{n}"),
        QmkKeycode::CustomKb(n) => custom
            .get(n as usize)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| format!("QK_KB_{n}")),
        QmkKeycode::CustomUser(n) => format!("QK_USER_{n}"),
        QmkKeycode::Raw(code) => format!("0x{code:04X}"),
    }
}

/// Compact code shown under a key legend: the short alias for plain keys, the expression
/// (`MO(1)`, `LCTL(KC_C)`) otherwise.
pub fn code_name(code: u16, custom: &[CustomKeycode]) -> String {
    if let QmkKeycode::CustomKb(n) = QmkKeycode::from_u16(code)
        && let Some(c) = custom.get(n as usize)
    {
        return c.name.clone();
    }
    short_name(code)
        .map(str::to_string)
        .unwrap_or_else(|| expr(code, custom))
}

/// Longer human description used in tooltips and the "selected key" panel.
pub fn describe(code: u16, custom: &[CustomKeycode]) -> String {
    match QmkKeycode::from_u16(code) {
        QmkKeycode::CustomKb(n) => custom
            .get(n as usize)
            .map(|c| c.title.clone())
            .unwrap_or_else(|| expr(code, custom)),
        QmkKeycode::LayerOp { op, layer } => {
            let what = match op {
                QmkLayerOp::Momentary => "Hold to activate layer",
                QmkLayerOp::Toggle => "Toggle layer",
                QmkLayerOp::To => "Switch to layer",
                QmkLayerOp::OneShot => "One-shot layer",
                QmkLayerOp::TapToggle => "Tap-toggle layer",
                QmkLayerOp::Default => "Set default layer",
                QmkLayerOp::PersistentDefault => "Set persistent default layer",
            };
            format!("{what} {layer}")
        }
        _ => expr(code, custom),
    }
}

fn parse_mods(s: &str) -> Option<QmkModMask> {
    let mut bits = 0u8;
    for part in s.split('|').map(str::trim) {
        let p = part.strip_prefix("MOD_").unwrap_or(part);
        bits |= match p {
            "LCTL" => QmkModMask::LCTL,
            "LSFT" => QmkModMask::LSFT,
            "LALT" => QmkModMask::LALT,
            "LGUI" => QmkModMask::LGUI,
            "RCTL" => QmkModMask::RCTL,
            "RSFT" => QmkModMask::RSFT,
            "RALT" => QmkModMask::RALT,
            "RGUI" => QmkModMask::RGUI,
            "MEH" => QmkModMask::LCTL | QmkModMask::LSFT | QmkModMask::LALT,
            "HYPR" => QmkModMask::LCTL | QmkModMask::LSFT | QmkModMask::LALT | QmkModMask::LGUI,
            _ => return None,
        };
    }
    Some(QmkModMask::from_bits(bits))
}

fn parse_number(s: &str) -> Option<u16> {
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u16::from_str_radix(hex, 16).ok()
    } else {
        s.parse().ok()
    }
}

/// Splits `NAME(a,b)` into `("NAME", ["a", "b"])`, respecting nested parentheses.
fn split_call(s: &str) -> Option<(&str, Vec<&str>)> {
    let open = s.find('(')?;
    if !s.ends_with(')') {
        return None;
    }
    let name = &s[..open];
    let inner = &s[open + 1..s.len() - 1];
    let mut args = Vec::new();
    let (mut depth, mut start) = (0i32, 0usize);
    for (i, ch) in inner.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                args.push(inner[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    args.push(inner[start..].trim());
    Some((name, args))
}

/// Parses a keycode expression: a name (`KC_A`, `KC_ENT`), a number (`0x5220`), or a
/// QMK function such as `MO(1)`, `LT(2,KC_SPC)`, `MT(MOD_LCTL,KC_A)`, `LCTL(KC_C)`.
pub fn parse(input: &str, custom: &[CustomKeycode]) -> Option<u16> {
    let s = input.trim().to_ascii_uppercase();
    if s.is_empty() {
        return None;
    }
    if let Some(code) = parse_number(&s) {
        return Some(code);
    }
    if let Some(code) = NAME_TO_CODE.get(&s) {
        return Some(*code);
    }
    if let Some(i) = custom.iter().position(|c| c.name.eq_ignore_ascii_case(&s)) {
        return Some(ranges::QK_KB.start + i as u16);
    }
    if let Some(n) = s.strip_prefix("MACRO").or_else(|| s.strip_prefix("M"))
        && let Ok(n) = n.parse::<u16>()
    {
        return (n < 128).then_some(ranges::QK_MACRO.start + n);
    }
    if let Some(n) = s.strip_prefix("QK_KB_").and_then(|n| n.parse::<u16>().ok()) {
        return Some(ranges::QK_KB.start + n);
    }

    let (name, args) = split_call(&s)?;
    let layer = |i: usize| args.get(i).and_then(|a| a.parse::<u8>().ok());
    let basic = |i: usize| {
        args.get(i)
            .and_then(|a| parse(a, custom))
            .filter(|c| *c <= 0xFF)
            .map(|c| c as u8)
    };
    let layer_op = |op: QmkLayerOp| layer(0).and_then(|l| op.encode(l));
    match (name, args.len()) {
        ("MO", 1) => layer_op(QmkLayerOp::Momentary),
        ("TG", 1) => layer_op(QmkLayerOp::Toggle),
        ("TO", 1) => layer_op(QmkLayerOp::To),
        ("OSL", 1) => layer_op(QmkLayerOp::OneShot),
        ("TT", 1) => layer_op(QmkLayerOp::TapToggle),
        ("DF", 1) => layer_op(QmkLayerOp::Default),
        ("PDF", 1) => layer_op(QmkLayerOp::PersistentDefault),
        ("TD", 1) => layer(0).map(|n| ranges::QK_TAP_DANCE.start + n as u16),
        ("LT", 2) => encode_layer_tap(layer(0)?, basic(1)?),
        ("LM", 2) => encode_layer_mod(layer(0)?, parse_mods(args[1])?),
        ("MT", 2) => encode_mod_tap(parse_mods(args[0])?, basic(1)?),
        ("OSM", 1) => encode_one_shot_mod(parse_mods(args[0])?),
        (wrapper, 1) => {
            // Modifier wrappers: LCTL(kc), C(kc), LSFT_T(kc) (mod-tap) ...
            let (base, tap) = match wrapper.strip_suffix("_T") {
                Some(b) => (b, true),
                None => (wrapper, false),
            };
            let bits = match base {
                "LCTL" | "C" | "CTL" => QmkModMask::LCTL,
                "LSFT" | "S" | "SFT" => QmkModMask::LSFT,
                "LALT" | "A" | "LOPT" | "ALT" | "OPT" => QmkModMask::LALT,
                "LGUI" | "G" | "LCMD" | "LWIN" | "GUI" | "CMD" | "WIN" => QmkModMask::LGUI,
                "RCTL" => QmkModMask::RCTL,
                "RSFT" => QmkModMask::RSFT,
                "RALT" | "ROPT" | "ALGR" => QmkModMask::RALT,
                "RGUI" | "RCMD" | "RWIN" => QmkModMask::RGUI,
                "MEH" => QmkModMask::LCTL | QmkModMask::LSFT | QmkModMask::LALT,
                "HYPR" | "ALL" => {
                    QmkModMask::LCTL | QmkModMask::LSFT | QmkModMask::LALT | QmkModMask::LGUI
                }
                _ => return None,
            };
            let inner = parse(args[0], custom)?;
            if tap {
                encode_mod_tap(QmkModMask::from_bits(bits), u8::try_from(inner).ok()?)
            } else if inner <= 0xFF {
                encode_mod_combo(QmkModMask::from_bits(bits), inner as u8)
            } else if (0x0100..0x2000).contains(&inner) {
                // Nested wrapper: merge modifier bits (side bit is shared).
                Some(inner | ((bits as u16) << 8))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// A group of keycodes for the picker.
pub struct PickerGroup {
    pub title: String,
    pub codes: Vec<u16>,
}

/// Builds the keycode picker tabs for a keyboard with the given capabilities.
pub fn picker_groups(
    layer_count: u8,
    macro_count: u8,
    custom: &[CustomKeycode],
) -> Vec<(&'static str, Vec<PickerGroup>)> {
    let codes = |cat: KeycodeCategory| cat.keycodes().iter().map(|k| *k as u16).collect();

    let basic: Vec<u16> = codes(KeycodeCategory::Basic);
    let (letters, rest): (Vec<u16>, Vec<u16>) =
        basic.into_iter().partition(|c| (0x04..=0x38).contains(c));
    let (fkeys, rest): (Vec<u16>, Vec<u16>) = rest
        .into_iter()
        .partition(|c| (0x3A..=0x45).contains(c) || (0x68..=0x73).contains(c));
    let (nav, rest): (Vec<u16>, Vec<u16>) = rest
        .into_iter()
        .partition(|c| (0x46..=0x52).contains(c) || *c == 0x39);
    let (numpad, rest): (Vec<u16>, Vec<u16>) = rest
        .into_iter()
        .partition(|c| (0x53..=0x63).contains(c) || *c == 0x67);
    let mut mods: Vec<u16> = (0xE0..=0xE7).collect();
    mods.retain(|c| name_of(*c).is_some());

    let mut layers = Vec::new();
    for op in [
        QmkLayerOp::Momentary,
        QmkLayerOp::Toggle,
        QmkLayerOp::To,
        QmkLayerOp::OneShot,
        QmkLayerOp::TapToggle,
        QmkLayerOp::Default,
    ] {
        layers.push(PickerGroup {
            title: op.label().to_string(),
            codes: (0..layer_count.max(1))
                .filter_map(|l| op.encode(l))
                .collect(),
        });
    }

    let mut lighting = Vec::new();
    for (cat, title) in [
        (KeycodeCategory::RgbMatrix, "RGB Matrix"),
        (KeycodeCategory::Rgblight, "RGB Underglow"),
        (KeycodeCategory::Backlight, "Backlight"),
    ] {
        lighting.push(PickerGroup {
            title: title.into(),
            codes: codes(cat),
        });
    }

    let mut custom_groups = vec![PickerGroup {
        title: "Macros".into(),
        codes: (0..macro_count as u16)
            .map(|n| ranges::QK_MACRO.start + n)
            .collect(),
    }];
    if !custom.is_empty() {
        custom_groups.push(PickerGroup {
            title: "Keyboard".into(),
            codes: (0..custom.len() as u16)
                .map(|n| ranges::QK_KB.start + n)
                .collect(),
        });
    }

    vec![
        (
            "Basic",
            vec![
                PickerGroup {
                    title: "Special".into(),
                    codes: vec![0x0000, 0x0001],
                },
                PickerGroup {
                    title: "Letters, numbers & punctuation".into(),
                    codes: letters,
                },
                PickerGroup {
                    title: "Modifiers".into(),
                    codes: mods,
                },
                PickerGroup {
                    title: "Function keys".into(),
                    codes: fkeys,
                },
                PickerGroup {
                    title: "Navigation".into(),
                    codes: nav,
                },
                PickerGroup {
                    title: "Numpad".into(),
                    codes: numpad,
                },
                PickerGroup {
                    title: "Other".into(),
                    codes: rest.into_iter().filter(|c| *c > 1).collect(),
                },
            ],
        ),
        (
            "Media",
            vec![PickerGroup {
                title: "Media & system".into(),
                codes: codes(KeycodeCategory::Media),
            }],
        ),
        ("Layers", layers),
        ("Lighting", lighting),
        ("Macros & Custom", custom_groups),
        (
            "Special",
            vec![PickerGroup {
                title: "QMK features".into(),
                codes: codes(KeycodeCategory::Special),
            }],
        ),
    ]
}

/// Maps a GPUI key name (as in `Keystroke::key`) to a basic HID keycode.
pub fn from_key_name(key: &str) -> Option<u16> {
    let k = key.to_ascii_lowercase();
    let code = match k.as_str() {
        c if c.len() == 1 => {
            let ch = c.chars().next()?;
            match ch {
                'a'..='z' => 0x04 + (ch as u16 - 'a' as u16),
                '1'..='9' => 0x1E + (ch as u16 - '1' as u16),
                '0' => 0x27,
                '-' => 0x2D,
                '=' => 0x2E,
                '[' => 0x2F,
                ']' => 0x30,
                '\\' => 0x31,
                ';' => 0x33,
                '\'' => 0x34,
                '`' => 0x35,
                ',' => 0x36,
                '.' => 0x37,
                '/' => 0x38,
                ' ' => 0x2C,
                _ => return None,
            }
        }
        "enter" => 0x28,
        "escape" => 0x29,
        "backspace" => 0x2A,
        "tab" => 0x2B,
        "space" => 0x2C,
        "capslock" => 0x39,
        "printscreen" => 0x46,
        "scrolllock" => 0x47,
        "pause" => 0x48,
        "insert" => 0x49,
        "home" => 0x4A,
        "pageup" => 0x4B,
        "delete" => 0x4C,
        "end" => 0x4D,
        "pagedown" => 0x4E,
        "right" => 0x4F,
        "left" => 0x50,
        "down" => 0x51,
        "up" => 0x52,
        "menu" => 0x65,
        f if f.starts_with('f') && f.len() <= 3 => {
            let n: u16 = f[1..].parse().ok()?;
            match n {
                1..=12 => 0x3A + n - 1,
                13..=24 => 0x68 + n - 13,
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_names_and_aliases() {
        assert_eq!(parse("KC_A", &[]), Some(0x04));
        assert_eq!(parse("kc_ent", &[]), Some(0x28));
        assert_eq!(parse("KC_LSFT", &[]), Some(0xE1));
        assert_eq!(parse("0x5220", &[]), Some(0x5220));
    }

    #[test]
    fn parses_functions() {
        assert_eq!(parse("MO(1)", &[]), Some(0x5221));
        assert_eq!(parse("LT(2, KC_SPC)", &[]), Some(0x4000 + (2 << 8) + 0x2C));
        assert_eq!(parse("LCTL(KC_C)", &[]), Some(0x0100 | 0x06));
        assert_eq!(parse("LCTL(LSFT(KC_C))", &[]), Some(0x0300 | 0x06));
        assert_eq!(
            parse("MT(MOD_LCTL|MOD_LSFT,KC_A)", &[]),
            Some(0x2000 + (0x03 << 8) + 0x04)
        );
        assert_eq!(
            parse("LSFT_T(KC_A)", &[]),
            Some(0x2000 + (0x02 << 8) + 0x04)
        );
        assert_eq!(parse("M3", &[]), Some(0x7703));
    }

    #[test]
    fn expr_round_trips() {
        for code in [0x04u16, 0x5221, 0x4204, 0x0306, 0x2304, 0x7703, 0x52A1] {
            let e = expr(code, &[]);
            assert_eq!(parse(&e, &[]), Some(code), "{e}");
        }
    }

    #[test]
    fn custom_keycodes() {
        let custom = vec![CustomKeycode {
            name: "KC_TASK".into(),
            title: "Task View".into(),
            short_name: Some("Task".into()),
        }];
        assert_eq!(parse("KC_TASK", &custom), Some(0x7E00));
        assert_eq!(label(0x7E00, &custom), "Task");
    }

    #[test]
    fn key_names() {
        assert_eq!(from_key_name("a"), Some(0x04));
        assert_eq!(from_key_name("f13"), Some(0x68));
        assert_eq!(from_key_name("enter"), Some(0x28));
    }
}
