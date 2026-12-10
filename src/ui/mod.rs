//! The GPUI interface. One root view owns all state; each tab lives in its own module as an
//! `impl KeyLab` block.

mod color_wheel;
mod keyboard;
mod keychron;
mod keymap;
mod lighting;
mod macros;
mod profiles;
mod settings;
mod style;
mod tester;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, anyhow};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme, Icon, WindowExt, h_flex, v_flex};
#[allow(unused_imports)]
use gpui_kit::component::{Disableable as _, StyledExt as _};
#[allow(unused_imports)]
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use qmk_via_api::scan::KeyboardDeviceInfo;

use crate::profiles::{Prefs, Profile};
use crate::via::definition::Definition;
use crate::via::device::{self, Device, Snapshot};
use crate::via::keychron::KeychronInfo;
use crate::via::macros::Macro;
use crate::via::menu::Command;
use crate::via::store::{self, Source};

pub use lighting::LightingControls;
pub use macros::Recorder;

actions!(keylab, [Undo, Redo]);

/// Registers the app's keyboard shortcuts. Text inputs keep their own Ctrl+Z / Ctrl+Y.
pub fn init(cx: &mut App) {
    // `KeyBinding::new` does not resolve `secondary-`, so spell the modifier out per platform.
    #[cfg(target_os = "macos")]
    let [undo, redo, redo_alt] = ["cmd-z", "cmd-y", "cmd-shift-z"];
    #[cfg(not(target_os = "macos"))]
    let [undo, redo, redo_alt] = ["ctrl-z", "ctrl-y", "ctrl-shift-z"];
    cx.bind_keys([
        KeyBinding::new(undo, Undo, Some("KeyLab")),
        KeyBinding::new(redo, Redo, Some("KeyLab")),
        KeyBinding::new(redo_alt, Redo, Some("KeyLab")),
    ]);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Keymap,
    Lighting,
    Macros,
    Performance,
    Tester,
    Profiles,
    Settings,
}

impl Tab {
    const ALL: [Tab; 7] = [
        Tab::Keymap,
        Tab::Lighting,
        Tab::Macros,
        Tab::Performance,
        Tab::Tester,
        Tab::Profiles,
        Tab::Settings,
    ];

    fn label(self) -> &'static str {
        match self {
            Tab::Keymap => "Keymap",
            Tab::Lighting => "Lighting",
            Tab::Macros => "Macros",
            Tab::Performance => "Performance",
            Tab::Tester => "Key Tester",
            Tab::Profiles => "Profiles",
            Tab::Settings => "Settings",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Tab::Keymap => IconName::Keyboard,
            Tab::Lighting => IconName::Sun,
            Tab::Macros => IconName::Zap,
            Tab::Performance => IconName::Gauge,
            Tab::Tester => IconName::CircleCheck,
            Tab::Profiles => IconName::Save,
            Tab::Settings => IconName::Settings,
        }
    }

    /// One-line context shown at the top of the page.
    fn hint(self) -> &'static str {
        match self {
            Tab::Keymap => "Click any key or the knob to customise it",
            Tab::Lighting => "Live preview — changes apply to the keyboard instantly",
            Tab::Macros => "Build key sequences, then bind them to any key",
            Tab::Performance => "Hardware tuning — changes apply immediately",
            Tab::Tester => "Type on your keyboard to check every switch",
            Tab::Profiles => {
                "Save everything you've set up, and switch between setups in one click"
            }
            Tab::Settings => "Layout, definition and device options",
        }
    }
}

/// What the keymap editor has selected.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Selection {
    Key { row: u8, col: u8 },
    Encoder { id: u8, clockwise: bool },
}

/// One keymap change, kept for undo / redo.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeyEdit {
    pub layer: u8,
    pub sel: Selection,
    pub before: u16,
    pub after: u16,
}

/// How many undo steps are kept.
const HISTORY_LIMIT: usize = 500;

