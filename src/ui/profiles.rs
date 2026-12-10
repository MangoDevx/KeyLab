//! Profiles: save everything configured on the keyboard under a name, and apply a saved
//! profile (all of it, or only the sections that are ticked) in one click.

use std::collections::BTreeSet;

use anyhow::{Result, anyhow, bail};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
#[allow(unused_imports)]
use gpui_kit::component::{Disableable as _, StyledExt as _};
#[allow(unused_imports)]
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use qmk_via_api::api::KeyboardValue;
use qmk_via_api::{KeyboardApi, MatrixInfo};

use super::{KeyEdit, KeyLab, Selection, Tab, style};
use crate::profiles::{self, EncoderEntry, KeychronSettings, MenuValue, Profile, Sections};
use crate::via::menu::{Command, ControlKind};
use crate::via::{device, keychron, macros};

/// Everything to write to the keyboard for one profile, prepared on the UI thread.
#[derive(Default)]
struct ApplyJob {
    matrix: Option<MatrixInfo>,
    layout_options: Option<u32>,
    keymap: Option<Vec<Vec<u16>>>,
    /// `(layer, encoder id, clockwise, keycode)`
    encoders: Vec<(u8, u8, bool, u16)>,
    macro_bytes: Option<Vec<u8>>,
    menu_values: Vec<(Command, Vec<u8>)>,
    menu_channels: BTreeSet<u8>,
    per_key_mode: Option<u8>,
    per_key_colors: Option<Vec<(u8, [u8; 3])>>,
    debounce: Option<(u8, u8)>,
    nkro: Option<bool>,
    report_rate: Option<u8>,
    snap_click: Vec<(u8, [u8; 3])>,
}

impl ApplyJob {
    /// Runs on the keyboard worker thread.
    fn run(self, api: &KeyboardApi) -> Result<()> {
        let e = |e: qmk_via_api::Error| anyhow!("{e}");
        if let Some(packed) = self.layout_options {
            api.set_keyboard_value(KeyboardValue::LayoutOptions, packed.to_be_bytes().to_vec())
                .map_err(e)?;
        }
        if let (Some(matrix), Some(keymap)) = (self.matrix, self.keymap) {
            api.write_raw_matrix(matrix, keymap).map_err(e)?;
        }
        for (layer, id, clockwise, code) in self.encoders {
            api.set_encoder_value(layer, id, clockwise, code)
                .map_err(e)?;
        }
        if let Some(bytes) = self.macro_bytes {
            api.set_macro_bytes(bytes).map_err(e)?;
        }
        for (cmd, value) in &self.menu_values {
            device::set_custom_value(api, cmd, value).map_err(e)?;
        }
        for channel in self.menu_channels {
            api.save_custom_menu(channel).map_err(e)?;
        }
        if let Some(mode) = self.per_key_mode {
            keychron::set_per_key_mode(api, mode)?;
        }
        if let Some(colors) = &self.per_key_colors {
            keychron::set_per_key_colors(api, colors)?;
        }
        if self.per_key_mode.is_some() || self.per_key_colors.is_some() {
            keychron::save_rgb(api)?;
        }
        if let Some((kind, ms)) = self.debounce {
            keychron::set_debounce(api, kind, ms)?;
        }
        if let Some(on) = self.nkro {
            keychron::set_nkro(api, on)?;
        }
        if let Some(divider) = self.report_rate {
            keychron::set_report_rate(api, divider)?;
        }
        for (slot, pair) in self.snap_click {
            keychron::set_snap_click(api, slot, pair)?;
        }
        Ok(())
    }
}

impl KeyLab {
    /// Re-reads the saved profiles for the connected keyboard.
    pub fn refresh_profiles(&mut self) {
        self.profiles = match &self.conn {
            Some(c) => profiles::list(c.def.vendor_id, c.def.product_id),
            None => Vec::new(),
        };
    }

    /// Captures the keyboard's current state as a profile.
    fn capture_profile(&mut self, name: String, cx: &mut Context<Self>) -> Option<Profile> {
        // Include macro edits that are typed but not yet sent to the keyboard.
        if self.macro_dirty && self.commit_editor(cx) {
            self.macros_unsaved = true;
            self.macro_dirty = false;
        }
        self.snapshot(name)
    }

