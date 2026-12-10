//! Keychron firmware extensions (what Keychron Launcher adds on top of VIA), implemented from
//! Keychron's open-source QMK fork (`keyboards/keychron/common/keychron_raw_hid.c`,
//! `rgb/keychron_rgb.c`, `debounce/`, `nkro.c`, `usb_report_rate.c`).
//!
//! These commands reply with a status byte where VIA would echo arguments, so they bypass
//! `KeyboardApi::hid_command`'s echo check and use raw reports instead.

use anyhow::{Result, anyhow, bail};
use qmk_via_api::KeyboardApi;

const GET_PROTOCOL_VERSION: u8 = 0xA0;
const GET_FIRMWARE_VERSION: u8 = 0xA1;
const GET_SUPPORT_FEATURE: u8 = 0xA2;
const GET_DEFAULT_LAYER: u8 = 0xA3;
const MISC: u8 = 0xA7;
const RGB: u8 = 0xA8;

// Feature flag (`KC_GET_SUPPORT_FEATURE`).
const FEATURE_KEYCHRON_RGB: u16 = 1 << 7;

// Misc group capability flags.
const MISC_DEBOUNCE: u8 = 1 << 2;
const MISC_SNAP_CLICK: u8 = 1 << 3;
const MISC_REPORT_RATE: u8 = 1 << 5;
const MISC_NKRO: u8 = 1 << 7;

// Misc sub-commands.
const MISC_GET_PROTOCOL_VER: u8 = 0x01;
const DEBOUNCE_GET: u8 = 0x05;
const DEBOUNCE_SET: u8 = 0x06;
const SNAP_CLICK_GET_INFO: u8 = 0x07;
const SNAP_CLICK_GET: u8 = 0x08;
const SNAP_CLICK_SET: u8 = 0x09;
const SNAP_CLICK_SAVE: u8 = 0x0A;
const REPORT_RATE_GET: u8 = 0x0D;
const REPORT_RATE_SET: u8 = 0x0E;
const NKRO_GET: u8 = 0x12;
const NKRO_SET: u8 = 0x13;

// RGB sub-commands.
const RGB_SAVE: u8 = 0x02;
const RGB_GET_LED_COUNT: u8 = 0x05;
const RGB_GET_LED_IDX: u8 = 0x06;
const PER_KEY_RGB_GET_TYPE: u8 = 0x07;
const PER_KEY_RGB_SET_TYPE: u8 = 0x08;
const PER_KEY_RGB_GET_COLOR: u8 = 0x09;
const PER_KEY_RGB_SET_COLOR: u8 = 0x0A;
const LEDS_PER_REPORT: usize = 9;

/// Snap Click (SOCD) resolution modes; index = firmware type.
pub const SNAP_CLICK_TYPES: [&str; 6] = [
    "Off",
    "Regular",
    "Last input wins",
    "First key wins",
    "Second key wins",
    "Neutral (both cancel)",
];

/// One Snap Click pair: `[type, key 1, key 2]` (basic keycodes).
pub type SnapPair = [u8; 3];

pub const PER_KEY_MODES: [&str; 5] = ["Solid", "Breathing", "Reactive", "Reactive wide", "Splash"];

#[derive(Debug, Clone, Default)]
pub struct KeychronInfo {
    pub firmware: String,
    pub features: u16,
    pub misc: u8,
    pub debounce: Option<(u8, u8)>,
    pub nkro: Option<NkroState>,
    pub report_rate: Option<(u8, u8)>,
    pub rgb: Option<PerKeyRgb>,
    pub snap_click: Option<Vec<SnapPair>>,
}

