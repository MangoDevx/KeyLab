//! Lighting: a studio view for the main lighting channel (colour wheel, brightness, speed,
//! effect cards) plus generic controls for any other custom menu items in the definition.

use std::collections::HashMap;

use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
#[allow(unused_imports)]
use gpui_kit::component::{Disableable as _, StyledExt as _};
#[allow(unused_imports)]
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::color_wheel::{self, ColorWheel, ColorWheelEvent};
use super::keyboard::qmk_hsv;
use super::{KeyLab, style};
use crate::via::device;
use crate::via::menu::{self, Command, Control, ControlKind};

/// Live widgets for the current keyboard's menus.
#[derive(Default)]
pub struct LightingControls {
    ranges: HashMap<Command, Entity<SliderState>>,
    wheels: HashMap<Command, Entity<ColorWheel>>,
    /// Effect to restore when the backlight is switched back on.
    last_effect: HashMap<Command, u32>,
    _subscriptions: Vec<Subscription>,
}

/// One-click colours (QMK hue, saturation).
pub const PRESETS: [(&str, u8, u8); 8] = [
    ("Cyan", 128, 255),
    ("Crimson", 248, 235),
    ("Amber", 25, 255),
    ("Lime", 70, 255),
    ("Violet", 195, 230),
    ("Rose", 232, 170),
    ("Ocean", 160, 255),
    ("White", 0, 0),
];

/// Short descriptions for common QMK effect names.
fn effect_blurb(name: &str) -> Option<&'static str> {
    let n = name.to_lowercase();
    Some(match n.as_str() {
        "none" | "off" | "all off" => "Lights off",
        "solid color" | "solid" | "static" => "Single static colour",
        "breathing" => "Gentle fade pulse",
        "band spiral val" | "band val" | "band sat" | "band spiral sat" => {
            "Brightness band sweeps round"
        }
        "cycle all" => "Whole board cycles hues",
        "cycle left right" => "Rainbow sweeps sideways",
        "cycle up down" => "Rainbow sweeps vertically",
        "rainbow moving chevron" => "Chevron rainbow wave",
        "cycle out in" | "cycle out in dual" => "Rainbow rings from the centre",
        "cycle pinwheel" => "Spinning rainbow pinwheel",
        "cycle spiral" => "Spiralling rainbow",
        "dual beacon" | "rainbow beacon" => "Rotating beacon of colour",
        "rainbow pinwheels" => "Twin rainbow pinwheels",
        "raindrops" | "jellybean raindrops" => "Random colour droplets",
        "pixel rain" | "pixel fractal" | "pixel flow" => "Random pixels light up",
        "typing heatmap" => "Keys warm up as you type",
        "digital rain" => "Falling code rain",
        "reactive simple" | "solid reactive simple" => "Keys light when pressed",
        "reactive multiwide" | "reactive multinexus" | "reactive wide" | "reactive nexus" => {
            "Glow spreads from presses"
        }
        "splash" | "solid splash" | "multisplash" | "solid multisplash" => {
            "Ripples from each press"
        }
        "per key rgb" => "Your own colour on each key",
        "mix pgb" | "mix rgb" | "mixed rgb" => "Different effects per region",
        "gradient up down" | "gradient left right" => "Smooth colour gradient",
        "hue breathing" | "hue pendulum" | "hue wave" => "Hue drifts back and forth",
        "starlight" | "starlight dual hue" | "starlight dual sat" => "Twinkling stars",
        "riverflow" => "Flowing river of light",
        _ => return None,
    })
}

fn number(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0u32, |acc, b| (acc << 8) | *b as u32)
}

fn slider_value(v: &SliderValue) -> f32 {
    match v {
        SliderValue::Single(x) => *x,
        SliderValue::Range(_, b) => *b,
    }
}

/// What the keyboard's LEDs are showing, roughly, for tinting the keyboard view.
#[derive(Clone, Copy)]
pub enum LedPreview {
    Off,
    Solid(Hsla),
    /// Keychron per-key colours.
    PerKey,
    /// A rainbow effect: hue follows the key's position.
    Rainbow {
        s: u8,
        v: u8,
    },
}