    /// The keyboard's current state as a profile, without touching the macro editor.
    fn snapshot(&self, name: String) -> Option<Profile> {
        let conn = self.conn.as_ref()?;
        let encoders = conn
            .encoders
            .iter()
            .map(|layer| {
                let mut v: Vec<_> = layer
                    .iter()
                    .map(|(&(id, clockwise), &code)| EncoderEntry {
                        id,
                        clockwise,
                        code,
                    })
                    .collect();
                v.sort_by_key(|e| (e.id, e.clockwise));
                v
            })
            .collect();
        let mut lighting: Vec<_> = conn
            .menu_values
            .iter()
            .map(|(cmd, value)| MenuValue {
                token: cmd.token.clone(),
                channel: cmd.channel,
                value_id: cmd.value_id,
                value: value.clone(),
            })
            .collect();
        lighting.sort_by_key(|m| (m.channel, m.value_id));
        let keychron = conn.keychron.as_ref().map(|k| KeychronSettings {
            debounce: k.debounce,
            nkro: k.nkro.map(|n| n.enabled),
            report_rate: k.report_rate.map(|r| r.0),
            snap_click: k.snap_click.clone(),
            per_key_mode: k.rgb.as_ref().map(|r| r.mode),
            per_key_colors: k.rgb.as_ref().map(|r| r.colors.clone()),
        });
        Some(Profile {
            name,
            vendor_id: conn.def.vendor_id,
            product_id: conn.def.product_id,
            keyboard: conn.def.name.to_string(),
            saved_at: profiles::now(),
            layout_choices: conn.layout_choices.clone(),
            keymap: conn.keymap.clone(),
            encoders,
            macros: conn.macros.iter().map(macros::to_text).collect(),
            lighting,
            keychron,
        })
    }

    /// The saved profile picked in the title bar switcher, if it still exists.
    pub fn active_profile(&self) -> Option<&Profile> {
        let name = self.active_profile.as_deref()?;
        self.profiles
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }

    /// Whether the keyboard has drifted from the active profile since it was applied or saved.
    pub fn active_profile_dirty(&self) -> bool {
        let Some(active) = self.active_profile() else {
            return false;
        };
        self.macro_dirty
            || !self
                .snapshot(String::new())
                .is_some_and(|now| now.same_settings(active))
    }

    /// Marks `name` as the active profile and remembers it for this keyboard.
    fn set_active_profile(&mut self, name: Option<String>) {
        let Some(conn) = &self.conn else { return };
        let key = profiles::keyboard_key(conn.def.vendor_id, conn.def.product_id);
        let changed = match &name {
            Some(n) => self.prefs.active_profiles.insert(key, n.clone()).as_ref() != Some(n),
            None => self.prefs.active_profiles.remove(&key).is_some(),
        };
        self.active_profile = name;
        if changed {
            self.prefs.save();
        }
    }

    /// Picks the active profile after the keyboard is (re)loaded: the one last selected, or
    /// else a saved profile that matches what is on the keyboard.
    pub fn pick_active_profile(&mut self) {
        let Some(conn) = &self.conn else { return };
        let key = profiles::keyboard_key(conn.def.vendor_id, conn.def.product_id);
        let remembered = self
            .prefs
            .active_profiles
            .get(&key)
            .filter(|n| self.profiles.iter().any(|p| p.name.eq_ignore_ascii_case(n)))
            .cloned();
        let matching = || {
            let now = self.snapshot(String::new())?;
            self.profiles
                .iter()
                .find(|p| p.same_settings(&now))
                .map(|p| p.name.clone())
        };
        let name = remembered.or_else(matching);
        self.set_active_profile(name);
    }

    /// Switches to a saved profile: writes all of it to the keyboard.
    pub fn switch_profile(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self
            .profiles
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
            .cloned()
        else {
            return;
        };
        self.apply_profile_sections(profile, Sections::default(), window, cx);
    }

