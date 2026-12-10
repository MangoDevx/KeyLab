//! Draws the keyboard from its definition geometry.

#[allow(unused_imports)]
use gpui_kit::component::StyledExt as _;
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
#[allow(unused_imports)]
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::lighting::LedPreview;
use super::{KeyLab, Selection, style};
use crate::via::definition::{KeyColor, KeyGeom};
use crate::via::keycodes;

/// Pixels per key unit.
const UNIT: f32 = 58.0;
const GAP: f32 = 5.0;

/// What clicking a key does (keys are always tinted with the keyboard's current lighting).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum KeyMode {
    /// Clicking selects the key for remapping or binding.
    Select,
    /// Clicking paints the key with the per-key brush.
    Paint,
    /// Switch matrix tester: keys that have worked stay marked.
    Tester,
}

/// Converts QMK HSV (0-255 each) to a GPUI colour.
pub fn qmk_hsv(h: u8, s: u8, v: u8) -> Hsla {
    let (h, s, v) = (h as f32 / 255.0, s as f32 / 255.0, v as f32 / 255.0);
    let l = v * (1.0 - s / 2.0);
    let sl = if l <= 0.0 || l >= 1.0 {
        0.0
    } else {
        (v - l) / l.min(1.0 - l)
    };
    hsla(h, sl, l, 1.0)
}

/// Colours of one keycap.
struct Cap {
    bg: Hsla,
    border: Hsla,
    glow: Hsla,
    fg: Hsla,
    sub: Hsla,
}

impl KeyLab {
    fn is_pressed(&self, matrix: Option<(u8, u8)>, cols: u8) -> bool {
        matrix.is_some_and(|(r, c)| {
            self.tester_pressed
                .get(r as usize * cols as usize + c as usize)
                .copied()
                .unwrap_or(false)
        })
    }

