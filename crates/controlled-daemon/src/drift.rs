//! Persistence of the stick drift settings (`anti-drift.json`).

use std::fs;
use std::io;
use std::path::Path;

use controlled_driver::{AntiDriftConfig, AntiDriftStick, DriftLevel};
use tracing::warn;

use crate::settings::write_atomic;

const FILE: &str = "anti-drift.json";

/// Missing or unreadable files mean mitigation is off.
pub fn load(config_root: &Path) -> AntiDriftConfig {
    let path = config_root.join(FILE);
    let mut config: AntiDriftConfig = match fs::read_to_string(&path) {
        Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
            warn!("ignoring unreadable {}: {e}", path.display());
            AntiDriftConfig::default()
        }),
        Err(_) => AntiDriftConfig::default(),
    };
    // Presets are persisted as numbers. Upgrade only exact factory values,
    // leaving manual tuning and measured centres alone.
    for stick in [&mut config.left, &mut config.right] {
        let current = AntiDriftStick::preset(stick.level);
        let old = match stick.level {
            DriftLevel::Light => AntiDriftStick { smoothing_ms: 8.0, hold_threshold: 0.0, ..current },
            DriftLevel::Medium => {
                AntiDriftStick { smoothing_ms: 18.0, hold_threshold: 0.008, spike_filter_ms: 6.0, ..current }
            }
            _ => continue,
        };
        if *stick == old {
            *stick = current;
        }
    }
    config
}

pub fn save(config_root: &Path, config: &AntiDriftConfig) -> io::Result<()> {
    fs::create_dir_all(config_root)?;
    let json = serde_json::to_vec_pretty(config).map_err(io::Error::other)?;
    write_atomic(&config_root.join(FILE), &json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrades_only_unchanged_factory_settings() {
        let root = std::env::temp_dir().join(format!("controlled-drift-{}", std::process::id()));
        let light = AntiDriftStick::preset(DriftLevel::Light);
        let medium = AntiDriftStick::preset(DriftLevel::Medium);
        let old = AntiDriftConfig {
            left: AntiDriftStick { smoothing_ms: 8.0, hold_threshold: 0.0, ..light },
            right: AntiDriftStick { smoothing_ms: 18.0, hold_threshold: 0.008, spike_filter_ms: 6.0, ..medium },
        };
        save(&root, &old).unwrap();
        assert_eq!(load(&root), AntiDriftConfig { left: light, right: medium });
        let tuned = AntiDriftConfig {
            left: AntiDriftStick { level: DriftLevel::Custom, ..old.left },
            right: AntiDriftStick { center_x: 0.01, ..old.right },
        };
        save(&root, &tuned).unwrap();
        assert_eq!(load(&root), tuned);
        fs::remove_file(root.join(FILE)).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