    /// Puts the keyboard back to the active profile, discarding changes made since.
    pub fn revert_active_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.active_profile().cloned() else {
            return;
        };
        self.apply_profile_sections(profile, Sections::default(), window, cx);
    }

    /// Saves the keyboard's current state over the active profile.
    pub fn save_active_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(name) = self.active_profile().map(|p| p.name.clone()) {
            self.write_profile(name, window, cx);
        }
    }

    fn write_profile(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let existed = self
            .profiles
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(&name));
        let Some(profile) = self.capture_profile(name.clone(), cx) else {
            return;
        };
        match profiles::save(&profile) {
            Ok(()) => {
                self.refresh_profiles();
                // The keyboard now matches this profile exactly.
                self.set_active_profile(Some(name.clone()));
                let verb = if existed { "Updated" } else { "Saved" };
                self.toast(format!("{verb} profile “{name}”"), window, cx);
            }
            Err(e) => self.error(format!("Could not save the profile: {e:#}"), window, cx),
        }
    }

    /// Saves the current setup under the name typed in the name box.
    pub fn save_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.profile_name.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.error("Type a name for the profile first", window, cx);
            return;
        }
        self.write_profile(name, window, cx);
        self.profile_name
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    fn delete_profile(&mut self, profile: Profile, window: &mut Window, cx: &mut Context<Self>) {
        if self.confirm_delete.as_deref() != Some(profile.name.as_str()) {
            self.confirm_delete = Some(profile.name);
            cx.notify();
            return;
        }
        self.confirm_delete = None;
        match profiles::delete(&profile) {
            Ok(()) => {
                self.refresh_profiles();
                if self.active_profile().is_none() {
                    self.set_active_profile(None);
                }
                self.toast(format!("Deleted profile “{}”", profile.name), window, cx);
            }
            Err(e) => self.error(format!("{e:#}"), window, cx),
        }
    }

    fn set_apply_section(
        &mut self,
        f: impl FnOnce(&mut Sections, bool),
        on: bool,
        cx: &mut Context<Self>,
    ) {
        f(&mut self.prefs.apply_sections, on);
        self.prefs.save();
        cx.notify();
    }

    /// Works out what applying `profile` writes, and the keymap edits it makes (for undo).
    fn plan_apply(
        &self,
        profile: &Profile,
        sections: Sections,
    ) -> Result<(ApplyJob, Vec<KeyEdit>)> {
        let conn = self
            .conn
            .as_ref()
            .ok_or_else(|| anyhow!("no keyboard connected"))?;
        let mut job = ApplyJob::default();
        let mut edits = Vec::new();

        if sections.keymap {
            let cols = conn.def.matrix.cols as usize;
            let mut keymap = conn.keymap.clone();
            for (layer, (current, saved)) in keymap.iter_mut().zip(&profile.keymap).enumerate() {
                for (i, (slot, &code)) in current.iter_mut().zip(saved).enumerate() {
                    if *slot != code {
                        let sel = Selection::Key {
                            row: (i / cols) as u8,
                            col: (i % cols) as u8,
                        };
                        edits.push(KeyEdit {
                            layer: layer as u8,
                            sel,
                            before: *slot,
                            after: code,
                        });
                        *slot = code;
                    }
                }
            }
            if !edits.is_empty() {
                job.matrix = Some(MatrixInfo {
                    rows: conn.def.matrix.rows,
                    cols: conn.def.matrix.cols,
                });
                job.keymap = Some(keymap);
            }
            for (layer, saved) in profile
                .encoders
                .iter()
                .enumerate()
                .take(conn.layer_count as usize)
            {
                for e in saved {
                    let Some(&before) = conn
                        .encoders
                        .get(layer)
                        .and_then(|m| m.get(&(e.id, e.clockwise)))
                    else {
                        continue;
                    };
                    if before != e.code {
                        job.encoders.push((layer as u8, e.id, e.clockwise, e.code));
                        let sel = Selection::Encoder {
                            id: e.id,
                            clockwise: e.clockwise,
                        };
                        edits.push(KeyEdit {
                            layer: layer as u8,
                            sel,
                            before,
                            after: e.code,
                        });
                    }
                }
            }
            if !conn.def.labels.is_empty()
                && profile.layout_choices.len() == conn.def.labels.len()
                && profile.layout_choices != conn.layout_choices
            {
                job.layout_options = Some(conn.def.pack_layout_options(&profile.layout_choices));
            }
        }

        if sections.macros && conn.macro_count > 0 && !profile.macros.is_empty() {
            let mut list = Vec::with_capacity(conn.macro_count as usize);
            for (i, text) in profile
                .macros
                .iter()
                .take(conn.macro_count as usize)
                .enumerate()
            {
                list.push(
                    macros::from_text(text)
                        .map_err(|e| anyhow!("macro M{i} in the profile: {e}"))?,
                );
            }
            list.resize(conn.macro_count as usize, Vec::new());
            if list != conn.macros {
                let bytes = macros::encode(&list, conn.protocol())?;
                if bytes.len() > conn.macro_buffer_size {
                    bail!(
                        "the profile's macros need {} bytes but this keyboard only has room for {}",
                        bytes.len(),
                        conn.macro_buffer_size
                    );
                }
                job.macro_bytes = Some(bytes);
            }
        }

        if sections.lighting {
            let controls = conn.def.menus.iter().flat_map(|m| m.controls());
            for control in controls {
                let Some(cmd) = &control.command else {
                    continue;
                };
                if matches!(control.kind, ControlKind::Button { .. } | ControlKind::Text) {
                    continue;
                }
                let saved = profile.lighting.iter().find(|m| {
                    m.channel == cmd.channel && m.value_id == cmd.value_id && m.token == cmd.token
                });
                if let Some(saved) = saved
                    && conn.menu_values.get(cmd) != Some(&saved.value)
                    && !job.menu_values.iter().any(|(c, _)| c == cmd)
                {
                    job.menu_values.push((cmd.clone(), saved.value.clone()));
                    job.menu_channels.insert(cmd.channel);
                }
            }
            let rgb = conn.keychron.as_ref().and_then(|k| k.rgb.as_ref());
            let saved = profile.keychron.as_ref();
            if let (Some(rgb), Some(saved)) = (rgb, saved) {
                job.per_key_mode = saved.per_key_mode.filter(|m| *m != rgb.mode);
                if let Some(colors) = &saved.per_key_colors
                    && colors.len() == rgb.colors.len()
                    && *colors != rgb.colors
                {
                    job.per_key_colors = Some(
                        colors
                            .iter()
                            .enumerate()
                            .map(|(i, c)| (i as u8, *c))
                            .collect(),
                    );
                }
            }
        }

        if sections.performance
            && let (Some(k), Some(saved)) = (conn.keychron.as_ref(), profile.keychron.as_ref())
        {
            job.debounce = saved
                .debounce
                .filter(|d| k.debounce.is_some_and(|cur| cur != *d));
            job.nkro = saved
                .nkro
                .filter(|on| k.nkro.is_some_and(|n| n.settable && n.enabled != *on));
            job.report_rate = saved
                .report_rate
                .filter(|d| k.report_rate.is_some_and(|cur| cur.0 != *d));
            if let (Some(cur), Some(pairs)) = (&k.snap_click, &saved.snap_click)
                && cur.len() == pairs.len()
            {
                job.snap_click = cur
                    .iter()
                    .zip(pairs)
                    .enumerate()
                    .filter(|(_, (a, b))| a != b)
                    .map(|(i, (_, b))| (i as u8, *b))
                    .collect();
            }
        }
        Ok((job, edits))
    }

    /// Writes the ticked parts of a saved profile to the keyboard.
    fn apply_profile(&mut self, profile: Profile, window: &mut Window, cx: &mut Context<Self>) {
        let sections = self.prefs.apply_sections;
        self.apply_profile_sections(profile, sections, window, cx);
    }

    /// Writes `sections` of a saved profile to the keyboard, makes it the active profile,
    /// then reads everything back.
    fn apply_profile_sections(
        &mut self,
        profile: Profile,
        sections: Sections,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.applying_profile {
            return;
        }
        if !sections.any() {
            self.error("Tick at least one part of the profile to apply", window, cx);
            return;
        }
        let (job, edits) = match self.plan_apply(&profile, sections) {
            Ok(plan) => plan,
            Err(e) => {
                return self.error(
                    format!("Could not apply “{}”: {e:#}", profile.name),
                    window,
                    cx,
                );
            }
        };
        let Some(conn) = &self.conn else { return };
        let (device, def, source) = (conn.device.clone(), conn.def.clone(), conn.source);
        self.stop_recording(window, cx);
        self.set_active_profile(Some(profile.name.clone()));
        self.applying_profile = true;
        self.status = format!("Applying profile “{}”…", profile.name).into();
        cx.notify();
        let rx = device.run(move |api| job.run(api));
        cx.spawn_in(window, async move |this, cx| {
            let result = rx.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.applying_profile = false;
                match result {
                    Ok(Ok(())) => {
                        // Key changes can be undone from the keymap like any other edit.
                        this.push_history(edits);
                        this.toast(format!("Applied profile “{}”", profile.name), window, cx);
                    }
                    Ok(Err(e)) => this.error(
                        format!("Applying “{}” failed: {e:#}", profile.name),
                        window,
                        cx,
                    ),
                    Err(_) => this.error("Keyboard disconnected", window, cx),
                }
                // Read back whatever made it to the keyboard, even after a partial failure.
                this.reload(source, def, cx);
            });
        })
        .detach();
    }

    fn render_section_toggles(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.prefs.apply_sections;
        let has_keychron = self
            .conn
            .as_ref()
            .and_then(|c| c.keychron.as_ref())
            .is_some_and(|k| {
                k.debounce.is_some()
                    || k.nkro.is_some()
                    || k.report_rate.is_some()
                    || k.snap_click.is_some()
            });
        type Setter = fn(&mut Sections, bool);
        let mut items: Vec<(&str, &str, bool, Setter)> = vec![
            ("apply-keymap", "Keymap & layout", s.keymap, |s, on| {
                s.keymap = on
            }),
            ("apply-macros", "Macros", s.macros, |s, on| s.macros = on),
            ("apply-lighting", "Lighting", s.lighting, |s, on| {
                s.lighting = on
            }),
        ];
        if has_keychron {
            items.push((
                "apply-performance",
                "Performance",
                s.performance,
                |s, on| s.performance = on,
            ));
        }
        let mut row = h_flex().gap_5().flex_wrap().items_center();
        for (id, label, checked, set) in items {
            row = row.child(Checkbox::new(id).label(label).checked(checked).on_click(
                cx.listener(move |this, on: &bool, _, cx| this.set_apply_section(set, *on, cx)),
            ));
        }
        row
    }

    fn render_profile_row(
        &mut self,
        index: usize,
        profile: &Profile,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = cx.theme().clone();
        let confirming = self.confirm_delete.as_deref() == Some(profile.name.as_str());
        let busy = self.applying_profile;
        let macros_used = profile
            .macros
            .iter()
            .filter(|m| !m.trim().is_empty())
            .count();
        let mut facts = vec![format!("{} layers", profile.keymap.len())];
        if macros_used > 0 {
            facts.push(format!("{macros_used} macros"));
        }
        if !profile.lighting.is_empty()
            || profile
                .keychron
                .as_ref()
                .is_some_and(|k| k.per_key_colors.is_some())
        {
            facts.push("lighting".into());
        }
        if profile
            .keychron
            .as_ref()
            .is_some_and(|k| k.debounce.is_some() || k.report_rate.is_some())
        {
            facts.push("performance".into());
        }
        let (apply_p, update_p, delete_p) =
            (profile.clone(), profile.name.clone(), profile.clone());
        style::inset(cx).child(
            h_flex()
                .gap_4()
                .items_center()
                .child(
                    div()
                        .size(px(36.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_lg()
                        .bg(theme.primary.opacity(0.12))
                        .text_color(theme.primary)
                        .child(Icon::new(IconName::Layers).size_4()),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_base()
                                .font_semibold()
                                .truncate()
                                .child(profile.name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format!(
                                    "Saved {} · {}",
                                    profiles::ago(profile.saved_at),
                                    facts.join(" · ")
                                )),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .flex_shrink_0()
                        .child(
                            Button::new(("profile-apply", index))
                                .label(if busy { "Applying…" } else { "Apply" })
                                .small()
                                .primary()
                                .disabled(busy)
                                .tooltip("Write this profile to the keyboard")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.apply_profile(apply_p.clone(), window, cx)
                                })),
                        )
                        .child(
                            Button::new(("profile-update", index))
                                .icon(IconName::Save)
                                .label("Update")
                                .small()
                                .outline()
                                .disabled(busy)
                                .tooltip(
                                    "Replace this profile with the keyboard's current settings",
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.write_profile(update_p.clone(), window, cx)
                                })),
                        )
                        .child(
                            Button::new(("profile-delete", index))
                                .icon(IconName::Trash)
                                .when(confirming, |b| b.label("Delete?"))
                                .small()
                                .when(confirming, |b| b.danger())
                                .when(!confirming, |b| b.ghost())
                                .tooltip(if confirming {
                                    "Click again to delete"
                                } else {
                                    "Delete profile"
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.delete_profile(delete_p.clone(), window, cx)
                                })),
                        ),
                ),
        )
    }

    pub fn render_profiles(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let keyboard = self
            .conn
            .as_ref()
            .map(|c| c.def.name.to_string())
            .unwrap_or_default();
        let name_typed = !self.profile_name.read(cx).value().trim().is_empty();

        let save_card = style::card(cx)
            .child(style::header(
                "Save current setup",
                Some("Captures the keymap, knobs, layout options, macros, lighting and performance settings."),
                cx,
            ))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().max_w(px(420.)).child(Input::new(&self.profile_name).cleanable(true)))
                    .child(
                        Button::new("profile-save")
                            .icon(IconName::Save)
                            .label("Save profile")
                            .primary()
                            .disabled(!name_typed)
                            .on_click(cx.listener(|this, _, window, cx| this.save_profile(window, cx))),
                    ),
            );

        let toggles = self.render_section_toggles(cx);
        let mut list = v_flex().gap_3();
        let saved = self.profiles.clone();
        if saved.is_empty() {
            list = list.child(
                div()
                    .py_6()
                    .text_sm()
                    .text_center()
                    .text_color(theme.muted_foreground)
                    .child(format!("No profiles saved for {keyboard} yet.")),
            );
        }
        for (i, profile) in saved.iter().enumerate() {
            list = list.child(self.render_profile_row(i, profile, cx));
        }

        let list_card = style::card(cx)
            .child(style::header(
                format!("Saved profiles · {keyboard}"),
                Some("Apply writes the ticked parts to the keyboard. Keymap changes can be undone on the Keymap page."),
                cx,
            ))
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(div().text_sm().font_medium().child("Apply:"))
                    .child(toggles),
            )
            .child(list);

        v_flex().gap_5().child(save_card).child(list_card)
    }

    /// Title bar pill that shows the active profile and switches to another in one click,
    /// with Save and Revert buttons once the keyboard drifts from it.
    pub fn render_profile_switcher(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        self.conn.as_ref()?;
        let theme = cx.theme().clone();
        let busy = self.applying_profile;
        let dirty = !busy && self.active_profile_dirty();
        let active = self.active_profile().map(|p| p.name.clone());
        let names: Vec<String> = self.profiles.iter().map(|p| p.name.clone()).collect();
        let (label, muted) = match (&active, busy) {
            (_, true) => ("Applying…".to_string(), true),
            (Some(name), _) => (name.clone(), false),
            (None, _) if names.is_empty() => ("No profiles".to_string(), true),
            (None, _) => ("No profile".to_string(), true),
        };
        let this = cx.entity().downgrade();

        let pill = Button::new("profile-switcher")
            .outline()
            .dropdown_caret(true)
            .disabled(busy)
            .tooltip(if dirty {
                "Switch profile · this profile has unsaved changes"
            } else {
                "Switch profile"
            })
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .min_w_0()
                    .child(
                        Icon::new(IconName::Layers)
                            .size_4()
                            .text_color(theme.primary),
                    )
                    .child(
                        div()
                            .max_w(px(180.))
                            .truncate()
                            .text_sm()
                            .font_semibold()
                            .when(muted, |el| el.text_color(theme.muted_foreground))
                            .child(label),
                    )
                    .when(dirty, |el| el.child(style::dot(theme.warning))),
            )
            .dropdown_menu(move |mut menu, _, _| {
                if names.is_empty() {
                    menu = menu.label("No saved profiles yet");
                }
                for name in &names {
                    let checked = active
                        .as_deref()
                        .is_some_and(|a| a.eq_ignore_ascii_case(name));
                    let (this, target) = (this.clone(), name.clone());
                    menu = menu.item(PopupMenuItem::new(name.clone()).checked(checked).on_click(
                        move |_, window, cx| {
                            let _ = this
                                .update(cx, |this, cx| this.switch_profile(&target, window, cx));
                        },
                    ));
                }
                let this = this.clone();
                menu.separator().item(
                    PopupMenuItem::new("Manage profiles…")
                        .icon(IconName::Settings)
                        .on_click(move |_, window, cx| {
                            let _ =
                                this.update(cx, |this, cx| this.set_tab(Tab::Profiles, window, cx));
                        }),
                )
            });

        Some(
            h_flex()
                .gap_2()
                .items_center()
                .min_w_0()
                .child(pill)
                .when(dirty, |el| {
                    el.child(
                        Button::new("profile-save-active")
                            .icon(IconName::Save)
                            .label("Save")
                            .small()
                            .primary()
                            .tooltip("Save the current settings over this profile")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_active_profile(window, cx)
                            })),
                    )
                    .child(
                        Button::new("profile-revert-active")
                            .icon(IconName::Undo2)
                            .label("Revert")
                            .small()
                            .outline()
                            .tooltip("Put the keyboard back to this profile")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.revert_active_profile(window, cx)
                            })),
                    )
                }),
        )
    }
}