/// A keyboard that is open and fully loaded.
pub struct Connection {
    pub device: Arc<Device>,
    pub def: Arc<Definition>,
    pub source: Source,
    pub layer_count: u8,
    pub keymap: Vec<Vec<u16>>,
    pub encoders: Vec<HashMap<(u8, bool), u16>>,
    pub layout_choices: Vec<u32>,
    pub macro_count: u8,
    pub macro_buffer_size: usize,
    pub macros: Vec<Macro>,
    pub menu_values: HashMap<Command, Vec<u8>>,
    pub keychron: Option<KeychronInfo>,
}

impl Connection {
    fn new(device: Arc<Device>, def: Arc<Definition>, source: Source, snap: Snapshot) -> Self {
        let layout_choices = def.unpack_layout_options(snap.layout_options);
        Self {
            device,
            def,
            source,
            layer_count: snap.layer_count,
            keymap: snap.keymap,
            encoders: snap.encoders,
            layout_choices,
            macro_count: snap.macro_count,
            macro_buffer_size: snap.macro_buffer_size,
            macros: snap.macros,
            menu_values: snap.menu_values,
            keychron: snap.keychron,
        }
    }

    pub fn keycode(&self, layer: u8, row: u8, col: u8) -> u16 {
        let cols = self.def.matrix.cols as usize;
        self.keymap
            .get(layer as usize)
            .and_then(|l| l.get(row as usize * cols + col as usize))
            .copied()
            .unwrap_or(0)
    }

    pub fn encoder_keycode(&self, layer: u8, id: u8, clockwise: bool) -> u16 {
        self.encoders
            .get(layer as usize)
            .and_then(|m| m.get(&(id, clockwise)))
            .copied()
            .unwrap_or(0)
    }

    pub fn protocol(&self) -> u16 {
        self.device.protocol
    }
}

/// A keyboard that opened but has no definition yet.
pub struct Pending {
    pub device: Arc<Device>,
    pub error: String,
}

pub enum Busy {
    Idle,
    Working(SharedString),
}

pub struct KeyLab {
    pub devices: Vec<KeyboardDeviceInfo>,
    pub conn: Option<Connection>,
    pub pending: Option<Pending>,
    pub busy: Busy,
    pub tab: Tab,
    pub status: SharedString,

    // Keymap editor
    /// The layer being viewed and edited.
    pub layer: u8,
    /// The keyboard's base layer, read live from Keychron firmware.
    pub default_layer: Option<u8>,
    /// Jump to the keyboard's base layer once it is first read after connecting.
    pub follow_default_layer: bool,
    pub selection: Option<Selection>,
    pub picker_tab: usize,
    pub any_input: Entity<InputState>,
    /// Each entry is one user action (a profile can change many keys at once).
    pub undo_stack: Vec<Vec<KeyEdit>>,
    pub redo_stack: Vec<Vec<KeyEdit>>,

    // Profiles
    pub prefs: Prefs,
    pub profiles: Vec<Profile>,
    pub profile_name: Entity<InputState>,
    /// Name of the profile whose delete button was clicked once.
    pub confirm_delete: Option<String>,
    pub applying_profile: bool,
    /// Name of the profile picked in the title bar switcher.
    pub active_profile: Option<String>,

    // Macros
    pub macro_index: usize,
    pub macro_editor: Entity<TextareaState>,
    pub macro_dirty: bool,
    pub macro_needs_load: bool,
    pub macros_unsaved: bool,
    pub macro_error: Option<SharedString>,
    pub recorder: Option<Recorder>,
    pub record_delays: bool,
    pub focus: FocusHandle,

    // Lighting
    pub lighting: LightingControls,
    pub perkey: keychron::PerKeyControls,

    // Key tester
    pub tester_pressed: Vec<bool>,
    pub tester_seen: Vec<bool>,
    pub tester_task: Option<Task<()>>,
    /// Matrix positions of recent presses (newest last) and the total press count.
    pub tester_history: Vec<(u8, u8)>,
    pub tester_presses: usize,

