//! VIA custom menus (`menus` in v3 definitions): lighting, audio and keyboard-specific
//! settings, all driven over the custom value channel protocol.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde_json::Value;

static BUILTIN: LazyLock<serde_json::Map<String, Value>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/menus/builtin.json"))
        .expect("built-in menus are valid JSON")
});

/// The get/set command of a control: `[token, channel, value id]`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Command {
    pub token: String,
    pub channel: u8,
    pub value_id: u8,
}

#[derive(Debug, Clone)]
pub enum ControlKind {
    Range {
        min: u32,
        max: u32,
        unit: Option<String>,
    },
    Dropdown(Vec<(String, u32)>),
    Toggle {
        off: Vec<u8>,
        on: Vec<u8>,
    },
    Color,
    Button {
        value: u8,
    },
    Keycode,
    Text,
}

#[derive(Debug, Clone)]
pub struct Control {
    pub label: String,
    pub show_if: Vec<String>,
    pub kind: ControlKind,
    pub command: Option<Command>,
    /// Value width in bytes (big-endian on the wire).
    pub bytes: usize,
}

impl Control {
    pub fn value_len(&self) -> usize {
        match &self.kind {
            ControlKind::Color => 2,
            ControlKind::Toggle { on, .. } => on.len().max(1),
            ControlKind::Range { max, .. } if self.bytes == 1 && *max > 255 => 2,
            _ => self.bytes,
        }
    }

    /// Encodes a numeric value for the wire.
    pub fn encode(&self, value: u32) -> Vec<u8> {
        let n = self.value_len();
        (0..n).rev().map(|i| (value >> (8 * i)) as u8).collect()
    }
}

#[derive(Debug, Clone)]
pub struct Section {
    pub label: String,
    pub show_if: Vec<String>,
    pub controls: Vec<Control>,
}

#[derive(Debug, Clone)]
pub struct Menu {
    pub label: String,
    pub sections: Vec<Section>,
}

impl Menu {
    pub fn controls(&self) -> impl Iterator<Item = &Control> {
        self.sections.iter().flat_map(|s| s.controls.iter())
    }
}

/// Parses `menus`: each entry is a built-in preset name or a menu object.
pub fn parse_menus(values: &[Value]) -> Vec<Menu> {
    let mut out = Vec::new();
    for v in values {
        match v {
            Value::String(name) => {
                if let Some(Value::Array(menus)) = BUILTIN.get(name.as_str()) {
                    out.extend(menus.iter().filter_map(parse_menu));
                }
            }
            Value::Object(_) => out.extend(parse_menu(v)),
            _ => {}
        }
    }
    // Merge menus that share a label (e.g. two presets both contributing "Lighting").
    let mut merged: Vec<Menu> = Vec::new();
    for m in out {
        match merged.iter_mut().find(|x| x.label == m.label) {
            Some(existing) => existing.sections.extend(m.sections),
            None => merged.push(m),
        }
    }
    merged
}

