//! Command-line interface definition.

use std::path::PathBuf;

use clap::{ArgAction, Args, Parser, Subcommand};

use crate::client::DEFAULT_URL;
use crate::watcher::Rule;

#[derive(Debug, Parser)]
#[command(
    name = "controlled",
    version,
    about = "Controlled — Rocket League deadzone studio CLI",
    long_about = "Command-line companion for the Controlled daemon: status, device selection, \
                  profile management, Steam .vdf import/export, automatic per-game profile switching \
                  and telemetry benchmarking.",
    propagate_version = true
)]
pub struct Cli {
    /// Daemon base URL.
    #[arg(long, global = true, env = "CONTROLLED_URL", default_value = DEFAULT_URL)]
    pub url: String,

    /// Print raw JSON instead of formatted output (status, devices, profiles list).
    #[arg(long, global = true)]
    pub json: bool,

    /// Disable ANSI colours (also honoured: NO_COLOR).
    #[arg(long, global = true)]
    pub no_color: bool,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Daemon health, virtual gamepad, active device, grab state and warnings.
    Status,
    /// List detected controllers; optionally select one.
    Devices(DevicesArgs),
    /// Manage profiles.
    #[command(subcommand)]
    Profiles(ProfilesCommand),
    /// Automatically switch profiles when a game process starts/stops.
    Watch(WatchArgs),
    /// Stream /ws/telemetry and report rate, latency, reach and circularity.
    Benchmark(BenchmarkArgs),
    /// Check (and fix) that Rocket League under Steam/Proton sees only the
    /// virtual pad: no duplicate physical / Steam Input controller.
    RlSetup(RlSetupArgs),
}

#[derive(Debug, Args)]
pub struct RlSetupArgs {
    /// Write the hide-duplicates launch options (and disable Steam Input) into
    /// Steam's localconfig.vdf. Steam must be closed unless --restart-steam.
    #[arg(long)]
    pub apply: bool,

    /// With --apply: exit Steam, write the config, and start Steam again.
    #[arg(long, requires = "apply")]
    pub restart_steam: bool,

    /// With --apply: leave the per-game Steam Input setting untouched.
    #[arg(long, requires = "apply")]
    pub keep_steam_input: bool,
}

#[derive(Debug, Args)]
pub struct DevicesArgs {
    /// Device id to make the active input (e.g. `simulator`, `event7`).
    #[arg(long, value_name = "ID")]
    pub select: Option<String>,

    /// Exclusively grab the selected device (EVIOCGRAB) so games only see the
    /// virtual pad. `--grab` alone means true.
    #[arg(long, requires = "select", action = ArgAction::Set, num_args = 0..=1, default_missing_value = "true", value_name = "BOOL")]
    pub grab: Option<bool>,
}

#[derive(Debug, Subcommand)]
pub enum ProfilesCommand {
    /// List profiles (● marks the active one).
    List,
    /// Activate a profile immediately.
    Activate { id: String },
    /// Import a Steam Input `.vdf` controller config as a new profile.
    ImportVdf {
        path: PathBuf,
        /// Profile name (default: the file name).
        #[arg(long)]
        name: Option<String>,
        /// Activate the imported profile.
        #[arg(long)]
        activate: bool,
    },
    /// Export a profile as a Steam Input `.vdf` (stdout unless --out).
    ExportVdf {
        id: String,
        #[arg(long, short)]
        out: Option<PathBuf>,
    },
}

#[derive(Debug, Args)]
pub struct WatchArgs {
    /// PROCESS=PROFILE_ID, highest priority first. Repeatable.
    /// PROCESS is case-insensitive; `.exe` optional; `*`/`?` wildcards; a
    /// pattern containing `/` or `\` matches anywhere in the command line.
    #[arg(long = "rule", short = 'r', value_name = "PROCESS=PROFILE")]
    pub rules: Vec<Rule>,

    /// Profile to activate when no rule matches (default: the profile active when the watcher started).
    #[arg(long, value_name = "PROFILE_ID")]
    pub fallback: Option<String>,

    /// Don't revert at all when the game exits (keep the game profile).
    #[arg(long, conflicts_with = "fallback")]
    pub no_revert: bool,

    /// Process scan interval in milliseconds [default: 1000].
    #[arg(long, value_name = "MS")]
    pub interval_ms: Option<u64>,

    /// TOML or JSON config with `fallback`, `interval_ms`, `[[rule]] process/profile`.
    #[arg(long, short, value_name = "FILE")]
    pub config: Option<PathBuf>,

    /// Consecutive scans a game must be seen before switching [default: 1].
    #[arg(long, value_name = "N")]
    pub launch_scans: Option<u32>,

    /// Consecutive scans without the game before reverting [default: 2].
    #[arg(long, value_name = "N")]
    pub exit_scans: Option<u32>,

