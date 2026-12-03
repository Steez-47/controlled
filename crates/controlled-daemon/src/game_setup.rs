//! Rocket League + Steam/Proton integration: make the game see exactly one
//! controller, the "Controlled Virtual Gamepad".
//!
//! `EVIOCGRAB` only hides the physical pad's evdev node. Under Proton the game
//! can still reach the physical controller through `/dev/hidraw*` (Wine's
//! winebus hidraw backend and SDL's HIDAPI driver), and with Steam Input on,
//! Steam adds its own virtual pad (`28de:11ff`) built from the physical one.
//! Either way the game sees a second controller: Start/Options on it joins a
//! split-screen player, and whichever pad enumerates first becomes player 1.
//!
//! Proton's winebus and SDL both honour `SDL_GAMECONTROLLER_IGNORE_DEVICES(_EXCEPT)`,
//! so a launch option that allows only our `045e:028e` pad fixes it for
//! every backend, whatever the (easily reset) per-game Steam Input setting is.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::vdf_text::VdfDoc;

pub const RL_APP_ID: &str = "252950";
pub const RL_NAME: &str = "Rocket League";
const RL_EXE: &str = "rocketleague.exe";

/// Our virtual pad's ids (Xbox 360 wired).
pub const VIRTUAL_PAD: (u16, u16) = (0x045e, 0x028e);
/// Steam Input's virtual pad ids.
pub const STEAM_VIRTUAL_PAD: (u16, u16) = (0x28de, 0x11ff);

pub const ENV_IGNORE: &str = "SDL_GAMECONTROLLER_IGNORE_DEVICES";
pub const ENV_EXCEPT: &str = "SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT";
pub const ENV_NO_HIDRAW: &str = "PROTON_DISABLE_HIDRAW";

const LAUNCH_PATH: [&str; 7] = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps", RL_APP_ID, "LaunchOptions"];
const STEAM_INPUT_PATH: [&str; 4] = ["UserLocalConfigStore", "apps", RL_APP_ID, "UseSteamControllerConfig"];
const LAST_PLAYED_PATH: [&str; 7] = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps", RL_APP_ID, "LastPlayed"];

/// `0xVVVV/0xPPPP`, the SDL / Proton device-list format.
pub fn vidpid(v: u16, p: u16) -> String {
    format!("0x{v:04x}/0x{p:04x}")
}

/// A physical controller that must stay hidden from the game.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PhysicalPad {
    pub vendor_id: u16,
    pub product_id: u16,
    pub name: String,
}

/// PlayStation pads Proton talks to over hidraw by default (the same list
/// Proton's own script disables for one title): DS4 v1/v2, the DS4 USB
/// wireless adapter, DualSense and DualSense Edge. Always hidden, so the
/// launch options stay correct even if they were applied with the pad unplugged.
pub const KNOWN_HIDRAW_PADS: [(u16, u16); 5] =
    [(0x054c, 0x05c4), (0x054c, 0x09cc), (0x054c, 0x0ba0), (0x054c, 0x0ce6), (0x054c, 0x0df2)];

/// Controller ids that games must not see: the connected physical pads plus
/// the PlayStation pads Proton opens over hidraw.
pub fn hidden_ids(physical: &[PhysicalPad]) -> BTreeSet<(u16, u16)> {
    physical
        .iter()
        .map(|p| (p.vendor_id, p.product_id))
        .chain(KNOWN_HIDRAW_PADS)
        .filter(|id| *id != VIRTUAL_PAD && *id != STEAM_VIRTUAL_PAD && id.0 != 0)
        .collect()
}

/// The launch-option prefix that hides everything but our virtual pad.
pub fn launch_env(physical: &[PhysicalPad]) -> String {
    let ids = hidden_ids(physical);
    let mut ignore: Vec<String> = ids.iter().map(|(v, p)| vidpid(*v, *p)).collect();
    ignore.push(vidpid(STEAM_VIRTUAL_PAD.0, STEAM_VIRTUAL_PAD.1));
    let mut out = format!(
        "{ENV_EXCEPT}={} {ENV_IGNORE}={}",
        vidpid(VIRTUAL_PAD.0, VIRTUAL_PAD.1),
        ignore.join(",")
    );
    if !ids.is_empty() {
        let hidraw: Vec<String> = ids.iter().map(|(v, p)| vidpid(*v, *p)).collect();
        out.push_str(&format!(" {ENV_NO_HIDRAW}={}", hidraw.join(",")));
    }
    out
}

