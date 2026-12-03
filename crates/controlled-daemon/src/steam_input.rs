//! "Turn off Steam Input" for every Steam game, in two reversible layers:
//!
//! 1. **Proton hook**: a managed block in each Proton install's
//!    `user_settings.py`. While the Controlled virtual pad exists, it makes
//!    Proton ignore the physical controller, both its `/dev/hidraw` node and
//!    SDL. That raw second copy is what produces double input. It covers every
//!    Proton game (later installs too) from its next launch, needs no Steam
//!    restart, and does nothing while Controlled is not running.
//! 2. **Per-game Steam Input = Disabled** in every account's `localconfig.vdf`,
//!    written whenever Steam is closed (Steam rewrites the file on exit).
//!
//! Steam's controller support itself stays on, so its guide-button shortcuts
//! (media controls) keep working. The engine keeps those off the virtual pad
//! (see `controlled_driver::shortcuts`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use controlled_driver::VIRTUAL_DEVICE_NAME;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::game_setup::{
    self, hidden_ids, vidpid, ApplyError, PhysicalPad, ENV_EXCEPT, ENV_NO_HIDRAW, VIRTUAL_PAD,
};
use crate::settings::write_atomic;
use crate::vdf_text::VdfDoc;

const HOOK_FILE: &str = "user_settings.py";
const HOOK_BEGIN: &str = "# >>> controlled (managed block: turn off under Controlled > Settings) >>>";
const HOOK_END: &str = "# <<< controlled <<<";
const ORIGINALS_FILE: &str = "steam-input-originals.json";

// ---------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------

/// The Steam root plus every extra library folder.
fn libraries(root: &Path) -> Vec<PathBuf> {
    let mut out = vec![root.to_path_buf()];
    let doc = fs::read_to_string(root.join("steamapps/libraryfolders.vdf")).ok().and_then(|t| VdfDoc::parse(t).ok());
    if let Some(doc) = doc {
        for key in doc.keys(&["libraryfolders"]) {
            if let Some(p) = doc.get(&["libraryfolders", &key, "path"]) {
                let p = fs::canonicalize(p).unwrap_or_else(|_| PathBuf::from(p));
                if !out.contains(&p) {
                    out.push(p);
                }
            }
        }
    }
    out
}

fn is_tool(name: &str) -> bool {
    ["Proton ", "Steam Linux Runtime", "Steamworks Common"].iter().any(|p| name.starts_with(p))
}

/// Installed games: app id → name.
pub fn installed_games(root: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for lib in libraries(root) {
        let Ok(rd) = fs::read_dir(lib.join("steamapps")) else { continue };
        for path in rd.filter_map(|e| e.ok()).map(|e| e.path()) {
            let manifest = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("appmanifest_") && n.ends_with(".acf"));
            if !manifest {
                continue;
            }
            let Some(doc) = fs::read_to_string(&path).ok().and_then(|t| VdfDoc::parse(t).ok()) else { continue };
            if let (Some(id), Some(name)) = (doc.get(&["AppState", "appid"]), doc.get(&["AppState", "name"])) {
                if !is_tool(name) {
                    out.insert(id.to_string(), name.to_string());
                }
            }
        }
    }
    out
}

/// Every Proton install: official ones in any library, plus custom compat tools.
pub fn proton_dirs(root: &Path) -> Vec<PathBuf> {
    let mut parents: Vec<PathBuf> = libraries(root).into_iter().map(|l| l.join("steamapps/common")).collect();
    parents.push(root.join("compatibilitytools.d"));
    let mut out: Vec<PathBuf> = parents
        .iter()
        .filter_map(|p| fs::read_dir(p).ok())
        .flatten()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|d| d.join("proton").is_file() && d.join("toolmanifest.vdf").is_file())
        .collect();
    out.sort();
    out
}

// ---------------------------------------------------------------------------
// Proton hook
// ---------------------------------------------------------------------------

