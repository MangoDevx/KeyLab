//! Keychron Launcher extras: per-key RGB painting and the Performance page (polling rate,
//! debounce, NKRO, Snap Click) for boards running Keychron's QMK fork.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
#[allow(unused_imports)]
use gpui_kit::component::{Disableable as _, StyledExt as _};
#[allow(unused_imports)]
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::color_wheel::{self, ColorWheel, ColorWheelEvent};
use super::keyboard::qmk_hsv;
use super::lighting::PRESETS;
use super::{KeyLab, style};
use crate::via::keychron;
use crate::via::menu::ControlKind;

/// Short titles and explanations for the firmware's debounce algorithms.
const DEBOUNCE_INFO: [(&str, &str); 7] = [
    ("Defer · global", "Waits until the whole board is stable"),
    ("Defer · per row", "Waits per row before reporting"),
    ("Defer · per key", "Waits per key before reporting"),
    (
        "Eager · per row",
        "Reports instantly, then ignores bounce per row",
    ),
    (
        "Eager · per key",
        "Reports instantly, then ignores bounce per key",
    ),
    (
        "Eager press / defer release",
        "Instant press, filtered release",
    ),
    ("None", "No filtering at all"),
];

/// Brush state for the per-key painter and widgets for the Performance page.
pub struct PerKeyControls {
    pub paint: [u8; 3],
    wheel: Option<Entity<ColorWheel>>,
    brightness: Option<Entity<SliderState>>,
    debounce: Option<Entity<SliderState>>,
    _subscriptions: Vec<Subscription>,
}

impl Default for PerKeyControls {
    fn default() -> Self {
        Self {
            paint: [14, 255, 255],
            wheel: None,
            brightness: None,
            debounce: None,
            _subscriptions: Vec::new(),
        }
    }
}

fn slider_value(v: &SliderValue) -> f32 {
    match v {
        SliderValue::Single(x) => *x,
        SliderValue::Range(_, b) => *b,
    }
}