fn is_our_var(token: &str) -> bool {
    [ENV_EXCEPT, ENV_IGNORE, ENV_NO_HIDRAW].iter().any(|v| token.strip_prefix(v).is_some_and(|r| r.starts_with('=')))
}

/// Merge our env prefix into existing Steam launch options, replacing any
/// previous values of our variables and keeping everything else.
pub fn merge_launch_options(existing: &str, env: &str) -> String {
    let kept: Vec<&str> = existing.split_whitespace().filter(|t| !is_our_var(t)).collect();
    let rest = kept.join(" ");
    if rest.is_empty() {
        format!("{env} %command%")
    } else if rest.contains("%command%") {
        format!("{env} {rest}")
    } else {
        // Plain game arguments (e.g. `-nomovie`) go after the command.
        format!("{env} %command% {rest}")
    }
}

/// Value of `VAR=` inside a launch-option string or environment, if any.
fn env_value<'a>(tokens: impl Iterator<Item = &'a str>, var: &str) -> Option<String> {
    tokens
        .filter_map(|t| t.strip_prefix(var).and_then(|r| r.strip_prefix('=')))
        .last()
        .map(|v| v.trim_matches(|c| c == '"' || c == '\'').to_string())
}

fn list_contains(list: &str, id: (u16, u16)) -> bool {
    list.to_ascii_lowercase().split(',').any(|e| e.trim() == vidpid(id.0, id.1))
}

/// Whether an env setting makes the game see only our virtual pad.
pub fn env_hides_duplicates(except: Option<&str>, ignore: Option<&str>, physical: &[PhysicalPad]) -> bool {
    if let Some(except) = except.filter(|e| !e.trim().is_empty()) {
        // Allow-list mode: everything not listed is hidden.
        return list_contains(except, VIRTUAL_PAD);
    }
    let Some(ignore) = ignore else { return false };
    list_contains(ignore, STEAM_VIRTUAL_PAD)
        && physical.iter().all(|p| list_contains(ignore, (p.vendor_id, p.product_id)))
}

/// Whether Steam launch options already hide duplicates.
pub fn launch_options_ok(opts: &str, physical: &[PhysicalPad]) -> bool {
    let except = env_value(opts.split_whitespace(), ENV_EXCEPT);
    let ignore = env_value(opts.split_whitespace(), ENV_IGNORE);
    env_hides_duplicates(except.as_deref(), ignore.as_deref(), physical)
}

pub fn steam_input_label(v: Option<u8>) -> &'static str {
    // Values from Steam's own UI (AppProperties_SteamInputOff/DefaultSettings/On).
    match v {
        Some(0) => "Disabled",
        Some(2) => "Enabled (forced on)",
        Some(1) | None => "Use default settings",
        Some(_) => "Unknown",
    }
}

