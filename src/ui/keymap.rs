//! Keymap editor: layer switcher, keyboard, selected-key details and the keycode picker.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::TabBar;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
#[allow(unused_imports)]
use gpui_kit::component::{Disableable as _, StyledExt as _};
#[allow(unused_imports)]
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{HISTORY_LIMIT, KeyEdit, KeyLab, Selection, Tab, style};
use crate::via::keycodes;

/// Width of one keycode tile in the picker.
/// `KC_TRNS`: falls through to the next active layer down.
const KC_TRNS: u16 = 0x0001;
/// `MO(0)` to `MO(31)`: layer on while held.
const MO_RANGE: std::ops::RangeInclusive<u16> = 0x5220..=0x523F;

const TILE_W: f32 = 92.0;

impl KeyLab {
    /// Selects a key, or deselects it when it is already selected.
    pub fn toggle_selection(
        &mut self,
        sel: Selection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selection = if self.selection == Some(sel) {
            None
        } else {
            Some(sel)
        };
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Stores `code` for a key or knob position and writes it to the keyboard.
    fn write_code(&mut self, layer: u8, sel: Selection, code: u16) {
        let Some(conn) = self.conn.as_mut() else {
            return;
        };
        match sel {
            Selection::Key { row, col } => {
                let cols = conn.def.matrix.cols as usize;
                if let Some(slot) = conn
                    .keymap
                    .get_mut(layer as usize)
                    .and_then(|l| l.get_mut(row as usize * cols + col as usize))
                {
                    *slot = code;
                }
                conn.device.fire("set key", move |api| {
                    api.set_key(layer, row, col, code).map(|_| ())
                });
            }
            Selection::Encoder { id, clockwise } => {
                if let Some(map) = conn.encoders.get_mut(layer as usize) {
                    map.insert((id, clockwise), code);
                }
                conn.device.fire("set encoder", move |api| {
                    api.set_encoder_value(layer, id, clockwise, code)
                });
            }
        }
    }

    /// Records one undoable action and forgets anything that was undone.
    pub fn push_history(&mut self, edits: Vec<KeyEdit>) {
        if edits.is_empty() {
            return;
        }
        self.undo_stack.push(edits);
        if self.undo_stack.len() > HISTORY_LIMIT {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    /// Assigns `code` to the selection and writes it to the keyboard. With auto-advance on,
    /// the next key is selected afterwards.
    pub fn assign(&mut self, code: u16, cx: &mut Context<Self>) {
        let layer = self.layer;
        let Some(sel) = self.selection else { return };
        let Some(before) = self.selection_code() else {
            return;
        };
        if before != code {
            self.write_code(layer, sel, code);
            self.push_history(vec![KeyEdit {
                layer,
                sel,
                before,
                after: code,
            }]);
        }
        if self.prefs.auto_advance {
            self.selection = self.next_selection(sel);
        }
        cx.notify();
    }

    /// Short "R2C3 → KC_A" description of an edit for the status bar.
    fn describe_edits(&self, edits: &[KeyEdit], undo: bool) -> String {
        let custom = self
            .conn
            .as_ref()
            .map(|c| c.def.custom_keycodes.clone())
            .unwrap_or_default();
        match edits {
            [e] => {
                let place = match e.sel {
                    Selection::Key { row, col } => format!("R{row}C{col}"),
                    Selection::Encoder { id, clockwise } => {
                        format!(
                            "knob {id} {}",
                            if clockwise {
                                "clockwise"
                            } else {
                                "counter-clockwise"
                            }
                        )
                    }
                };
                let code = if undo { e.before } else { e.after };
                format!(
                    "layer {} {place} → {}",
                    e.layer,
                    keycodes::code_name(code, &custom)
                )
            }
            many => format!("{} keys", many.len()),
        }
    }

    /// Shows the key an undo/redo touched, so the change is visible.
    fn reveal_edits(&mut self, edits: &[KeyEdit]) {
        if let Some(last) = edits.last() {
            self.layer = last.layer;
            self.selection = (edits.len() == 1).then_some(last.sel);
        }
    }

    /// Whether Ctrl+Z / Ctrl+Y should act on the keymap right now.
    fn history_active(&self) -> bool {
        self.tab == Tab::Keymap
            && self.conn.is_some()
            && self.recorder.is_none()
            && self.snap_capture.is_none()
    }

    pub fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.history_active() {
            cx.propagate();
            return;
        }
        let Some(edits) = self.undo_stack.pop() else {
            self.status = "Nothing to undo".into();
            cx.notify();
            return;
        };
        for e in edits.iter().rev() {
            self.write_code(e.layer, e.sel, e.before);
        }
        let what = self.describe_edits(&edits, true);
        self.reveal_edits(&edits);
        self.redo_stack.push(edits);
        self.status = format!("Undid: {what}").into();
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.history_active() {
            cx.propagate();
            return;
        }
        let Some(edits) = self.redo_stack.pop() else {
            self.status = "Nothing to redo".into();
            cx.notify();
            return;
        };
        for e in &edits {
            self.write_code(e.layer, e.sel, e.after);
        }
        let what = self.describe_edits(&edits, false);
        self.reveal_edits(&edits);
        self.undo_stack.push(edits);
        self.status = format!("Redid: {what}").into();
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn set_auto_advance(&mut self, on: bool, cx: &mut Context<Self>) {
        self.prefs.auto_advance = on;
        self.prefs.save();
        cx.notify();
    }

    /// Undo / redo buttons and the auto-advance switch, shown above the editor.
    fn render_keymap_toolbar(&mut self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let (undo_n, redo_n) = (self.undo_stack.len(), self.redo_stack.len());
        h_flex()
            .gap_3()
            .items_center()
            .justify_between()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Button::new("keymap-undo")
                            .icon(IconName::Undo2)
                            .label("Undo")
                            .small()
                            .outline()
                            .disabled(undo_n == 0)
                            .tooltip("Undo the last key change (Ctrl+Z)")
                            .on_click(cx.listener(|this, _, window, cx| this.undo(window, cx))),
                    )
                    .child(
                        Button::new("keymap-redo")
                            .icon(IconName::Redo2)
                            .label("Redo")
                            .small()
                            .outline()
                            .disabled(redo_n == 0)
                            .tooltip("Redo (Ctrl+Y)")
                            .on_click(cx.listener(|this, _, window, cx| this.redo(window, cx))),
                    )
                    .when(undo_n > 0, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format!(
                                    "{undo_n} change{} this session",
                                    if undo_n == 1 { "" } else { "s" }
                                )),
                        )
                    }),
            )
            .child(
                Switch::new("auto-advance")
                    .checked(self.prefs.auto_advance)
                    .label("Auto-advance to next key")
                    .tooltip("After you pick a keycode, select the next key automatically")
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.set_auto_advance(*checked, cx)
                    })),
            )
    }

    /// The next key in reading order (top-to-bottom, left-to-right), like VIA.
    fn next_selection(&self, sel: Selection) -> Option<Selection> {
        let Selection::Key { row, col } = sel else {
            return Some(sel);
        };
        let conn = self.conn.as_ref()?;
        let mut keys: Vec<_> = conn
            .def
            .visible_keys(&conn.layout_choices)
            .filter_map(|k| k.matrix.map(|m| (k.y, k.x, m)))
            .collect();
        keys.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let pos = keys.iter().position(|k| k.2 == (row, col))?;
        keys.get(pos + 1)
            .map(|k| Selection::Key {
                row: k.2.0,
                col: k.2.1,
            })
            .or(Some(sel))
    }

    pub fn assign_from_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conn) = &self.conn else { return };
        if self.selection.is_none() {
            self.error("Select a key on the keyboard first", window, cx);
            return;
        }
        match keycodes::parse(text, &conn.def.custom_keycodes) {
            Some(code) => {
                self.assign(code, cx);
                self.any_input
                    .update(cx, |input, cx| input.set_value("", window, cx));
            }
            None => self.error(
                format!("'{text}' is not a keycode I understand"),
                window,
                cx,
            ),
        }
    }

    pub fn selection_code(&self) -> Option<u16> {
        let conn = self.conn.as_ref()?;
        Some(match self.selection? {
            Selection::Key { row, col } => conn.keycode(self.layer, row, col),
            Selection::Encoder { id, clockwise } => conn.encoder_keycode(self.layer, id, clockwise),
        })
    }

    fn on_keymap_key_down(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.key == "escape" && self.selection.is_some() {
            self.selection = None;
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// Records the keyboard's base layer. The first reading after connecting also opens
    /// that layer, so the editor starts on the layer you type on.
    pub fn set_default_layer(&mut self, layer: u8, cx: &mut Context<Self>) {
        let count = self.conn.as_ref().map_or(0, |c| c.layer_count);
        if layer >= count {
            return;
        }
        if self.follow_default_layer {
            self.follow_default_layer = false;
            if self.layer != layer {
                self.layer = layer;
                self.selection = None;
                cx.notify();
            }
        }
        if self.default_layer != Some(layer) {
            self.default_layer = Some(layer);
            cx.notify();
        }
    }

    /// The layer the keyboard is typing on right now: its base layer, or the layer a held
    /// `MO()` key (such as Fn) turns on.
    pub fn live_layer(&self) -> Option<u8> {
        let conn = self.conn.as_ref()?;
        let base = match (self.default_layer, &conn.keychron) {
            (Some(layer), _) => layer,
            // Other boards almost always type on layer 0.
            (None, None) => 0,
            // Keychron board whose base layer isn't known (yet).
            (None, Some(_)) => return None,
        };
        let count = conn.layer_count.min(32);
        let cols = conn.def.matrix.cols as usize;
        let mut on = 1u32 << base;
        // Held MO() keys can turn on layers that hold more MO() keys, so repeat until stable.
        for _ in 0..count {
            let mut next = on;
            for (i, _) in self.tester_pressed.iter().enumerate().filter(|(_, p)| **p) {
                let (row, col) = ((i / cols) as u8, (i % cols) as u8);
                let code = (0..count)
                    .rev()
                    .filter(|l| on & (1 << l) != 0)
                    .map(|l| conn.keycode(l, row, col))
                    .find(|&c| c != KC_TRNS);
                if let Some(code) = code
                    && MO_RANGE.contains(&code)
                    && ((code & 0x1F) as u8) < count
                {
                    next |= 1 << (code & 0x1F);
                }
            }
            if next == on {
                break;
            }
            on = next;
        }
        Some((31 - on.leading_zeros()) as u8)
    }

    /// Mac / Win pairs of (normal, function) layers on 4-layer Keychron boards.
    fn layer_groups(&self) -> Option<[(&'static str, u8); 2]> {
        let conn = self.conn.as_ref()?;
        (conn.keychron.is_some() && conn.layer_count == 4).then_some([("Mac", 0), ("Win", 2)])
    }

    fn show_layer(&mut self, layer: u8, cx: &mut Context<Self>) {
        self.follow_default_layer = false;
        if self.layer != layer {
            self.layer = layer;
            cx.notify();
        }
    }

    /// Layer picker shown above the keyboard. The highlighted segment is the layer being
    /// edited; an ACTIVE tag marks the layer the keyboard is typing on.
    pub fn render_layer_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let layer_count = self.conn.as_ref().map(|c| c.layer_count).unwrap_or(0);
        let live = self.live_layer();
        let theme = cx.theme().clone();
        let caption = |text: &'static str| {
            div()
                .px_2()
                .text_xs()
                .font_semibold()
                .text_color(theme.muted_foreground)
                .child(text)
        };

        if let Some(groups) = self.layer_groups() {
            let (group_base, fn_offset) = (self.layer & !1, self.layer & 1);
            let mut os = style::segmented(cx).items_center().child(caption("LAYER"));
            for (name, base) in groups {
                let selected = group_base == base;
                let is_live = live.is_some_and(|l| l & !1 == base);
                let mut seg = style::segment(("layer-group", base as usize), name, selected, cx)
                    .flex()
                    .items_center()
                    .when(is_live, |el| el.child(live_tag(selected, cx)));
                if !selected {
                    seg = seg.on_click(
                        cx.listener(move |this, _, _, cx| this.show_layer(base + fn_offset, cx)),
                    );
                }
                os = os.child(seg);
            }
            let mut kind = style::segmented(cx).items_center();
            for (offset, name) in [(0u8, "Normal"), (1, "Function")] {
                let layer = group_base + offset;
                let selected = fn_offset == offset;
                let mut seg = style::segment(("layer-kind", offset as usize), name, selected, cx)
                    .flex()
                    .items_center()
                    .when(live == Some(layer), |el| el.child(live_tag(selected, cx)));
                if !selected {
                    seg =
                        seg.on_click(cx.listener(move |this, _, _, cx| this.show_layer(layer, cx)));
                }
                kind = kind.child(seg);
            }
            return h_flex()
                .gap_3()
                .items_center()
                .child(os)
                .child(kind)
                .into_any_element();
        }

        let mut bar = style::segmented(cx).items_center().child(caption("LAYER"));
        for l in 0..layer_count {
            let selected = self.layer == l;
            let mut seg = style::segment(("layer", l as usize), format!("Layer {l}"), selected, cx)
                .flex()
                .items_center()
                .when(live == Some(l), |el| el.child(live_tag(selected, cx)));
            if !selected {
                seg = seg.on_click(cx.listener(move |this, _, _, cx| this.show_layer(l, cx)));
            }
            bar = bar.child(seg);
        }
        bar.into_any_element()
    }

    /// The "Selected key" strip: big keycap preview, name, description and actions.
    fn render_selected(&mut self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let conn = self.conn.as_ref().unwrap();
        let custom = conn.def.custom_keycodes.clone();
        let Some((sel, code)) = self.selection.zip(self.selection_code()) else {
            return h_flex()
                .gap_3()
                .items_center()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(Icon::new(IconName::Info).size_4())
                .child("Select a key or the knob above, then pick what it should do. Click it again (or press Esc) to deselect.");
        };
        let place = match sel {
            Selection::Key { row, col } => format!("R{row}C{col}"),
            Selection::Encoder { id, clockwise } => {
                format!(
                    "knob {id} {}",
                    if clockwise {
                        "clockwise"
                    } else {
                        "counter-clockwise"
                    }
                )
            }
        };
        let label = keycodes::label(code, &custom).replace('\n', " ");
        let label = if label.is_empty() {
            "None".to_string()
        } else {
            label
        };
        let name = keycodes::code_name(code, &custom);
        h_flex()
            .gap_4()
            .items_center()
            .child(
                v_flex()
                    .size(px(64.))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.primary)
                    .bg(theme.primary.opacity(0.10))
                    .child(
                        div()
                            .text_sm()
                            .font_bold()
                            .text_center()
                            .child(label.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(9.))
                            .font_family(style::MONO)
                            .text_color(theme.muted_foreground)
                            .child(name.clone()),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().text_base().font_semibold().child("Selected key:"))
                            .child(
                                div()
                                    .text_base()
                                    .font_semibold()
                                    .text_color(theme.primary)
                                    .child(format!("{label} ({place})")),
                            )
                            .child(style::badge(format!("Layer {}", self.layer), false, cx)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(format!("{} ({name})", keycodes::describe(code, &custom))),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("sel-none")
                            .label("Clear key")
                            .small()
                            .outline()
                            .tooltip("Make this key do nothing (KC_NO)")
                            .on_click(cx.listener(|this, _, _, cx| this.assign(0x0000, cx))),
                    )
                    .child(
                        Button::new("sel-trns")
                            .label("Transparent")
                            .small()
                            .outline()
                            .tooltip("Fall through to the layer below (KC_TRNS)")
                            .on_click(cx.listener(|this, _, _, cx| this.assign(0x0001, cx))),
                    )
                    .child(
                        Button::new("sel-done")
                            .icon(IconName::X)
                            .small()
                            .ghost()
                            .tooltip("Deselect (Esc)")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.selection = None;
                                cx.notify();
                            })),
                    ),
            )
    }

    pub fn render_keymap(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let conn = self.conn.as_ref().unwrap();
        let custom = conn.def.custom_keycodes.clone();
        let layer_count = conn.layer_count;
        let macro_count = conn.macro_count;
        let theme = cx.theme().clone();

        let selected = self.render_selected(cx);
        let toolbar = self.render_keymap_toolbar(cx);
        let has_selection = self.selection.is_some();
        let current = self.selection_code();

        // Picker
        let groups = keycodes::picker_groups(layer_count, macro_count, &custom);
        let picker_tab = self.picker_tab.min(groups.len() - 1);
        let filter = self.any_input.read(cx).value().trim().to_string();
        let filtering = !filter.is_empty();
        let needle = filter.to_lowercase();

        let tabs = TabBar::new("picker-tabs")
            .underline()
            .selected_index(if filtering { usize::MAX } else { picker_tab })
            .children(groups.iter().map(|(title, _)| *title))
            .on_click(cx.listener(|this, ix: &usize, window, cx| {
                this.picker_tab = *ix;
                this.any_input
                    .update(cx, |i, cx| i.set_value("", window, cx));
                cx.notify();
            }))
            .suffix(
                div().w(px(260.)).child(
                    Input::new(&self.any_input)
                        .small()
                        .cleanable(true)
                        .prefix(Icon::new(IconName::Search).size_4()),
                ),
            );

        let tile = |code: u16, idx: usize, cx: &mut Context<Self>| {
            let label = keycodes::label(code, &custom).replace('\n', " ");
            let label = if label.is_empty() {
                "None".to_string()
            } else {
                label
            };
            let name = keycodes::code_name(code, &custom);
            let is_current = has_selection && current == Some(code);
            let tip: SharedString = keycodes::describe(code, &custom).into();
            let hover = theme.primary.opacity(0.7);
            v_flex()
                .id(("pick", idx))
                .w(px(TILE_W))
                .h(px(54.))
                .items_center()
                .justify_center()
                .gap_0p5()
                .px_1()
                .rounded_lg()
                .border_1()
                .border_color(if is_current {
                    theme.primary
                } else {
                    theme.border
                })
                .bg(if is_current {
                    theme.primary.opacity(0.10)
                } else {
                    theme.secondary
                })
                .when(!has_selection, |el| el.opacity(0.55))
                .when(has_selection, |el| {
                    el.cursor_pointer()
                        .hover(move |s| s.border_color(hover))
                        .on_click(cx.listener(move |this, _, _, cx| this.assign(code, cx)))
                })
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                })
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .text_sm()
                        .font_semibold()
                        .truncate()
                        .child(label),
                )
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .text_size(px(9.))
                        .font_family(style::MONO)
                        .text_color(theme.muted_foreground)
                        .truncate()
                        .child(name),
                )
        };

        let mut body = v_flex().gap_4();
        if filtering {
            // Search every group; also offer the typed expression itself.
            let mut grid = h_flex().flex_wrap().gap_2();
            let mut count = 0usize;
            if let Some(code) = keycodes::parse(&filter, &custom) {
                grid = grid.child(tile(code, 900_000, cx));
                count += 1;
            }
            let mut seen = std::collections::HashSet::new();
            for (gi, (_, gs)) in groups.iter().enumerate() {
                for (si, group) in gs.iter().enumerate() {
                    for (ci, code) in group.codes.iter().copied().enumerate() {
                        if count >= 120 {
                            break;
                        }
                        let hay = format!(
                            "{} {} {}",
                            keycodes::label(code, &custom),
                            keycodes::code_name(code, &custom),
                            keycodes::describe(code, &custom)
                        )
                        .to_lowercase();
                        if hay.contains(&needle) && seen.insert(code) {
                            grid = grid.child(tile(code, gi * 100_000 + si * 1_000 + ci, cx));
                            count += 1;
                        }
                    }
                }
            }
            body = body.child(if count == 0 {
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "Nothing matches “{filter}”. You can type any QMK expression, e.g. LT(1,KC_SPC) or LCTL(KC_C)."
                    ))
                    .into_any_element()
            } else {
                grid.into_any_element()
            });
        } else {
            for (gi, group) in groups[picker_tab].1.iter().enumerate() {
                if group.codes.is_empty() {
                    continue;
                }
                let mut grid = h_flex().flex_wrap().gap_2();
                for (ci, code) in group.codes.iter().copied().enumerate() {
                    grid = grid.child(tile(code, gi * 10_000 + ci, cx));
                }
                body = body.child(
                    v_flex()
                        .gap_2()
                        .child(style::eyebrow(group.title.clone(), cx))
                        .child(grid),
                );
            }
        }

        let page = v_flex()
            .gap_4()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_keymap_key_down))
            .child(toolbar);

        if !has_selection {
            return page
                .child(
                    style::card(cx)
                .py_10()
                .items_center()
                .gap_2()
                .child(Icon::new(IconName::Keyboard).size_6().text_color(theme.primary))
                .child(div().text_lg().font_semibold().child("Select a key to get started."))
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("Click any key or the knob on the keyboard above, then choose what it should do."),
                ),
                )
                .into_any_element();
        }

        page.child(
            style::card(cx)
                .p_0()
                .gap_0()
                .overflow_hidden()
                .child(
                    div()
                        .p_5()
                        .border_b_1()
                        .border_color(theme.border)
                        .child(selected),
                )
                .child(div().px_5().pt_2().child(tabs))
                .child(div().p_5().child(body)),
        )
        .into_any_element()
    }
}

/// Small "ACTIVE" tag for the layer the keyboard is typing on.
fn live_tag(on_selected: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let (fg, bg) = if on_selected {
        (
            theme.primary_foreground,
            theme.primary_foreground.opacity(0.18),
        )
    } else {
        (theme.success, theme.success.opacity(0.14))
    };
    h_flex()
        .ml_2()
        .gap_1()
        .items_center()
        .px_1p5()
        .rounded_sm()
        .bg(bg)
        .text_color(fg)
        .text_xs()
        .font_semibold()
        .child(
            div()
                .size(px(6.))
                .rounded_full()
                .bg(if on_selected { fg } else { theme.success }),
        )
        .child("ACTIVE")
}