    pub fn render_keyboard(
        &self,
        mode: KeyMode,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let Some(conn) = &self.conn else {
            return div().into_any_element();
        };
        let theme = cx.theme().clone();
        let def = conn.def.clone();
        let keys: Vec<&KeyGeom> = def.visible_keys(&conn.layout_choices).collect();
        if keys.is_empty() {
            return div()
                .child("This definition has no keys")
                .into_any_element();
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for k in &keys {
            let (a, b, c, d) = k.bounds();
            x0 = x0.min(a);
            y0 = y0.min(b);
            x1 = x1.max(c);
            y1 = y1.max(d);
        }

        let mut board = div()
            .relative()
            .w(px((x1 - x0) * UNIT))
            .h(px((y1 - y0) * UNIT))
            .flex_shrink_0();

        let dark = theme.mode.is_dark();
        let preview = self.led_preview();
        for (i, k) in keys.iter().enumerate() {
            if k.decal {
                continue;
            }
            // Rotated keys are drawn upright at their rotated position.
            let (cx_u, cy_u) = k.rotate(k.x + k.w / 2.0, k.y + k.h / 2.0);
            let left = (cx_u - k.w / 2.0 - x0) * UNIT;
            let top = (cy_u - k.h / 2.0 - y0) * UNIT;

            let selected = matches!(
                (self.selection, k.matrix),
                (Some(Selection::Key { row, col }), Some((r, c))) if row == r && col == c
            ) && mode == KeyMode::Select;
            let pressed = self.is_pressed(k.matrix, def.matrix.cols);

            let base = if dark {
                match k.color {
                    KeyColor::Mod => hsla(30. / 360., 0.07, 0.085, 1.),
                    _ => hsla(30. / 360., 0.08, 0.135, 1.),
                }
            } else {
                match k.color {
                    KeyColor::Alpha => theme.background,
                    _ => theme.secondary,
                }
            };
            let mut cap = Cap {
                bg: base,
                border: theme.border,
                glow: theme.primary.opacity(0.35),
                fg: if matches!(k.color, KeyColor::Accent) {
                    theme.primary
                } else {
                    theme.foreground
                },
                sub: theme.muted_foreground,
            };

            // Tint with what the LEDs are showing.
            let tint = match preview {
                LedPreview::Off => None,
                LedPreview::Solid(c) => Some(c),
                LedPreview::PerKey => k.matrix.and_then(|(r, c)| self.key_led_color(r, c)),
                LedPreview::Rainbow { s, v } => {
                    let t = ((cx_u - x0) / (x1 - x0).max(1.0)).clamp(0.0, 1.0);
                    let mut c = qmk_hsv((t * 255.0) as u8, s, v);
                    c.l = c.l.max(0.3);
                    Some(c)
                }
            };
            match tint {
                Some(c) => {
                    cap.bg = c.opacity(if dark { 0.16 } else { 0.22 });
                    cap.border = c.opacity(0.4);
                    cap.glow = c;
                }
                None => cap.glow = theme.border,
            }

            let seen = mode == KeyMode::Tester
                && k.matrix.is_some_and(|(r, c)| {
                    self.tester_seen
                        .get(r as usize * def.matrix.cols as usize + c as usize)
                        .copied()
                        .unwrap_or(false)
                });
            if seen {
                cap.bg = theme.success.opacity(0.18);
                cap.border = theme.success.opacity(0.7);
                cap.glow = theme.success;
            }
            if selected {
                cap.bg = theme.primary.opacity(0.22);
                cap.border = theme.primary;
                cap.glow = theme.primary;
            }
            if pressed {
                cap.bg = theme.primary;
                cap.border = theme.primary;
                cap.glow = theme.primary;
                cap.fg = theme.primary_foreground;
                cap.sub = theme.primary_foreground.opacity(0.7);
            }

            // Legend (top-left) and code (bottom-right).
            let (legend, code) = match k.matrix {
                Some((r, c)) => {
                    let kc = conn.keycode(self.layer, r, c);
                    (
                        keycodes::label(kc, &def.custom_keycodes),
                        keycodes::code_name(kc, &def.custom_keycodes),
                    )
                }
                None => (String::new(), String::new()),
            };

            // Secondary rectangle (ISO / big-ass enter) drawn underneath.
            if k.has_second_rect() && k.rotation == 0.0 {
                board = board.child(
                    div()
                        .absolute()
                        .left(px((k.x + k.x2 - x0) * UNIT + GAP / 2.0))
                        .top(px((k.y + k.y2 - y0) * UNIT + GAP / 2.0))
                        .w(px(k.w2 * UNIT - GAP))
                        .h(px(k.h2 * UNIT - GAP))
                        .rounded_md()
                        .bg(cap.bg)
                        .border_1()
                        .border_color(cap.border),
                );
            }

            let key_el = if let Some(enc) = k.encoder {
                self.render_encoder(i, k, enc, legend, &cap, mode, cx)
                    .into_any_element()
            } else {
                let lines: Vec<String> = legend.split('\n').map(str::to_string).collect();
                let small = legend.chars().count() > 5 || lines.len() > 1;
                let mut el = v_flex()
                    .id(("key", i))
                    .relative()
                    .size_full()
                    .justify_between()
                    .px_1p5()
                    .pt_1()
                    .pb_1()
                    .rounded_md()
                    .bg(cap.bg)
                    .border_1()
                    .border_color(cap.border)
                    .overflow_hidden()
                    .child(
                        v_flex()
                            .text_color(cap.fg)
                            .font_semibold()
                            .when(small, |s| s.text_xs())
                            .when(!small, |s| s.text_sm())
                            .children(
                                lines
                                    .into_iter()
                                    .map(|l| div().line_height(rems(1.0)).child(l)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_right()
                            .text_size(px(9.))
                            .font_family(style::MONO)
                            .text_color(cap.sub)
                            .truncate()
                            .child(code),
                    )
                    // Under-glow line along the bottom edge.
                    .child(
                        div()
                            .absolute()
                            .bottom_0()
                            .left(px(5.))
                            .right(px(5.))
                            .h(px(2.))
                            .rounded_full()
                            .bg(cap.glow),
                    );
                match (mode, k.matrix) {
                    (KeyMode::Select, Some((row, col))) => {
                        let hover = theme.primary.opacity(0.7);
                        el = el
                            .cursor_pointer()
                            .hover(move |s| s.border_color(hover))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.toggle_selection(Selection::Key { row, col }, window, cx)
                            }));
                    }
                    (KeyMode::Paint, Some((row, col))) => {
                        let hover = theme.foreground;
                        el = el
                            .cursor_pointer()
                            .hover(move |s| s.border_color(hover))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.paint_key(row, col, cx)),
                            );
                    }
                    _ => {}
                }
                el.into_any_element()
            };

