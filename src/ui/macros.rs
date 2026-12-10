//! Macro editor and recorder.

use std::time::Instant;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
#[allow(unused_imports)]
use gpui_kit::component::{Disableable as _, StyledExt as _};
#[allow(unused_imports)]
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{KeyLab, style};
use crate::via::keycodes;
use crate::via::macros::{self, MacroAction};

/// Captures key presses while recording a macro.
pub struct Recorder {
    actions: Vec<MacroAction>,
    last: Instant,
    mods: Modifiers,
}

type HeldFn = fn(&Modifiers) -> bool;

const MODIFIER_KEYS: [(HeldFn, u8); 4] = [
    (|m| m.control, 0xE0),
    (|m| m.shift, 0xE1),
    (|m| m.alt, 0xE2),
    (|m| m.platform, 0xE3),
];

impl Recorder {
    fn new() -> Self {
        Self {
            actions: Vec::new(),
            last: Instant::now(),
            mods: Modifiers::default(),
        }
    }

    fn push(&mut self, action: MacroAction, with_delay: bool) {
        let now = Instant::now();
        if with_delay && !self.actions.is_empty() {
            let ms = now.duration_since(self.last).as_millis() as u32;
            if ms > 0 {
                self.actions
                    .push(MacroAction::Delay(ms.min(macros::MAX_DELAY_MS)));
            }
        }
        self.last = now;
        self.actions.push(action);
    }
}

impl KeyLab {
    fn current_macro_text(&self, cx: &App) -> String {
        self.macro_editor.read(cx).value().to_string()
    }

