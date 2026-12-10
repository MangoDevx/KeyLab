//! HID access. Every keyboard gets one worker thread that owns its `KeyboardApi`, so commands
//! run strictly in order and never block the UI thread.

use std::collections::HashMap;
use std::sync::mpsc;
use std::thread;

use anyhow::{Context as _, Result, anyhow};
use futures::channel::oneshot;
use qmk_via_api::api::KeyboardValue;
use qmk_via_api::api_commands::ViaCommandId;
use qmk_via_api::scan::KeyboardDeviceInfo;
use qmk_via_api::{KeyboardApi, MatrixInfo};

use super::definition::Definition;
use super::keychron::{self, KeychronInfo};
use super::macros::{self, Macro};
use super::menu::{Command, ControlKind};

pub use qmk_via_api::scan::scan_keyboards;

const HID_TIMEOUT_MS: i32 = 500;

type Job = Box<dyn FnOnce(&KeyboardApi) + Send>;

/// A connected keyboard.
pub struct Device {
    pub info: KeyboardDeviceInfo,
    pub protocol: u16,
    tx: mpsc::Sender<Job>,
}

impl Device {
    /// Opens the keyboard on a fresh worker thread. Blocking.
    pub fn open(info: KeyboardDeviceInfo) -> Result<Self> {
        let (tx, rx) = mpsc::channel::<Job>();
        let (ready_tx, ready_rx) = mpsc::channel();
        let open_info = info.clone();
        thread::Builder::new()
            .name(format!(
                "hid-{:04x}:{:04x}",
                info.vendor_id, info.product_id
            ))
            .spawn(move || {
                let api = match KeyboardApi::from_device(&open_info, Some(HID_TIMEOUT_MS)) {
                    Ok(api) => api,
                    Err(e) => {
                        let _ = ready_tx.send(Err(anyhow!("{e}")));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok(api.get_protocol_version().unwrap_or(0)));
                while let Ok(job) = rx.recv() {
                    job(&api);
                }
            })?;
        let protocol = ready_rx
            .recv()
            .context("HID worker exited")?
            .context("could not open the keyboard")?;
        Ok(Self { info, protocol, tx })
    }

    /// Runs `f` on the worker and returns its result asynchronously.
    pub fn run<R, F>(&self, f: F) -> oneshot::Receiver<R>
    where
        R: Send + 'static,
        F: FnOnce(&KeyboardApi) -> R + Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        let _ = self.tx.send(Box::new(move |api| {
            let _ = tx.send(f(api));
        }));
        rx
    }