impl KeyLab {
    /// Creates the brush wheel and sliders. Called whenever a keyboard is (re)loaded.
    pub fn rebuild_perkey(&mut self, cx: &mut Context<Self>) {
        let paint = self.perkey.paint;
        let mut subs = Vec::new();

        let wheel = cx.new(|_| ColorWheel::new(paint[0], paint[1], paint[2]));
        subs.push(cx.subscribe(&wheel, |this, _, ev: &ColorWheelEvent, cx| {
            let (ColorWheelEvent::Change { h, s } | ColorWheelEvent::Release { h, s }) = *ev;
            this.perkey.paint[0] = h;
            this.perkey.paint[1] = s;
            cx.notify();
        }));

        let brightness = cx.new(|_| {
            SliderState::new()
                .min(0.0)
                .max(255.0)
                .step(1.0)
                .default_value(paint[2] as f32)
        });
        subs.push(cx.subscribe(&brightness, |this, _, ev: &SliderEvent, cx| {
            if let SliderEvent::Change(v) = ev {
                let v = slider_value(v).round() as u8;
                this.perkey.paint[2] = v;
                if let Some(w) = this.perkey.wheel.clone() {
                    w.update(cx, |w, cx| w.set_value(v, cx));
                }
                cx.notify();
            }
        }));

        let debounce_ms = self
            .conn
            .as_ref()
            .and_then(|c| c.keychron.as_ref())
            .and_then(|k| k.debounce)
            .map(|d| d.1);
        let debounce = debounce_ms.map(|ms| {
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(0.0)
                    .max(50.0)
                    .step(1.0)
                    .default_value(ms.min(50) as f32)
            });
            subs.push(
                cx.subscribe(&slider, |this, _, ev: &SliderEvent, cx| match ev {
                    SliderEvent::Change(v) => {
                        let ms = slider_value(v).round() as u8;
                        if let Some(d) = this
                            .conn
                            .as_mut()
                            .and_then(|c| c.keychron.as_mut())
                            .and_then(|k| k.debounce.as_mut())
                        {
                            d.1 = ms;
                        }
                        cx.notify();
                    }
                    SliderEvent::Release(v) => {
                        this.set_debounce(None, Some(slider_value(v).round() as u8), cx)
                    }
                }),
            );
            slider
        });

        self.perkey = PerKeyControls {
            paint,
            wheel: Some(wheel),
            brightness: Some(brightness),
            debounce,
            _subscriptions: subs,
        };
    }

    fn set_paint_hs(&mut self, h: u8, s: u8, cx: &mut Context<Self>) {
        self.perkey.paint[0] = h;
        self.perkey.paint[1] = s;
        if let Some(w) = self.perkey.wheel.clone() {
            w.update(cx, |w, cx| w.set(h, s, cx));
        }
        cx.notify();
    }

    /// Paints LEDs with the brush colour and saves.
    fn paint_leds(&mut self, leds: Vec<u8>, cx: &mut Context<Self>) {
        let paint = self.perkey.paint;
        let Some(conn) = self.conn.as_mut() else {
            return;
        };
        let Some(rgb) = conn.keychron.as_mut().and_then(|k| k.rgb.as_mut()) else {
            return;
        };
        let changes: Vec<(u8, [u8; 3])> = leds
            .into_iter()
            .filter(|l| rgb.colors.get(*l as usize).is_some_and(|c| *c != paint))
            .map(|l| (l, paint))
            .collect();
        if changes.is_empty() {
            return;
        }
        for (l, c) in &changes {
            rgb.colors[*l as usize] = *c;
        }
        conn.device.fire("set per-key colours", move |api| {
            keychron::set_per_key_colors(api, &changes)?;
            keychron::save_rgb(api)
        });
        cx.notify();
    }

    /// Paints the key at a matrix position (called from the keyboard view).
    pub fn paint_key(&mut self, row: u8, col: u8, cx: &mut Context<Self>) {
        let Some(conn) = &self.conn else { return };
        let cols = conn.def.matrix.cols as usize;
        let led = conn
            .keychron
            .as_ref()
            .and_then(|k| k.rgb.as_ref())
            .and_then(|rgb| {
                rgb.led_of
                    .get(row as usize * cols + col as usize)
                    .copied()
                    .flatten()
            });
        if let Some(led) = led {
            self.paint_leds(vec![led], cx);
        }
    }

    /// Colour of the LED under a key, for the keyboard view.
    pub fn key_led_color(&self, row: u8, col: u8) -> Option<Hsla> {
        let conn = self.conn.as_ref()?;
        let rgb = conn.keychron.as_ref()?.rgb.as_ref()?;
        let led = rgb
            .led_of
            .get(row as usize * conn.def.matrix.cols as usize + col as usize)?
            .as_ref()?;
        let [h, s, v] = *rgb.colors.get(*led as usize)?;
        let mut c = qmk_hsv(h, s, v.max(90));
        c.l = c.l.max(0.3);
        Some(c)
    }

    /// The definition's effect dropdown and the value of its "Per Key" entry.
    pub fn per_key_effect(&self) -> Option<(crate::via::menu::Control, u32)> {
        let conn = self.conn.as_ref()?;
        conn.def
            .menus
            .iter()
            .flat_map(|m| m.controls())
            .find_map(|c| {
                let cmd = c.command.as_ref()?;
                if !cmd.token.ends_with("_effect") {
                    return None;
                }
                let ControlKind::Dropdown(options) = &c.kind else {
                    return None;
                };
                options
                    .iter()
                    .find(|(label, _)| label.to_lowercase().starts_with("per key"))
                    .map(|(_, v)| (c.clone(), *v))
            })
    }

    pub fn render_perkey(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let conn = self.conn.as_ref()?;
        let rgb = conn.keychron.as_ref()?.rgb.as_ref()?;
        let theme = cx.theme().clone();
        let mode = rgb.mode;
        let all_leds: Vec<u8> = (0..rgb.colors.len() as u8).collect();
        let effect = self.per_key_effect();
        let [h, s, v] = self.perkey.paint;

        // Brush column.
        let mut presets = h_flex().gap_2().justify_center();
        for (i, (name, ph, ps)) in PRESETS.into_iter().enumerate() {
            presets = presets.child(
                div()
                    .id(("pk-preset", i))
                    .size(px(24.))
                    .rounded_full()
                    .border_2()
                    .border_color(if (h, s) == (ph, ps) {
                        theme.foreground
                    } else {
                        theme.border
                    })
                    .bg(qmk_hsv(ph, ps, 255))
                    .cursor_pointer()
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(name).build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_paint_hs(ph, ps, cx))),
            );
        }
        let brush = style::inset(cx)
            .w(px(390.))
            .flex_shrink_0()
            .gap_4()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(style::eyebrow("Brush", cx))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .px_2p5()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background)
                            .child(
                                div()
                                    .size(px(12.))
                                    .rounded_full()
                                    .bg(qmk_hsv(h, s, v.max(60))),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_family(style::MONO)
                                    .child(color_wheel::hex(h, s, v)),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .gap_5()
                    .items_center()
                    .justify_center()
                    .children(self.perkey.wheel.clone())
                    .when_some(self.perkey.brightness.clone(), |el, slider| {
                        el.child(
                            v_flex()
                                .items_center()
                                .gap_2()
                                .child(style::eyebrow("Val", cx))
                                .child(div().h(px(190.)).child(Slider::new(&slider).vertical()))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_family(style::MONO)
                                        .text_color(theme.primary)
                                        .child(format!("{}%", (v as u32 * 100 + 127) / 255)),
                                ),
                        )
                    }),
            )
            .child(presets);

        // Modes column.
        let mut modes = div().grid().grid_cols(2).gap_2();
        let blurbs = [
            "Every key holds its colour",
            "Keys pulse softly",
            "Keys light when pressed",
            "Glow spreads from presses",
            "Ripples from each press",
        ];
        for (i, name) in keychron::PER_KEY_MODES.iter().enumerate() {
            let m = i as u8;
            modes = modes.child(
                style::tile(("pk-mode", i), *name, Some(blurbs[i].into()), mode == m, cx).on_click(
                    cx.listener(move |this, _, _, cx| {
                        let Some(conn) = this.conn.as_mut() else {
                            return;
                        };
                        if let Some(rgb) = conn.keychron.as_mut().and_then(|k| k.rgb.as_mut()) {
                            rgb.mode = m;
                        }
                        conn.device.fire("set per-key mode", move |api| {
                            keychron::set_per_key_mode(api, m)?;
                            keychron::save_rgb(api)
                        });
                        cx.notify();
                    }),
                ),
            );
        }
        let right = style::inset(cx)
            .flex_1()
            .min_w_0()
            .child(style::eyebrow("Per-key mode", cx))
            .child(modes)
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .pt_3()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(
                                "Click keys on the keyboard above to paint them with the brush.",
                            ),
                    )
                    .child(
                        Button::new("pk-fill")
                            .label("Fill all keys")
                            .icon(IconName::Palette)
                            .outline()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.paint_leds(all_leds.clone(), cx)
                            })),
                    ),
            );

        let mut head = style::header(
            "Per-key RGB",
            Some("Give every key its own colour — saved to the keyboard."),
            cx,
        );
        if let Some((control, _)) = effect {
            // Leave per-key mode: go back to the solid colour effect (or the first real effect).
            let back = match &control.kind {
                ControlKind::Dropdown(options) => options
                    .iter()
                    .find(|(l, _)| l.to_lowercase().starts_with("solid"))
                    .or_else(|| options.iter().find(|(_, v)| *v != 0))
                    .map(|(_, v)| *v)
                    .unwrap_or(1),
                _ => 1,
            };
            head = head.child(
                Button::new("pk-leave")
                    .label("Back to lighting effects")
                    .icon(IconName::Sparkles)
                    .outline()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let cmd = control.command.clone().unwrap();
                        this.set_menu_value(&cmd, control.encode(back), true, cx);
                    })),
            );
        }
        Some(
            style::card(cx)
                .child(head)
                .child(h_flex().gap_5().items_start().child(brush).child(right))
                .into_any_element(),
        )
    }

    pub fn render_performance(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let info = self
            .conn
            .as_ref()
            .and_then(|c| c.keychron.clone())
            .unwrap_or_default();
        let sections = [
            info.report_rate.is_some(),
            info.debounce.is_some(),
            info.nkro.is_some(),
        ]
        .iter()
        .filter(|b| **b)
        .count();
        let mut grid = div()
            .grid()
            .grid_cols(if sections > 1 { 2 } else { 1 })
            .gap_4();

        if let Some((divider, mask)) = info.report_rate {
            let mut rates = h_flex().gap_2().flex_wrap();
            for d in (0..7u8).rev() {
                if mask & (1 << d) == 0 {
                    continue;
                }
                let hz = keychron::report_rate_hz(d);
                let mut t = style::tile(
                    ("kc-rate", d as usize),
                    format!("{hz} Hz"),
                    None,
                    divider == d,
                    cx,
                )
                .min_w(px(96.))
                .items_center();
                if divider != d {
                    t = t.on_click(cx.listener(move |this, _, _, cx| {
                        let Some(conn) = this.conn.as_mut() else {
                            return;
                        };
                        if let Some(r) = conn.keychron.as_mut().and_then(|k| k.report_rate.as_mut())
                        {
                            r.0 = d;
                        }
                        conn.device.fire("set polling rate", move |api| {
                            keychron::set_report_rate(api, d)
                        });
                        cx.notify();
                    }));
                }
                rates = rates.child(t);
            }
            let hz = keychron::report_rate_hz(divider);
            grid = grid.child(
                style::inset(cx)
                    .child(
                        style::setting_row(
                            "USB polling rate",
                            Some("Higher rates reduce input latency."),
                            cx,
                        )
                        .child(style::badge(
                            format!("{hz} Hz ({:.3} ms)", 1000.0 / hz as f32),
                            true,
                            cx,
                        )),
                    )
                    .child(rates),
            );
        }

        if let Some((kind, ms)) = info.debounce {
            let mut kinds = div()
                .grid()
                .grid_cols(if sections > 1 { 2 } else { 4 })
                .gap_2();
            for (i, (title, blurb)) in DEBOUNCE_INFO.iter().enumerate() {
                let k = i as u8;
                kinds = kinds.child(
                    style::tile(("kc-deb", i), *title, Some((*blurb).into()), kind == k, cx)
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.set_debounce(Some(k), None, cx)),
                        ),
                );
            }
            grid = grid.child(
                style::inset(cx)
                    .child(
                        style::setting_row(
                            "Switch debounce",
                            Some("Filters mechanical contact bounce so keys don't double-type."),
                            cx,
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_family(style::MONO)
                                .text_color(theme.primary)
                                .child(format!("{ms} ms")),
                        ),
                    )
                    .children(self.perkey.debounce.clone().map(|s| Slider::new(&s)))
                    .child(
                        h_flex()
                            .justify_between()
                            .text_xs()
                            .font_family(style::MONO)
                            .text_color(theme.muted_foreground)
                            .child("0 ms (fastest)")
                            .child("5 ms (balanced)")
                            .child("50 ms (worn switches)"),
                    )
                    .child(style::eyebrow("Algorithm", cx))
                    .child(kinds),
            );
        }

        if let Some(nkro) = info.nkro {
            grid = grid.child(
                style::inset(cx).child(
                    style::setting_row(
                        "N-key rollover (NKRO)",
                        Some(if nkro.adaptive {
                            "Adaptive: switches automatically when needed."
                        } else {
                            "Report every simultaneous key press with no ghosting."
                        }),
                        cx,
                    )
                    .child(
                        Switch::new("kc-nkro")
                            .checked(nkro.enabled)
                            .disabled(!nkro.settable)
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                let on = *on;
                                let Some(conn) = this.conn.as_mut() else {
                                    return;
                                };
                                if let Some(n) =
                                    conn.keychron.as_mut().and_then(|k| k.nkro.as_mut())
                                {
                                    n.enabled = on;
                                }
                                conn.device
                                    .fire("set NKRO", move |api| keychron::set_nkro(api, on));
                                cx.notify();
                            })),
                    ),
                ),
            );
        }

        let snap = self.render_snap_click(window, cx);
        v_flex()
            .gap_5()
            .child(
                style::card(cx)
                    .child(style::header(
                        "Performance & switch tuning",
                        Some("Fine-tune polling, debounce filtering and rollover. Changes apply to the keyboard immediately."),
                        cx,
                    ))
                    .child(grid),
            )
            .children(snap)
    }

    fn set_debounce(&mut self, kind: Option<u8>, ms: Option<u8>, cx: &mut Context<Self>) {
        let Some(conn) = self.conn.as_mut() else {
            return;
        };
        let Some(deb) = conn.keychron.as_mut().and_then(|k| k.debounce.as_mut()) else {
            return;
        };
        if let Some(k) = kind {
            deb.0 = k;
        }
        if let Some(m) = ms {
            deb.1 = m;
        }
        let (k, m) = *deb;
        conn.device
            .fire("set debounce", move |api| keychron::set_debounce(api, k, m));
        cx.notify();
    }
}

