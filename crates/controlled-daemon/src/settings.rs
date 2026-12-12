//! App settings (`settings.json`), the XDG "start at login" entry, and the rule
//! for whether a launch opens the studio window.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tracing::warn;

const SETTINGS_FILE: &str = "settings.json";
const AUTOSTART_FILE: &str = "controlled.desktop";

/// Persisted settings. "Start at login" is not stored here: the autostart
/// entry itself is the truth, so the desktop's own autostart editor stays in sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Start without opening the studio window.
    pub start_in_background: bool,
    /// Turn Steam Input off for games and hide the physical controller from them.
    pub disable_steam_input: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { start_in_background: false, disable_steam_input: true }
    }
}

impl Settings {
    pub fn load(config_root: &Path) -> Self {
        let path = config_root.join(SETTINGS_FILE);
        match fs::read_to_string(&path) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
                warn!("ignoring unreadable {}: {e}", path.display());
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, config_root: &Path) -> io::Result<()> {
        fs::create_dir_all(config_root)?;
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        write_atomic(&config_root.join(SETTINGS_FILE), &json)
    }
}

pub(crate) fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".controlled-tmp");
    let tmp = PathBuf::from(tmp);
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path)
}

// ---------------------------------------------------------------------------
// Start at login (XDG autostart)
// ---------------------------------------------------------------------------

/// `~/.config/autostart`.
pub fn default_autostart_dir() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("autostart")
}

/// This executable, even if it was replaced on disk since it started.
pub fn current_exe() -> io::Result<PathBuf> {
    // An AppImage's mounted executable disappears at exit.
    #[cfg(target_os = "linux")]
    if let Some(image) = std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|p| p.is_absolute() && p.is_file()) {
        return Ok(image);
    }
    let exe = std::env::current_exe()?;
    match exe.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
        Some(s) => Ok(PathBuf::from(s)),
        None => Ok(exe),
    }
}

/// Quote a path for a desktop entry `Exec=` line.
fn exec_quote(path: &Path) -> String {
    let mut out = String::from("\"");
    for c in path.to_string_lossy().chars() {
        match c {
            // Escaped for the quoted argument, then again for the string value.
            '"' | '`' | '$' => {
                out.push_str("\\\\");
                out.push(c);
            }
            '\\' => out.push_str("\\\\\\\\"),
            '%' => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn autostart_entry(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Controlled\n\
         Comment=Controller deadzone studio, started at login\n\
         Icon=controlled\n\
         Exec={} --open --autostart\n\
         Terminal=false\n\
         StartupNotify=false\n",
        exec_quote(exe)
    )
}

pub fn autostart_enabled(dir: &Path) -> bool {
    fs::read_to_string(dir.join(AUTOSTART_FILE)).is_ok_and(|s| !s.lines().any(|l| l.trim().eq_ignore_ascii_case("Hidden=true")))
}

pub fn set_autostart(dir: &Path, exe: &Path, enabled: bool) -> io::Result<()> {
    let path = dir.join(AUTOSTART_FILE);
    if enabled {
        fs::create_dir_all(dir)?;
        return write_atomic(&path, autostart_entry(exe).as_bytes());
    }
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// Launch behaviour
// ---------------------------------------------------------------------------

/// Command-line flags that affect whether a window opens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LaunchFlags {
    /// `--open`: the app icon or the login entry.
    pub open: bool,
    /// `--autostart`: started by the login entry, not by a person.
    pub autostart: bool,
    /// `--background`: never open a window.
    pub background: bool,
}

impl LaunchFlags {
    pub fn parse(args: impl IntoIterator<Item = String>) -> Self {
        let mut f = Self::default();
        for a in args {
            match a.as_str() {
                "--open" | "-o" => f.open = true,
                "--autostart" => f.autostart = true,
                "--background" => f.background = true,
                _ => {}
            }
        }
        f
    }

    /// Whether this launch should open the studio in the browser. Clicking the
    /// app icon while the daemon is already running always opens it.
    pub fn opens_window(self, settings: Settings, already_running: bool) -> bool {
        if !self.open || self.background {
            return false;
        }
        let explicit_click = already_running && !self.autostart;
        explicit_click || !settings.start_in_background
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("controlled-settings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn settings_round_trip_with_defaults() {
        let root = tmp("roundtrip");
        assert_eq!(Settings::load(&root), Settings::default());
        let s = Settings { start_in_background: true, disable_steam_input: false };
        s.save(&root).unwrap();
        assert_eq!(Settings::load(&root), s);
        fs::write(root.join(SETTINGS_FILE), r#"{"start_in_background":true}"#).unwrap();
        assert!(Settings::load(&root).disable_steam_input, "missing keys take defaults");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn autostart_entry_toggles() {
        let dir = tmp("autostart");
        let exe = Path::new("/home/a b/$x/controlled-daemon");
        assert!(!autostart_enabled(&dir));
        set_autostart(&dir, exe, true).unwrap();
        assert!(autostart_enabled(&dir));
        let text = fs::read_to_string(dir.join(AUTOSTART_FILE)).unwrap();
        assert!(text.contains(r#"Exec="/home/a b/\\$x/controlled-daemon" --open --autostart"#), "{text}");
        // KDE disables entries by adding Hidden=true.
        fs::write(dir.join(AUTOSTART_FILE), format!("{text}Hidden=true\n")).unwrap();
        assert!(!autostart_enabled(&dir));
        set_autostart(&dir, exe, false).unwrap();
        set_autostart(&dir, exe, false).unwrap();
        assert!(!dir.join(AUTOSTART_FILE).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn window_opening_rules() {
        let flags = |a: &[&str]| LaunchFlags::parse(a.iter().map(|s| s.to_string()));
        let loud = Settings::default();
        let quiet = Settings { start_in_background: true, ..loud };
        let icon = flags(&["--open"]);
        let login = flags(&["--open", "--autostart"]);
        assert!(icon.opens_window(loud, false));
        assert!(!icon.opens_window(quiet, false), "quiet start");
        assert!(icon.opens_window(quiet, true), "second click opens the studio");
        assert!(login.opens_window(loud, false));
        assert!(!login.opens_window(quiet, false));
        assert!(!login.opens_window(quiet, true));
        assert!(!flags(&["--open", "--background"]).opens_window(loud, true));
        assert!(!flags(&[]).opens_window(loud, false));
    }
}