            board = board.child(
                div()
                    .absolute()
                    .left(px(left + GAP / 2.0))
                    .top(px(top + GAP / 2.0))
                    .w(px(k.w * UNIT - GAP))
                    .h(px(k.h * UNIT - GAP))
                    .child(key_el),
            );
        }

        style::card(cx)
            .gap_3()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().w(px(4.)).h(px(14.)).rounded_full().bg(theme.primary))
                    .child(
                        div()
                            .text_xs()
                            .font_family(style::MONO)
                            .text_color(theme.muted_foreground)
                            .child(def.name.to_uppercase()),
                    ),
            )
            .child(
                div()
                    .id("board-scroll")
                    .overflow_x_scroll()
                    .child(h_flex().justify_center().min_w_full().child(board)),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_encoder(
        &self,
        i: usize,
        k: &KeyGeom,
        id: u8,
        press_label: String,
        cap: &Cap,
        mode: KeyMode,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let conn = self.conn.as_ref().unwrap();
        let custom = &conn.def.custom_keycodes;
        let half = |clockwise: bool, cx: &mut Context<Self>| {
            let code = conn.encoder_keycode(self.layer, id, clockwise);
            let selected = self.selection == Some(Selection::Encoder { id, clockwise })
                && mode == KeyMode::Select;
            let arrow = if clockwise { "↻" } else { "↺" };
            let tip: SharedString = format!(
                "{} → {}",
                if clockwise {
                    "Turn clockwise"
                } else {
                    "Turn counter-clockwise"
                },
                keycodes::describe(code, custom)
            )
            .into();
            let mut el = div()
                .id(("enc", i * 2 + clockwise as usize))
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .rounded_full()
                .when(selected, |s| s.bg(theme.primary.opacity(0.5)))
                .child(arrow);
            if mode == KeyMode::Select {
                let hover = theme.primary.opacity(0.25);
                el = el
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_selection(Selection::Encoder { id, clockwise }, window, cx)
                    }));
            }
            el
        };
        let ccw = half(false, cx);
        let cw = half(true, cx);

        let mut press = div()
            .id(("enc-press", i))
            .flex_1()
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(9.))
            .font_semibold()
            .overflow_hidden()
            .child(if press_label.is_empty() {
                "●".to_string()
            } else {
                press_label.replace('\n', " ")
            });
        if let (KeyMode::Select, Some((row, col))) = (mode, k.matrix) {
            let selected = self.selection == Some(Selection::Key { row, col });
            let hover = theme.primary.opacity(0.25);
            press = press
                .rounded_full()
                .cursor_pointer()
                .when(selected, |s| s.bg(theme.primary.opacity(0.5)))
                .hover(move |s| s.bg(hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.toggle_selection(Selection::Key { row, col }, window, cx)
                }));
        }

        v_flex()
            .size_full()
            .rounded_full()
            .bg(cap.bg)
            .border_2()
            .border_color(cap.glow.opacity(0.7))
            .text_color(cap.fg)
            .p_0p5()
            .overflow_hidden()
            .shadow_md()
            .child(press)
            .child(h_flex().flex_1().w_full().child(ccw).child(cw))
    }
}
