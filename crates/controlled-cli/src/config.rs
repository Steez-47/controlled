//! `controlled watch --config <file>`: TOML or JSON watcher configuration.
//!
//! ```toml
//! fallback = "rl-native-cross"
//! interval_ms = 1000
//! launch_scans = 1
//! exit_scans = 2
//!
//! [[rule]]
//! process = "RocketLeague.exe"
//! profile = "rl-pro-square"
//! ```
//!
//! JSON uses the same keys (`"rule": [{ "process": ..., "profile": ... }]`;
//! `rules` is accepted as an alias in both formats).

use std::path::Path;

use anyhow::{bail, Context};
use serde::Deserialize;

use crate::watcher::{Debounce, Rule};

pub const DEFAULT_INTERVAL_MS: u64 = 1000;
pub const MIN_INTERVAL_MS: u64 = 50;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WatchFileConfig {
    #[serde(default)]
    pub fallback: Option<String>,
    #[serde(default)]
    pub interval_ms: Option<u64>,
    #[serde(default)]
    pub launch_scans: Option<u32>,
    #[serde(default)]
    pub exit_scans: Option<u32>,
    #[serde(default, alias = "rules")]
    pub rule: Vec<Rule>,
}

impl WatchFileConfig {
    /// Parse by extension: `.json` → JSON, anything else → TOML.
    pub fn parse(text: &str, path_hint: &Path) -> anyhow::Result<Self> {
        let is_json = path_hint
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"));
        let cfg: Self = if is_json {
            serde_json::from_str(text).context("invalid JSON watch config")?
        } else {
            toml::from_str(text).context("invalid TOML watch config")?
        };
        for r in &cfg.rule {
            r.validate().map_err(anyhow::Error::msg)?;
        }
        Ok(cfg)
    }

    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        Self::parse(&text, path).with_context(|| format!("in {}", path.display()))
    }
}

/// Fully resolved watcher settings (CLI flags override the config file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchSettings {
    pub rules: Vec<Rule>,
    pub fallback: Option<String>,
    pub interval_ms: u64,
    pub debounce: Debounce,
}

/// Merge CLI values with an optional config file. CLI rules take priority
/// (are checked first), followed by config rules in file order.
pub fn resolve(
    cli_rules: &[Rule],
    cli_fallback: Option<&str>,
    cli_interval_ms: Option<u64>,
    cli_launch_scans: Option<u32>,
    cli_exit_scans: Option<u32>,
    file: Option<WatchFileConfig>,
) -> anyhow::Result<WatchSettings> {
    let file = file.unwrap_or_default();
    let mut rules: Vec<Rule> = cli_rules.to_vec();
    rules.extend(file.rule);
    if rules.is_empty() {
        bail!("no rules: pass --rule PROCESS=PROFILE_ID (e.g. --rule RocketLeague.exe=rl-pro-square) or --config <file>");
    }
    let interval_ms = cli_interval_ms
        .or(file.interval_ms)
        .unwrap_or(DEFAULT_INTERVAL_MS);
    if interval_ms < MIN_INTERVAL_MS {
        bail!("--interval-ms must be at least {MIN_INTERVAL_MS}");
    }
    let defaults = Debounce::default();
    Ok(WatchSettings {
        rules,
        fallback: cli_fallback
            .map(str::to_string)
            .or(file.fallback)
            .filter(|f| !f.trim().is_empty()),
        interval_ms,
        debounce: Debounce {
            launch_scans: cli_launch_scans
                .or(file.launch_scans)
                .unwrap_or(defaults.launch_scans)
                .max(1),
            exit_scans: cli_exit_scans
                .or(file.exit_scans)
                .unwrap_or(defaults.exit_scans)
                .max(1),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOML: &str = r#"
fallback = "rl-native-cross"
interval_ms = 500
exit_scans = 4

[[rule]]
process = "RocketLeague.exe"
profile = "rl-pro-square"

[[rule]]
process = "steam"
profile = "desktop"
"#;

    #[test]
    fn parses_toml() {
        let c = WatchFileConfig::parse(TOML, Path::new("watch.toml")).unwrap();
        assert_eq!(c.fallback.as_deref(), Some("rl-native-cross"));
        assert_eq!(c.interval_ms, Some(500));
        assert_eq!(c.exit_scans, Some(4));
        assert_eq!(
            c.rule,
            vec![
                Rule::new("RocketLeague.exe", "rl-pro-square"),
                Rule::new("steam", "desktop")
            ]
        );
    }

    #[test]
    fn parses_json_with_alias() {
        let json = r#"{ "fallback": "default", "rules": [{ "process": "RocketLeague.exe", "profile": "rl" }] }"#;
        let c = WatchFileConfig::parse(json, Path::new("w.JSON")).unwrap();
        assert_eq!(c.rule, vec![Rule::new("RocketLeague.exe", "rl")]);
        assert_eq!(c.fallback.as_deref(), Some("default"));
    }

    #[test]
    fn shipped_example_config_parses() {
        let c = WatchFileConfig::parse(
            include_str!("../watch.example.toml"),
            Path::new("watch.toml"),
        )
        .unwrap();
        assert_eq!(c.rule, vec![Rule::new("RocketLeague.exe", "rl-pro-square")]);
        assert_eq!(c.fallback.as_deref(), Some("rl-native-cross"));
    }

    #[test]
    fn rejects_bad_config() {
        assert!(WatchFileConfig::parse("bogus = 1", Path::new("w.toml")).is_err());
        assert!(WatchFileConfig::parse(
            "[[rule]]\nprocess = \"\"\nprofile = \"x\"",
            Path::new("w.toml")
        )
        .is_err());
    }

    #[test]
    fn cli_overrides_and_prepends() {
        let file = WatchFileConfig::parse(TOML, Path::new("watch.toml")).unwrap();
        let s = resolve(
            &[Rule::new("sl.exe", "sideswipe")],
            Some("cli-fallback"),
            None,
            Some(3),
            None,
            Some(file),
        )
        .unwrap();
        assert_eq!(s.rules[0], Rule::new("sl.exe", "sideswipe"));
        assert_eq!(s.rules.len(), 3);
        assert_eq!(s.fallback.as_deref(), Some("cli-fallback"));
        assert_eq!(s.interval_ms, 500);
        assert_eq!(
            s.debounce,
            Debounce {
                launch_scans: 3,
                exit_scans: 4
            }
        );
    }

    #[test]
    fn defaults_and_validation() {
        let s = resolve(&[Rule::new("a", "b")], None, None, None, None, None).unwrap();
        assert_eq!(s.interval_ms, DEFAULT_INTERVAL_MS);
        assert_eq!(s.debounce, Debounce::default());
        assert_eq!(s.fallback, None);
        assert!(resolve(&[], None, None, None, None, None).is_err());
        assert!(resolve(&[Rule::new("a", "b")], None, Some(10), None, None, None).is_err());
    }
}
