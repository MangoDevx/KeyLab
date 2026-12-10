//! Finds keyboard definitions: the local cache first, then VIA's public definition repository.

use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};

use super::definition::{Definition, vendor_product_id};

const VIA_DEFINITIONS: &str = "https://usevia.app/definitions";

fn cache_dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "KeyLab").map(|d| d.cache_dir().join("definitions"))
}

fn cache_path(vpid: u32) -> Option<PathBuf> {
    cache_dir().map(|d| d.join(format!("{vpid}.json")))
}

fn save(vpid: u32, json: &str) {
    if let Some(path) = cache_path(vpid) {
        let _ = std::fs::create_dir_all(path.parent().unwrap());
        if let Err(e) = std::fs::write(&path, json) {
            log::warn!("could not cache definition {}: {e}", path.display());
        }
    }
}

/// Keychron Launcher's definitions (VIA compiled format), covering boards VIA doesn't list.
const KEYCHRON_DEFINITIONS: &str = "https://launcher.keychron.com/static/device";

fn download(vpid: u32) -> Result<String> {
    let mut last_err = None;
    let urls = [
        format!("{VIA_DEFINITIONS}/v3/{vpid}.json"),
        format!("{VIA_DEFINITIONS}/v2/{vpid}.json"),
        format!("{KEYCHRON_DEFINITIONS}/{vpid}/json/v3.json"),
        format!("{KEYCHRON_DEFINITIONS}/{vpid}/json/v2.json"),
    ];
    for url in &urls {
        match ureq::get(url).call() {
            Ok(mut resp) => {
                let body = resp.body_mut().read_to_string()?;
                // usevia.app answers unknown ids with its HTML app shell.
                if body.trim_start().starts_with('{') {
                    return Ok(body);
                }
            }
            // 404 just means "not in this repository".
            Err(ureq::Error::StatusCode(_)) => {}
            Err(e) => last_err = Some(e),
        }
    }
    match last_err {
        Some(e) => Err(e).context("could not reach the definition servers (offline?)"),
        None => bail!("neither VIA nor Keychron publish a definition for this keyboard"),
    }
}

/// Where a definition came from, for the status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Cache,
    Downloaded,
    Imported,
}

/// Loads the definition for a keyboard: cache, else download (and cache).
/// Blocking: run off the UI thread.
pub fn load(vendor_id: u16, product_id: u16) -> Result<(Definition, Source)> {
    let vpid = vendor_product_id(vendor_id, product_id);
    if let Some(path) = cache_path(vpid)
        && let Ok(json) = std::fs::read_to_string(&path)
    {
        match Definition::parse(&json) {
            Ok(def) => return Ok((def, Source::Cache)),
            Err(e) => log::warn!("ignoring broken cached definition: {e:#}"),
        }
    }
    let json = download(vpid)?;
    let def = Definition::parse(&json)?;
    save(vpid, &json);
    Ok((def, Source::Downloaded))
}

/// Imports a definition file chosen by the user and caches it for its keyboard.
pub fn import(path: &std::path::Path) -> Result<Definition> {
    let json = std::fs::read_to_string(path)
        .with_context(|| format!("could not read {}", path.display()))?;
    let def = Definition::parse(&json)?;
    save(def.vendor_product_id(), &json);
    Ok(def)
}

/// Forgets the cached definition so the next connect downloads it again.
pub fn forget(vendor_id: u16, product_id: u16) {
    if let Some(path) = cache_path(vendor_product_id(vendor_id, product_id)) {
        let _ = std::fs::remove_file(path);
    }
}
