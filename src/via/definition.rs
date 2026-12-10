//! VIA keyboard definitions: matrix, layout, layout options, menus.
//!
//! Two shapes are accepted:
//! * the *source* format keyboard makers publish (`vendorId`/`productId` and a KLE
//!   `layouts.keymap`), v2 or v3;
//! * the *compiled* format served by usevia.app (`vendorProductId` and pre-parsed
//!   `layouts.keys` / `layouts.optionKeys`).

use std::collections::BTreeMap;

use anyhow::{Context as _, Result, anyhow, bail};
use serde::Deserialize;
use serde_json::Value;

use super::keycodes::CustomKeycode;
use super::menu::{self, Menu};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawDefinition {
    name: String,
    #[serde(default)]
    vendor_id: Option<String>,
    #[serde(default)]
    product_id: Option<String>,
    #[serde(default)]
    vendor_product_id: Option<u32>,
    matrix: Matrix,
    layouts: RawLayouts,
    #[serde(default)]
    menus: Vec<Value>,
    #[serde(default)]
    custom_keycodes: Vec<RawCustomKeycode>,
    /// v2 only.
    #[serde(default)]
    lighting: Option<Value>,
}

#[derive(Deserialize, Clone, Copy, Debug)]
pub struct Matrix {
    pub rows: u8,
    pub cols: u8,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawLayouts {
    /// Source format: KLE JSON.
    #[serde(default)]
    keymap: Option<Value>,
    /// Compiled format: keys always shown.
    #[serde(default)]
    keys: Option<Vec<CompiledKey>>,
    /// Compiled format: `group -> option -> keys`.
    #[serde(default)]
    option_keys: BTreeMap<String, BTreeMap<String, Vec<CompiledKey>>>,
    #[serde(default)]
    labels: Vec<Value>,
}

#[derive(Deserialize)]
struct CompiledKey {
    #[serde(default)]
    row: Option<i32>,
    #[serde(default)]
    col: Option<i32>,
    x: f32,
    y: f32,
    #[serde(default = "one")]
    w: f32,
    #[serde(default = "one")]
    h: f32,
    #[serde(default)]
    x2: f32,
    #[serde(default)]
    y2: f32,
    #[serde(default)]
    w2: f32,
    #[serde(default)]
    h2: f32,
    #[serde(default)]
    r: f32,
    #[serde(default)]
    rx: f32,
    #[serde(default)]
    ry: f32,
    #[serde(default)]
    d: bool,
    #[serde(default)]
    ei: Option<u8>,
    #[serde(default)]
    color: Option<String>,
}

fn one() -> f32 {
    1.0
}

impl CompiledKey {
    fn into_geom(self, group: Option<(u8, u8)>) -> KeyGeom {
        let matrix = match (self.row, self.col) {
            (Some(r), Some(c)) if r >= 0 && c >= 0 && !self.d => Some((r as u8, c as u8)),
            _ => None,
        };
        KeyGeom {
            x: self.x,
            y: self.y,
            w: self.w,
            h: self.h,
            x2: self.x2,
            y2: self.y2,
            w2: self.w2,
            h2: self.h2,
            rotation: self.r,
            rx: self.rx,
            ry: self.ry,
            matrix,
            group,
            encoder: self.ei,
            decal: self.d,
            color: match self.color.as_deref() {
                Some("mod") => KeyColor::Mod,
                Some("accent") => KeyColor::Accent,
                _ => KeyColor::Alpha,
            },
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawCustomKeycode {
    name: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    short_name: Option<String>,
}

/// One layout option from `layouts.labels`.
#[derive(Debug, Clone)]
pub enum LayoutLabel {
    /// A plain string: an on/off option.
    Toggle(String),
    /// `[title, choice0, choice1, ...]`.
    Select(String, Vec<String>),
}

impl LayoutLabel {
    pub fn title(&self) -> &str {
        match self {
            Self::Toggle(t) | Self::Select(t, _) => t,
        }
    }

    pub fn choice_count(&self) -> u32 {
        match self {
            Self::Toggle(_) => 2,
            Self::Select(_, choices) => choices.len() as u32,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyColor {
    Alpha,
    Mod,
    Accent,
}

/// A key's geometry in keyboard units (1u = one standard key).
#[derive(Debug, Clone)]
pub struct KeyGeom {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Second rectangle (ISO enter, big-ass enter), relative to `x`/`y`. Zero size if unused.
    pub x2: f32,
    pub y2: f32,
    pub w2: f32,
    pub h2: f32,
    pub rotation: f32,
    pub rx: f32,
    pub ry: f32,
    pub matrix: Option<(u8, u8)>,
    pub group: Option<(u8, u8)>,
    pub encoder: Option<u8>,
    pub decal: bool,
    pub color: KeyColor,
}

impl KeyGeom {
    pub fn has_second_rect(&self) -> bool {
        self.w2 > 0.0
            && self.h2 > 0.0
            && (self.x2 != 0.0 || self.y2 != 0.0 || self.w2 != self.w || self.h2 != self.h)
    }

    /// The pivot used to align layout option alternatives (top-left-most rectangle corner).
    fn pivot(&self) -> (f32, f32) {
        let second_first = if self.y2 == 0.0 {
            self.x2 < 0.0
        } else {
            self.y2 < 0.0
        };
        if self.has_second_rect() && second_first {
            (self.x + self.x2, self.y + self.y2)
        } else {
            (self.x, self.y)
        }
    }

    /// Axis-aligned bounds after rotation, as (x0, y0, x1, y1).
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        let mut xs = vec![self.x, self.x + self.w];
        let mut ys = vec![self.y, self.y + self.h];
        if self.has_second_rect() {
            xs.extend([self.x + self.x2, self.x + self.x2 + self.w2]);
            ys.extend([self.y + self.y2, self.y + self.y2 + self.h2]);
        }
        let (x0, x1) = min_max(&xs);
        let (y0, y1) = min_max(&ys);
        let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| self.rotate(x, y));
        let (rx0, rx1) = min_max(&corners.map(|c| c.0));
        let (ry0, ry1) = min_max(&corners.map(|c| c.1));
        (rx0, ry0, rx1, ry1)
    }

    /// Rotates a point around the key's rotation origin.
    pub fn rotate(&self, x: f32, y: f32) -> (f32, f32) {
        if self.rotation == 0.0 {
            return (x, y);
        }
        let (s, c) = self.rotation.to_radians().sin_cos();
        let (dx, dy) = (x - self.rx, y - self.ry);
        (self.rx + dx * c - dy * s, self.ry + dx * s + dy * c)
    }
}

fn min_max(v: &[f32]) -> (f32, f32) {
    v.iter()
        .fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(*x), hi.max(*x)))
}

/// A parsed keyboard definition.
#[derive(Debug, Clone)]
pub struct Definition {
    pub name: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub matrix: Matrix,
    pub keys: Vec<KeyGeom>,
    pub labels: Vec<LayoutLabel>,
    pub menus: Vec<Menu>,
    pub custom_keycodes: Vec<CustomKeycode>,
}

fn parse_hex(s: &str) -> Result<u16> {
    let t = s.trim();
    let t = t
        .strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .unwrap_or(t);
    u16::from_str_radix(t, 16).with_context(|| format!("invalid hex id '{s}'"))
}

/// Combined vendor/product id as used by VIA's definition repository.
pub fn vendor_product_id(vendor_id: u16, product_id: u16) -> u32 {
    ((vendor_id as u32) << 16) | product_id as u32
}

impl Definition {
    pub fn parse(json: &str) -> Result<Self> {
        let mut raw: RawDefinition = serde_json::from_str(json).context("not a VIA definition")?;
        let keys = if let Some(keymap) = raw.layouts.keymap.take() {
            let kle: kle_serial::f32::Keyboard =
                serde_json::from_value(keymap).context("invalid KLE layout in layouts.keymap")?;
            convert_keys(&kle.keys)?
        } else if let Some(compiled) = raw.layouts.keys.take() {
            let mut keys: Vec<KeyGeom> = compiled.into_iter().map(|k| k.into_geom(None)).collect();
            for (group, options) in std::mem::take(&mut raw.layouts.option_keys) {
                let Ok(g) = group.parse::<u8>() else { continue };
                for (option, option_keys) in options {
                    let Ok(o) = option.parse::<u8>() else {
                        continue;
                    };
                    keys.extend(option_keys.into_iter().map(|k| k.into_geom(Some((g, o)))));
                }
            }
            keys
        } else {
            bail!("definition has no layout (layouts.keymap or layouts.keys)");
        };
        let (vendor_id, product_id) = match (&raw.vendor_id, &raw.product_id, raw.vendor_product_id)
        {
            (Some(v), Some(p), _) => (parse_hex(v)?, parse_hex(p)?),
            (_, _, Some(vpid)) => ((vpid >> 16) as u16, vpid as u16),
            _ => bail!("definition has no vendorId/productId"),
        };

        let labels = raw
            .layouts
            .labels
            .iter()
            .filter_map(|l| match l {
                Value::String(s) => Some(LayoutLabel::Toggle(s.clone())),
                Value::Array(a) => {
                    let mut it = a.iter().filter_map(|v| v.as_str().map(str::to_string));
                    let title = it.next()?;
                    Some(LayoutLabel::Select(title, it.collect()))
                }
                _ => None,
            })
            .collect();

        let mut menu_values = raw.menus;
        if menu_values.is_empty() {
            // v2 definitions describe lighting with a single preset name.
            if let Some(lighting) = &raw.lighting {
                let preset = match lighting {
                    Value::String(s) => Some(s.clone()),
                    Value::Object(o) => o.get("extends").and_then(|v| v.as_str()).map(String::from),
                    _ => None,
                };
                if let Some(p) = preset.filter(|p| p.starts_with("qmk_")) {
                    menu_values.push(Value::String(p));
                }
            }
        }
        let menus = menu::parse_menus(&menu_values);

        Ok(Definition {
            name: raw.name,
            vendor_id,
            product_id,
            matrix: raw.matrix,
            keys,
            labels,
            menus,
            custom_keycodes: raw
                .custom_keycodes
                .into_iter()
                .map(|c| CustomKeycode {
                    title: c.title.unwrap_or_else(|| c.name.clone()),
                    short_name: c.short_name,
                    name: c.name,
                })
                .collect(),
        })
    }

    pub fn vendor_product_id(&self) -> u32 {
        vendor_product_id(self.vendor_id, self.product_id)
    }

    /// Bits per option, as VIA packs them into the 32-bit layout options value.
    fn option_bits(&self) -> Vec<u32> {
        self.labels
            .iter()
            .map(|l| {
                let n = l.choice_count().max(1);
                (1..=5).find(|b| (1u32 << b) >= n).unwrap_or(5)
            })
            .collect()
    }

    /// Unpacks the layout options value into one choice per label.
    pub fn unpack_layout_options(&self, value: u32) -> Vec<u32> {
        let bits = self.option_bits();
        let mut out = vec![0; bits.len()];
        let mut v = value;
        for (i, b) in bits.iter().enumerate().rev() {
            out[i] = v & ((1 << b) - 1);
            v >>= b;
        }
        out
    }

    pub fn pack_layout_options(&self, choices: &[u32]) -> u32 {
        self.option_bits()
            .iter()
            .zip(choices)
            .fold(0u32, |acc, (b, c)| (acc << b) | c)
    }

    /// Keys visible with the given layout option choices.
    pub fn visible_keys<'a>(&'a self, choices: &'a [u32]) -> impl Iterator<Item = &'a KeyGeom> {
        self.keys.iter().filter(move |k| match k.group {
            None => true,
            Some((g, o)) => choices.get(g as usize).copied().unwrap_or(0) == o as u32,
        })
    }

    /// Encoder ids used by the layout.
    pub fn encoders(&self) -> Vec<u8> {
        let mut ids: Vec<u8> = self.keys.iter().filter_map(|k| k.encoder).collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }
}

fn parse_pair(s: &str) -> Option<(u8, u8)> {
    let mut it = s.split([',', '，']).map(|p| p.trim().parse::<u8>());
    match (it.next(), it.next(), it.next()) {
        (Some(Ok(a)), Some(Ok(b)), None) => Some((a, b)),
        _ => None,
    }
}

fn legend(k: &kle_serial::f32::Key, i: usize) -> Option<&str> {
    k.legends[i]
        .as_ref()
        .map(|l| l.text.trim())
        .filter(|t| !t.is_empty())
}

fn convert_keys(kle_keys: &[kle_serial::f32::Key]) -> Result<Vec<KeyGeom>> {
    // Keycap colours: most common = alphas, next = mods, next = accents.
    let mut counts: Vec<(kle_serial::Color, usize)> = Vec::new();
    for k in kle_keys.iter().filter(|k| !k.decal) {
        match counts.iter_mut().find(|(c, _)| *c == k.color) {
            Some((_, n)) => *n += 1,
            None => counts.push((k.color, 1)),
        }
    }
    counts.sort_by_key(|a| std::cmp::Reverse(a.1));
    let color_of = |c: kle_serial::Color| match counts.iter().position(|(cc, _)| *cc == c) {
        Some(1) => KeyColor::Mod,
        Some(n) if n >= 2 => KeyColor::Accent,
        _ => KeyColor::Alpha,
    };

    let mut keys = Vec::with_capacity(kle_keys.len());
    for k in kle_keys {
        let encoder = legend(k, 4)
            .filter(|t| t.len() > 1 && t.starts_with(['e', 'E']))
            .and_then(|t| t[1..].trim().parse().ok());
        let matrix = if k.decal {
            None
        } else {
            match legend(k, 0) {
                Some(t) => Some(parse_pair(t).ok_or_else(|| {
                    anyhow!(
                        "key at ({}, {}) has an invalid matrix label '{t}'",
                        k.x,
                        k.y
                    )
                })?),
                None if encoder.is_some() => None,
                None => None,
            }
        };
        let group = legend(k, 8).and_then(parse_pair);
        keys.push(KeyGeom {
            x: k.x,
            y: k.y,
            w: k.width,
            h: k.height,
            x2: k.x2,
            y2: k.y2,
            w2: k.width2,
            h2: k.height2,
            rotation: k.rotation,
            rx: k.rx,
            ry: k.ry,
            matrix,
            group,
            encoder,
            decal: k.decal,
            color: color_of(k.color),
        });
    }

    // Align every layout option alternative onto option 0 of its group (as VIA does).
    let groups: Vec<u8> = {
        let mut g: Vec<u8> = keys.iter().filter_map(|k| k.group.map(|g| g.0)).collect();
        g.sort_unstable();
        g.dedup();
        g
    };
    for g in groups {
        let pivot_of = |opt: u8, keys: &[KeyGeom]| {
            keys.iter()
                .filter(|k| k.group == Some((g, opt)))
                .map(KeyGeom::pivot)
                .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)))
        };
        let Some(zero) = pivot_of(0, &keys) else {
            continue;
        };
        let options: Vec<u8> = {
            let mut o: Vec<u8> = keys
                .iter()
                .filter_map(|k| k.group.filter(|gr| gr.0 == g).map(|gr| gr.1))
                .collect();
            o.sort_unstable();
            o.dedup();
            o
        };
        for opt in options.into_iter().filter(|o| *o != 0) {
            let Some(p) = pivot_of(opt, &keys) else {
                continue;
            };
            let (dx, dy) = (p.0 - zero.0, p.1 - zero.1);
            for k in keys.iter_mut().filter(|k| k.group == Some((g, opt))) {
                k.x -= dx;
                k.y -= dy;
                k.rx -= dx;
                k.ry -= dy;
            }
        }
    }
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEF: &str = r##"{
      "name": "Test 4",
      "vendorId": "0x3434",
      "productId": "0x0311",
      "matrix": {"rows": 1, "cols": 4},
      "menus": ["qmk_rgb_matrix"],
      "customKeycodes": [{"name": "KC_TASK", "title": "Task View", "shortName": "Task"}],
      "layouts": {
        "labels": ["Split", ["Bottom", "A", "B", "C"]],
        "keymap": [
          [{"c": "#cccccc"}, "0,0", "0,1", {"c": "#777777"}, "0,2\n\n\n0,0", {"x": 1}, "0,2\n\n\n0,1", "0,3\n\n\n\n\n\n\n\n\ne0"]
        ]
      }
    }"##;

    #[test]
    fn parses_definition() {
        let d = Definition::parse(DEF).unwrap();
        assert_eq!(d.vendor_id, 0x3434);
        assert_eq!(d.vendor_product_id(), 0x3434_0311);
        assert_eq!(d.keys.len(), 5);
        assert_eq!(d.keys[0].matrix, Some((0, 0)));
        assert_eq!(d.keys[2].group, Some((0, 0)));
        // option 1 is moved onto option 0's position
        assert_eq!(d.keys[3].group, Some((0, 1)));
        assert_eq!(d.keys[3].x, d.keys[2].x);
        assert_eq!(d.keys[4].encoder, Some(0));
        // 3 dark keys vs 2 light ones: dark is the alpha colour.
        assert_eq!(d.keys[2].color, KeyColor::Alpha);
        assert_eq!(d.keys[0].color, KeyColor::Mod);
        assert_eq!(d.custom_keycodes[0].title, "Task View");
        assert!(!d.menus.is_empty());
    }

    #[test]
    fn layout_option_packing() {
        let d = Definition::parse(DEF).unwrap();
        // "Split": 1 bit, "Bottom" (3 choices): 2 bits; last label is least significant.
        assert_eq!(d.pack_layout_options(&[1, 2]), 0b110);
        assert_eq!(d.unpack_layout_options(0b110), vec![1, 2]);
        assert_eq!(d.visible_keys(&[1, 0]).count(), 4);
    }
}

#[cfg(test)]
mod fixture_tests {
    use super::*;

    #[test]
    fn compiled_keychron_v1() {
        let json = include_str!("../../tests/fixtures/keychron_v1_ansi_knob.json");
        let d = Definition::parse(json).unwrap();
        assert_eq!((d.vendor_id, d.product_id), (0x3434, 0x0311));
        assert_eq!(d.encoders(), vec![0]);
        assert!(d.keys.iter().filter(|k| k.matrix.is_some()).count() > 80);
        assert_eq!(d.custom_keycodes.len(), 11);
        let controls: Vec<_> = d.menus.iter().flat_map(|m| m.controls()).collect();
        assert_eq!(controls.len(), 4);
    }

    #[test]
    fn compiled_with_layout_options() {
        let json = include_str!("../../tests/fixtures/sebelas_compiled.json");
        let d = Definition::parse(json).unwrap();
        assert_eq!(d.labels.len(), 3);
        assert!(d.keys.iter().any(|k| k.group == Some((0, 1))));
        let all = d.keys.len();
        assert!(d.visible_keys(&[0, 0, 0]).count() < all);
    }
}