/// The controls that make up the main lighting channel.
#[derive(Default, Clone)]
struct Studio {
    brightness: Option<Control>,
    effect: Option<Control>,
    speed: Option<Control>,
    color: Option<Control>,
}

impl Studio {
    fn find(controls: &[Control]) -> Self {
        let tok = |c: &Control| {
            c.command
                .as_ref()
                .map(|c| c.token.clone())
                .unwrap_or_default()
        };
        let effect = controls
            .iter()
            .find(|c| matches!(c.kind, ControlKind::Dropdown(_)) && tok(c).ends_with("_effect"))
            .cloned();
        let channel = effect
            .as_ref()
            .and_then(|e| e.command.as_ref())
            .map(|c| c.channel);
        let same =
            |c: &Control| channel.is_none() || c.command.as_ref().map(|c| c.channel) == channel;
        Self {
            brightness: controls
                .iter()
                .find(|c| {
                    matches!(c.kind, ControlKind::Range { .. })
                        && tok(c).ends_with("_brightness")
                        && same(c)
                })
                .cloned(),
            speed: controls
                .iter()
                .find(|c| {
                    matches!(c.kind, ControlKind::Range { .. })
                        && tok(c).ends_with("_speed")
                        && same(c)
                })
                .cloned(),
            color: controls
                .iter()
                .find(|c| matches!(c.kind, ControlKind::Color) && same(c))
                .cloned(),
            effect,
        }
    }

    fn uses(&self, c: &Control) -> bool {
        c.command.is_some()
            && [&self.brightness, &self.effect, &self.speed, &self.color]
                .iter()
                .any(|s| s.as_ref().and_then(|s| s.command.as_ref()) == c.command.as_ref())
    }

    fn is_empty(&self) -> bool {
        self.brightness.is_none() && self.effect.is_none() && self.color.is_none()
    }
}

impl KeyLab {
    fn menu_number(&self, cmd: &Command) -> u32 {
        self.conn
            .as_ref()
            .and_then(|c| c.menu_values.get(cmd))
            .map(|v| number(v))
            .unwrap_or(0)
    }