// ---------------------------------------------------------------------------
// Report types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Ok,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Check {
    pub id: String,
    pub level: Level,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SteamAccount {
    pub account_id: String,
    pub localconfig: String,
    pub has_game: bool,
    pub last_played: Option<u64>,
    pub launch_options: String,
    pub launch_options_ok: bool,
    /// Per-game Steam Input: 0 = disabled, 1 = default, 2 = enabled.
    pub steam_input: Option<u8>,
    pub steam_input_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SteamStatus {
    pub root: String,
    pub running: bool,
    pub flatpak: bool,
    pub accounts: Vec<SteamAccount>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceHandle {
    pub pid: u32,
    pub process: String,
    pub node: String,
    pub device: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunningGame {
    pub pids: Vec<u32>,
    pub env_ok: bool,
    pub except: Option<String>,
    pub ignore: Option<String>,
    /// Physical-controller device nodes the game's processes hold open.
    pub physical_handles: Vec<DeviceHandle>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameSetupReport {
    pub supported: bool,
    pub app_id: String,
    pub game: String,
    /// The full recommended Steam launch options (env prefix + `%command%`).
    pub launch_options: String,
    pub hidden_devices: Vec<PhysicalPad>,
    /// Every Proton install carries Controlled's controller hook, so Proton
    /// games hide the physical pad without launch options.
    pub proton_hook: bool,
    pub steam: Option<SteamStatus>,
    pub game_running: Option<RunningGame>,
    pub steam_virtual_pads: Vec<String>,
    pub checks: Vec<Check>,
    /// No warnings or errors.
    pub ok: bool,
    pub can_apply: bool,
}

/// What the engine currently knows (filled in by the API layer).
#[derive(Debug, Clone, Default)]
pub struct EngineFacts {
    pub physical: Vec<PhysicalPad>,
    pub virtual_active: bool,
    pub grabbed: bool,
    pub active_is_physical: bool,
    pub proton_hook: bool,
}

// ---------------------------------------------------------------------------
// Steam discovery
// ---------------------------------------------------------------------------

fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

/// Steam installs: `(root, is_flatpak)`, deduplicated by canonical path.
pub fn steam_roots() -> Vec<(PathBuf, bool)> {
    let h = home();
    let candidates = [
        (h.join(".steam/steam"), false),
        (h.join(".local/share/Steam"), false),
        (h.join(".steam/root"), false),
        (h.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"), true),
        (h.join(".var/app/com.valvesoftware.Steam/.steam/steam"), true),
    ];
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (p, flatpak) in candidates {
        if let Ok(c) = fs::canonicalize(&p) {
            if c.join("userdata").is_dir() && seen.insert(c.clone()) {
                out.push((c, flatpak));
            }
        }
    }
    out
}

fn pid_comm(pid: u32) -> Option<String> {
    fs::read_to_string(format!("/proc/{pid}/comm")).ok().map(|s| s.trim().to_string())
}

/// PID of the running Steam client for an install, if any.
pub fn steam_pid(flatpak: bool) -> Option<u32> {
    let h = home();
    let pidfile = if flatpak { h.join(".var/app/com.valvesoftware.Steam/.steam/steam.pid") } else { h.join(".steam/steam.pid") };
    if let Some(pid) = fs::read_to_string(pidfile).ok().and_then(|s| s.trim().parse::<u32>().ok()) {
        if pid_comm(pid).is_some_and(|c| c.starts_with("steam")) {
            return Some(pid);
        }
    }
    // Fallback: any process named exactly `steam`.
    proc_pids().into_iter().find(|pid| pid_comm(*pid).as_deref() == Some("steam"))
}

fn read_account(localconfig: &Path, physical: &[PhysicalPad]) -> Option<SteamAccount> {
    let text = fs::read_to_string(localconfig).ok()?;
    let doc = VdfDoc::parse(text).map_err(|e| warn!("cannot parse {}: {e}", localconfig.display())).ok()?;
    let account_id = localconfig.parent()?.parent()?.file_name()?.to_string_lossy().into_owned();
    let has_game = doc.has_block(&LAUNCH_PATH[..6]) || doc.has_block(&STEAM_INPUT_PATH[..3]);
    let launch = doc.get(&LAUNCH_PATH).unwrap_or_default().to_string();
    let steam_input = doc.get(&STEAM_INPUT_PATH).and_then(|v| v.trim().parse::<u8>().ok());
    Some(SteamAccount {
        account_id,
        localconfig: localconfig.display().to_string(),
        has_game,
        last_played: doc.get(&LAST_PLAYED_PATH).and_then(|v| v.parse().ok()),
        launch_options_ok: launch_options_ok(&launch, physical),
        launch_options: launch,
        steam_input,
        steam_input_label: steam_input_label(steam_input).into(),
    })
}

fn steam_status(physical: &[PhysicalPad]) -> Option<SteamStatus> {
    let (root, flatpak) = steam_roots().into_iter().next()?;
    let mut accounts: Vec<SteamAccount> = fs::read_dir(root.join("userdata"))
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path().join("config/localconfig.vdf"))
        .filter(|p| p.is_file())
        .filter_map(|p| read_account(&p, physical))
        .collect();
    // Accounts that own the game first, most recently played first.
    accounts.sort_by(|a, b| b.has_game.cmp(&a.has_game).then(b.last_played.cmp(&a.last_played)));
    Some(SteamStatus { root: root.display().to_string(), running: steam_pid(flatpak).is_some(), flatpak, accounts })
}

// ---------------------------------------------------------------------------
// Running-game inspection (/proc)
// ---------------------------------------------------------------------------

pub(crate) fn proc_pids() -> Vec<u32> {
    fs::read_dir("/proc")
        .map(|rd| rd.filter_map(|e| e.ok()?.file_name().to_str()?.parse::<u32>().ok()).collect())
        .unwrap_or_default()
}

pub(crate) fn read_environ(pid: u32) -> Option<Vec<String>> {
    let raw = fs::read(format!("/proc/{pid}/environ")).ok()?;
    Some(raw.split(|b| *b == 0).filter(|s| !s.is_empty()).map(|s| String::from_utf8_lossy(s).into_owned()).collect())
}

fn is_game_process(pid: u32, env: &[String]) -> bool {
    let app = |k: &str| env.iter().any(|e| e.strip_prefix(k).is_some_and(|v| v == RL_APP_ID));
    if app("SteamAppId=") || app("SteamGameId=") {
        return true;
    }
    fs::read(format!("/proc/{pid}/cmdline"))
        .map(|c| String::from_utf8_lossy(&c).to_ascii_lowercase().contains(RL_EXE))
        .unwrap_or(false)
}

/// `(vendor, product)` behind a `/dev/hidrawN` node, from sysfs `HID_ID`.
fn hidraw_ids(node: &str) -> Option<(u16, u16)> {
    let name = Path::new(node).file_name()?.to_str()?;
    let uevent = fs::read_to_string(format!("/sys/class/hidraw/{name}/device/uevent")).ok()?;
    let id = uevent.lines().find_map(|l| l.strip_prefix("HID_ID="))?;
    let mut parts = id.split(':');
    let _bus = parts.next()?;
    let v = u32::from_str_radix(parts.next()?, 16).ok()? as u16;
    let p = u32::from_str_radix(parts.next()?, 16).ok()? as u16;
    Some((v, p))
}

/// `(vendor, product)` behind a `/dev/input/eventN` node (physical devices only).
fn event_ids(node: &str) -> Option<(u16, u16)> {
    let name = Path::new(node).file_name()?.to_str()?;
    let sys = Path::new("/sys/class/input").join(name).join("device");
    if fs::canonicalize(&sys).ok()?.starts_with("/sys/devices/virtual") {
        return None;
    }
    let rd = |f: &str| fs::read_to_string(sys.join("id").join(f)).ok().and_then(|s| u16::from_str_radix(s.trim(), 16).ok());
    Some((rd("vendor")?, rd("product")?))
}

/// Physical-controller nodes (from `wanted` ids) that a process holds open.
pub(crate) fn physical_handles(pid: u32, wanted: &BTreeSet<(u16, u16)>) -> Vec<(String, (u16, u16))> {
    let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) else { return Vec::new() };
    let mut out: Vec<(String, (u16, u16))> = Vec::new();
    for fd in fds.filter_map(|f| f.ok()) {
        let Ok(target) = fs::read_link(fd.path()) else { continue };
        let node = target.to_string_lossy().into_owned();
        let ids = if node.starts_with("/dev/hidraw") {
            hidraw_ids(&node)
        } else if node.starts_with("/dev/input/event") {
            event_ids(&node)
        } else {
            None
        };
        if let Some(id) = ids.filter(|id| wanted.contains(id)) {
            if !out.iter().any(|(n, _)| *n == node) {
                out.push((node, id));
            }
        }
    }
    out
}

fn running_game(physical: &[PhysicalPad]) -> Option<RunningGame> {
    let mut pids = Vec::new();
    let mut except = None;
    let mut ignore = None;
    let mut handles = Vec::new();
    let wanted: BTreeSet<(u16, u16)> = physical.iter().map(|p| (p.vendor_id, p.product_id)).collect();
    for pid in proc_pids() {
        let Some(env) = read_environ(pid) else { continue };
        if !is_game_process(pid, &env) {
            continue;
        }
        pids.push(pid);
        let comm = pid_comm(pid).unwrap_or_default();
        // The game executable's env is authoritative; any game process works as a fallback.
        let is_exe = comm.to_ascii_lowercase().starts_with("rocketleague");
        let e = env_value(env.iter().map(String::as_str), ENV_EXCEPT);
        let i = env_value(env.iter().map(String::as_str), ENV_IGNORE);
        if e.is_some() && (is_exe || except.is_none()) {
            except = e;
        }
        if i.is_some() && (is_exe || ignore.is_none()) {
            ignore = i;
        }
        for (node, id) in physical_handles(pid, &wanted) {
            if !handles.iter().any(|h: &DeviceHandle| h.node == node) {
                let device = physical
                    .iter()
                    .find(|p| (p.vendor_id, p.product_id) == id)
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                handles.push(DeviceHandle { pid, process: comm.clone(), node, device });
            }
        }
    }
    if pids.is_empty() {
        return None;
    }
    let env_ok = env_hides_duplicates(except.as_deref(), ignore.as_deref(), physical);
    Some(RunningGame { pids, env_ok, except, ignore, physical_handles: handles })
}

/// Names of Steam Input virtual pads currently present.
fn steam_virtual_pads() -> Vec<String> {
    let Ok(rd) = fs::read_dir("/sys/class/input") else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.filter_map(|e| e.ok()) {
        let p = e.path();
        if !p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("input")) {
            continue;
        }
        let rd = |f: &str| fs::read_to_string(p.join("id").join(f)).ok().and_then(|s| u16::from_str_radix(s.trim(), 16).ok());
        if (rd("vendor"), rd("product")) == (Some(STEAM_VIRTUAL_PAD.0), Some(STEAM_VIRTUAL_PAD.1)) {
            out.push(fs::read_to_string(p.join("name")).map(|s| s.trim().to_string()).unwrap_or_default());
        }
    }
    out.sort();
    out
}

// ---------------------------------------------------------------------------
// Report
// ---------------------------------------------------------------------------

fn check(id: &str, level: Level, title: impl Into<String>, detail: impl Into<String>) -> Check {
    Check { id: id.into(), level, title: title.into(), detail: detail.into() }
}

/// Build the full Rocket League setup report.
pub fn report(facts: &EngineFacts) -> GameSetupReport {
    let launch_options = merge_launch_options("", &launch_env(&facts.physical));
    if !cfg!(target_os = "linux") {
        return GameSetupReport {
            supported: false,
            app_id: RL_APP_ID.into(),
            game: RL_NAME.into(),
            launch_options,
            hidden_devices: facts.physical.clone(),
            proton_hook: false,
            steam: None,
            game_running: None,
            steam_virtual_pads: Vec::new(),
            checks: vec![check(
                "platform",
                Level::Info,
                "Steam/Proton checks are Linux-only",
                "On Windows, HidHide hides the physical controller from games.",
            )],
            ok: true,
            can_apply: false,
        };
    }
    let steam = steam_status(&facts.physical);
    let game = running_game(&facts.physical);
    let steam_pads = steam_virtual_pads();
    let mut checks = Vec::new();

    checks.push(if facts.virtual_active {
        check("virtual", Level::Ok, "Virtual gamepad is active", "Games can read “Controlled Virtual Gamepad” (045e:028e).")
    } else {
        check("virtual", Level::Error, "Virtual gamepad is off", "Enable the virtual controller in Driver & Devices; otherwise the game gets no processed input.")
    });
    if !facts.active_is_physical {
        checks.push(check("capture", Level::Warn, "No physical controller captured", "Connect your controller (it is picked up automatically) or select it in Driver & Devices."));
    } else if !facts.grabbed {
        checks.push(check("grab", Level::Warn, "Exclusive grab is off", "Turn on Exclusive grab so evdev readers (and Steam's SDL fallback) do not also see the raw controller."));
    } else {
        checks.push(check("grab", Level::Ok, "Physical controller captured with exclusive grab", "Its evdev node is hidden; the launch options below hide its hidraw node too."));
    }

    let mut can_apply = false;
    match &steam {
        None => checks.push(check("steam", Level::Info, "Steam not found", "Add the launch options below to however you start the game (Heroic/Lutris: environment variables).")),
        Some(st) => {
            let with_game: Vec<&SteamAccount> = st.accounts.iter().filter(|a| a.has_game).collect();
            can_apply = !st.accounts.is_empty();
            if with_game.is_empty() {
                checks.push(check("steam-game", Level::Info, format!("{RL_NAME} not found in any Steam account"), "Launch it once through Steam, then come back."));
            }
            for a in &with_game {
                if a.launch_options_ok {
                    checks.push(check("launch", Level::Ok, format!("Launch options hide duplicate controllers (account {})", a.account_id), a.launch_options.clone()));
                } else if facts.proton_hook {
                    checks.push(check("launch", Level::Ok, format!("Controlled's Proton hook hides your physical controller (account {})", a.account_id), "Applies to every Proton game from its next launch; no launch options needed."));
                } else {
                    checks.push(check(
                        "launch",
                        Level::Error,
                        format!("Launch options do not hide your physical controller (account {})", a.account_id),
                        "Proton still exposes it through /dev/hidraw, so the game sees two pads: Options/Start on the second one opens a split-screen player, and the raw pad can take player 1. Apply the fix (or paste the launch options).",
                    ));
                }
                if a.steam_input != Some(0) {
                    checks.push(check(
                        "steam-input",
                        Level::Warn,
                        format!("Steam Input for {RL_NAME} is “{}” (account {})", a.steam_input_label, a.account_id),
                        "With Steam Input on, Steam builds its own virtual pad from your controller. The launch options hide that pad anyway; Apply also sets this to Disabled.",
                    ));
                } else {
                    checks.push(check("steam-input", Level::Ok, format!("Steam Input disabled for {RL_NAME} (account {})", a.account_id), ""));
                }
            }
        }
    }

    if let Some(g) = &game {
        if g.env_ok && g.physical_handles.is_empty() {
            checks.push(check("running", Level::Ok, format!("{RL_NAME} is running and only sees the virtual pad"), format!("pids {:?}", g.pids)));
        } else {
            let mut detail = String::new();
            if !g.env_ok {
                detail.push_str("It was launched without the hide-controller launch options. ");
            }
            for h in &g.physical_handles {
                detail.push_str(&format!("{} (pid {}) holds {} ({}). ", h.process, h.pid, h.node, h.device));
            }
            if !steam_pads.is_empty() && !g.env_ok {
                detail.push_str(&format!("Steam Input's virtual pad is present: {}. ", steam_pads.join(", ")));
            }
            detail.push_str("Restart the game after applying the fix.");
            checks.push(check("running", Level::Error, format!("{RL_NAME} is running with a duplicate controller"), detail));
        }
    }

    let ok = !checks.iter().any(|c| matches!(c.level, Level::Warn | Level::Error));
    GameSetupReport {
        supported: true,
        app_id: RL_APP_ID.into(),
        game: RL_NAME.into(),
        launch_options,
        hidden_devices: facts.physical.clone(),
        proton_hook: facts.proton_hook,
        steam,
        game_running: game,
        steam_virtual_pads: steam_pads,
        checks,
        ok,
        can_apply,
    }
}

// ---------------------------------------------------------------------------
// Apply
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
pub struct ApplyRequest {
    /// Exit Steam (`steam -shutdown`), apply, then start it again.
    #[serde(default)]
    pub restart_steam: bool,
    /// Also set the per-game Steam Input setting to Disabled.
    #[serde(default = "yes")]
    pub disable_steam_input: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
pub struct ApplyResult {
    pub updated: Vec<String>,
    pub backups: Vec<String>,
    pub launch_options: String,
    pub steam_restarted: bool,
}

#[derive(Debug)]
pub enum ApplyError {
    SteamRunning,
    GameRunning(String),
    NotFound(String),
    Failed(String),
}

impl std::fmt::Display for ApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SteamRunning => write!(f, "Steam is running and would overwrite localconfig.vdf on exit. Close Steam (Steam → Exit) or use “Restart Steam & apply”."),
            Self::GameRunning(game) => write!(f, "{game} is running. Close it first."),
            Self::NotFound(m) | Self::Failed(m) => write!(f, "{m}"),
        }
    }
}