/// The managed Python block. Proton applies `user_settings` entries to every
/// game launch unless the variable is already set (e.g. by launch options).
pub fn hook_block(physical: &[PhysicalPad]) -> String {
    let hidraw: Vec<String> =
        hidden_ids(physical).into_iter().map(|(v, p)| format!("0x{v:04X}/0x{p:04X}")).collect();
    let hidraw = hidraw.join(",");
    let only = vidpid(VIRTUAL_PAD.0, VIRTUAL_PAD.1);
    format!(
        r#"{HOOK_BEGIN}
def _controlled_env():
    # Only hide the physical controller while the virtual one actually exists.
    try:
        with open("/proc/bus/input/devices", errors="ignore") as devices:
            if 'Name="{VIRTUAL_DEVICE_NAME}"' not in devices.read():
                return {{}}
    except OSError:
        return {{}}
    return {{
        "{ENV_EXCEPT}": "{only}",
        "{ENV_NO_HIDRAW}": "{hidraw}",
    }}


try:
    user_settings
except NameError:
    user_settings = {{}}
for _key, _value in _controlled_env().items():
    user_settings.setdefault(_key, _value)
{HOOK_END}
"#
    )
}

/// `text` without our block (unchanged if there is no complete block).
fn strip_hook(text: &str) -> String {
    let Some(start) = text.find(HOOK_BEGIN) else { return text.to_string() };
    let Some(end) = text[start..].find(HOOK_END).map(|i| start + i + HOOK_END.len()) else { return text.to_string() };
    let tail = text[end..].strip_prefix('\n').unwrap_or(&text[end..]);
    format!("{}{tail}", &text[..start])
}

/// File contents with `block` installed, keeping anything the user wrote.
pub fn with_hook(existing: &str, block: &str) -> String {
    let rest = strip_hook(existing);
    match rest.trim_end() {
        "" => block.to_string(),
        rest => format!("{rest}\n\n{block}"),
    }
}

/// File contents with our block removed; `None` means delete the file.
pub fn without_hook(existing: &str) -> Option<String> {
    if !existing.contains(HOOK_BEGIN) {
        return Some(existing.to_string());
    }
    let rest = strip_hook(existing);
    match rest.trim_end() {
        "" => None,
        rest => Some(format!("{rest}\n")),
    }
}

fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Install or remove the block in one Proton directory. Writes only on change.
pub fn sync_hook(dir: &Path, physical: &[PhysicalPad], enabled: bool) -> io::Result<()> {
    let path = dir.join(HOOK_FILE);
    let path = fs::canonicalize(&path).unwrap_or(path);
    let existing = read_optional(&path)?;
    let desired = if enabled {
        Some(with_hook(existing.as_deref().unwrap_or(""), &hook_block(physical)))
    } else {
        existing.as_deref().and_then(without_hook)
    };
    if desired == existing {
        return Ok(());
    }
    match desired {
        Some(text) => write_atomic(&path, text.as_bytes())?,
        None => fs::remove_file(&path)?,
    }
    info!("{} controller hook in {}", if enabled { "installed" } else { "removed" }, path.display());
    Ok(())
}

fn hook_installed(dir: &Path, physical: &[PhysicalPad]) -> bool {
    fs::read_to_string(dir.join(HOOK_FILE)).is_ok_and(|t| t.contains(&hook_block(physical)))
}

// ---------------------------------------------------------------------------
// Per-game Steam Input
// ---------------------------------------------------------------------------

/// Values we replaced, keyed `account/appid`, so turning the setting off
/// restores them. `None` means the key did not exist.
type Originals = BTreeMap<String, Option<String>>;

fn input_path(app: &str) -> [&str; 4] {
    ["UserLocalConfigStore", "apps", app, "UseSteamControllerConfig"]
}

fn account_configs(root: &Path) -> Vec<(String, PathBuf)> {
    let Ok(rd) = fs::read_dir(root.join("userdata")) else { return Vec::new() };
    let mut out: Vec<(String, PathBuf)> = rd
        .filter_map(|e| e.ok())
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path().join("config/localconfig.vdf")))
        .filter(|(_, p)| p.is_file())
        .collect();
    out.sort();
    out
}