    /// Log what would be switched without calling the daemon.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Args)]
pub struct BenchmarkArgs {
    /// Seconds to sample.
    #[arg(long, short, default_value_t = 5.0, value_parser = parse_seconds)]
    pub seconds: f64,
}

fn parse_seconds(s: &str) -> Result<f64, String> {
    let v: f64 = s.parse().map_err(|_| format!("'{s}' is not a number"))?;
    if v.is_finite() && v > 0.0 && v <= 3600.0 {
        Ok(v)
    } else {
        Err("must be between 0 and 3600 seconds".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("controlled").chain(args.iter().copied()))
    }

    #[test]
    fn clap_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn status_and_global_url() {
        let c = parse(&["--url", "http://box:1", "status"]).unwrap();
        assert_eq!(c.url, "http://box:1");
        assert!(matches!(c.command, Command::Status));
        let c = parse(&["status", "--json"]).unwrap();
        assert!(c.json);
    }

    #[test]
    fn devices_select_and_grab() {
        let c = parse(&["devices"]).unwrap();
        let Command::Devices(d) = c.command else {
            panic!()
        };
        assert_eq!((d.select, d.grab), (None, None));

        let c = parse(&["devices", "--select", "event7", "--grab"]).unwrap();
        let Command::Devices(d) = c.command else {
            panic!()
        };
        assert_eq!((d.select.as_deref(), d.grab), (Some("event7"), Some(true)));

        let c = parse(&["devices", "--select", "event7", "--grab", "false"]).unwrap();
        let Command::Devices(d) = c.command else {
            panic!()
        };
        assert_eq!(d.grab, Some(false));

        assert!(
            parse(&["devices", "--grab", "true"]).is_err(),
            "--grab requires --select"
        );
        assert!(parse(&["devices", "--select", "x", "--grab", "maybe"]).is_err());
    }

    #[test]
    fn profiles_subcommands() {
        assert!(matches!(
            parse(&["profiles", "list"]).unwrap().command,
            Command::Profiles(ProfilesCommand::List)
        ));
        let Command::Profiles(ProfilesCommand::Activate { id }) =
            parse(&["profiles", "activate", "rl-pro-square"])
                .unwrap()
                .command
        else {
            panic!()
        };
        assert_eq!(id, "rl-pro-square");

        let Command::Profiles(ProfilesCommand::ImportVdf {
            path,
            name,
            activate,
        }) = parse(&[
            "profiles",
            "import-vdf",
            "cfg.vdf",
            "--name",
            "My Steam",
            "--activate",
        ])
        .unwrap()
        .command
        else {
            panic!()
        };
        assert_eq!(
            (path, name.as_deref(), activate),
            (PathBuf::from("cfg.vdf"), Some("My Steam"), true)
        );

        let Command::Profiles(ProfilesCommand::ExportVdf { id, out }) =
            parse(&["profiles", "export-vdf", "rl", "--out", "x.vdf"])
                .unwrap()
                .command
        else {
            panic!()
        };
        assert_eq!((id.as_str(), out), ("rl", Some(PathBuf::from("x.vdf"))));
        assert!(parse(&["profiles", "activate"]).is_err());
    }

    #[test]
    fn watch_args() {
        let c = parse(&[
            "watch",
            "--rule",
            "RocketLeague.exe=rl-pro-square",
            "-r",
            "steam=desktop",
            "--fallback",
            "rl-native-cross",
            "--interval-ms",
            "500",
            "--dry-run",
        ])
        .unwrap();
        let Command::Watch(w) = c.command else {
            panic!()
        };
        assert_eq!(
            w.rules,
            vec![
                Rule::new("RocketLeague.exe", "rl-pro-square"),
                Rule::new("steam", "desktop")
            ]
        );
        assert_eq!(w.fallback.as_deref(), Some("rl-native-cross"));
        assert_eq!(w.interval_ms, Some(500));
        assert!(w.dry_run);
        assert!(parse(&["watch", "--rule", "no-equals-sign"]).is_err());
        assert!(parse(&["watch", "--fallback", "a", "--no-revert"]).is_err());
    }

    #[test]
    fn benchmark_seconds() {
        let Command::Benchmark(b) = parse(&["benchmark"]).unwrap().command else {
            panic!()
        };
        assert_eq!(b.seconds, 5.0);
        let Command::Benchmark(b) = parse(&["benchmark", "--seconds", "2.5"]).unwrap().command
        else {
            panic!()
        };
        assert_eq!(b.seconds, 2.5);
        assert!(parse(&["benchmark", "--seconds", "0"]).is_err());
        assert!(parse(&["benchmark", "--seconds", "abc"]).is_err());
    }
}