/// Wait for the client and any wrapper processes also named `steam`.
fn wait_for_exit(pid: u32, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !Path::new(&format!("/proc/{pid}")).exists() && steam_pid(false).is_none() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    false
}

/// Ask a native Steam client to exit and wait for its final config write.
pub(crate) fn stop_steam(pid: u32) -> Result<(), ApplyError> {
    info!("asking Steam (pid {pid}) to shut down before editing localconfig.vdf");
    let _ = std::process::Command::new("steam")
        .arg("-shutdown")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    if !wait_for_exit(pid, Duration::from_secs(45)) {
        return Err(ApplyError::Failed("Steam did not exit within 45 s; close it manually and apply again.".into()));
    }
    // Steam writes its config while exiting; let the last write land.
    std::thread::sleep(Duration::from_millis(500));
    Ok(())
}

/// Start Steam outside our own cgroup so stopping the daemon never kills it.
pub(crate) fn start_steam() {
    let mut cmd = std::process::Command::new("systemd-run");
    cmd.args(["--user", "--collect", "--no-block", "--quiet"]);
    for var in ["DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS", "XDG_CURRENT_DESKTOP", "XDG_SESSION_TYPE"] {
        if std::env::var_os(var).is_some() {
            cmd.arg(format!("--setenv={var}"));
        }
    }
    cmd.args(["--", "steam", "-silent"]);
    let ok = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        let _ = std::process::Command::new("steam")
            .arg("-silent")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }
}

