//! Switch matrix tester: polls which switches are pressed.

use std::time::Duration;

use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
#[allow(unused_imports)]
use gpui_kit::component::{Disableable as _, StyledExt as _};
#[allow(unused_imports)]
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{KeyLab, style};
use crate::via::{device, keychron, keycodes};

const POLL: Duration = Duration::from_millis(20);
/// Read the base layer every this many matrix polls (every 200 ms).
const DEFAULT_LAYER_EVERY: u32 = 10;
const HISTORY: usize = 24;

impl KeyLab {
    pub fn start_tester(&mut self, cx: &mut Context<Self>) {
        let Some(conn) = &self.conn else { return };
        let device = conn.device.clone();
        let (rows, cols) = (conn.def.matrix.rows, conn.def.matrix.cols);
        // Keychron firmware reports which base layer the Mac / Win switch selects.
        let mut poll_default = conn.keychron.is_some();
        self.tester_task = Some(cx.spawn(async move |this, cx| {
            let mut tick = 0u32;
            loop {
                let ask_default = poll_default && tick.is_multiple_of(DEFAULT_LAYER_EVERY);
                tick = tick.wrapping_add(1);
                let result = device
                    .run(move |api| {
                        let pressed = device::read_matrix_state(api, rows, cols)?;
                        let default = ask_default.then(|| keychron::default_layer(api));
                        anyhow::Ok((pressed, default))
                    })
                    .await;
                let keep = this.update(cx, |this, cx| match result {
                    Ok(Ok((pressed, default))) => {
                        match default {
                            Some(Ok(layer)) => this.set_default_layer(layer, cx),
                            // Older firmware without the command: stop asking.
                            Some(Err(_)) => poll_default = false,
                            None => {}
                        }
                        if pressed != this.tester_pressed {
                            if this.tab == super::Tab::Tester {
                                for (i, (&now, seen)) in
                                    pressed.iter().zip(this.tester_seen.iter_mut()).enumerate()
                                {
                                    let before =
                                        this.tester_pressed.get(i).copied().unwrap_or(false);
                                    if now && !before {
                                        this.tester_presses += 1;
                                        this.tester_history.push((
                                            (i / cols as usize) as u8,
                                            (i % cols as usize) as u8,
                                        ));
                                    }
                                    *seen |= now;
                                }
                                let excess = this.tester_history.len().saturating_sub(HISTORY);
                                this.tester_history.drain(..excess);
                            }
                            this.tester_pressed = pressed;
                            cx.notify();
                        }
                        true
                    }
                    Ok(Err(e)) => {
                        this.status = format!("Live key presses unavailable: {e:#}").into();
                        cx.notify();
                        false
                    }
                    Err(_) => false,
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
                cx.background_executor().timer(POLL).await;
            }
        }));
    }

    pub fn render_tester(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let conn = self.conn.as_ref().unwrap();
        let total = conn
            .def
            .keys
            .iter()
            .filter(|k| k.matrix.is_some() && k.group.is_none())
            .count();
        let seen = self.tester_seen.iter().filter(|s| **s).count();
        let label = |(r, c): (u8, u8)| {
            let l = keycodes::label(conn.keycode(self.layer, r, c), &conn.def.custom_keycodes)
                .replace('\n', " ");
            if l.is_empty() {
                format!("{r},{c}")
            } else {
                l.to_uppercase()
            }
        };
        let last = self.tester_history.last().copied();
        let last_detail = match last {
            Some((r, c)) => format!(
                "Matrix R{r} C{c} · {}",
                keycodes::code_name(conn.keycode(self.layer, r, c), &conn.def.custom_keycodes)
            ),
            None => "Waiting for a key press".into(),
        };
        let last_label = last.map(label).unwrap_or_else(|| "—".into());
        let history: Vec<String> = self
            .tester_history
            .iter()
            .rev()
            .map(|p| label(*p))
            .collect();

        let stat = |title: &'static str, value: String, cx: &App| {
            v_flex()
                .gap_0p5()
                .px_4()
                .py_2()
                .rounded_lg()
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().background.opacity(0.55))
                .child(style::eyebrow(title, cx))
                .child(
                    div()
                        .text_lg()
                        .font_family(style::MONO)
                        .text_color(cx.theme().primary)
                        .child(value),
                )
        };
        let presses = self.tester_presses;

        v_flex()
            .gap_5()
            .child(
                style::card(cx)
                    .child(
                        style::header(
                            "Live switch matrix tester",
                            Some("Type on your keyboard: keys light up while held and stay green once they've worked."),
                            cx,
                        )
                        .child(
                            h_flex()
                                .gap_3()
                                .items_center()
                                .child(stat("Switches seen", format!("{seen} / {total}"), cx))
                                .child(stat("Total presses", presses.to_string(), cx))
                                .child(Button::new("tester-reset").label("Reset").outline().on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.tester_seen.iter_mut().for_each(|s| *s = false);
                                        this.tester_history.clear();
                                        this.tester_presses = 0;
                                        cx.notify();
                                    },
                                ))),
                        ),
                    )
                    .child(
                        h_flex()
                            .gap_4()
                            .items_start()
                            .child(
                                style::inset(cx)
                                    .w(px(320.))
                                    .flex_shrink_0()
                                    .child(style::eyebrow("Last detected", cx))
                                    .child(div().text_2xl().font_bold().child(last_label))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_family(style::MONO)
                                            .text_color(theme.primary)
                                            .child(last_detail),
                                    ),
                            )
                            .child(
                                style::inset(cx)
                                    .flex_1()
                                    .min_w_0()
                                    .min_h(px(108.))
                                    .child(style::eyebrow("Recent keystrokes", cx))
                                    .child(h_flex().flex_wrap().gap_2().children(history.into_iter().enumerate().map(
                                        |(i, l)| {
                                            div()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_md()
                                                .text_sm()
                                                .font_family(style::MONO)
                                                .when(i == 0, |d| d.bg(theme.primary).text_color(theme.primary_foreground))
                                                .when(i > 0, |d| d.bg(theme.secondary).border_1().border_color(theme.border))
                                                .child(l)
                                        },
                                    ))),
                            ),
                    ),
            )
    }
}