impl KeyLab {
    fn snap_pairs(&self) -> Option<&Vec<keychron::SnapPair>> {
        self.conn.as_ref()?.keychron.as_ref()?.snap_click.as_ref()
    }

    /// Updates a Snap Click slot locally and writes it once it is complete.
    fn update_snap(
        &mut self,
        slot: usize,
        f: impl FnOnce(&mut keychron::SnapPair),
        cx: &mut Context<Self>,
    ) {
        let Some(conn) = self.conn.as_mut() else {
            return;
        };
        let Some(pairs) = conn.keychron.as_mut().and_then(|k| k.snap_click.as_mut()) else {
            return;
        };
        let Some(pair) = pairs.get_mut(slot) else {
            return;
        };
        f(pair);
        let p = *pair;
        if p[0] == 0 || (p[1] != 0 && p[2] != 0) {
            conn.device.fire("set Snap Click", move |api| {
                keychron::set_snap_click(api, slot as u8, p)
            });
        }
        cx.notify();
    }

    fn on_snap_key_down(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((slot, idx)) = self.snap_capture else {
            return;
        };
        cx.stop_propagation();
        if ev.keystroke.key == "escape" {
            self.snap_capture = None;
            cx.notify();
            return;
        }
        let Some(code) =
            crate::via::keycodes::from_key_name(&ev.keystroke.key).filter(|c| *c <= 0xFF)
        else {
            return;
        };
        let other_empty = self
            .snap_pairs()
            .and_then(|p| p.get(slot))
            .is_some_and(|p| p[2 - idx] == 0);
        self.snap_capture = if other_empty {
            Some((slot, 1 - idx))
        } else {
            None
        };
        self.update_snap(slot, |p| p[1 + idx] = code as u8, cx);
    }