/// Write the launch options (and optionally disable Steam Input) for every
/// Steam account that has the game. Steam must not be running.
pub fn apply(facts: &EngineFacts, req: &ApplyRequest) -> Result<ApplyResult, ApplyError> {
    let (root, flatpak) = steam_roots().into_iter().next().ok_or_else(|| ApplyError::NotFound("No Steam installation found".into()))?;
    if running_game(&facts.physical).is_some() {
        return Err(ApplyError::GameRunning(RL_NAME.into()));
    }
    let mut restarted = false;
    if let Some(pid) = steam_pid(flatpak) {
        if !req.restart_steam {
            return Err(ApplyError::SteamRunning);
        }
        if flatpak {
            return Err(ApplyError::Failed("Flatpak Steam: close Steam manually, then apply.".into()));
        }
        stop_steam(pid)?;
        restarted = true;
    }

    let written = write_configs(&root, &facts.physical, req.disable_steam_input);
    // Restart Steam even if writing failed, so the user is not left without it.
    if restarted {
        start_steam();
    }
    let (updated, backups, launch_options) = written?;
    Ok(ApplyResult { updated, backups, launch_options, steam_restarted: restarted })
}

/// Update every account's `localconfig.vdf` under a Steam root (accounts that
/// own the game, or all of them if none do). Each file is backed up first and
/// replaced atomically. Returns `(updated, backups, launch_options)`.
pub fn write_configs(
    root: &Path,
    physical: &[PhysicalPad],
    disable_steam_input: bool,
) -> Result<(Vec<String>, Vec<String>, String), ApplyError> {
    let env = launch_env(physical);
    let mut updated = Vec::new();
    let mut backups = Vec::new();
    let mut last_opts = String::new();
    let configs: Vec<PathBuf> = fs::read_dir(root.join("userdata"))
        .map_err(|e| ApplyError::Failed(format!("reading {}: {e}", root.display())))?
        .filter_map(|e| e.ok())
        .map(|e| e.path().join("config/localconfig.vdf"))
        .filter(|p| p.is_file())
        .collect();
    let mut targets = Vec::new();
    for path in &configs {
        let text = fs::read_to_string(path).map_err(|e| ApplyError::Failed(format!("reading {}: {e}", path.display())))?;
        let doc = VdfDoc::parse(text).map_err(|e| ApplyError::Failed(format!("parsing {}: {e}", path.display())))?;
        let has_game = doc.has_block(&LAUNCH_PATH[..6]) || doc.has_block(&STEAM_INPUT_PATH[..3]);
        targets.push((path.clone(), doc, has_game));
    }
    let any_game = targets.iter().any(|t| t.2);
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    for (path, mut doc, has_game) in targets {
        if any_game && !has_game {
            continue;
        }
        let existing = doc.get(&LAUNCH_PATH).unwrap_or_default().to_string();
        let opts = merge_launch_options(&existing, &env);
        doc.set(&LAUNCH_PATH, &opts).map_err(|e| ApplyError::Failed(format!("{}: {e}", path.display())))?;
        if disable_steam_input {
            doc.set(&STEAM_INPUT_PATH, "0").map_err(|e| ApplyError::Failed(format!("{}: {e}", path.display())))?;
        }
        let backup = path.with_file_name(format!("localconfig.vdf.controlled-{stamp}.bak"));
        fs::copy(&path, &backup).map_err(|e| ApplyError::Failed(format!("backup {}: {e}", backup.display())))?;
        let tmp = path.with_file_name("localconfig.vdf.controlled-tmp");
        fs::write(&tmp, doc.text())
            .and_then(|_| fs::rename(&tmp, &path))
            .map_err(|e| ApplyError::Failed(format!("writing {}: {e}", path.display())))?;
        info!("updated {} (launch options: {opts})", path.display());
        updated.push(path.display().to_string());
        backups.push(backup.display().to_string());
        last_opts = opts;
    }
    if updated.is_empty() {
        return Err(ApplyError::NotFound("No Steam account config (userdata/*/config/localconfig.vdf) found".into()));
    }
    Ok((updated, backups, last_opts))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ds() -> Vec<PhysicalPad> {
        vec![PhysicalPad { vendor_id: 0x054c, product_id: 0x0ce6, name: "DualSense".into() }]
    }

    #[test]
    fn env_prefix_allows_only_virtual_pad() {
        let sony = "0x054c/0x05c4,0x054c/0x09cc,0x054c/0x0ba0,0x054c/0x0ce6,0x054c/0x0df2";
        assert_eq!(
            launch_env(&ds()),
            format!("SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT=0x045e/0x028e SDL_GAMECONTROLLER_IGNORE_DEVICES={sony},0x28de/0x11ff PROTON_DISABLE_HIDRAW={sony}")
        );
        // Nothing plugged in: same result, the PlayStation ids are always covered.
        assert_eq!(launch_env(&[]), launch_env(&ds()));
        let pro = PhysicalPad { vendor_id: 0x057e, product_id: 0x2009, name: "Pro".into() };
        assert!(launch_env(&[pro]).contains("0x054c/0x0df2,0x057e/0x2009,0x28de/0x11ff"));
    }

    #[test]
    fn merging_keeps_user_options_and_replaces_ours() {
        let env = launch_env(&ds());
        assert_eq!(merge_launch_options("", &env), format!("{env} %command%"));
        assert_eq!(merge_launch_options("gamemoderun %command% -nomovie", &env), format!("{env} gamemoderun %command% -nomovie"));
        assert_eq!(merge_launch_options("-nomovie", &env), format!("{env} %command% -nomovie"));
        let once = merge_launch_options("mangohud %command%", &env);
        assert_eq!(merge_launch_options(&once, &env), once, "idempotent");
        let stale = "SDL_GAMECONTROLLER_IGNORE_DEVICES=0x1/0x2 PROTON_DISABLE_HIDRAW=1 %command%";
        assert_eq!(merge_launch_options(stale, &env), format!("{env} %command%"));
    }

    #[test]
    fn detects_hiding_launch_options() {
        let pads = ds();
        assert!(!launch_options_ok("", &pads));
        assert!(!launch_options_ok("gamemoderun %command%", &pads));
        assert!(launch_options_ok(&merge_launch_options("", &launch_env(&pads)), &pads));
        assert!(launch_options_ok("SDL_GAMECONTROLLER_IGNORE_DEVICES_EXCEPT=0x045E/0x028E %command%", &pads));
        // Ignore-list mode must cover the physical pad and Steam's virtual pad.
        assert!(!launch_options_ok("SDL_GAMECONTROLLER_IGNORE_DEVICES=0x054c/0x0ce6 %command%", &pads));
        assert!(launch_options_ok("SDL_GAMECONTROLLER_IGNORE_DEVICES=0x054c/0x0ce6,0x28de/0x11ff %command%", &pads));
    }

    #[test]
    fn steam_input_labels_match_steam_ui() {
        assert_eq!(steam_input_label(Some(0)), "Disabled");
        assert_eq!(steam_input_label(Some(1)), "Use default settings");
        assert_eq!(steam_input_label(None), "Use default settings");
        assert_eq!(steam_input_label(Some(2)), "Enabled (forced on)");
    }

    #[test]
    fn writes_configs_with_backup_and_is_idempotent() {
        let root = std::env::temp_dir().join(format!("controlled-steam-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let owner = root.join("userdata/111/config");
        let other = root.join("userdata/222/config");
        fs::create_dir_all(&owner).unwrap();
        fs::create_dir_all(&other).unwrap();
        let with_game = "\"UserLocalConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"apps\"\n\t\t\t\t{\n\t\t\t\t\t\"252950\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LaunchOptions\"\t\t\"gamemoderun %command%\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n";
        let without = "\"UserLocalConfigStore\"\n{\n\t\"friends\"\n\t{\n\t}\n}\n";
        fs::write(owner.join("localconfig.vdf"), with_game).unwrap();
        fs::write(other.join("localconfig.vdf"), without).unwrap();

        let (updated, backups, opts) = write_configs(&root, &ds(), true).unwrap();
        assert_eq!(updated.len(), 1, "only the account that owns the game");
        assert!(Path::new(&backups[0]).is_file());
        assert_eq!(fs::read_to_string(&backups[0]).unwrap(), with_game);
        assert!(opts.ends_with("gamemoderun %command%"), "{opts}");
        let doc = VdfDoc::parse(fs::read_to_string(owner.join("localconfig.vdf")).unwrap()).unwrap();
        assert_eq!(doc.get(&LAUNCH_PATH), Some(opts.as_str()));
        assert_eq!(doc.get(&STEAM_INPUT_PATH), Some("0"));
        assert!(launch_options_ok(&opts, &ds()));
        assert_eq!(fs::read_to_string(other.join("localconfig.vdf")).unwrap(), without, "untouched");

        let first = fs::read_to_string(owner.join("localconfig.vdf")).unwrap();
        write_configs(&root, &ds(), true).unwrap();
        assert_eq!(fs::read_to_string(owner.join("localconfig.vdf")).unwrap(), first, "idempotent");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn report_runs_on_this_machine() {
        let r = report(&EngineFacts { physical: ds(), virtual_active: true, grabbed: true, active_is_physical: true, proton_hook: false });
        assert!(r.launch_options.ends_with("%command%"));
        assert!(!r.checks.is_empty());
    }
}