fn label_of(v: &Value) -> String {
    v.get("label")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn show_if_of(v: &Value, inherited: &[String]) -> Vec<String> {
    let mut conds = inherited.to_vec();
    if let Some(s) = v.get("showIf").and_then(Value::as_str) {
        conds.push(s.to_string());
    }
    conds
}

fn content(v: &Value) -> &[Value] {
    v.get("content")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn parse_menu(v: &Value) -> Option<Menu> {
    let mut sections = Vec::new();
    collect_sections(content(v), &[], &mut sections);
    Some(Menu {
        label: label_of(v),
        sections,
    })
}

fn collect_sections(items: &[Value], inherited: &[String], out: &mut Vec<Section>) {
    for item in items {
        let conds = show_if_of(item, inherited);
        if item.get("label").is_some() {
            let mut controls = Vec::new();
            collect_controls(content(item), &[], &mut controls);
            out.push(Section {
                label: label_of(item),
                show_if: conds,
                controls,
            });
        } else {
            // A conditional group of submenus.
            collect_sections(content(item), &conds, out);
        }
    }
}

fn collect_controls(items: &[Value], inherited: &[String], out: &mut Vec<Control>) {
    for item in items {
        let conds = show_if_of(item, inherited);
        let Some(kind) = item.get("type").and_then(Value::as_str) else {
            // A conditional group of controls.
            collect_controls(content(item), &conds, out);
            continue;
        };
        let command = item.get("content").and_then(Value::as_array).and_then(|c| {
            Some(Command {
                token: c.first()?.as_str()?.to_string(),
                channel: c.get(1)?.as_u64()? as u8,
                value_id: c.get(2)?.as_u64()? as u8,
            })
        });
        let options = item.get("options");
        let kind = match kind {
            "range" => {
                let o = options.and_then(Value::as_array);
                let num = |i: usize, d: u32| {
                    o.and_then(|o| o.get(i))
                        .and_then(Value::as_u64)
                        .map_or(d, |n| n as u32)
                };
                ControlKind::Range {
                    min: num(0, 0),
                    max: num(1, 255),
                    unit: item.get("unit").and_then(Value::as_str).map(String::from),
                }
            }
            "dropdown" => ControlKind::Dropdown(
                options
                    .and_then(Value::as_array)
                    .map(|opts| {
                        opts.iter()
                            .enumerate()
                            .filter_map(|(i, o)| match o {
                                Value::String(s) => Some((s.clone(), i as u32)),
                                Value::Array(a) => Some((
                                    a.first()?.as_str()?.to_string(),
                                    a.get(1)?.as_u64()? as u32,
                                )),
                                _ => None,
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            ),
            "toggle" => {
                let bytes_of = |v: Option<&Value>, d: u8| -> Vec<u8> {
                    match v {
                        Some(Value::Number(n)) => vec![n.as_u64().unwrap_or(d as u64) as u8],
                        Some(Value::Array(a)) => a
                            .iter()
                            .filter_map(|x| x.as_u64().map(|n| n as u8))
                            .collect(),
                        _ => vec![d],
                    }
                };
                let o = options.and_then(Value::as_array);
                ControlKind::Toggle {
                    off: bytes_of(o.and_then(|o| o.first()), 0),
                    on: bytes_of(o.and_then(|o| o.get(1)), 1),
                }
            }
            "color" => ControlKind::Color,
            "button" => ControlKind::Button {
                value: options
                    .and_then(Value::as_array)
                    .and_then(|o| o.first())
                    .and_then(Value::as_u64)
                    .unwrap_or(1) as u8,
            },
            "keycode" => ControlKind::Keycode,
            _ => ControlKind::Text,
        };
        out.push(Control {
            label: label_of(item),
            show_if: conds,
            kind,
            command,
            bytes: item
                .get("bytes")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .clamp(1, 4) as usize,
        });
    }
}

/// Evaluates `showIf` conditions against current values (keyed by token).
pub fn visible(conds: &[String], values: &HashMap<String, u32>) -> bool {
    conds.iter().all(|c| eval(c, values))
}

/// Tiny evaluator for VIA's `showIf` expressions:
/// `{token}`, numbers, `== != < <= > >=`, `&& ||`, `!`, parentheses.
pub fn eval(expr: &str, values: &HashMap<String, u32>) -> bool {
    let tokens = tokenize(expr);
    let mut p = Parser {
        tokens,
        pos: 0,
        values,
    };
    p.or() != 0
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(i64),
    Var(String),
    Op(&'static str),
    LParen,
    RParen,
}

fn tokenize(s: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            ' ' | '\t' | '\n' => i += 1,
            '{' => {
                let end = chars[i..]
                    .iter()
                    .position(|c| *c == '}')
                    .map_or(chars.len(), |p| i + p);
                out.push(Tok::Var(
                    chars[i + 1..end]
                        .iter()
                        .collect::<String>()
                        .trim()
                        .to_string(),
                ));
                i = end + 1;
            }
            '(' => {
                out.push(Tok::LParen);
                i += 1;
            }
            ')' => {
                out.push(Tok::RParen);
                i += 1;
            }
            '0'..='9' => {
                let start = i;
                while i < chars.len() && chars[i].is_ascii_alphanumeric() {
                    i += 1;
                }
                let t: String = chars[start..i].iter().collect();
                let n = t
                    .strip_prefix("0x")
                    .map(|h| i64::from_str_radix(h, 16))
                    .unwrap_or_else(|| t.parse())
                    .unwrap_or(0);
                out.push(Tok::Num(n));
            }
            _ => {
                let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
                let op = ["==", "!=", "<=", ">=", "&&", "||"]
                    .into_iter()
                    .find(|o| *o == two)
                    .or_else(|| ["<", ">", "!"].into_iter().find(|o| o.starts_with(c)));
                match op {
                    Some(o) => {
                        out.push(Tok::Op(o));
                        i += o.len();
                    }
                    None => i += 1,
                }
            }
        }
    }
    out
}

struct Parser<'a> {
    tokens: Vec<Tok>,
    pos: usize,
    values: &'a HashMap<String, u32>,
}

impl Parser<'_> {
    fn peek_op(&self, op: &str) -> bool {
        matches!(self.tokens.get(self.pos), Some(Tok::Op(o)) if *o == op)
    }

    fn or(&mut self) -> i64 {
        let mut v = self.and();
        while self.peek_op("||") {
            self.pos += 1;
            let r = self.and();
            v = ((v != 0) || (r != 0)) as i64;
        }
        v
    }

    fn and(&mut self) -> i64 {
        let mut v = self.cmp();
        while self.peek_op("&&") {
            self.pos += 1;
            let r = self.cmp();
            v = ((v != 0) && (r != 0)) as i64;
        }
        v
    }

    fn cmp(&mut self) -> i64 {
        let l = self.unary();
        for op in ["==", "!=", "<=", ">=", "<", ">"] {
            if self.peek_op(op) {
                self.pos += 1;
                let r = self.unary();
                return match op {
                    "==" => l == r,
                    "!=" => l != r,
                    "<=" => l <= r,
                    ">=" => l >= r,
                    "<" => l < r,
                    _ => l > r,
                } as i64;
            }
        }
        l
    }

    fn unary(&mut self) -> i64 {
        if self.peek_op("!") {
            self.pos += 1;
            return (self.unary() == 0) as i64;
        }
        match self.tokens.get(self.pos).cloned() {
            Some(Tok::Num(n)) => {
                self.pos += 1;
                n
            }
            Some(Tok::Var(name)) => {
                self.pos += 1;
                self.values.get(&name).copied().unwrap_or(0) as i64
            }
            Some(Tok::LParen) => {
                self.pos += 1;
                let v = self.or();
                if matches!(self.tokens.get(self.pos), Some(Tok::RParen)) {
                    self.pos += 1;
                }
                v
            }
            _ => {
                self.pos += 1;
                0
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_rgb_matrix() {
        let menus = parse_menus(&[Value::String("qmk_rgb_matrix".into())]);
        assert_eq!(menus.len(), 1);
        let controls: Vec<_> = menus[0].controls().collect();
        assert_eq!(controls.len(), 4);
        assert_eq!(controls[0].command.as_ref().unwrap().channel, 3);
        assert!(matches!(controls[3].kind, ControlKind::Color));
        assert_eq!(controls[3].value_len(), 2);
    }

    #[test]
    fn merges_presets() {
        let menus = parse_menus(&[
            Value::String("qmk_backlight".into()),
            Value::String("qmk_rgblight".into()),
        ]);
        assert_eq!(menus.len(), 1);
        assert_eq!(menus[0].sections.len(), 2);
    }

    #[test]
    fn show_if() {
        let mut v = HashMap::new();
        v.insert("id_effect".to_string(), 24);
        assert!(!eval("{id_effect} != 0 && {id_effect} != 24", &v));
        assert!(eval("{id_effect} == 24 || {other} == 1", &v));
        assert!(eval("!({id_effect} < 10)", &v));
        assert!(eval("{id_effect} >= 0x18", &v));
    }

    #[test]
    fn encodes_multi_byte() {
        let c = Control {
            label: String::new(),
            show_if: vec![],
            kind: ControlKind::Range {
                min: 0,
                max: 1000,
                unit: None,
            },
            command: None,
            bytes: 1,
        };
        assert_eq!(c.encode(0x0123), vec![0x01, 0x23]);
    }
}