    /// Puts macro `macro_index` into the editor (needs a window, so it runs from render).
    fn load_macro_into_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self
            .conn
            .as_ref()
            .and_then(|c| c.macros.get(self.macro_index))
            .map(macros::to_text)
            .unwrap_or_default();
        self.macro_editor
            .update(cx, |e, cx| e.set_value(text, window, cx));
        self.macro_dirty = false;
        self.macro_error = None;
        self.macro_needs_load = false;
    }

    /// Parses the editor into the in-memory macro list. Returns false (and shows why) if invalid.
    pub(super) fn commit_editor(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.macro_dirty {
            return true;
        }
        let text = self.current_macro_text(cx);
        match macros::from_text(&text) {
            Ok(m) => {
                if let Some(conn) = self.conn.as_mut()
                    && let Some(slot) = conn.macros.get_mut(self.macro_index)
                {
                    *slot = m;
                }
                self.macro_error = None;
                true
            }
            Err(e) => {
                self.macro_error = Some(e.to_string().into());
                cx.notify();
                false
            }
        }
    }

    fn select_macro(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index == self.macro_index {
            return;
        }
        self.stop_recording(window, cx);
        if self.macro_dirty {
            // Keep the edit in memory so switching back does not lose it.
            if !self.commit_editor(cx) {
                return;
            }
            self.macros_unsaved = true;
        }
        self.macro_index = index;
        self.load_macro_into_editor(window, cx);
        cx.notify();
    }

    fn save_macros(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_recording(window, cx);
        if !self.commit_editor(cx) {
            return;
        }
        let Some(conn) = &self.conn else { return };
        let bytes = match macros::encode(&conn.macros, conn.protocol()) {
            Ok(b) => b,
            Err(e) => return self.error(e.to_string(), window, cx),
        };
        if bytes.len() > conn.macro_buffer_size {
            return self.error(
                format!(
                    "Macros use {} bytes but the keyboard only has room for {}",
                    bytes.len(),
                    conn.macro_buffer_size
                ),
                window,
                cx,
            );
        }
        let rx = conn.device.run(move |api| api.set_macro_bytes(bytes));
        cx.spawn_in(window, async move |this, cx| {
            let result = rx.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(Ok(())) => {
                    this.macro_dirty = false;
                    this.macros_unsaved = false;
                    this.toast("Macros saved to the keyboard", window, cx);
                }
                Ok(Err(e)) => this.error(format!("Saving macros failed: {e}"), window, cx),
                Err(_) => this.error("Keyboard disconnected", window, cx),
            });
        })
        .detach();
    }

    fn start_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.recorder = Some(Recorder::new());
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn stop_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut rec) = self.recorder.take() else {
            return;
        };
        // Release anything still held.
        for (held, kc) in MODIFIER_KEYS {
            if held(&rec.mods) {
                rec.push(MacroAction::Up(kc), false);
            }
        }
        let tidy = macros::tidy_recording(rec.actions);
        if !tidy.is_empty() {
            let mut text = self.current_macro_text(cx);
            text.push_str(&macros::to_text(&tidy));
            self.macro_editor
                .update(cx, |e, cx| e.set_value(text, window, cx));
            self.macro_dirty = true;
        }
        cx.notify();
    }

    fn on_record_key_down(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delays = self.record_delays;
        let Some(rec) = self.recorder.as_mut() else {
            return;
        };
        cx.stop_propagation();
        if ev.is_held {
            return;
        }
        if let Some(kc) = keycodes::from_key_name(&ev.keystroke.key) {
            rec.push(MacroAction::Down(kc as u8), delays);
            cx.notify();
        }
    }

    fn on_record_key_up(&mut self, ev: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delays = self.record_delays;
        let Some(rec) = self.recorder.as_mut() else {
            return;
        };
        cx.stop_propagation();
        if let Some(kc) = keycodes::from_key_name(&ev.keystroke.key) {
            rec.push(MacroAction::Up(kc as u8), delays);
            cx.notify();
        }
    }

    fn on_record_modifiers(
        &mut self,
        ev: &ModifiersChangedEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delays = self.record_delays;
        let Some(rec) = self.recorder.as_mut() else {
            return;
        };
        let new = ev.modifiers;
        for (held, kc) in MODIFIER_KEYS {
            match (held(&rec.mods), held(&new)) {
                (false, true) => rec.push(MacroAction::Down(kc), delays),
                (true, false) => rec.push(MacroAction::Up(kc), delays),
                _ => {}
            }
        }
        rec.mods = new;
        cx.notify();
    }

    /// Removes one step from the macro being edited.
    fn remove_step(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(mut steps) = macros::from_text(&self.current_macro_text(cx)) else {
            return;
        };
        if index < steps.len() {
            steps.remove(index);
            let text = macros::to_text(&steps);
            self.macro_editor
                .update(cx, |e, cx| e.set_value(text, window, cx));
            self.macro_dirty = true;
            cx.notify();
        }
    }

    /// Assigns macro `index` to the key selected in the keymap.
    fn bind_macro(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conn) = &self.conn else { return };
        if self.selection.is_none() {
            return self.error("Select a key on the keyboard above first", window, cx);
        }
        if let Some(code) = keycodes::parse(&format!("MACRO{index}"), &conn.def.custom_keycodes) {
            self.assign(code, cx);
            self.toast(format!("M{index} bound to the selected key"), window, cx);
        }
    }

    pub fn render_macros(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        if self.macro_needs_load {
            self.load_macro_into_editor(window, cx);
        }
        let theme = cx.theme().clone();
        let conn = self.conn.as_ref().unwrap();
        if conn.macro_count == 0 {
            return style::card(cx)
                .child(style::header(
                    "Macros",
                    Some("This keyboard's firmware has dynamic macros disabled."),
                    cx,
                ))
                .into_any_element();
        }
        let custom = conn.def.custom_keycodes.clone();

        // Buffer usage, counting the macro being edited.
        let mut all = conn.macros.clone();
        let editing = macros::from_text(&self.current_macro_text(cx));
        if let (Ok(m), Some(slot)) = (&editing, all.get_mut(self.macro_index)) {
            *slot = m.clone();
        }
        let used = macros::encode(&all, conn.protocol())
            .map(|b| b.len())
            .unwrap_or(0);
        let capacity = conn.macro_buffer_size;
        let unsaved = self.macros_unsaved || self.macro_dirty;

        // Macro list.
        let mut list = v_flex().gap_2().w(px(260.)).flex_shrink_0();
        for i in 0..conn.macro_count as usize {
            let steps = all.get(i).map(|m| m.len()).unwrap_or(0);
            let preview = all
                .get(i)
                .map(macros::to_text)
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "Empty".into());
            let active = self.macro_index == i;
            let hover = theme.primary.opacity(0.6);
            list = list.child(
                h_flex()
                    .id(("macro", i))
                    .gap_3()
                    .items_center()
                    .px_3()
                    .py_2p5()
                    .rounded_lg()
                    .border_1()
                    .border_color(if active { theme.primary } else { theme.border })
                    .bg(if active {
                        theme.primary.opacity(0.10)
                    } else {
                        theme.secondary
                    })
                    .cursor_pointer()
                    .hover(move |s| s.border_color(hover))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.select_macro(i, window, cx)),
                    )
                    .child(
                        div()
                            .w(px(30.))
                            .text_sm()
                            .font_family(style::MONO)
                            .font_semibold()
                            .text_color(if active {
                                theme.primary
                            } else {
                                theme.muted_foreground
                            })
                            .child(format!("M{i}")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .truncate()
                            .text_color(if steps == 0 {
                                theme.muted_foreground
                            } else {
                                theme.foreground
                            })
                            .child(preview),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_family(style::MONO)
                            .text_color(theme.muted_foreground)
                            .child(steps.to_string()),
                    ),
            );
        }

        let recording = self.recorder.is_some();
        let live = self
            .recorder
            .as_ref()
            .map(|r| macros::tidy_recording(r.actions.clone()))
            .unwrap_or_default();

        // Step chips for the macro being edited (or the live recording).
        let chip = |i: usize, action: &MacroAction, removable: bool, cx: &mut Context<Self>| {
            let key = |kc: &u8| {
                keycodes::label(*kc as u16, &custom)
                    .replace('\n', " ")
                    .to_uppercase()
            };
            let (text, delay) = match action {
                MacroAction::Tap(kc) => (key(kc), false),
                MacroAction::Down(kc) => (format!("{} ↓", key(kc)), false),
                MacroAction::Up(kc) => (format!("{} ↑", key(kc)), false),
                MacroAction::Delay(ms) => (format!("{ms} ms"), true),
                MacroAction::Text(t) => (format!("“{t}”"), false),
            };
            let color = if delay {
                theme.warning
            } else {
                theme.foreground
            };
            h_flex()
                .gap_2()
                .items_center()
                .pl_2p5()
                .pr(px(if removable { 4. } else { 10. }))
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(if delay {
                    theme.warning.opacity(0.5)
                } else {
                    theme.border
                })
                .bg(if delay {
                    theme.warning.opacity(0.08)
                } else {
                    theme.secondary
                })
                .text_sm()
                .font_family(style::MONO)
                .text_color(color)
                .child(text)
                .when(removable, |el| {
                    el.child(
                        div()
                            .id(("step-x", i))
                            .px_1()
                            .rounded_sm()
                            .text_color(theme.muted_foreground)
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.danger.opacity(0.2)))
                            .child("×")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.remove_step(i, window, cx)
                            })),
                    )
                })
        };
        let mut chips = h_flex().flex_wrap().gap_2().min_h(px(40.)).items_start();
        let steps: Vec<MacroAction> = if recording {
            live.clone()
        } else {
            editing.as_ref().cloned().unwrap_or_default()
        };
        for (i, a) in steps.iter().enumerate() {
            chips = chips.child(chip(i, a, !recording, cx));
        }
        if steps.is_empty() {
            chips = chips.child(div().text_sm().text_color(theme.muted_foreground).child(
                if recording {
                    "Recording… press keys now"
                } else {
                    "No steps yet. Record keystrokes or type below."
                },
            ));
        }

        let index = self.macro_index;
        let can_bind = self.selection.is_some();
        let head = h_flex()
            .gap_3()
            .items_center()
            .child(
                div()
                    .px_2()
                    .py_0p5()
                    .rounded_md()
                    .bg(theme.primary.opacity(0.15))
                    .text_color(theme.primary)
                    .font_family(style::MONO)
                    .font_semibold()
                    .child(format!("M{index}")),
            )
            .child(
                div()
                    .text_base()
                    .font_semibold()
                    .child(format!("Macro {index}")),
            )
            .child(div().flex_1())
            .child(
                Button::new("macro-clear")
                    .label("Clear")
                    .ghost()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.macro_editor
                            .update(cx, |e, cx| e.set_value("", window, cx));
                        this.macro_dirty = true;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("macro-revert")
                    .label("Revert")
                    .icon(IconName::Undo2)
                    .ghost()
                    .small()
                    .disabled(!self.macro_dirty)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.load_macro_into_editor(window, cx)),
                    ),
            );

        let editor = style::inset(cx)
            .flex_1()
            .min_w_0()
            .gap_4()
            .child(head)
            .child(
                v_flex()
                    .gap_2()
                    .when(recording, |el| {
                        el.p_3().rounded_lg().border_1().border_color(theme.danger.opacity(0.6)).bg(theme.danger.opacity(0.06))
                    })
                    .child(chips),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(style::eyebrow("Edit as text", cx))
                    .child(Textarea::new(&self.macro_editor))
                    .when_some(
                        self.macro_error
                            .clone()
                            .or_else(|| editing.as_ref().err().map(|e| SharedString::from(e.to_string()))),
                        |s, err| s.child(div().text_sm().text_color(theme.danger).child(err)),
                    )
                    .child(div().text_xs().text_color(theme.muted_foreground).child(
                        "Plain text is typed as-is · {KC_ENT} taps a key · {KC_LCTL,KC_C} presses a chord · {+KC_LSFT} / {-KC_LSFT} hold / release · {250} waits 250 ms",
                    )),
            )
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
                            .text_xs()
                            .text_color(if used > capacity { theme.danger } else { theme.muted_foreground })
                            .child(format!(
                                "{used} / {capacity} bytes of macro memory{}",
                                if unsaved { " · unsaved changes" } else { "" }
                            )),
                    )
                    .child(
                        Button::new("macro-bind")
                            .label(format!("Bind M{index} to selected key"))
                            .outline()
                            .disabled(!can_bind)
                            .tooltip(if can_bind { "Assign this macro to the selected key" } else { "Select a key on the keyboard above first" })
                            .on_click(cx.listener(move |this, _, window, cx| this.bind_macro(index, window, cx))),
                    )
                    .child(
                        Button::new("macro-save")
                            .label("Save to keyboard")
                            .icon(IconName::Save)
                            .primary()
                            .disabled(!unsaved)
                            .on_click(cx.listener(|this, _, window, cx| this.save_macros(window, cx))),
                    ),
            );

        let record = if recording {
            Button::new("rec-stop")
                .label("Stop recording")
                .danger()
                .on_click(cx.listener(|this, _, window, cx| this.stop_recording(window, cx)))
        } else {
            Button::new("rec-start")
                .label("Record keystrokes")
                .icon(IconName::CircleDot)
                .outline()
                .on_click(cx.listener(|this, _, window, cx| this.start_recording(window, cx)))
        };

        style::card(cx)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_record_key_down))
            .on_key_up(cx.listener(Self::on_record_key_up))
            .on_modifiers_changed(cx.listener(Self::on_record_modifiers))
            .child(
                style::header(
                    "Macro engine",
                    Some("Record keystroke sequences with delays, then bind them to any key."),
                    cx,
                )
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(
                            Switch::new("rec-delays")
                                .checked(self.record_delays)
                                .label("Record delays")
                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                    this.record_delays = *checked;
                                    cx.notify();
                                })),
                        )
                        .child(record),
                ),
            )
            .child(
                h_flex()
                    .gap_5()
                    .items_start()
                    .child(
                        div()
                            .id("macro-list")
                            .max_h(px(560.))
                            .overflow_y_scroll()
                            .child(list),
                    )
                    .child(editor),
            )
            .into_any_element()
    }
}
