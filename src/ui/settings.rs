//! Settings: layout options, definition management and device actions.

use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Selectable, Sizable, h_flex, v_flex};
#[allow(unused_imports)]
use gpui_kit::component::{Disableable as _, StyledExt as _};
#[allow(unused_imports)]
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use qmk_via_api::api::KeyboardValue;

use super::{KeyLab, panel};
use crate::via::definition::LayoutLabel;
use crate::via::store::{self, Source};

impl KeyLab {
    fn set_layout_choice(&mut self, index: usize, choice: u32, cx: &mut Context<Self>) {
        let Some(conn) = self.conn.as_mut() else {
            return;
        };
        if let Some(slot) = conn.layout_choices.get_mut(index) {
            *slot = choice;
        }
        let packed = conn.def.pack_layout_options(&conn.layout_choices);
        conn.device.fire("set layout options", move |api| {
            api.set_keyboard_value(KeyboardValue::LayoutOptions, packed.to_be_bytes().to_vec())
        });
        cx.notify();
    }

    fn import_definition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import VIA definition".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let result = cx
                .background_executor()
                .spawn(async move { store::import(&path) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(def) => {
                    let connected = this
                        .conn
                        .as_ref()
                        .map(|c| &c.device.info)
                        .or(this.pending.as_ref().map(|p| &p.device.info))
                        .map(|i| (i.vendor_id, i.product_id));
                    match connected {
                        Some(ids) if ids == (def.vendor_id, def.product_id) => {
                            this.toast(format!("Imported definition for {}", def.name), window, cx);
                            this.reload(Source::Imported, Arc::new(def), cx);
                        }
                        Some((v, p)) => this.error(
                            format!(
                                "That definition is for {:04X}:{:04X}, but the connected keyboard is {v:04X}:{p:04X}. It was saved and will be used when that keyboard connects.",
                                def.vendor_id, def.product_id
                            ),
                            window,
                            cx,
                        ),
                        None => this.toast(format!("Saved definition for {}", def.name), window, cx),
                    }
                }
                Err(e) => this.error(format!("Import failed: {e:#}"), window, cx),
            });
        })
        .detach();
    }

    fn redownload_definition(&mut self, cx: &mut Context<Self>) {
        let Some(info) = self
            .conn
            .as_ref()
            .map(|c| c.device.info.clone())
            .or(self.pending.as_ref().map(|p| p.device.info.clone()))
        else {
            return;
        };
        store::forget(info.vendor_id, info.product_id);
        self.connect(info, cx);
    }

    fn reset_eeprom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.confirm_reset {
            self.confirm_reset = true;
            cx.notify();
            return;
        }
        self.confirm_reset = false;
        let Some(conn) = &self.conn else { return };
        let (device, def) = (conn.device.clone(), conn.def.clone());
        let rx = device.run(|api| api.reset_eeprom());
        cx.spawn_in(window, async move |this, cx| {
            let result = rx.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(Ok(())) => {
                    this.toast("Keyboard reset to its firmware defaults", window, cx);
                    this.reload(Source::Cache, def, cx);
                }
                Ok(Err(e)) => this.error(format!("Reset failed: {e}"), window, cx),
                Err(_) => this.error("Keyboard disconnected", window, cx),
            });
        })
        .detach();
    }

    fn bootloader(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conn) = &self.conn else { return };
        conn.device
            .fire("bootloader", |api| api.jump_to_bootloader());
        self.disconnect(cx);
        self.toast(
            "Keyboard is now in bootloader mode, ready for flashing",
            window,
            cx,
        );
    }

    pub fn render_settings(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let mut col = v_flex().gap_4().p_4();

        if let Some(pending) = &self.pending {
            col = col.child(
                panel("Keyboard definition needed", cx)
                    .child(div().text_sm().child(format!(
                        "VIA needs a definition (JSON) describing this keyboard's layout. None was found online for {:04X}:{:04X}: {}",
                        pending.device.info.vendor_id, pending.device.info.product_id, pending.error
                    )))
                    .child(div().text_sm().text_color(theme.muted_foreground).child(
                        "Keyboard makers publish these files (Keychron: on their website / GitHub; others: the VIA keyboards repository). Import it once and it's remembered.",
                    ))
                    .child(
                        h_flex().child(
                            Button::new("import-pending")
                                .label("Import definition JSON…")
                                .primary()
                                .on_click(cx.listener(|this, _, window, cx| this.import_definition(window, cx))),
                        ),
                    ),
            );
        }

        if let Some(conn) = &self.conn {
            // Layout options
            if !conn.def.labels.is_empty() {
                let mut p = panel("Physical layout", cx).child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("Match these to your keyboard so the right keys are shown."),
                );
                for (i, label) in conn.def.labels.iter().enumerate() {
                    let current = conn.layout_choices.get(i).copied().unwrap_or(0);
                    let control: AnyElement = match label {
                        LayoutLabel::Toggle(_) => Switch::new(("layout", i))
                            .checked(current == 1)
                            .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                this.set_layout_choice(i, *checked as u32, cx)
                            }))
                            .into_any_element(),
                        LayoutLabel::Select(_, choices) => {
                            let mut group = h_flex().gap_1().flex_wrap();
                            for (ci, choice) in choices.iter().enumerate() {
                                let ci = ci as u32;
                                group = group.child(
                                    Button::new(("layout-choice", i * 100 + ci as usize))
                                        .label(choice.clone())
                                        .small()
                                        .outline()
                                        .selected(current == ci)
                                        .when(current == ci, |b| b.primary())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.set_layout_choice(i, ci, cx)
                                        })),
                                );
                            }
                            group.into_any_element()
                        }
                    };
                    p = p.child(
                        h_flex()
                            .gap_4()
                            .items_center()
                            .child(div().w(px(180.)).text_sm().child(label.title().to_string()))
                            .child(control),
                    );
                }
                col = col.child(p);
            }

            // Definition
            let source = match conn.source {
                Source::Cache => "cached on this computer",
                Source::Downloaded => "downloaded from the VIA / Keychron definition servers",
                Source::Imported => "imported from a file",
            };
            col = col.child(
                panel("Keyboard", cx)
                    .child(
                        v_flex()
                            .gap_1()
                            .text_sm()
                            .child(conn.def.name.to_string())
                            .child(
                                div().text_color(theme.muted_foreground).child(format!(
                                    "USB {:04X}:{:04X} · VIA protocol {} · matrix {}×{} · {} layers · definition {source}",
                                    conn.def.vendor_id,
                                    conn.def.product_id,
                                    conn.protocol(),
                                    conn.def.matrix.rows,
                                    conn.def.matrix.cols,
                                    conn.layer_count
                                )),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("import")
                                    .label("Import definition JSON…")
                                    .on_click(cx.listener(|this, _, window, cx| this.import_definition(window, cx))),
                            )
                            .child(
                                Button::new("redownload")
                                    .label("Re-download definition")
                                    .ghost()
                                    .on_click(cx.listener(|this, _, _, cx| this.redownload_definition(cx))),
                            )
                            .child(
                                Button::new("reload")
                                    .label("Reload from keyboard")
                                    .ghost()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(c) = &this.conn {
                                            let (source, def) = (c.source, c.def.clone());
                                            this.reload(source, def, cx);
                                        }
                                    })),
                            ),
                    ),
            );

            // Danger zone
            col = col.child(
                panel("Device", cx)
                    .child(div().text_sm().text_color(theme.muted_foreground).child(
                        "Resetting restores the firmware's default keymap, macros and lighting.",
                    ))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("eeprom")
                                    .label(if self.confirm_reset {
                                        "Click again to erase all settings"
                                    } else {
                                        "Reset keyboard to defaults"
                                    })
                                    .danger()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.reset_eeprom(window, cx)
                                    })),
                            )
                            .when(self.confirm_reset, |r| {
                                r.child(
                                    Button::new("eeprom-cancel")
                                        .label("Cancel")
                                        .ghost()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.confirm_reset = false;
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                Button::new("bootloader")
                                    .label("Enter bootloader (for flashing)")
                                    .warning()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.bootloader(window, cx)
                                    })),
                            ),
                    ),
            );
        }

        col
    }
}