    // Settings
    pub confirm_reset: bool,
    /// Snap Click slot and key (0 or 1) waiting for a key press.
    pub snap_capture: Option<(usize, usize)>,

    /// Focus for the window as a whole, so shortcuts work when nothing else is focused.
    root_focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
    _scan_task: Task<()>,
}

impl KeyLab {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let any_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Filter, or type MO(1), LT(2,KC_SPC)…")
        });
        let profile_name =
            cx.new(|cx| InputState::new(window, cx).placeholder("Profile name, e.g. Gaming"));
        let macro_editor = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).placeholder(
                "Type text, or use {KC_LCTL,KC_C} for chords, {+KC_LSFT}/{-KC_LSFT} to hold/release, {100} to wait 100 ms",
            );
            state.set_auto_grow(4, 12, cx);
            state
        });
        let subscriptions = vec![
            cx.subscribe_in(
                &any_input,
                window,
                |this, input, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        let text = input.read(cx).value().to_string();
                        this.assign_from_text(&text, window, cx);
                    }
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &profile_name,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.save_profile(window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            ),
            cx.subscribe_in(&macro_editor, window, |this, _, event, _, cx| {
                if let InputEvent::Change = event {
                    this.macro_dirty = true;
                    this.macro_error = None;
                    cx.notify();
                }
            }),
        ];

        // Hot-plug: rescan HID devices every couple of seconds.
        let scan_task = cx.spawn(async move |this, cx| {
            loop {
                let found = cx
                    .background_executor()
                    .spawn(async { device::scan_keyboards().unwrap_or_default() })
                    .await;
                let keep_going = this
                    .update(cx, |this, cx| this.set_devices(found, cx))
                    .is_ok();
                if !keep_going {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(2)).await;
            }
        });

        let root_focus = cx.focus_handle();
        root_focus.focus(window, cx);

        Self {
            devices: Vec::new(),
            conn: None,
            pending: None,
            busy: Busy::Idle,
            tab: Tab::Keymap,
            status: "Plug in a QMK/VIA keyboard to get started".into(),
            layer: 0,
            default_layer: None,
            follow_default_layer: false,
            selection: None,
            picker_tab: 0,
            any_input,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            prefs: Prefs::load(),
            profiles: Vec::new(),
            profile_name,
            confirm_delete: None,
            applying_profile: false,
            active_profile: None,
            macro_index: 0,
            macro_editor,
            macro_dirty: false,
            macro_needs_load: false,
            macros_unsaved: false,
            macro_error: None,
            recorder: None,
            record_delays: false,
            focus: cx.focus_handle(),
            lighting: LightingControls::default(),
            perkey: Default::default(),
            tester_pressed: Vec::new(),
            tester_seen: Vec::new(),
            tester_task: None,
            tester_history: Vec::new(),
            tester_presses: 0,
            confirm_reset: false,
            snap_capture: None,
            root_focus,
            _subscriptions: subscriptions,
            _scan_task: scan_task,
        }
    }

    fn set_devices(&mut self, mut found: Vec<KeyboardDeviceInfo>, cx: &mut Context<Self>) {
        // hidapi reports one entry per interface; keep one per keyboard.
        found.sort_by_key(|d| (d.vendor_id, d.product_id));
        found.dedup_by_key(|d| (d.vendor_id, d.product_id));
        let same = found.len() == self.devices.len()
            && found
                .iter()
                .zip(&self.devices)
                .all(|(a, b)| (a.vendor_id, a.product_id) == (b.vendor_id, b.product_id));
        if same {
            return;
        }
        // Drop a connection whose keyboard was unplugged.
        let connected = self.connected_ids();
        if let Some(ids) = connected
            && !found.iter().any(|d| (d.vendor_id, d.product_id) == ids)
        {
            self.disconnect(cx);
            self.status = "Keyboard unplugged".into();
        }
        let auto_connect = self.conn.is_none() && self.pending.is_none() && self.devices.is_empty();
        self.devices = found;
        cx.notify();
        if auto_connect && self.devices.len() == 1 && matches!(self.busy, Busy::Idle) {
            self.connect_soon(self.devices[0].clone(), cx);
        }
    }

    fn connected_ids(&self) -> Option<(u16, u16)> {
        self.conn
            .as_ref()
            .map(|c| &c.device.info)
            .or(self.pending.as_ref().map(|p| &p.device.info))
            .map(|i| (i.vendor_id, i.product_id))
    }

    /// Connects without a window handle (used by hot-plug auto-connect).
    fn connect_soon(&mut self, info: KeyboardDeviceInfo, cx: &mut Context<Self>) {
        self.busy = Busy::Working("Connecting…".into());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { open_and_load(info) })
                .await;
            let _ = this.update(cx, |this, cx| this.finish_connect(result, cx));
        })
        .detach();
    }

    pub fn connect(&mut self, info: KeyboardDeviceInfo, cx: &mut Context<Self>) {
        self.disconnect(cx);
        self.connect_soon(info, cx);
    }

    fn finish_connect(&mut self, result: ConnectResult, cx: &mut Context<Self>) {
        self.busy = Busy::Idle;
        match result {
            ConnectResult::Ready(conn) => self.install(*conn, cx),
            ConnectResult::NoDefinition(pending) => {
                self.status = format!(
                    "Connected, but no definition was found: import the keyboard's VIA JSON in Settings ({})",
                    pending.error
                )
                .into();
                self.pending = Some(pending);
                self.tab = Tab::Settings;
            }
            ConnectResult::Failed(err) => {
                self.status = format!("Could not connect: {err}").into();
            }
        }
        cx.notify();
    }

    fn install(&mut self, conn: Connection, cx: &mut Context<Self>) {
        self.status = format!(
            "{} · VIA protocol {} · {} layers · {} macros{}",
            conn.def.name,
            conn.protocol(),
            conn.layer_count,
            conn.macro_count,
            match conn.source {
                Source::Cache => "",
                Source::Downloaded => " · definition downloaded",
                Source::Imported => " · definition imported",
            }
        )
        .into();
        self.layer = 0;
        self.default_layer = None;
        self.follow_default_layer = true;
        self.selection = None;
        self.macro_index = 0;
        self.macro_dirty = false;
        self.pending = None;
        let cells = conn.def.matrix.rows as usize * conn.def.matrix.cols as usize;
        self.tester_pressed = vec![false; cells];
        self.tester_seen = vec![false; cells];
        self.conn = Some(conn);
        self.refresh_profiles();
        self.pick_active_profile();
        self.rebuild_lighting(cx);
        self.macro_needs_load = true;
        self.macros_unsaved = false;
        self.start_tester(cx);
        cx.notify();
    }

    pub fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.conn = None;
        self.default_layer = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.profiles.clear();
        self.active_profile = None;
        self.confirm_delete = None;
        self.pending = None;
        self.recorder = None;
        self.tester_task = None;
        self.lighting = LightingControls::default();
        cx.notify();
    }

    /// Reloads everything from the keyboard (after imports, EEPROM resets, ...).
    pub fn reload(&mut self, source: Source, def: Arc<Definition>, cx: &mut Context<Self>) {
        let device = match (&self.conn, &self.pending) {
            (Some(c), _) => c.device.clone(),
            (None, Some(p)) => p.device.clone(),
            _ => return,
        };
        self.busy = Busy::Working("Reading keyboard…".into());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let rx = {
                let def = def.clone();
                device.run(move |api| device::read_snapshot(api, &def))
            };
            let result = match rx.await {
                Ok(Ok(snap)) => {
                    ConnectResult::Ready(Box::new(Connection::new(device, def, source, snap)))
                }
                Ok(Err(e)) => ConnectResult::Failed(format!("{e:#}")),
                Err(_) => ConnectResult::Failed("keyboard worker stopped".into()),
            };
            let _ = this.update(cx, |this, cx| this.finish_connect(result, cx));
        })
        .detach();
    }

    pub fn set_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab == tab {
            return;
        }
        if self.tab == Tab::Macros {
            self.stop_recording(window, cx);
        }
        self.tab = tab;
        if self.tester_task.is_none() {
            self.start_tester(cx);
        }
        cx.notify();
    }

    pub fn error(
        &mut self,
        message: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let message = message.into();
        self.status = message.clone();
        window.push_notification(Notification::error(message), cx);
        cx.notify();
    }

    pub fn toast(
        &mut self,
        message: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let message = message.into();
        self.status = message.clone();
        window.push_notification(Notification::success(message), cx);
        cx.notify();
    }

    fn tab_available(&self, tab: Tab) -> bool {
        match tab {
            Tab::Settings => self.conn.is_some() || self.pending.is_some(),
            Tab::Profiles => self.conn.is_some(),
            Tab::Performance => self
                .conn
                .as_ref()
                .and_then(|c| c.keychron.as_ref())
                .is_some_and(|k| {
                    k.debounce.is_some()
                        || k.nkro.is_some()
                        || k.report_rate.is_some()
                        || k.snap_click.is_some()
                }),
            _ => self.conn.is_some(),
        }
    }

    /// Top bar: app identity, the connected keyboard and how we talk to it.
    fn render_titlebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let mut device = h_flex()
            .gap_2()
            .items_center()
            .px_3()
            .py_1p5()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.group_box);
        let subtitle;
        if let Some(conn) = &self.conn {
            let protocol = conn.protocol();
            let via = if protocol >= 11 { "VIA v3" } else { "VIA v2" };
            subtitle = format!("QMK firmware · {via} protocol ({protocol}) · live EEPROM sync");
            let firmware = conn
                .keychron
                .as_ref()
                .map(|k| {
                    k.firmware
                        .split_whitespace()
                        .next()
                        .unwrap_or_default()
                        .to_string()
                })
                .filter(|f| !f.is_empty());
            device =
                device
                    .child(style::dot(theme.success))
                    .child(div().text_sm().font_semibold().child(conn.def.name.clone()))
                    .child(div().text_sm().text_color(theme.muted_foreground).child(
                        match &firmware {
                            Some(fw) => format!("/ QMK {fw}"),
                            None => "/ QMK".to_string(),
                        },
                    ))
                    .child(div().w(px(1.)).h(px(16.)).bg(theme.border))
                    .child(style::badge(format!("{via} · {protocol}"), true, cx))
                    .when_some(conn.keychron.as_ref(), |el, k| {
                        el.child(style::badge("Keychron", false, cx))
                            .when_some(k.report_rate, |el, (d, _)| {
                                let hz = crate::via::keychron::report_rate_hz(d);
                                el.child(style::badge(format!("{hz} Hz"), false, cx))
                            })
                            .when(k.nkro.is_some_and(|n| n.enabled), |el| {
                                el.child(style::badge("NKRO", false, cx))
                            })
                    });
        } else if let Some(p) = &self.pending {
            subtitle = "QMK firmware · VIA protocol — waiting for a definition".into();
            device = device
                .child(style::dot(theme.warning))
                .child(
                    div().text_sm().font_semibold().child(
                        p.device
                            .info
                            .product
                            .clone()
                            .unwrap_or_else(|| "Keyboard".into()),
                    ),
                )
                .child(style::badge(
                    format!("VIA · {}", p.device.protocol),
                    true,
                    cx,
                ));
        } else {
            subtitle = "QMK & VIA keyboard configurator".into();
            device = device.child(style::dot(theme.muted_foreground)).child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(match &self.busy {
                        Busy::Working(m) => m.to_string(),
                        Busy::Idle => "No keyboard connected".to_string(),
                    }),
            );
        }

        let switcher = self.render_profile_switcher(cx);

        // Equal-width sides keep the device pill centred; the profile switcher sits on its right.
        h_flex()
            .h(px(64.))
            .flex_shrink_0()
            .px_5()
            .gap_4()
            .items_center()
            .bg(theme.title_bar)
            .border_b_1()
            .border_color(theme.title_bar_border)
            .child(
                h_flex()
                    .flex_1()
                    .flex_basis(px(0.))
                    .min_w_0()
                    .gap_3()
                    .items_center()
                    .child(img("icons/keylab-logo.png").size(px(40.)).flex_shrink_0())
                    .child(
                        v_flex()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(div().text_base().font_bold().child("KeyLab"))
                                    .child(style::badge("QMK // VIA", true, cx)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(subtitle),
                            ),
                    ),
            )
            .child(device.flex_shrink_0())
            .child(
                h_flex()
                    .flex_1()
                    .flex_basis(px(0.))
                    .min_w_0()
                    .items_center()
                    .children(switcher),
            )
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme().clone();
        let connected = self.connected_ids();

        let mut nav = v_flex().gap_1();
        for tab in Tab::ALL {
            if tab == Tab::Performance && !self.tab_available(tab) {
                continue;
            }
            let enabled = self.tab_available(tab);
            let active = self.tab == tab;
            let (fg, bg, border) = if active {
                (
                    theme.sidebar_accent_foreground,
                    theme.sidebar_accent,
                    theme.primary.opacity(0.5),
                )
            } else {
                (
                    theme.sidebar_foreground,
                    theme.transparent,
                    theme.transparent,
                )
            };
            let hover_bg = theme.secondary;
            nav = nav.child(
                h_flex()
                    .id(SharedString::from(format!("tab-{}", tab.label())))
                    .gap_3()
                    .items_center()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .text_color(fg)
                    .text_sm()
                    .font_medium()
                    .when(!enabled, |el| el.opacity(0.4))
                    .when(enabled && !active, |el| {
                        el.cursor_pointer().hover(move |s| s.bg(hover_bg))
                    })
                    .child(Icon::new(tab.icon()).size_4())
                    .child(tab.label())
                    .when(enabled, |el| {
                        el.on_click(
                            cx.listener(move |this, _, window, cx| this.set_tab(tab, window, cx)),
                        )
                    }),
            );
        }

        // Only list keyboards when there is a choice to make.
        let show_devices =
            self.devices.len() > 1 || (self.conn.is_none() && self.pending.is_none());
        let mut devices = v_flex().gap_1();
        if self.devices.is_empty() {
            devices = devices.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("No VIA keyboards found. Plug one in and it appears here."),
            );
        }
        for (i, info) in self.devices.iter().enumerate() {
            let is_connected = connected == Some((info.vendor_id, info.product_id));
            let name = info
                .product
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Unknown keyboard".into());
            let info2 = info.clone();
            let hover = theme.secondary;
            devices = devices.child(
                h_flex()
                    .id(("device", i))
                    .gap_2()
                    .items_center()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(style::dot(if is_connected {
                        theme.success
                    } else {
                        theme.muted_foreground
                    }))
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(div().text_sm().truncate().child(name))
                            .child(
                                div()
                                    .text_xs()
                                    .font_family(style::MONO)
                                    .text_color(theme.muted_foreground)
                                    .child(format!(
                                        "{:04X}:{:04X}",
                                        info.vendor_id, info.product_id
                                    )),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.connected_ids() != Some((info2.vendor_id, info2.product_id)) {
                            this.connect(info2.clone(), cx);
                        }
                    })),
            );
        }

        let fw = self
            .conn
            .as_ref()
            .and_then(|c| c.keychron.as_ref())
            .and_then(|k| k.firmware.split_whitespace().next().map(str::to_string));

        let memory = self.conn.as_ref().filter(|c| c.macro_count > 0).map(|c| {
            let used = crate::via::macros::encode(&c.macros, c.protocol())
                .map(|b| b.len())
                .unwrap_or(0);
            (used, c.macro_buffer_size)
        });

        v_flex()
            .w(px(232.))
            .h_full()
            .flex_shrink_0()
            .gap_5()
            .px_3()
            .py_4()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .px_3()
                            .justify_between()
                            .child(style::eyebrow("Modules", cx))
                            .when_some(fw, |el, fw| {
                                el.child(
                                    div().text_xs().font_family(style::MONO).text_color(theme.primary).child(format!("FW {fw}")),
                                )
                            }),
                    )
                    .child(nav),
            )
            .when(show_devices, |el| {
                el.child(v_flex().gap_2().child(div().px_3().child(style::eyebrow("Keyboards", cx))).child(devices))
            })
            .child(div().flex_1())
            .child(
                v_flex()
                    .gap_2()
                    .p_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.group_box)
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .text_color(theme.primary)
                            .child(Icon::new(IconName::Info).size_4())
                            .child(div().text_sm().font_semibold().child("Instant sync")),
                    )
                    .child(div().text_xs().text_color(theme.muted_foreground).child(
                        "Changes are written straight to the keyboard's memory — nothing needs to stay running.",
                    ))
                    .when_some(memory, |el, (used, cap)| {
                        el.child(
                            h_flex()
                                .pt_2()
                                .border_t_1()
                                .border_color(theme.border)
                                .justify_between()
                                .text_xs()
                                .child(div().text_color(theme.muted_foreground).child("Macro memory"))
                                .child(
                                    div()
                                        .font_family(style::MONO)
                                        .text_color(theme.success)
                                        .child(format!("{used} / {cap} B")),
                                ),
                        )
                    }),
            )
    }

    fn render_empty(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (title, body) = match &self.busy {
            Busy::Working(msg) => (
                msg.to_string(),
                "Talking to the keyboard over USB…".to_string(),
            ),
            Busy::Idle if self.devices.is_empty() => (
                "No keyboard connected".to_string(),
                "Connect a keyboard running QMK with VIA enabled (Keychron boards included)."
                    .to_string(),
            ),
            Busy::Idle => (
                "Pick a keyboard".to_string(),
                "Choose a keyboard on the left to start configuring it.".to_string(),
            ),
        };
        v_flex()
            .size_full()
            .min_h(px(480.))
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                div()
                    .size(px(64.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_xl()
                    .border_1()
                    .border_color(theme.primary.opacity(0.5))
                    .bg(theme.primary.opacity(0.1))
                    .text_color(theme.primary)
                    .child(Icon::new(IconName::Keyboard).size_8()),
            )
            .child(div().text_xl().font_semibold().child(title))
            .child(div().text_color(theme.muted_foreground).child(body))
    }
}

