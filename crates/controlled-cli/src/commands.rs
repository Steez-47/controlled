//! Subcommand implementations.

use std::future::Future;
use std::path::Path;
use std::time::Duration;

use anyhow::{bail, Context};

use crate::benchmark;
use crate::cli::{BenchmarkArgs, Cli, Command, DevicesArgs, ProfilesCommand, RlSetupArgs, WatchArgs};
use crate::client::{telemetry_ws_url, ApiClient};
use crate::config::{self, WatchFileConfig, WatchSettings};
use crate::output::{format_devices, format_game_setup, format_profiles, format_status, Style};
use crate::watcher::{default_scanner, Action, ProcessScanner, RuleSet, SwitchController, Watcher};

pub async fn run(cli: Cli) -> anyhow::Result<()> {
    let style = Style::detect(cli.no_color);
    let api = ApiClient::new(&cli.url)?;
    match cli.command {
        Command::Status => status(&api, cli.json, &style).await,
        Command::Devices(args) => devices(&api, args, cli.json, &style).await,
        Command::Profiles(cmd) => profiles(&api, cmd, cli.json, &style).await,
        Command::Watch(args) => watch(&api, args, &style).await,
        Command::Benchmark(args) => bench(&api, args, &style).await,
        Command::RlSetup(args) => rl_setup(&api, args, cli.json, &style).await,
    }
}

async fn rl_setup(api: &ApiClient, args: RlSetupArgs, json: bool, st: &Style) -> anyhow::Result<()> {
    if args.apply {
        let r = api.apply_game_setup(args.restart_steam, !args.keep_steam_input).await?;
        if json {
            return print_json(&r);
        }
        let result = &r["result"];
        for path in result["updated"].as_array().into_iter().flatten() {
            println!("{} {}", st.green("updated"), path.as_str().unwrap_or_default());
        }
        for path in result["backups"].as_array().into_iter().flatten() {
            println!("{} {}", st.dim("backup "), path.as_str().unwrap_or_default());
        }
        if result["steam_restarted"].as_bool() == Some(true) {
            println!("{}", st.dim("Steam is restarting."));
        } else {
            println!("{}", st.dim("Start Steam and launch the game."));
        }
        println!();
        print!("{}", format_game_setup(&r["report"], st));
        return Ok(());
    }
    let r = api.game_setup().await?;
    if json {
        return print_json(&r);
    }
    print!("{}", format_game_setup(&r, st));
    Ok(())
}

fn print_json(v: &impl serde::Serialize) -> anyhow::Result<()> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}

async fn status(api: &ApiClient, json: bool, st: &Style) -> anyhow::Result<()> {
    let (health, status, profiles) =
        tokio::join!(api.health(), api.driver_status(), api.profiles());
    let (health, status) = (health?, status?);
    let active = profiles
        .ok()
        .map(|p| p.active_profile_id)
        .filter(|id| !id.is_empty());
    if json {
        return print_json(
            &serde_json::json!({ "health": health, "driver": status, "active_profile_id": active }),
        );
    }
    print!(
        "{}",
        format_status(&health, &status, active.as_deref(), api.base_url(), st)
    );
    Ok(())
}

async fn devices(api: &ApiClient, args: DevicesArgs, json: bool, st: &Style) -> anyhow::Result<()> {
    if let Some(id) = &args.select {
        let grab = args.grab.unwrap_or(false);
        let status = api.select_device(id, grab).await?;
        if json {
            return print_json(&status);
        }
        let grab_txt = if status.exclusive_grab {
            "exclusive grab"
        } else {
            "shared"
        };
        println!(
            "{} active device → {} ({grab_txt})",
            st.green("✓"),
            st.bold(&status.active_device_id)
        );
        for w in &status.warnings {
            println!("  ⚠ {w}");
        }
        return Ok(());
    }
    let (devs, status) = tokio::join!(api.devices(), api.driver_status());
    let devs = devs?;
    if json {
        return print_json(&serde_json::json!({ "devices": devs }));
    }
    print!("{}", format_devices(&devs, status.ok().as_ref(), st));
    Ok(())
}