    pub fn render_snap_click(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let pairs = self.snap_pairs()?.clone();
        let theme = cx.theme().clone();
        let capture = self.snap_capture;
        let free = pairs
            .iter()
            .position(|p| p[0] == 0 && p[1] == 0 && p[2] == 0);

        let mut list = v_flex().gap_3();
        for (slot, pair) in pairs.iter().enumerate() {
            let in_use = pair[0] != 0
                || pair[1] != 0
                || pair[2] != 0
                || capture.is_some_and(|c| c.0 == slot);
            if !in_use {
                continue;
            }
            let key_slot = |idx: usize, cx: &mut Context<Self>| {
                let waiting = capture == Some((slot, idx));
                let code = pair[1 + idx];
                let text = if waiting {
                    "Press a key…".to_string()
                } else if code == 0 {
                    "Set key".to_string()
                } else {
                    crate::via::keycodes::label(code as u16, &[]).replace('\n', " ")
                };
                style::tile(("snap-key", slot * 2 + idx), text, None, waiting, cx)
                    .w(px(120.))
                    .items_center()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.snap_capture = Some((slot, idx));
                        this.focus.focus(window, cx);
                        cx.notify();
                    }))
            };
            let mut types = style::segmented(cx).flex_wrap();
            for (t, name) in keychron::SNAP_CLICK_TYPES.iter().enumerate().skip(1) {
                let t = t as u8;
                let mut seg = style::segment(
                    ("snap-type", slot * 8 + t as usize),
                    *name,
                    pair[0] == t,
                    cx,
                );
                if pair[0] != t {
                    seg =
                        seg.on_click(cx.listener(move |this, _, _, cx| {
                            this.update_snap(slot, |p| p[0] = t, cx)
                        }));
                }
                types = types.child(seg);
            }
            list = list.child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .p_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.background.opacity(0.55))
                    .child(key_slot(0, cx))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("+"),
                    )
                    .child(key_slot(1, cx))
                    .child(div().w(px(8.)))
                    .child(types)
                    .child(div().flex_1())
                    .child(
                        Button::new(("snap-del", slot))
                            .icon(IconName::Trash)
                            .small()
                            .ghost()
                            .tooltip("Remove pair")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.snap_capture = None;
                                this.update_snap(slot, |p| *p = [0, 0, 0], cx);
                            })),
                    ),
            );
        }

        let mut head = style::header(
            "Snap Click (SOCD)",
            Some(
                "Choose what happens when two opposing keys (e.g. A and D) are held together — popular for games.",
            ),
            cx,
        );
        if let Some(slot) = free {
            head = head.child(
                Button::new("snap-add")
                    .label("Add pair")
                    .icon(IconName::Plus)
                    .primary()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        // Local only until both keys are chosen.
                        if let Some(pairs) = this
                            .conn
                            .as_mut()
                            .and_then(|c| c.keychron.as_mut())
                            .and_then(|k| k.snap_click.as_mut())
                        {
                            pairs[slot] = [2, 0, 0];
                        }
                        this.snap_capture = Some((slot, 0));
                        this.focus.focus(window, cx);
                        cx.notify();
                    })),
            );
        }
        let empty = !pairs.iter().any(|p| p.iter().any(|b| *b != 0)) && capture.is_none();
        Some(
            style::card(cx)
                .track_focus(&self.focus)
                .on_key_down(cx.listener(Self::on_snap_key_down))
                .child(head)
                .when(empty, |el| {
                    el.child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("No pairs yet."),
                    )
                })
                .child(list)
                .into_any_element(),
        )
    }
}