    fn menu_token_values(&self) -> HashMap<String, u32> {
        self.conn
            .as_ref()
            .map(|c| {
                c.menu_values
                    .iter()
                    .map(|(cmd, v)| (cmd.token.clone(), number(v)))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Sends a menu value; `save` also commits the channel to EEPROM.
    pub(super) fn set_menu_value(
        &mut self,
        cmd: &Command,
        data: Vec<u8>,
        save: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(conn) = self.conn.as_mut() else {
            return;
        };
        conn.menu_values.insert(cmd.clone(), data.clone());
        let (set_cmd, channel) = (cmd.clone(), cmd.channel);
        conn.device.fire("set lighting value", move |api| {
            device::set_custom_value(api, &set_cmd, &data)
        });
        if save {
            conn.device
                .fire("save lighting", move |api| api.save_custom_menu(channel));
        }
        cx.notify();
    }

    fn save_channel(&mut self, channel: u8) {
        if let Some(conn) = &self.conn {
            conn.device
                .fire("save lighting", move |api| api.save_custom_menu(channel));
        }
    }

    fn all_controls(&self) -> Vec<Control> {
        self.conn
            .as_ref()
            .map(|c| {
                c.def
                    .menus
                    .iter()
                    .flat_map(|m| m.controls().cloned())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Creates slider and colour-wheel entities for the connected keyboard's menus.
    pub fn rebuild_lighting(&mut self, cx: &mut Context<Self>) {
        let mut controls = LightingControls::default();
        if self.conn.is_none() {
            self.lighting = controls;
            return;
        }
        let all = self.all_controls();
        let brightness_cmd = Studio::find(&all).brightness.and_then(|c| c.command);
        let brightness = brightness_cmd
            .as_ref()
            .map(|c| self.menu_number(c).min(255) as u8)
            .unwrap_or(255);
        for control in all {
            let Some(cmd) = control.command.clone() else {
                continue;
            };
            let current = self
                .conn
                .as_ref()
                .unwrap()
                .menu_values
                .get(&cmd)
                .cloned()
                .unwrap_or_default();
            match &control.kind {
                ControlKind::Range { min, max, .. } => {
                    let slider = cx.new(|_| {
                        SliderState::new()
                            .min(*min as f32)
                            .max(*max as f32)
                            .step(1.0)
                            .default_value(number(&current).clamp(*min, *max) as f32)
                    });
                    let c = control.clone();
                    let is_brightness = Some(&cmd) == brightness_cmd.as_ref();
                    controls._subscriptions.push(cx.subscribe(
                        &slider,
                        move |this, _, ev: &SliderEvent, cx| {
                            let cmd = c.command.clone().unwrap();
                            match ev {
                                SliderEvent::Change(v) => {
                                    let n = slider_value(v).round() as u32;
                                    if this.menu_number(&cmd) != n {
                                        this.set_menu_value(&cmd, c.encode(n), false, cx);
                                        if is_brightness {
                                            let wheels: Vec<_> =
                                                this.lighting.wheels.values().cloned().collect();
                                            for w in wheels {
                                                w.update(cx, |w, cx| {
                                                    w.set_value(n.min(255) as u8, cx)
                                                });
                                            }
                                        }
                                    }
                                }
                                SliderEvent::Release(_) => this.save_channel(cmd.channel),
                            }
                        },
                    ));
                    controls.ranges.insert(cmd, slider);
                }
                ControlKind::Color => {
                    let (h, s) = (
                        current.first().copied().unwrap_or(0),
                        current.get(1).copied().unwrap_or(255),
                    );
                    let wheel = cx.new(|_| ColorWheel::new(h, s, brightness));
                    let cmd2 = cmd.clone();
                    controls._subscriptions.push(cx.subscribe(
                        &wheel,
                        move |this, _, ev: &ColorWheelEvent, cx| match *ev {
                            ColorWheelEvent::Change { h, s } => {
                                this.set_menu_value(&cmd2, vec![h, s], false, cx)
                            }
                            ColorWheelEvent::Release { h, s } => {
                                this.set_menu_value(&cmd2, vec![h, s], true, cx)
                            }
                        },
                    ));
                    controls.wheels.insert(cmd, wheel);
                }
                _ => {}
            }
        }
        self.lighting = controls;
        self.rebuild_perkey(cx);
    }

    fn set_color(&mut self, cmd: &Command, h: u8, s: u8, cx: &mut Context<Self>) {
        self.set_menu_value(cmd, vec![h, s], true, cx);
        if let Some(w) = self.lighting.wheels.get(cmd).cloned() {
            w.update(cx, |w, cx| w.set(h, s, cx));
        }
    }

    /// What the keyboard's LEDs are (roughly) showing.
    pub fn led_preview(&self) -> LedPreview {
        let Some(conn) = &self.conn else {
            return LedPreview::Off;
        };
        if conn.protocol() < 11 || conn.menu_values.is_empty() {
            return LedPreview::Off;
        }
        if self.per_key_active() {
            return LedPreview::PerKey;
        }
        let studio = Studio::find(&self.all_controls());
        if studio.is_empty() {
            return LedPreview::Off;
        }
        let get = |c: &Option<Control>| {
            c.as_ref()
                .and_then(|c| c.command.as_ref())
                .map(|c| self.menu_number(c))
        };
        let brightness = get(&studio.brightness).unwrap_or(255);
        let effect = get(&studio.effect).unwrap_or(1);
        let effect_name = studio
            .effect
            .as_ref()
            .and_then(|e| match &e.kind {
                ControlKind::Dropdown(options) => options
                    .iter()
                    .find(|(_, v)| *v == effect)
                    .map(|(l, _)| l.to_lowercase()),
                _ => None,
            })
            .unwrap_or_default();
        let hs = studio
            .color
            .as_ref()
            .and_then(|c| c.command.as_ref())
            .and_then(|c| self.conn.as_ref()?.menu_values.get(c).cloned())
            .filter(|v| v.len() >= 2)
            .map(|v| (v[0], v[1]))
            .unwrap_or((0, 0));
        if effect == 0 || brightness == 0 {
            return LedPreview::Off;
        }
        let v = brightness.clamp(90, 255) as u8;
        let rainbow = ["cycle", "rainbow", "pinwheel"]
            .iter()
            .any(|w| effect_name.contains(w))
            || (effect_name.contains("spiral") && !effect_name.contains("band"));
        if rainbow {
            return LedPreview::Rainbow {
                s: hs.1.max(200),
                v,
            };
        }
        let mut c = qmk_hsv(hs.0, hs.1, v);
        c.l = c.l.max(0.3);
        LedPreview::Solid(c)
    }

    /// Whether the per-key effect is selected (so the preview shows per-key colours).
    pub fn per_key_active(&self) -> bool {
        let Some((control, value)) = self.per_key_effect() else {
            return false;
        };
        control.command.as_ref().map(|c| self.menu_number(c)) == Some(value)
    }

    fn render_studio(&mut self, studio: &Studio, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let values = self.menu_token_values();
        let num = |c: &Option<Control>| {
            c.as_ref()
                .and_then(|c| c.command.as_ref())
                .map(|c| self.menu_number(c))
        };
        let effect_value = num(&studio.effect).unwrap_or(1);

        // LED on/off: effect 0 means off.
        let power = studio.effect.clone().map(|effect| {
            let cmd = effect.command.clone().unwrap();
            let on = effect_value != 0;
            let last = self.lighting.last_effect.get(&cmd).copied().unwrap_or(1);
            Switch::new("led-power").checked(on).on_click(cx.listener(
                move |this, on: &bool, _, cx| {
                    let current = this.menu_number(&cmd);
                    if *on {
                        this.set_menu_value(&cmd, effect.encode(last.max(1)), true, cx);
                    } else {
                        this.lighting.last_effect.insert(cmd.clone(), current);
                        this.set_menu_value(&cmd, effect.encode(0), true, cx);
                    }
                },
            ))
        });

        // Colour column.
        let mut color_col = style::inset(cx).w(px(390.)).flex_shrink_0().gap_4();
        if let Some(color) = &studio.color {
            let cmd = color.command.clone().unwrap();
            let hs = self
                .conn
                .as_ref()
                .and_then(|c| c.menu_values.get(&cmd).cloned())
                .unwrap_or_else(|| vec![0, 255]);
            let (h, s) = (
                hs.first().copied().unwrap_or(0),
                hs.get(1).copied().unwrap_or(0),
            );
            let v = num(&studio.brightness).unwrap_or(255).min(255);
            let shown = menu::visible(&color.show_if, &values);
            color_col = color_col.child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(style::eyebrow("Color spectrum", cx))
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
                            .child(div().size(px(12.)).rounded_full().bg(qmk_hsv(h, s, 255)))
                            .child(
                                div()
                                    .text_sm()
                                    .font_family(style::MONO)
                                    .child(color_wheel::hex(h, s, 255)),
                            ),
                    ),
            );
            let wheel = self.lighting.wheels.get(&cmd).cloned();
            let val_slider = studio
                .brightness
                .as_ref()
                .and_then(|b| b.command.as_ref())
                .and_then(|c| self.lighting.ranges.get(c))
                .cloned();
            color_col = color_col.child(
                h_flex()
                    .gap_5()
                    .items_center()
                    .justify_center()
                    .relative()
                    .children(wheel)
                    .when_some(val_slider, |el, slider| {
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
                                        .child(format!("{}%", (v * 100 + 127) / 255)),
                                ),
                        )
                    })
                    .when(!shown, |el| {
                        el.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_lg()
                                .bg(theme.group_box.opacity(0.8))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(theme.muted_foreground)
                                        .child("This effect chooses its own colours"),
                                ),
                        )
                    }),
            );
            // Preset colour dots.
            let mut presets = h_flex().gap_2().justify_center();
            for (i, (name, ph, ps)) in PRESETS.into_iter().enumerate() {
                let cmd = cmd.clone();
                let active = (h, s) == (ph, ps);
                presets = presets.child(
                    div()
                        .id(("preset", i))
                        .size(px(26.))
                        .rounded_full()
                        .border_2()
                        .border_color(if active {
                            theme.foreground
                        } else {
                            theme.border
                        })
                        .bg(qmk_hsv(ph, ps, 255))
                        .cursor_pointer()
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(name).build(window, cx)
                        })
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.set_color(&cmd, ph, ps, cx)),
                        ),
                );
            }
            color_col = color_col.child(presets);
        } else if let Some(b) = &studio.brightness
            && let Some(slider) = b
                .command
                .as_ref()
                .and_then(|c| self.lighting.ranges.get(c))
                .cloned()
        {
            let pct = num(&studio.brightness).unwrap_or(0) * 100 / 255;
            color_col = color_col.child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .justify_between()
                            .child(div().text_sm().child("Brightness"))
                            .child(
                                div()
                                    .text_sm()
                                    .font_family(style::MONO)
                                    .text_color(theme.primary)
                                    .child(format!("{pct}%")),
                            ),
                    )
                    .child(Slider::new(&slider)),
            );
        }
        if let Some(speed) = &studio.speed
            && menu::visible(&speed.show_if, &values)
            && let Some(slider) = speed
                .command
                .as_ref()
                .and_then(|c| self.lighting.ranges.get(c))
                .cloned()
        {
            let pct = num(&studio.speed).unwrap_or(0) * 100 / 255;
            color_col = color_col.child(
                v_flex()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        h_flex()
                            .justify_between()
                            .child(div().text_sm().child("Effect speed"))
                            .child(
                                div()
                                    .text_sm()
                                    .font_family(style::MONO)
                                    .text_color(theme.primary)
                                    .child(format!("{pct}%")),
                            ),
                    )
                    .child(Slider::new(&slider)),
            );
        }

        // Effect column.
        let mut effects = div().grid().grid_cols(3).gap_2();
        let mut effect_count = 0;
        if let Some(effect) = &studio.effect
            && let ControlKind::Dropdown(options) = &effect.kind
        {
            effect_count = options.len();
            for (i, (label, value)) in options.iter().enumerate() {
                let value = *value;
                let e = effect.clone();
                effects = effects.child(
                    style::tile(
                        ("effect", i),
                        label.clone(),
                        effect_blurb(label).map(SharedString::from),
                        effect_value == value,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let cmd = e.command.clone().unwrap();
                        this.set_menu_value(&cmd, e.encode(value), true, cx);
                    })),
                );
            }
        }
        let effect_col = style::inset(cx)
            .flex_1()
            .min_w_0()
            .child(
                h_flex()
                    .justify_between()
                    .child(style::eyebrow("Lighting effect mode", cx))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("{effect_count} effects")),
                    ),
            )
            .child(
                div()
                    .id("effects-scroll")
                    .max_h(px(470.))
                    .overflow_y_scroll()
                    .child(effects),
            );

        style::card(cx)
            .child(
                style::header(
                    "RGB Lighting Studio",
                    Some("Pick a colour on the wheel, set brightness and speed, and choose an animation."),
                    cx,
                )
                .when_some(power, |el, sw| {
                    el.child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .px_3()
                            .py_2()
                            .rounded_lg()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.background.opacity(0.55))
                            .child(div().text_sm().child("LED backlight"))
                            .child(sw),
                    )
                }),
            )
            .child(h_flex().gap_5().items_start().child(color_col).child(effect_col))
            .into_any_element()
    }

    fn render_control(
        &self,
        control: &Control,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let row = style::setting_row(control.label.clone(), None, cx);
        let Some(cmd) = control.command.clone() else {
            return row.into_any_element();
        };
        let value = self.menu_number(&cmd);
        let body: AnyElement = match &control.kind {
            ControlKind::Range { unit, .. } => match self.lighting.ranges.get(&cmd) {
                Some(slider) => h_flex()
                    .w(px(360.))
                    .gap_3()
                    .items_center()
                    .child(div().flex_1().child(Slider::new(slider)))
                    .child(
                        div()
                            .w(px(56.))
                            .text_right()
                            .text_sm()
                            .font_family(style::MONO)
                            .text_color(theme.primary)
                            .child(format!("{value}{}", unit.clone().unwrap_or_default())),
                    )
                    .into_any_element(),
                None => div().into_any_element(),
            },
            ControlKind::Dropdown(options) => {
                let mut grid = style::segmented(cx).flex_wrap().max_w(px(640.));
                for (oi, (label, v)) in options.iter().enumerate() {
                    let v = *v;
                    let c = control.clone();
                    let mut seg =
                        style::segment(("opt", index * 1000 + oi), label.clone(), value == v, cx);
                    if value != v {
                        seg = seg.on_click(cx.listener(move |this, _, _, cx| {
                            let cmd = c.command.clone().unwrap();
                            this.set_menu_value(&cmd, c.encode(v), true, cx);
                        }));
                    }
                    grid = grid.child(seg);
                }
                grid.into_any_element()
            }
            ControlKind::Toggle { off, on } => {
                let current = self
                    .conn
                    .as_ref()
                    .and_then(|c| c.menu_values.get(&cmd).cloned())
                    .unwrap_or_default();
                let checked = &current == on;
                let (off, on) = (off.clone(), on.clone());
                Switch::new(("toggle", index))
                    .checked(checked)
                    .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                        let data = if *checked { on.clone() } else { off.clone() };
                        this.set_menu_value(&cmd, data, true, cx);
                    }))
                    .into_any_element()
            }
            ControlKind::Color => self
                .lighting
                .wheels
                .get(&cmd)
                .map(|w| w.clone().into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
            ControlKind::Button { value } => {
                let v = *value;
                gpui_kit::component::button::Button::new(("btn", index))
                    .label(control.label.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_menu_value(&cmd, vec![v], true, cx)
                    }))
                    .into_any_element()
            }
            ControlKind::Keycode | ControlKind::Text => div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child("Not supported yet")
                .into_any_element(),
        };
        row.child(body).into_any_element()
    }

    pub fn render_lighting(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let conn = self.conn.as_ref().unwrap();
        let menus = conn.def.menus.clone();
        let protocol = conn.protocol();
        let values = self.menu_token_values();
        let studio = Studio::find(&self.all_controls());

        let mut page = v_flex().gap_5();
        if menus.is_empty() {
            return page
                .child(style::card(cx).child(style::header(
                    "Lighting",
                    Some("This keyboard's definition has no lighting controls."),
                    cx,
                )))
                .into_any_element();
        }
        if protocol < 11 {
            let msg = format!(
                "This firmware speaks VIA protocol {protocol}; lighting control needs protocol 11 or newer. Update the keyboard's firmware to adjust lighting here."
            );
            return page
                .child(style::card(cx).child(style::header("Lighting", Some(&msg), cx)))
                .into_any_element();
        }

        // Per-key mode swaps the studio for the per-key painter.
        let perkey = if self.per_key_active() {
            self.render_perkey(cx)
        } else {
            None
        };
        if let Some(perkey) = perkey {
            page = page.child(perkey);
        } else if !studio.is_empty() {
            page = page.child(self.render_studio(&studio, cx));
        }

        // Anything the studio doesn't cover, grouped by section.
        let mut index = 0usize;
        for m in &menus {
            for section in &m.sections {
                if !menu::visible(&section.show_if, &values) {
                    continue;
                }
                let controls: Vec<Control> = section
                    .controls
                    .iter()
                    .filter(|c| !studio.uses(c) && menu::visible(&c.show_if, &values))
                    .cloned()
                    .collect();
                if controls.is_empty() {
                    continue;
                }
                let rows: Vec<AnyElement> = controls
                    .iter()
                    .map(|c| {
                        index += 1;
                        self.render_control(c, index, cx)
                    })
                    .collect();
                let title = if m.label.is_empty() || m.label == section.label {
                    section.label.clone()
                } else {
                    format!("{} · {}", m.label, section.label)
                };
                page = page.child(
                    style::card(cx)
                        .child(style::header(title, None, cx))
                        .children(rows),
                );
            }
        }
        page.child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("Changes apply instantly and are saved to the keyboard."),
        )
        .into_any_element()
    }
}