/// Default profile name for an imported file: its stem.
fn default_import_name(path: &Path) -> Option<String> {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

async fn profiles(
    api: &ApiClient,
    cmd: ProfilesCommand,
    json: bool,
    st: &Style,
) -> anyhow::Result<()> {
    match cmd {
        ProfilesCommand::List => {
            let resp = api.profiles().await?;
            if json {
                return print_json(&resp);
            }
            print!("{}", format_profiles(&resp, st));
        }
        ProfilesCommand::Activate { id } => {
            api.activate_profile(&id).await?;
            println!("{} activated profile {}", st.green("✓"), st.bold(&id));
        }
        ProfilesCommand::ImportVdf {
            path,
            name,
            activate,
        } => {
            let bytes =
                std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
            let text = String::from_utf8_lossy(&bytes);
            let name = name.or_else(|| default_import_name(&path));
            let p = api.import_vdf(&text, name.as_deref()).await?;
            println!(
                "{} imported {} as profile {}",
                st.green("✓"),
                path.display(),
                st.bold(&p.id)
            );
            if !p.name.is_empty() {
                println!("  name: {}", p.name);
            }
            if activate {
                api.activate_profile(&p.id).await?;
                println!("{} activated profile {}", st.green("✓"), st.bold(&p.id));
            }
        }
        ProfilesCommand::ExportVdf { id, out } => {
            let vdf = api.export_vdf(&id).await?;
            match out {
                Some(path) => {
                    std::fs::write(&path, &vdf)
                        .with_context(|| format!("writing {}", path.display()))?;
                    eprintln!(
                        "{} wrote {} ({} bytes)",
                        st.green("✓"),
                        path.display(),
                        vdf.len()
                    );
                }
                None => {
                    print!("{vdf}");
                    if !vdf.ends_with('\n') {
                        println!();
                    }
                }
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// watch
// ---------------------------------------------------------------------------

/// Something that can activate a profile (the daemon, or a dry-run logger).
pub trait Activator {
    fn activate(&self, profile_id: &str) -> impl Future<Output = anyhow::Result<()>> + Send;
}

impl Activator for ApiClient {
    async fn activate(&self, profile_id: &str) -> anyhow::Result<()> {
        self.activate_profile(profile_id).await.map(|_| ())
    }
}

/// Dry run: every activation "succeeds" without touching the daemon.
pub struct DryRun;

impl Activator for DryRun {
    async fn activate(&self, _profile_id: &str) -> anyhow::Result<()> {
        Ok(())
    }
}

/// Outcome of one watcher tick, for logging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TickEvent {
    Switched(Action),
    SwitchFailed(Action, String),
    ScanFailed(String),
}

/// Run one scan → decide → activate cycle.
pub async fn watch_tick<S: ProcessScanner, A: Activator>(
    w: &mut Watcher<S>,
    activator: &A,
) -> Option<TickEvent> {
    let action = match w.step() {
        Ok((_, action)) => action?,
        Err(e) => return Some(TickEvent::ScanFailed(e.to_string())),
    };
    Some(match activator.activate(&action.profile_id).await {
        Ok(()) => {
            w.controller.mark_applied(&action.profile_id);
            TickEvent::Switched(action)
        }
        Err(e) => TickEvent::SwitchFailed(action, format!("{e:#}")),
    })
}

fn now_hms() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!(
        "{:02}:{:02}:{:02}Z",
        (secs / 3600) % 24,
        (secs / 60) % 60,
        secs % 60
    )
}

fn log_event(ev: &TickEvent, dry_run: bool, st: &Style) {
    let ts = st.dim(&now_hms());
    match ev {
        TickEvent::Switched(a) => {
            let tag = if dry_run {
                st.yellow("[dry-run]")
            } else {
                st.green("✓")
            };
            println!("{ts} {tag} {a}");
        }
        TickEvent::SwitchFailed(a, e) => {
            let first = e.lines().next().unwrap_or(e);
            eprintln!("{ts} {} {a}: {first} (will retry)", st.red("✗"));
        }
        TickEvent::ScanFailed(e) => eprintln!("{ts} {} process scan failed: {e}", st.red("✗")),
    }
}

fn resolve_settings(args: &WatchArgs) -> anyhow::Result<WatchSettings> {
    let file = args
        .config
        .as_deref()
        .map(WatchFileConfig::load)
        .transpose()?;
    config::resolve(
        &args.rules,
        args.fallback.as_deref(),
        args.interval_ms,
        args.launch_scans,
        args.exit_scans,
        file,
    )
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = term.recv() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

async fn watch(api: &ApiClient, args: WatchArgs, st: &Style) -> anyhow::Result<()> {
    let settings = resolve_settings(&args)?;
    let dry_run = args.dry_run;

    // Learn the current profile (for fallback default + validation).
    let (active_now, known_ids) = match api.profiles().await {
        Ok(p) => (
            Some(p.active_profile_id.clone()).filter(|s| !s.is_empty()),
            Some(p.profiles.into_iter().map(|p| p.id).collect::<Vec<_>>()),
        ),
        Err(e) if dry_run => {
            eprintln!(
                "{} daemon unreachable, continuing dry run: {}",
                st.yellow("⚠"),
                format!("{e:#}").lines().next().unwrap_or("")
            );
            (None, None)
        }
        Err(e) => return Err(e),
    };
    if let Some(ids) = &known_ids {
        let wanted = settings
            .rules
            .iter()
            .map(|r| r.profile.as_str())
            .chain(settings.fallback.as_deref());
        let missing: Vec<&str> = wanted.filter(|id| !ids.iter().any(|k| k == id)).collect();
        if !missing.is_empty() {
            bail!(
                "unknown profile id(s): {} — see `controlled profiles list`",
                missing.join(", ")
            );
        }
    }

    let fallback = if args.no_revert {
        None
    } else {
        settings.fallback.clone().or_else(|| active_now.clone())
    };
    let controller = SwitchController::new(settings.debounce, fallback.clone(), active_now.clone());
    let rules = RuleSet::new(settings.rules.clone());

    println!(
        "{} watching {} rule(s) every {} ms{}",
        st.bold("controlled watch"),
        rules.rules().len(),
        settings.interval_ms,
        if dry_run { " (dry run)" } else { "" }
    );
    for (i, r) in rules.rules().iter().enumerate() {
        println!("  {}. {r}", i + 1);
    }
    match &fallback {
        Some(f) => println!("  fallback → {f}"),
        None => println!("  fallback → (keep game profile)"),
    }
    println!(
        "  debounce: launch {} scan(s), exit {} scan(s)",
        settings.debounce.launch_scans, settings.debounce.exit_scans
    );

    let mut watcher = Watcher::new(default_scanner(), rules, controller);
    let mut ticker = tokio::time::interval(Duration::from_millis(settings.interval_ms));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let shutdown = shutdown_signal();
    tokio::pin!(shutdown);

    loop {
        tokio::select! {
            _ = &mut shutdown => break,
            _ = ticker.tick() => {
                let ev = if dry_run { watch_tick(&mut watcher, &DryRun).await } else { watch_tick(&mut watcher, api).await };
                if let Some(ev) = ev {
                    if let TickEvent::ScanFailed(_) = &ev {
                        if cfg!(not(target_os = "linux")) {
                            log_event(&ev, dry_run, st);
                            bail!("process watching is unsupported on this platform");
                        }
                    }
                    log_event(&ev, dry_run, st);
                }
            }
        }
    }

    // Restore the fallback if we leave while a game profile is applied.
    if let Some(a) = watcher.controller.shutdown_action() {
        let res = if dry_run {
            Ok(())
        } else {
            api.activate(&a.profile_id).await
        };
        match res {
            Ok(()) => println!("{} stopping: restored '{}'", st.green("✓"), a.profile_id),
            Err(e) => eprintln!(
                "{} stopping: could not restore '{}': {e:#}",
                st.red("✗"),
                a.profile_id
            ),
        }
    } else {
        println!("stopping.");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// benchmark
// ---------------------------------------------------------------------------

async fn bench(api: &ApiClient, args: BenchmarkArgs, st: &Style) -> anyhow::Result<()> {
    let ws = telemetry_ws_url(api.base_url());
    eprintln!("Sampling {ws} for {:.1}s — sweep the left stick around its full range for a circularity snapshot…", args.seconds);
    let summary = benchmark::run(&ws, args.seconds).await?;
    print!("{}", summary.render(st));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watcher::{Debounce, ProcessInfo, Rule};
    use std::sync::Mutex;

    struct Script(Vec<Vec<ProcessInfo>>, usize);
    impl ProcessScanner for Script {
        fn scan(&mut self) -> std::io::Result<Vec<ProcessInfo>> {
            let i = self.1.min(self.0.len() - 1);
            self.1 += 1;
            Ok(self.0[i].clone())
        }
    }

    #[derive(Default)]
    struct Recorder {
        calls: Mutex<Vec<String>>,
        fail_next: Mutex<u32>,
    }
    impl Activator for Recorder {
        async fn activate(&self, id: &str) -> anyhow::Result<()> {
            self.calls.lock().unwrap().push(id.to_string());
            let mut f = self.fail_next.lock().unwrap();
            if *f > 0 {
                *f -= 1;
                bail!("connection refused");
            }
            Ok(())
        }
    }

    fn rl() -> ProcessInfo {
        ProcessInfo::new(
            4242,
            "RocketLeague.ex",
            &[r"Z:\steam\steamapps\common\rocketleague\Binaries\Win64\RocketLeague.exe"],
        )
    }

    #[tokio::test]
    async fn end_to_end_launch_exit_with_retry() {
        let idle = vec![ProcessInfo::new(1, "systemd", &["/sbin/init"])];
        let mut with_rl = idle.clone();
        with_rl.push(rl());
        let mut w = Watcher::new(
            Script(
                vec![
                    idle.clone(),
                    with_rl.clone(),
                    with_rl.clone(),
                    with_rl,
                    idle.clone(),
                    idle,
                ],
                0,
            ),
            RuleSet::new(vec![Rule::new("RocketLeague.exe", "rl-pro-square")]),
            SwitchController::new(
                Debounce {
                    launch_scans: 1,
                    exit_scans: 2,
                },
                Some("rl-native-cross".into()),
                Some("rl-native-cross".into()),
            ),
        );
        let rec = Recorder::default();
        *rec.fail_next.lock().unwrap() = 1;

        assert_eq!(watch_tick(&mut w, &rec).await, None);
        assert!(matches!(
            watch_tick(&mut w, &rec).await,
            Some(TickEvent::SwitchFailed(_, _))
        ));
        assert!(
            matches!(watch_tick(&mut w, &rec).await, Some(TickEvent::Switched(a)) if a.profile_id == "rl-pro-square")
        );
        assert_eq!(watch_tick(&mut w, &rec).await, None);
        assert_eq!(watch_tick(&mut w, &rec).await, None, "exit debounce");
        assert!(
            matches!(watch_tick(&mut w, &rec).await, Some(TickEvent::Switched(a)) if a.profile_id == "rl-native-cross")
        );
        assert_eq!(
            *rec.calls.lock().unwrap(),
            vec!["rl-pro-square", "rl-pro-square", "rl-native-cross"]
        );
        assert_eq!(w.controller.shutdown_action(), None);
    }

    #[tokio::test]
    async fn dry_run_marks_applied() {
        let mut w = Watcher::new(
            Script(vec![vec![rl()]], 0),
            RuleSet::new(vec![Rule::new("rocketleague", "rl")]),
            SwitchController::new(
                Debounce::default(),
                Some("base".into()),
                Some("base".into()),
            ),
        );
        assert!(matches!(
            watch_tick(&mut w, &DryRun).await,
            Some(TickEvent::Switched(_))
        ));
        assert_eq!(watch_tick(&mut w, &DryRun).await, None);
        assert_eq!(w.controller.shutdown_action().unwrap().profile_id, "base");
    }

    #[test]
    fn import_name_defaults_to_file_stem() {
        assert_eq!(
            default_import_name(Path::new("/x/My Steam Config.vdf")).as_deref(),
            Some("My Steam Config")
        );
        assert_eq!(default_import_name(Path::new("/")), None);
    }
}
