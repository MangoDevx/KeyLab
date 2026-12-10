//! Saved profiles (a snapshot of everything configurable on one keyboard) and app
//! preferences, stored as JSON in the user's config directory.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

fn config_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "KeyLab").map(|d| d.config_dir().to_path_buf())
}

fn profiles_dir() -> Option<PathBuf> {
    config_dir().map(|d| d.join("profiles"))
}

/// Which parts of a profile get written to the keyboard when it is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sections {
    /// Keymap, knobs and physical layout options.
    pub keymap: bool,
    pub macros: bool,
    /// Lighting menus and Keychron per-key RGB.
    pub lighting: bool,
    /// Keychron polling rate, debounce, NKRO and Snap Click.
    pub performance: bool,
}

impl Default for Sections {
    fn default() -> Self {
        Self {
            keymap: true,
            macros: true,
            lighting: true,
            performance: true,
        }
    }
}

impl Sections {
    pub fn any(&self) -> bool {
        self.keymap || self.macros || self.lighting || self.performance
    }
}

/// App preferences that survive restarts.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Jump to the next key after assigning a keycode.
    pub auto_advance: bool,
    pub apply_sections: Sections,
    /// The profile last selected for each keyboard, keyed by [`keyboard_key`].
    pub active_profiles: BTreeMap<String, String>,
}

/// Identifies a keyboard model in [`Prefs::active_profiles`].
pub fn keyboard_key(vendor_id: u16, product_id: u16) -> String {
    format!("{vendor_id:04x}{product_id:04x}")
}

impl Prefs {
    pub fn load() -> Self {
        config_dir()
            .and_then(|d| std::fs::read_to_string(d.join("settings.json")).ok())
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(dir) = config_dir() else { return };
        let result = std::fs::create_dir_all(&dir).and_then(|_| {
            std::fs::write(
                dir.join("settings.json"),
                serde_json::to_string_pretty(self).unwrap(),
            )
        });
        if let Err(e) = result {
            log::warn!("could not save settings: {e}");
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncoderEntry {
    pub id: u8,
    pub clockwise: bool,
    pub code: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuValue {
    pub token: String,
    pub channel: u8,
    pub value_id: u8,
    pub value: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeychronSettings {
    /// `(algorithm, milliseconds)`
    pub debounce: Option<(u8, u8)>,
    pub nkro: Option<bool>,
    /// Report-rate divider.
    pub report_rate: Option<u8>,
    pub snap_click: Option<Vec<[u8; 3]>>,
    pub per_key_mode: Option<u8>,
    /// HSV per LED.
    pub per_key_colors: Option<Vec<[u8; 3]>>,
}

/// Everything needed to put a keyboard back the way it was.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub keyboard: String,
    /// Unix seconds.
    pub saved_at: u64,
    #[serde(default)]
    pub layout_choices: Vec<u32>,
    /// `keymap[layer][row * cols + col]`
    #[serde(default)]
    pub keymap: Vec<Vec<u16>>,
    /// `encoders[layer]`
    #[serde(default)]
    pub encoders: Vec<Vec<EncoderEntry>>,
    /// Macros in the editor's text syntax.
    #[serde(default)]
    pub macros: Vec<String>,
    #[serde(default)]
    pub lighting: Vec<MenuValue>,
    #[serde(default)]
    pub keychron: Option<KeychronSettings>,
}

impl Profile {
    /// Whether two profiles hold the same settings, ignoring their names and save times.
    pub fn same_settings(&self, other: &Profile) -> bool {
        self.layout_choices == other.layout_choices
            && self.keymap == other.keymap
            && self.encoders == other.encoders
            && self.macros == other.macros
            && self.lighting == other.lighting
            && self.keychron == other.keychron
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// File-name-safe form of a profile name.
fn slug(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    s.trim_matches('_').chars().take(60).collect()
}

fn path_for(vendor_id: u16, product_id: u16, name: &str) -> Option<PathBuf> {
    profiles_dir().map(|d| {
        d.join(format!(
            "{vendor_id:04x}{product_id:04x}-{}.json",
            slug(name)
        ))
    })
}

pub fn save(profile: &Profile) -> Result<()> {
    if slug(&profile.name).is_empty() {
        bail!("give the profile a name with at least one letter or number");
    }
    let path = path_for(profile.vendor_id, profile.product_id, &profile.name)
        .context("could not find a settings folder")?;
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(&path, serde_json::to_string_pretty(profile)?)
        .with_context(|| format!("could not write {}", path.display()))
}

pub fn delete(profile: &Profile) -> Result<()> {
    let path = path_for(profile.vendor_id, profile.product_id, &profile.name)
        .context("could not find a settings folder")?;
    std::fs::remove_file(&path).with_context(|| format!("could not delete {}", path.display()))
}

/// Profiles saved for a keyboard, newest first.
pub fn list(vendor_id: u16, product_id: u16) -> Vec<Profile> {
    let Some(dir) = profiles_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<Profile> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|json| serde_json::from_str::<Profile>(&json).ok())
        .filter(|p| p.vendor_id == vendor_id && p.product_id == product_id)
        .collect();
    out.sort_by(|a, b| {
        b.saved_at
            .cmp(&a.saved_at)
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

/// A short "x minutes ago" for the profile list.
pub fn ago(saved_at: u64) -> String {
    let secs = now().saturating_sub(saved_at);
    match secs {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86_399 => format!("{} h ago", secs / 3600),
        _ => format!("{} days ago", secs / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_are_file_safe() {
        assert_eq!(slug("  Gaming / WASD  "), "gaming___wasd");
        assert_eq!(slug("***"), "");
    }

    #[test]
    fn old_files_without_new_fields_still_load() {
        let json = r#"{"name":"a","vendor_id":1,"product_id":2,"keyboard":"k","saved_at":0}"#;
        let p: Profile = serde_json::from_str(json).unwrap();
        assert!(p.keymap.is_empty() && p.keychron.is_none());
    }
}
