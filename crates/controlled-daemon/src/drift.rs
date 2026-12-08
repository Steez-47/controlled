//! Persistence of the stick drift settings (`anti-drift.json`).

use std::fs;
use std::io;
use std::path::Path;

use controlled_driver::AntiDriftConfig;
use tracing::warn;

use crate::settings::write_atomic;

const FILE: &str = "anti-drift.json";

/// Missing or unreadable files mean mitigation is off.
pub fn load(config_root: &Path) -> AntiDriftConfig {
    let path = config_root.join(FILE);
    match fs::read_to_string(&path) {
        Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
            warn!("ignoring unreadable {}: {e}", path.display());
            AntiDriftConfig::default()
        }),
        Err(_) => AntiDriftConfig::default(),
    }
}

pub fn save(config_root: &Path, config: &AntiDriftConfig) -> io::Result<()> {
    fs::create_dir_all(config_root)?;
    let json = serde_json::to_vec_pretty(config).map_err(io::Error::other)?;
    write_atomic(&config_root.join(FILE), &json)
}