#[derive(Debug, Clone, Copy)]
pub struct NkroState {
    pub enabled: bool,
    pub adaptive: bool,
    pub settable: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PerKeyRgb {
    pub mode: u8,
    /// `led_of[row * cols + col]`, `None` when the switch has no LED.
    pub led_of: Vec<Option<u8>>,
    /// HSV per LED.
    pub colors: Vec<[u8; 3]>,
}

impl KeychronInfo {
    pub fn has(&self, feature: u16) -> bool {
        self.features & feature != 0
    }
}

/// Sends a raw report and returns the reply whose first byte matches the command.
fn raw(api: &KeyboardApi, bytes: &[u8]) -> Result<Vec<u8>> {
    api.hid_send(bytes.to_vec()).map_err(|e| anyhow!("{e}"))?;
    // Skip unsolicited reports (e.g. Keychron state notifications).
    for _ in 0..8 {
        let resp = api.hid_read().map_err(|e| anyhow!("{e}"))?;
        // A timed-out read comes back as all zeros.
        if resp.iter().all(|b| *b == 0) {
            bail!("no reply to command 0x{:02X}", bytes[0]);
        }
        if resp.first() == bytes.first() {
            log::debug!("keychron {:02X?} -> {:02X?}", bytes, &resp[..12]);
            return Ok(resp);
        }
        if resp.first() == Some(&0xFF) {
            bail!("command 0x{:02X} not supported by this firmware", bytes[0]);
        }
    }
    bail!("no reply to command 0x{:02X}", bytes[0])
}

/// Group commands answer `[cmd, sub, status, data...]`; status 0 means success.
fn group(api: &KeyboardApi, bytes: &[u8]) -> Result<Vec<u8>> {
    let resp = raw(api, bytes)?;
    match resp.get(2) {
        Some(0) => Ok(resp),
        _ => bail!("keyboard rejected command {:02X?}", &bytes[..2]),
    }
}

/// Probes for Keychron firmware. `Ok(None)` for any other keyboard.
pub fn probe(api: &KeyboardApi, rows: u8, cols: u8) -> Result<Option<KeychronInfo>> {
    let Ok(resp) = raw(api, &[GET_PROTOCOL_VERSION]) else {
        return Ok(None);
    };
    if resp.first() != Some(&GET_PROTOCOL_VERSION) {
        return Ok(None);
    }
    let mut info = KeychronInfo::default();
    if let Ok(fw) = raw(api, &[GET_FIRMWARE_VERSION]) {
        info.firmware = fw[1..]
            .iter()
            .take_while(|b| **b != 0)
            .map(|b| *b as char)
            .collect::<String>()
            .trim()
            .to_string();
    }
    if let Ok(f) = raw(api, &[GET_SUPPORT_FEATURE]) {
        info.features = u16::from(f[2]) | (u16::from(f[3]) << 8);
    }
    if let Ok(m) = group(api, &[MISC, MISC_GET_PROTOCOL_VER]) {
        info.misc = m[5];
    }
    if info.misc & MISC_DEBOUNCE != 0 {
        info.debounce = group(api, &[MISC, DEBOUNCE_GET]).ok().map(|r| (r[4], r[5]));
    }
    if info.misc & MISC_NKRO != 0 {
        info.nkro = group(api, &[MISC, NKRO_GET]).ok().map(|r| NkroState {
            enabled: r[3] & 1 != 0,
            settable: r[3] & 2 != 0,
            adaptive: r[3] & 4 != 0,
        });
    }
    if info.misc & MISC_REPORT_RATE != 0 {
        info.report_rate = group(api, &[MISC, REPORT_RATE_GET])
            .ok()
            .map(|r| (r[3], r[4]));
    }
    if info.misc & MISC_SNAP_CLICK != 0 {
        info.snap_click = read_snap_click(api).ok();
    }
    if info.has(FEATURE_KEYCHRON_RGB) {
        info.rgb = read_per_key(api, rows, cols).ok();
    }
    Ok(Some(info))
}

fn read_per_key(api: &KeyboardApi, rows: u8, cols: u8) -> Result<PerKeyRgb> {
    let count = group(api, &[RGB, RGB_GET_LED_COUNT])?[3] as usize;
    let mode = group(api, &[RGB, PER_KEY_RGB_GET_TYPE])?[3];
    let mask = (1u32 << cols.min(24)) - 1;
    let mut led_of = vec![None; rows as usize * cols as usize];
    for row in 0..rows {
        let m = mask.to_le_bytes();
        let resp = group(api, &[RGB, RGB_GET_LED_IDX, row, m[0], m[1], m[2]])?;
        for col in 0..cols as usize {
            let led = resp.get(3 + col).copied().unwrap_or(0xFF);
            if led != 0xFF && (led as usize) < count {
                led_of[row as usize * cols as usize + col] = Some(led);
            }
        }
    }
    let mut colors = Vec::with_capacity(count);
    let mut start = 0usize;
    while start < count {
        let n = (count - start).min(LEDS_PER_REPORT);
        let resp = group(api, &[RGB, PER_KEY_RGB_GET_COLOR, start as u8, n as u8])?;
        for i in 0..n {
            let o = 3 + i * 3;
            colors.push([resp[o], resp[o + 1], resp[o + 2]]);
        }
        start += n;
    }
    Ok(PerKeyRgb {
        mode,
        led_of,
        colors,
    })
}

/// The base layer the keyboard types on, which the Mac / Win switch picks.
pub fn default_layer(api: &KeyboardApi) -> Result<u8> {
    Ok(raw(api, &[GET_DEFAULT_LAYER])?[1])
}

pub fn set_per_key_colors(api: &KeyboardApi, leds: &[(u8, [u8; 3])]) -> Result<()> {
    // Contiguous runs go in one report; otherwise one report per LED.
    let mut sorted = leds.to_vec();
    sorted.sort_by_key(|l| l.0);
    let mut i = 0;
    while i < sorted.len() {
        let start = sorted[i].0;
        let mut run = vec![sorted[i].1];
        while i + run.len() < sorted.len()
            && run.len() < LEDS_PER_REPORT
            && sorted[i + run.len()].0 == start + run.len() as u8
        {
            run.push(sorted[i + run.len()].1);
        }
        let mut bytes = vec![RGB, PER_KEY_RGB_SET_COLOR, start, run.len() as u8];
        for hsv in &run {
            bytes.extend_from_slice(hsv);
        }
        group(api, &bytes)?;
        i += run.len();
    }
    Ok(())
}

fn read_snap_click(api: &KeyboardApi) -> Result<Vec<SnapPair>> {
    let count = group(api, &[MISC, SNAP_CLICK_GET_INFO])?[3] as usize;
    let mut pairs = Vec::with_capacity(count);
    while pairs.len() < count {
        let start = pairs.len();
        let n = (count - start).min(9);
        let resp = group(api, &[MISC, SNAP_CLICK_GET, start as u8, n as u8])?;
        for i in 0..n {
            let o = 3 + i * 3;
            pairs.push([resp[o], resp[o + 1], resp[o + 2]]);
        }
    }
    Ok(pairs)
}

/// Writes one Snap Click slot and saves it.
pub fn set_snap_click(api: &KeyboardApi, index: u8, pair: SnapPair) -> Result<()> {
    group(
        api,
        &[MISC, SNAP_CLICK_SET, index, 1, pair[0], pair[1], pair[2]],
    )?;
    group(api, &[MISC, SNAP_CLICK_SAVE]).map(|_| ())
}

pub fn set_per_key_mode(api: &KeyboardApi, mode: u8) -> Result<()> {
    group(api, &[RGB, PER_KEY_RGB_SET_TYPE, mode]).map(|_| ())
}

pub fn save_rgb(api: &KeyboardApi) -> Result<()> {
    group(api, &[RGB, RGB_SAVE]).map(|_| ())
}

pub fn set_debounce(api: &KeyboardApi, kind: u8, ms: u8) -> Result<()> {
    group(api, &[MISC, DEBOUNCE_SET, kind, ms]).map(|_| ())
}

pub fn set_nkro(api: &KeyboardApi, enabled: bool) -> Result<()> {
    group(api, &[MISC, NKRO_SET, enabled as u8]).map(|_| ())
}

pub fn set_report_rate(api: &KeyboardApi, divider: u8) -> Result<()> {
    group(api, &[MISC, REPORT_RATE_SET, divider]).map(|_| ())
}

/// Polling rate for a report-rate divider (0 = 8 kHz … 6 = 125 Hz).
pub fn report_rate_hz(divider: u8) -> u32 {
    8000 >> divider.min(6)
}