    /// Queues `f` without waiting; errors are logged.
    pub fn fire<F, E>(&self, what: &'static str, f: F)
    where
        F: FnOnce(&KeyboardApi) -> std::result::Result<(), E> + Send + 'static,
        E: std::fmt::Display,
    {
        let _ = self.tx.send(Box::new(move |api| {
            if let Err(e) = f(api) {
                log::error!("{what} failed: {e:#}");
            }
        }));
    }
}

/// Reads a custom menu value. (`KeyboardApi::get_custom_menu_value` returns the echoed
/// header rather than the value, so the response is sliced here.)
pub fn get_custom_value(api: &KeyboardApi, cmd: &Command, len: usize) -> Result<Vec<u8>> {
    let resp = api
        .hid_command(
            ViaCommandId::CustomMenuGetValue,
            vec![cmd.channel, cmd.value_id],
        )
        .map_err(|e| anyhow!("{e}"))?;
    Ok(resp.get(3..3 + len).unwrap_or_default().to_vec())
}

pub fn set_custom_value(api: &KeyboardApi, cmd: &Command, data: &[u8]) -> qmk_via_api::Result<()> {
    let mut bytes = vec![cmd.channel, cmd.value_id];
    bytes.extend_from_slice(data);
    api.set_custom_menu_value(bytes)
}

/// Everything read from the keyboard on connect.
pub struct Snapshot {
    pub layer_count: u8,
    /// `keymap[layer][row * cols + col]`
    pub keymap: Vec<Vec<u16>>,
    /// `encoders[layer][(encoder id, clockwise?)]`
    pub encoders: Vec<HashMap<(u8, bool), u16>>,
    pub layout_options: u32,
    pub macro_count: u8,
    pub macro_buffer_size: usize,
    pub macros: Vec<Macro>,
    /// Raw custom menu values keyed by command token.
    pub menu_values: HashMap<Command, Vec<u8>>,
    /// Keychron firmware extras, when the keyboard runs Keychron's QMK fork.
    pub keychron: Option<KeychronInfo>,
}

/// Reads keymap, encoders, macros, layout options and menu values. Blocking (worker thread).
pub fn read_snapshot(api: &KeyboardApi, def: &Definition) -> Result<Snapshot> {
    let e = |e: qmk_via_api::Error| anyhow!("{e}");
    let protocol = api.get_protocol_version().map_err(e)?;
    let layer_count = api.get_layer_count().map_err(e)?;
    let matrix = MatrixInfo {
        rows: def.matrix.rows,
        cols: def.matrix.cols,
    };
    let keymap = (0..layer_count)
        .map(|layer| api.read_raw_matrix(matrix, layer).map_err(e))
        .collect::<Result<Vec<_>>>()?;

    let encoder_ids = def.encoders();
    let mut encoders = Vec::new();
    for layer in 0..layer_count {
        let mut map = HashMap::new();
        for id in &encoder_ids {
            for cw in [false, true] {
                if let Ok(code) = api.get_encoder_value(layer, *id, cw) {
                    map.insert((*id, cw), code);
                }
            }
        }
        encoders.push(map);
    }

    let layout_options = if def.labels.is_empty() {
        0
    } else {
        api.get_keyboard_value(KeyboardValue::LayoutOptions, vec![], 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
            .unwrap_or(0)
    };

    let macro_count = api.get_macro_count().unwrap_or(0);
    let (macros, macro_buffer_size) = if macro_count > 0 {
        let bytes = api.get_macro_bytes().map_err(e)?;
        (
            macros::decode(&bytes, macro_count as usize, protocol),
            bytes.len(),
        )
    } else {
        (Vec::new(), 0)
    };

    let mut menu_values = HashMap::new();
    if protocol >= 11 {
        for control in def.menus.iter().flat_map(|m| m.controls()) {
            let Some(cmd) = &control.command else {
                continue;
            };
            if matches!(control.kind, ControlKind::Button { .. } | ControlKind::Text) {
                continue;
            }
            match get_custom_value(api, cmd, control.value_len()) {
                Ok(v) => {
                    menu_values.insert(cmd.clone(), v);
                }
                Err(err) => log::warn!("reading {} failed: {err:#}", cmd.token),
            }
        }
    }

    let keychron = match keychron::probe(api, def.matrix.rows, def.matrix.cols) {
        Ok(info) => info,
        Err(err) => {
            log::warn!("Keychron probe failed: {err:#}");
            None
        }
    };

    Ok(Snapshot {
        layer_count,
        keymap,
        encoders,
        layout_options,
        macro_count,
        macro_buffer_size,
        macros,
        menu_values,
        keychron,
    })
}

/// Reads the pressed-switch bitmap for the matrix tester: `pressed[row * cols + col]`.
pub fn read_matrix_state(api: &KeyboardApi, rows: u8, cols: u8) -> Result<Vec<bool>> {
    let protocol = api.get_protocol_version().map_err(|e| anyhow!("{e}"))?;
    let bytes_per_row = (cols as usize).div_ceil(8);
    let rows_per_query = (28 / bytes_per_row).max(1);
    let total = rows as usize * bytes_per_row;
    let mut flat = Vec::with_capacity(total);
    let mut row = 0usize;
    while row < rows as usize {
        let size = (total - flat.len()).min(bytes_per_row * rows_per_query);
        let params = if protocol >= 12 {
            vec![row as u8]
        } else {
            vec![]
        };
        let chunk = api
            .get_keyboard_value(KeyboardValue::SwitchMatrixState, params, size)
            .map_err(|e| anyhow!("{e}"))?;
        flat.extend(chunk);
        row += rows_per_query;
        if protocol < 12 {
            break;
        }
    }
    let mut pressed = vec![false; rows as usize * cols as usize];
    for (i, byte) in flat.iter().enumerate() {
        let r = i / bytes_per_row;
        let col_offset = 8 * (bytes_per_row - 1 - (i % bytes_per_row));
        for bit in 0..8 {
            let c = col_offset + bit;
            if r < rows as usize && c < cols as usize && (byte >> bit) & 1 == 1 {
                pressed[r * cols as usize + c] = true;
            }
        }
    }
    Ok(pressed)
}