fn load_config(path: &Path) -> Result<VdfDoc, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    let doc = VdfDoc::parse(text).map_err(|e| format!("parsing {}: {e}", path.display()))?;
    if !doc.has_block(&["UserLocalConfigStore"]) {
        return Err(format!("{}: not a Steam user config", path.display()));
    }
    Ok(doc)
}

/// `(app id, new value)` still to be written for one account.
fn changes(
    doc: &VdfDoc,
    account: &str,
    enabled: bool,
    installed: &BTreeMap<String, String>,
    originals: &Originals,
) -> Vec<(String, String)> {
    if enabled {
        let configured = doc.keys(&["UserLocalConfigStore", "apps"]);
        let apps: BTreeSet<&String> = installed
            .keys()
            .chain(configured.iter().filter(|k| k.chars().all(|c| c.is_ascii_digit())))
            .collect();
        apps.into_iter()
            .filter(|app| doc.get(&input_path(app)) != Some("0"))
            .map(|app| (app.clone(), "0".to_string()))
            .collect()
    } else {
        originals
            .iter()
            .filter_map(|(key, old)| {
                let app = key.strip_prefix(account)?.strip_prefix('/')?;
                // Leave anything the user changed since.
                (doc.get(&input_path(app)) == Some("0")).then(|| (app.to_string(), old.clone().unwrap_or_else(|| "1".into())))
            })
            .collect()
    }
}

fn load_originals(path: &Path) -> Result<Originals, String> {
    match read_optional(path).map_err(|e| format!("reading {}: {e}", path.display()))? {
        Some(s) => serde_json::from_str(&s).map_err(|e| format!("parsing {}: {e}", path.display())),
        None => Ok(Originals::new()),
    }
}

fn save_originals(path: &Path, originals: &Originals) -> Result<(), String> {
    let fail = |e: io::Error| format!("writing {}: {e}", path.display());
    if originals.is_empty() {
        return match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(fail(e)),
            _ => Ok(()),
        };
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(fail)?;
    }
    let json = serde_json::to_vec_pretty(originals).map_err(|e| e.to_string())?;
    write_atomic(path, &json).map_err(fail)
}

/// Bring every account's per-game Steam Input in line with `enabled`.
/// **Only call while Steam is closed.** Changed files are backed up first.
pub fn reconcile_configs(root: &Path, originals_path: &Path, enabled: bool) -> Result<Vec<PathBuf>, String> {
    let installed = installed_games(root);
    let mut originals = load_originals(originals_path)?;
    let mut updated = Vec::new();
    for (account, path) in account_configs(root) {
        let mut doc = load_config(&path)?;
        let todo = changes(&doc, &account, enabled, &installed, &originals);
        if enabled {
            for (app, _) in &todo {
                originals
                    .entry(format!("{account}/{app}"))
                    .or_insert_with(|| doc.get(&input_path(app)).map(str::to_string));
            }
        }
        if !todo.is_empty() {
            for (app, value) in &todo {
                doc.set(&input_path(app), value).map_err(|e| format!("{}: {e}", path.display()))?;
            }
            if enabled {
                // Record what we are about to replace before replacing it.
                save_originals(originals_path, &originals)?;
            }
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let backup = path.with_file_name(format!("localconfig.vdf.controlled-{stamp}.bak"));
            fs::copy(&path, &backup).map_err(|e| format!("backup {}: {e}", backup.display()))?;
            write_atomic(&path, doc.text().as_bytes()).map_err(|e| format!("writing {}: {e}", path.display()))?;
            info!("Steam Input {} for {} games in {}", if enabled { "disabled" } else { "restored" }, todo.len(), path.display());
            updated.push(path.clone());
        }
        if !enabled {
            originals.retain(|k, _| !k.starts_with(&format!("{account}/")));
            save_originals(originals_path, &originals)?;
        }
    }
    Ok(updated)
}