/// Result of opening a keyboard and loading its definition and state.
enum ConnectResult {
    Ready(Box<Connection>),
    NoDefinition(Pending),
    Failed(String),
}

fn open_and_load(info: KeyboardDeviceInfo) -> ConnectResult {
    let (vid, pid) = (info.vendor_id, info.product_id);
    let device = match Device::open(info) {
        Ok(d) => Arc::new(d),
        Err(e) => return ConnectResult::Failed(format!("{e:#}")),
    };
    let (def, source) = match store::load(vid, pid) {
        Ok(found) => found,
        Err(e) => {
            return ConnectResult::NoDefinition(Pending {
                device,
                error: format!("{e:#}"),
            });
        }
    };
    let def = Arc::new(def);
    let snap: Result<Snapshot> = {
        let def = def.clone();
        futures::executor::block_on(device.run(move |api| device::read_snapshot(api, &def)))
            .map_err(|_| anyhow!("keyboard worker stopped"))
            .and_then(|r| r)
    };
    match snap {
        Ok(snap) => ConnectResult::Ready(Box::new(Connection::new(device, def, source, snap))),
        Err(e) => ConnectResult::Failed(format!("{e:#}")),
    }
}

impl Focusable for KeyLab {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for KeyLab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let titlebar = self.render_titlebar(cx);
        let sidebar = self.render_sidebar(cx);
        let page_hint = (self.conn.is_some() || self.pending.is_some()).then(|| self.tab.hint());
        let content: AnyElement = match (&self.conn, self.tab) {
            (_, Tab::Settings) if self.conn.is_some() || self.pending.is_some() => {
                self.render_settings(window, cx).into_any_element()
            }
            (Some(_), Tab::Keymap) => self.render_keymap(window, cx).into_any_element(),
            (Some(_), Tab::Macros) => self.render_macros(window, cx).into_any_element(),
            (Some(_), Tab::Lighting) => self.render_lighting(window, cx).into_any_element(),
            (Some(_), Tab::Performance) => self.render_performance(window, cx).into_any_element(),
            (Some(_), Tab::Tester) => self.render_tester(window, cx).into_any_element(),
            (Some(_), Tab::Profiles) => self.render_profiles(window, cx).into_any_element(),
            _ => self.render_empty(cx).into_any_element(),
        };
        let layer_bar =
            (self.conn.is_some() && self.tab != Tab::Profiles).then(|| self.render_layer_bar(cx));
        // The keyboard stays put; the tabs swap what is underneath it.
        let keyboard = (self.conn.is_some() && self.tab != Tab::Profiles).then(|| {
            let mode = match self.tab {
                Tab::Tester => keyboard::KeyMode::Tester,
                Tab::Lighting if self.per_key_active() => keyboard::KeyMode::Paint,
                _ => keyboard::KeyMode::Select,
            };
            self.render_keyboard(mode, cx).into_any_element()
        });
        let theme = cx.theme();
        let busy = matches!(self.busy, Busy::Working(_));
        v_flex()
            .size_full()
            .key_context("KeyLab")
            .track_focus(&self.root_focus)
            .on_action(cx.listener(|this, _: &Undo, window, cx| this.undo(window, cx)))
            .on_action(cx.listener(|this, _: &Redo, window, cx| this.redo(window, cx)))
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(titlebar)
            .child(
                h_flex().flex_1().min_h_0().child(sidebar).child(
                    v_flex()
                        .flex_1()
                        .h_full()
                        .min_w_0()
                        .child(
                            div()
                                .id("content")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(
                                    v_flex()
                                        .w_full()
                                        .max_w(px(1280.))
                                        .mx_auto()
                                        .px_6()
                                        .py_5()
                                        .gap_5()
                                        .when(layer_bar.is_some() || page_hint.is_some(), |el| {
                                            el.child(
                                                h_flex()
                                                    .gap_4()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(div().children(layer_bar))
                                                    .children(
                                                        page_hint.map(|h| style::hint(h, cx)),
                                                    ),
                                            )
                                        })
                                        .children(keyboard)
                                        .child(content),
                                ),
                        )
                        .child(
                            h_flex()
                                .h(px(26.))
                                .flex_shrink_0()
                                .px_4()
                                .gap_2()
                                .items_center()
                                .border_t_1()
                                .border_color(theme.status_bar_border)
                                .bg(theme.status_bar)
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .when(busy, |s| s.child("⏳"))
                                .child(self.status.clone()),
                        ),
                ),
            )
    }
}

/// A card with a title (kept for screens that only need a simple titled group).
pub fn panel(title: impl Into<SharedString>, cx: &App) -> Div {
    style::card(cx).child(div().text_base().font_semibold().child(title.into()))
}