// ---------------------------------------------------------------------------
// Status
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProtonHook {
    pub name: String,
    pub installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameState {
    pub app_id: String,
    pub name: String,
    /// Steam Input is disabled for it in every account.
    pub steam_input_off: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunningSteamGame {
    pub app_id: String,
    pub name: String,
    /// Physical-controller nodes its processes hold open (the double input).
    pub physical_nodes: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SteamInputReport {
    pub steam_found: bool,
    pub steam_running: bool,
    pub flatpak: bool,
    pub proton: Vec<ProtonHook>,
    pub games: Vec<GameState>,
    /// Per-game settings still to be written (or restored) once Steam closes.
    pub pending: usize,
    pub running_games: Vec<RunningSteamGame>,
    pub errors: Vec<String>,
}

/// Running Steam games and which physical-controller nodes they hold open.
fn running_games(installed: &BTreeMap<String, String>, physical: &[PhysicalPad]) -> Vec<RunningSteamGame> {
    let wanted: BTreeSet<(u16, u16)> = physical.iter().map(|p| (p.vendor_id, p.product_id)).collect();
    let mut games: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for pid in game_setup::proc_pids() {
        let Some(env) = game_setup::read_environ(pid) else { continue };
        let Some(app) = env.iter().find_map(|e| e.strip_prefix("SteamAppId=")).filter(|a| installed.contains_key(*a)) else {
            continue;
        };
        let nodes = games.entry(app.to_string()).or_default();
        nodes.extend(game_setup::physical_handles(pid, &wanted).into_iter().map(|(node, _)| node));
    }
    games
        .into_iter()
        .map(|(app_id, nodes)| RunningSteamGame {
            name: installed[&app_id].clone(),
            app_id,
            physical_nodes: nodes.into_iter().collect(),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Service
// ---------------------------------------------------------------------------

/// Steam installs to manage. All file writes go through one lock.
pub struct SteamInput {
    roots: Vec<(PathBuf, bool)>,
    originals: PathBuf,
    steam_pid: fn(bool) -> Option<u32>,
    lock: Mutex<()>,
}

impl SteamInput {
    pub fn new(roots: Vec<(PathBuf, bool)>, config_root: &Path, steam_pid: fn(bool) -> Option<u32>) -> Self {
        Self { roots, originals: config_root.join(ORIGINALS_FILE), steam_pid, lock: Mutex::new(()) }
    }

    fn originals_for(&self, index: usize) -> PathBuf {
        match index {
            0 => self.originals.clone(),
            n => self.originals.with_extension(format!("{n}.json")),
        }
    }

    /// Reconcile the system with the setting. Safe to call repeatedly.
    pub fn sync(&self, enabled: bool, physical: &[PhysicalPad]) -> Vec<String> {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut errors = Vec::new();
        for (i, (root, flatpak)) in self.roots.iter().enumerate() {
            for dir in proton_dirs(root) {
                if let Err(e) = sync_hook(&dir, physical, enabled) {
                    errors.push(format!("{}: {e}", dir.display()));
                }
            }
            if (self.steam_pid)(*flatpak).is_none() {
                if let Err(e) = reconcile_configs(root, &self.originals_for(i), enabled) {
                    errors.push(e);
                }
            }
        }
        errors
    }

    /// Whether every Proton install currently carries an up-to-date hook.
    pub fn hooked(&self, physical: &[PhysicalPad]) -> bool {
        let dirs: Vec<PathBuf> = self.roots.iter().flat_map(|(r, _)| proton_dirs(r)).collect();
        !dirs.is_empty() && dirs.iter().all(|d| hook_installed(d, physical))
    }

    pub fn report(&self, enabled: bool, physical: &[PhysicalPad]) -> SteamInputReport {
        let mut out = SteamInputReport { steam_found: !self.roots.is_empty(), ..Default::default() };
        for (i, (root, flatpak)) in self.roots.iter().enumerate() {
            out.flatpak |= *flatpak;
            out.steam_running |= (self.steam_pid)(*flatpak).is_some();
            out.proton.extend(proton_dirs(root).iter().map(|d| ProtonHook {
                name: d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                installed: hook_installed(d, physical),
            }));
            let installed = installed_games(root);
            let originals = load_originals(&self.originals_for(i)).unwrap_or_else(|e| {
                out.errors.push(e);
                Originals::new()
            });
            let mut docs = Vec::new();
            for (account, path) in account_configs(root) {
                match load_config(&path) {
                    Ok(doc) => {
                        out.pending += changes(&doc, &account, enabled, &installed, &originals).len();
                        docs.push(doc);
                    }
                    Err(e) => out.errors.push(e),
                }
            }
            out.games.extend(installed.iter().map(|(id, name)| GameState {
                app_id: id.clone(),
                name: name.clone(),
                steam_input_off: !docs.is_empty() && docs.iter().all(|d| d.get(&input_path(id)) == Some("0")),
            }));
            out.running_games.extend(running_games(&installed, physical));
        }
        out.games.sort_by_key(|g| g.name.to_lowercase());
        out
    }

    /// Exit Steam, apply the per-game settings, and start Steam again.
    pub fn restart_and_apply(&self, enabled: bool, physical: &[PhysicalPad]) -> Result<(), ApplyError> {
        for (root, flatpak) in &self.roots {
            if let Some(game) = running_games(&installed_games(root), physical).first() {
                return Err(ApplyError::GameRunning(game.name.clone()));
            }
            if *flatpak && (self.steam_pid)(true).is_some() {
                return Err(ApplyError::Failed("Flatpak Steam: close Steam manually; the settings apply by themselves.".into()));
            }
        }
        let running = self.roots.iter().find_map(|(_, flatpak)| (self.steam_pid)(*flatpak));
        if let Some(pid) = running {
            game_setup::stop_steam(pid)?;
        }
        let errors = self.sync(enabled, physical);
        // Restart Steam even if writing failed, so the user is not left without it.
        if running.is_some() {
            game_setup::start_steam();
        }
        match errors.is_empty() {
            true => Ok(()),
            false => {
                warn!("Steam Input apply: {errors:?}");
                Err(ApplyError::Failed(errors.join("; ")))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = "\"UserLocalConfigStore\"\n{\n\t\"apps\"\n\t{\n\t\t\"252950\"\n\t\t{\n\t\t\t\"UseSteamControllerConfig\"\t\t\"0\"\n\t\t}\n\t\t\"1174180\"\n\t\t{\n\t\t\t\"UseSteamControllerConfig\"\t\t\"2\"\n\t\t}\n\t}\n}\n";

    fn fake_steam(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("controlled-steaminput-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let common = root.join("steamapps/common");
        fs::create_dir_all(common.join("Proton - Experimental")).unwrap();
        fs::create_dir_all(common.join("Trackmania")).unwrap();
        for f in ["proton", "toolmanifest.vdf"] {
            fs::write(common.join("Proton - Experimental").join(f), "").unwrap();
        }
        for (id, game) in [("2225070", "Trackmania"), ("4628710", "Proton 11.0"), ("252950", "Rocket League")] {
            fs::write(
                root.join(format!("steamapps/appmanifest_{id}.acf")),
                format!("\"AppState\"\n{{\n\t\"appid\"\t\t\"{id}\"\n\t\"name\"\t\t\"{game}\"\n}}\n"),
            )
            .unwrap();
        }
        let config = root.join("userdata/111/config");
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join("localconfig.vdf"), CONFIG).unwrap();
        root
    }

    fn value(root: &Path, app: &str) -> Option<String> {
        let doc = load_config(&root.join("userdata/111/config/localconfig.vdf")).unwrap();
        doc.get(&input_path(app)).map(str::to_string)
    }

    #[test]
    fn discovers_games_and_proton_installs() {
        let root = fake_steam("discover");
        assert_eq!(installed_games(&root).into_values().collect::<Vec<_>>(), ["Trackmania", "Rocket League"]);
        assert_eq!(proton_dirs(&root), [root.join("steamapps/common/Proton - Experimental")]);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn disables_every_game_and_restores_on_off() {
        let root = fake_steam("reconcile");
        let originals = root.join("originals.json");
        assert_eq!(reconcile_configs(&root, &originals, true).unwrap().len(), 1);
        for app in ["252950", "1174180", "2225070"] {
            assert_eq!(value(&root, app).as_deref(), Some("0"), "{app}");
        }
        assert_eq!(value(&root, "4628710"), None, "tools are left alone");
        assert!(reconcile_configs(&root, &originals, true).unwrap().is_empty(), "idempotent, no new backups");

        reconcile_configs(&root, &originals, false).unwrap();
        assert_eq!(value(&root, "1174180").as_deref(), Some("2"));
        assert_eq!(value(&root, "2225070").as_deref(), Some("1"), "absent becomes default");
        assert_eq!(value(&root, "252950").as_deref(), Some("0"), "was already off before us");
        assert!(!originals.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn hook_preserves_user_settings_and_is_removable() {
        let block = hook_block(&[]);
        assert_eq!(with_hook("", &block), block);
        assert_eq!(without_hook(&block), None);
        let mine = "user_settings = {\n    \"DXVK_HUD\": \"fps\",\n}\n";
        let both = with_hook(mine, &block);
        assert!(both.starts_with("user_settings = {"));
        assert_eq!(with_hook(&both, &block), both, "idempotent");
        assert_eq!(without_hook(&both).as_deref(), Some(mine));
        assert_eq!(without_hook(mine).as_deref(), Some(mine));
    }

    /// Run the generated block in a real Python, as Proton does.
    #[test]
    fn hook_python_only_hides_while_the_virtual_pad_exists() {
        let dir = std::env::temp_dir().join(format!("controlled-hookpy-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let devices = dir.join("devices");
        let block = hook_block(&[]).replace("/proc/bus/input/devices", &devices.display().to_string());
        fs::write(dir.join("user_settings.py"), with_hook("user_settings = {\"KEEP\": \"1\"}\n", &block)).unwrap();
        let run = || {
            std::process::Command::new("python3")
                .args(["-B", "-c", "import sys; sys.path.insert(0, sys.argv[1]); import user_settings as u; print(sorted(u.user_settings))"])
                .arg(&dir)
                .output()
        };
        fs::write(&devices, "N: Name=\"Some Other Pad\"\n").unwrap();
        let Ok(off) = run() else { return };
        assert_eq!(String::from_utf8_lossy(&off.stdout).trim(), "['KEEP']", "{off:?}");
        fs::write(&devices, format!("N: Name=\"{VIRTUAL_DEVICE_NAME}\"\n")).unwrap();
        let on = String::from_utf8_lossy(&run().unwrap().stdout).into_owned();
        assert_eq!(on.trim(), format!("['KEEP', '{ENV_NO_HIDRAW}', '{ENV_EXCEPT}']").as_str(), "{on}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_waits_for_steam_to_close_but_hooks_immediately() {
        let root = fake_steam("sync");
        let hook = root.join("steamapps/common/Proton - Experimental").join(HOOK_FILE);
        let running = SteamInput::new(vec![(root.clone(), false)], &root.join("cfg"), |_| Some(1));
        assert!(running.sync(true, &[]).is_empty());
        assert!(hook.is_file() && running.hooked(&[]));
        assert_eq!(value(&root, "2225070"), None, "untouched while Steam runs");
        let r = running.report(true, &[]);
        assert!(r.steam_running && r.pending == 2, "{r:?}");

        let closed = SteamInput::new(vec![(root.clone(), false)], &root.join("cfg"), |_| None);
        assert!(closed.sync(true, &[]).is_empty());
        let r = closed.report(true, &[]);
        assert_eq!(r.pending, 0);
        assert!(r.games.iter().all(|g| g.steam_input_off), "{r:?}");

        assert!(closed.sync(false, &[]).is_empty());
        assert!(!hook.exists());
        assert_eq!(value(&root, "1174180").as_deref(), Some("2"));
        let _ = fs::remove_dir_all(&root);
    }
}
