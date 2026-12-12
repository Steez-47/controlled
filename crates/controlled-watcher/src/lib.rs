//! Automatic per-game profile switcher.
//!
//! * [`ProcessScanner`] abstracts "list running processes" so the matching and
//!   switching logic is unit-testable with mock process lists.
//! * [`ProcFsScanner`] reads `/proc/<pid>/comm` and `/proc/<pid>/cmdline` on Linux.
//!   Wine/Proton games show up as e.g. `Z:\...\Binaries\Win64\RocketLeague.exe`
//!   in `cmdline` while `comm` is truncated to 15 bytes (`RocketLeague.ex`), so
//!   both are inspected.
//! * [`RuleSet`] matches processes against `PATTERN=profile` rules in priority
//!   order (first rule wins).
//! * [`SwitchController`] debounces launch/exit transitions and decides which
//!   profile should be active, reverting to the fallback when the game exits.

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::Deserialize;

/// Linux `TASK_COMM_LEN - 1`: `comm` is truncated to this many bytes.
const COMM_MAX: usize = 15;

/// Launchers / compatibility layers whose later arguments name the real game.
const WRAPPERS: &[&str] = &[
    "wine",
    "wine64",
    "wine-preloader",
    "wine64-preloader",
    "proton",
    "reaper",
    "pressure-vessel-wrap",
    "steam-launch-wrapper",
    "gamemoderun",
    "mangohud",
    "gamescope",
];

// ---------------------------------------------------------------------------
// Processes
// ---------------------------------------------------------------------------

/// One running process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: u32,
    /// `/proc/<pid>/comm` (kernel-truncated to 15 bytes).
    pub comm: String,
    /// `/proc/<pid>/cmdline` split on NUL.
    pub cmdline: Vec<String>,
}

impl ProcessInfo {
    pub fn new(pid: u32, comm: impl Into<String>, cmdline: &[&str]) -> Self {
        Self {
            pid,
            comm: comm.into(),
            cmdline: cmdline.iter().map(|s| s.to_string()).collect(),
        }
    }
}

/// Source of running processes.
pub trait ProcessScanner {
    fn scan(&mut self) -> std::io::Result<Vec<ProcessInfo>>;
}

impl<T: ProcessScanner + ?Sized> ProcessScanner for Box<T> {
    fn scan(&mut self) -> std::io::Result<Vec<ProcessInfo>> {
        (**self).scan()
    }
}

/// Reads processes from a procfs mount (`/proc` by default).
#[derive(Debug, Clone)]
pub struct ProcFsScanner {
    root: PathBuf,
}

impl Default for ProcFsScanner {
    fn default() -> Self {
        Self {
            root: PathBuf::from("/proc"),
        }
    }
}

impl ProcFsScanner {
    /// Scanner over an alternative procfs root (used by tests).
    pub fn with_root(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn read_process(dir: &Path, pid: u32) -> Option<ProcessInfo> {
        // Processes can vanish between readdir and read: skip quietly.
        let comm = std::fs::read(dir.join("comm")).ok()?;
        let comm = String::from_utf8_lossy(&comm)
            .trim_end_matches('\n')
            .to_string();
        let cmdline = std::fs::read(dir.join("cmdline")).unwrap_or_default();
        Some(ProcessInfo {
            pid,
            comm,
            cmdline: split_cmdline(&cmdline),
        })
    }
}

impl ProcessScanner for ProcFsScanner {
    fn scan(&mut self) -> std::io::Result<Vec<ProcessInfo>> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&self.root)? {
            let Ok(entry) = entry else { continue };
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            if let Some(p) = Self::read_process(&entry.path(), pid) {
                out.push(p);
            }
        }
        out.sort_by_key(|p| p.pid);
        Ok(out)
    }
}

/// Split a raw NUL-separated `/proc/<pid>/cmdline`.
pub fn split_cmdline(raw: &[u8]) -> Vec<String> {
    let raw = raw.strip_suffix(&[0]).unwrap_or(raw);
    if raw.is_empty() {
        return Vec::new();
    }
    raw.split(|b| *b == 0)
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect()
}

/// Windows stub: the watcher currently relies on procfs.
#[cfg(target_os = "windows")]
#[derive(Debug, Default, Clone)]
pub struct WindowsProcessScanner;

#[cfg(target_os = "windows")]
impl ProcessScanner for WindowsProcessScanner {
    fn scan(&mut self) -> std::io::Result<Vec<ProcessInfo>> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "`controlled watch` is not implemented on Windows yet (needs a Toolhelp32 process snapshot)",
        ))
    }
}

/// Generic stub for platforms without procfs.
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
#[derive(Debug, Default, Clone)]
pub struct UnsupportedScanner;

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
impl ProcessScanner for UnsupportedScanner {
    fn scan(&mut self) -> std::io::Result<Vec<ProcessInfo>> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "`controlled watch` needs Linux /proc",
        ))
    }
}

/// The scanner for the current platform.
pub fn default_scanner() -> Box<dyn ProcessScanner + Send> {
    #[cfg(target_os = "linux")]
    {
        Box::new(ProcFsScanner::default())
    }
    #[cfg(target_os = "windows")]
    {
        Box::new(WindowsProcessScanner)
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        Box::new(UnsupportedScanner)
    }
}

// ---------------------------------------------------------------------------
// Rules & matching
// ---------------------------------------------------------------------------

/// `PATTERN=profile_id`, e.g. `RocketLeague.exe=rl-pro-square`.
///
/// Pattern semantics (all case-insensitive):
/// * plain name (`RocketLeague.exe`, `RocketLeague`): compared with the
///   executable's basename; a trailing `.exe` is optional on either side.
/// * wildcards `*` / `?` (`Rocket*`): glob against the basename.
/// * contains `/` or `\` (`rocketleague/Binaries`): substring of the full
///   command line, with `\` normalized to `/`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, serde::Serialize)]
pub struct Rule {
    pub process: String,
    pub profile: String,
}

impl Rule {
    pub fn new(process: impl Into<String>, profile: impl Into<String>) -> Self {
        Self {
            process: process.into(),
            profile: profile.into(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.process.trim().is_empty() {
            return Err("rule has an empty process pattern".into());
        }
        if self.profile.trim().is_empty() {
            return Err(format!("rule '{}' has an empty profile id", self.process));
        }
        Ok(())
    }

    /// The matched executable name if this rule matches `p`.
    pub fn matches(&self, p: &ProcessInfo) -> Option<String> {
        let pattern = self.process.trim().to_lowercase();
        if pattern.contains('/') || pattern.contains('\\') {
            let needle = pattern.replace('\\', "/");
            let hay = match_args(p).join(" ").to_lowercase().replace('\\', "/");
            return hay.contains(&needle).then(|| display_name(p));
        }
        if comm_matches(&pattern, &p.comm) {
            return Some(display_name(p));
        }
        candidate_names(p)
            .into_iter()
            .find(|name| name_matches(&pattern, &name.to_lowercase()))
    }
}

impl FromStr for Rule {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // Profile ids never contain '=', so split on the last one.
        let (process, profile) = s
            .rsplit_once('=')
            .ok_or_else(|| format!("expected PROCESS=PROFILE_ID, got '{s}'"))?;
        let rule = Rule::new(process.trim(), profile.trim());
        rule.validate()?;
        Ok(rule)
    }
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} → {}", self.process, self.profile)
    }
}

fn display_name(p: &ProcessInfo) -> String {
    candidate_names(p)
        .into_iter()
        .next()
        .unwrap_or_else(|| p.comm.clone())
}

fn strip_exe(s: &str) -> &str {
    s.strip_suffix(".exe").unwrap_or(s)
}

fn has_wildcard(s: &str) -> bool {
    s.contains('*') || s.contains('?')
}

/// `pattern` and `name` are lowercase.
fn name_matches(pattern: &str, name: &str) -> bool {
    if has_wildcard(pattern) {
        glob_match(pattern, name) || glob_match(pattern, strip_exe(name))
    } else {
        strip_exe(name) == strip_exe(pattern)
    }
}

/// `comm` is truncated to 15 bytes, so `RocketLeague.exe` shows as `RocketLeague.ex`.
fn comm_matches(pattern: &str, comm: &str) -> bool {
    let comm = comm.to_lowercase();
    if comm.is_empty() {
        return false;
    }
    if name_matches(pattern, &comm) {
        return true;
    }
    !has_wildcard(pattern)
        && comm.len() == COMM_MAX
        && pattern.len() > COMM_MAX
        && pattern.starts_with(&comm)
}

/// Basename after the last `/` or `\`, without surrounding quotes.
fn basename(s: &str) -> &str {
    let s = s.trim().trim_matches('"').trim_matches('\'');
    s.rsplit(['/', '\\']).next().unwrap_or(s)
}

/// Executable names an argument may refer to. Handles Wine's single-string
/// cmdlines like `C:\Program Files\Game\Game.exe -nomovie -log=C:\x\y.txt`.
fn names_in_arg(arg: &str, out: &mut Vec<String>) {
    let base = basename(arg);
    if !base.is_empty() {
        out.push(base.to_string());
    }
    let lower = arg.to_ascii_lowercase();
    let mut from = 0;
    while let Some(pos) = lower[from..].find(".exe") {
        let end = from + pos + 4;
        let at_boundary = lower[end..]
            .chars()
            .next()
            .map_or(true, |c| c.is_whitespace() || c == '"' || c == '\'');
        if at_boundary {
            let name = basename(&arg[..end]);
            if !name.is_empty() && !out.iter().any(|n| n == name) {
                out.push(name.to_string());
            }
        }
        from = end;
    }
}

/// Shell interpreters: their `-c` script text often *mentions* a game path
/// (launch scripts, terminals running loops), so only `argv[0]` is considered.
const SHELLS: &[&str] = &[
    "sh", "bash", "dash", "zsh", "fish", "ksh", "mksh", "tcsh", "csh", "busybox",
];

fn argv0_kind(p: &ProcessInfo) -> (bool, bool) {
    let Some(argv0) = p.cmdline.first() else {
        return (false, false);
    };
    let base = basename(argv0).to_lowercase();
    let base = strip_exe(&base);
    (WRAPPERS.contains(&base), SHELLS.contains(&base))
}

/// The arguments eligible for matching (shells: `argv[0]` only).
fn match_args(p: &ProcessInfo) -> &[String] {
    match argv0_kind(p) {
        (_, true) => &p.cmdline[..p.cmdline.len().min(1)],
        _ => &p.cmdline,
    }
}

/// All executable names worth matching for a process: `argv[0]`, plus later
/// arguments when launched through a wrapper (wine/proton/reaper/...) or when
/// the whole argument is a path (Proton: `python3 proton waitforexitandrun /…/Game.exe`).
/// Bare words in later arguments are ignored so `grep RocketLeague.exe` never
/// matches, and shell `-c` scripts are ignored entirely.
fn candidate_names(p: &ProcessInfo) -> Vec<String> {
    let mut out = Vec::new();
    let args = match_args(p);
    let Some(argv0) = args.first() else {
        return out;
    };
    names_in_arg(argv0, &mut out);
    let (wrapped, _) = argv0_kind(p);
    for arg in &args[1..] {
        if wrapped {
            names_in_arg(arg, &mut out);
        } else if arg.contains('/') || arg.contains('\\') {
            let base = basename(arg);
            if !base.is_empty() && !out.iter().any(|n| n == base) {
                out.push(base.to_string());
            }
        }
    }
    out
}

/// Minimal `*` / `?` glob over chars.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((sp, st)) = star {
            pi = sp + 1;
            ti = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

/// A rule that matched a running process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    pub rule_index: usize,
    pub pattern: String,
    pub profile_id: String,
    pub pid: u32,
    pub process_name: String,
}

/// Rules in priority order (index 0 = highest).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleSet {
    rules: Vec<Rule>,
}

impl RuleSet {
    pub fn new(rules: Vec<Rule>) -> Self {
        Self { rules }
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// Highest-priority rule matching any process, ignoring `ignore_pid` (ourselves).
    pub fn best_match(&self, procs: &[ProcessInfo], ignore_pid: Option<u32>) -> Option<Match> {
        self.rules
            .iter()
            .enumerate()
            .find_map(|(rule_index, rule)| {
                procs
                    .iter()
                    .filter(|p| Some(p.pid) != ignore_pid)
                    .find_map(|p| {
                        rule.matches(p).map(|process_name| Match {
                            rule_index,
                            pattern: rule.process.clone(),
                            profile_id: rule.profile.clone(),
                            pid: p.pid,
                            process_name,
                        })
                    })
            })
    }
}

// ---------------------------------------------------------------------------
// Switching state machine
// ---------------------------------------------------------------------------

/// Consecutive scans required before a transition is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Debounce {
    /// Scans a newly matched (or higher-priority) game must be seen.
    pub launch_scans: u32,
    /// Scans without any match before reverting to the fallback. Bridges
    /// launcher → game restarts and brief `/proc` read races.
    pub exit_scans: u32,
}

impl Default for Debounce {
    fn default() -> Self {
        Self {
            launch_scans: 1,
            exit_scans: 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    Idle,
    Game {
        rule_index: usize,
        profile_id: String,
        pattern: String,
    },
}

impl Target {
    fn from_match(m: Option<&Match>) -> Self {
        match m {
            None => Target::Idle,
            Some(m) => Target::Game {
                rule_index: m.rule_index,
                profile_id: m.profile_id.clone(),
                pattern: m.pattern.clone(),
            },
        }
    }
}

/// Why a profile switch was requested.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// A matching game is running.
    Launched {
        pattern: String,
        process_name: String,
        pid: u32,
    },
    /// No matching game is running any more (or the watcher just started idle).
    Idle { previous_pattern: Option<String> },
}

/// A profile activation the caller should perform, then confirm with
/// [`SwitchController::mark_applied`]. Unconfirmed actions are re-issued on the
/// next tick, so a briefly unreachable daemon is retried automatically.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub profile_id: String,
    pub reason: Reason,
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.reason {
            Reason::Launched {
                process_name, pid, ..
            } => {
                write!(
                    f,
                    "{process_name} (pid {pid}) detected → activating '{}'",
                    self.profile_id
                )
            }
            Reason::Idle {
                previous_pattern: Some(p),
            } => {
                write!(f, "{p} exited → reverting to '{}'", self.profile_id)
            }
            Reason::Idle {
                previous_pattern: None,
            } => write!(f, "no game running → activating '{}'", self.profile_id),
        }
    }
}

/// Debounced game → profile state machine.
#[derive(Debug, Clone)]
pub struct SwitchController {
    debounce: Debounce,
    fallback: Option<String>,
    applied: Option<String>,
    stable: Target,
    last_game_pattern: Option<String>,
    last_match: Option<Match>,
    candidate: Option<Target>,
    candidate_scans: u32,
}

impl SwitchController {
    /// `fallback`: profile used while no game runs (`None` = leave the profile alone).
    /// `currently_active`: the daemon's active profile at startup, so no redundant
    /// activation is sent when it already equals the desired profile.
    pub fn new(
        debounce: Debounce,
        fallback: Option<String>,
        currently_active: Option<String>,
    ) -> Self {
        Self {
            debounce: Debounce {
                launch_scans: debounce.launch_scans.max(1),
                exit_scans: debounce.exit_scans.max(1),
            },
            fallback,
            applied: currently_active,
            stable: Target::Idle,
            last_game_pattern: None,
            last_match: None,
            candidate: None,
            candidate_scans: 0,
        }
    }

    pub fn fallback(&self) -> Option<&str> {
        self.fallback.as_deref()
    }

    /// Profile the watcher last applied (or found active at startup).
    pub fn applied(&self) -> Option<&str> {
        self.applied.as_deref()
    }

    /// Whether a game profile is currently in effect.
    pub fn game_active(&self) -> bool {
        matches!(self.stable, Target::Game { .. })
    }

    /// Feed one scan result; returns the activation to perform, if any.
    pub fn tick(&mut self, observed: Option<&Match>) -> Option<Action> {
        if observed.is_some() {
            self.last_match = observed.cloned();
        }
        let target = Target::from_match(observed);
        if target == self.stable {
            self.candidate = None;
            self.candidate_scans = 0;
        } else {
            if self.candidate.as_ref() == Some(&target) {
                self.candidate_scans += 1;
            } else {
                self.candidate = Some(target.clone());
                self.candidate_scans = 1;
            }
            let needed = if target == Target::Idle {
                self.debounce.exit_scans
            } else {
                self.debounce.launch_scans
            };
            if self.candidate_scans >= needed {
                if let Target::Game { pattern, .. } = &self.stable {
                    self.last_game_pattern = Some(pattern.clone());
                }
                self.stable = target;
                self.candidate = None;
                self.candidate_scans = 0;
            }
        }
        self.pending()
    }

    /// The activation still required for the current stable state.
    pub fn pending(&self) -> Option<Action> {
        let (profile_id, reason) = match &self.stable {
            Target::Game {
                profile_id,
                pattern,
                ..
            } => {
                let (process_name, pid) = self
                    .last_match
                    .as_ref()
                    .filter(|m| &m.pattern == pattern)
                    .map(|m| (m.process_name.clone(), m.pid))
                    .unwrap_or_else(|| (pattern.clone(), 0));
                (
                    profile_id.clone(),
                    Reason::Launched {
                        pattern: pattern.clone(),
                        process_name,
                        pid,
                    },
                )
            }
            Target::Idle => (
                self.fallback.clone()?,
                Reason::Idle {
                    previous_pattern: self.last_game_pattern.clone(),
                },
            ),
        };
        (self.applied.as_deref() != Some(profile_id.as_str()))
            .then_some(Action { profile_id, reason })
    }

    /// Record a successful activation.
    pub fn mark_applied(&mut self, profile_id: &str) {
        self.applied = Some(profile_id.to_string());
    }

    /// Activation to restore the fallback on shutdown, if a game profile is in effect.
    pub fn shutdown_action(&self) -> Option<Action> {
        let fallback = self.fallback.clone()?;
        let previous_pattern = match &self.stable {
            Target::Game { pattern, .. } => Some(pattern.clone()),
            Target::Idle => self.last_game_pattern.clone(),
        };
        (self.applied.as_deref() != Some(fallback.as_str())).then_some(Action {
            profile_id: fallback,
            reason: Reason::Idle { previous_pattern },
        })
    }
}

/// Scanner + rules + controller: one call per polling interval.
pub struct Watcher<S: ProcessScanner> {
    pub scanner: S,
    pub rules: RuleSet,
    pub controller: SwitchController,
    pub ignore_pid: Option<u32>,
}

impl<S: ProcessScanner> Watcher<S> {
    pub fn new(scanner: S, rules: RuleSet, controller: SwitchController) -> Self {
        Self {
            scanner,
            rules,
            controller,
            ignore_pid: Some(std::process::id()),
        }
    }

    /// Scan once. Returns the current best match and the action to perform.
    pub fn step(&mut self) -> std::io::Result<(Option<Match>, Option<Action>)> {
        let procs = self.scanner.scan()?;
        let m = self.rules.best_match(&procs, self.ignore_pid);
        let action = self.controller.tick(m.as_ref());
        Ok((m, action))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// Returns a scripted sequence of process lists (last one repeats).
    struct SequenceScanner {
        frames: VecDeque<Vec<ProcessInfo>>,
        last: Vec<ProcessInfo>,
    }

    impl SequenceScanner {
        fn new(frames: Vec<Vec<ProcessInfo>>) -> Self {
            Self {
                frames: frames.into(),
                last: Vec::new(),
            }
        }
    }

    impl ProcessScanner for SequenceScanner {
        fn scan(&mut self) -> std::io::Result<Vec<ProcessInfo>> {
            if let Some(f) = self.frames.pop_front() {
                self.last = f;
            }
            Ok(self.last.clone())
        }
    }

    fn proton_rl(pid: u32) -> ProcessInfo {
        ProcessInfo::new(
            pid,
            "RocketLeague.ex",
            &[
                r"Z:\home\steez\.local\share\Steam\steamapps\common\rocketleague\Binaries\Win64\RocketLeague.exe",
                "-nomovie",
            ],
        )
    }

    fn shell(pid: u32) -> ProcessInfo {
        ProcessInfo::new(pid, "bash", &["/usr/bin/bash"])
    }

    fn rules() -> RuleSet {
        RuleSet::new(vec![
            "RocketLeague.exe=rl-pro-square".parse().unwrap(),
            "steam=desktop".parse().unwrap(),
        ])
    }

    #[test]
    fn parses_rules() {
        let r: Rule = "RocketLeague.exe=rl-pro-square".parse().unwrap();
        assert_eq!(r, Rule::new("RocketLeague.exe", "rl-pro-square"));
        let r: Rule = " a=b=c ".parse().unwrap();
        assert_eq!(r, Rule::new("a=b", "c"));
        assert!("RocketLeague.exe".parse::<Rule>().is_err());
        assert!("=rl".parse::<Rule>().is_err());
        assert!("RocketLeague.exe=".parse::<Rule>().is_err());
    }

    #[test]
    fn matches_proton_windows_path_case_insensitively() {
        let p = ProcessInfo::new(
            10,
            "wine64-preload",
            &[
                r"Z:\home\u\.steam\steam\steamapps\common\rocketleague\Binaries\Win64\RocketLeague.exe",
            ],
        );
        for pat in [
            "RocketLeague.exe",
            "rocketleague.EXE",
            "RocketLeague",
            "rocket*",
            "ROCKET?EAGUE.exe",
        ] {
            assert_eq!(
                Rule::new(pat, "x").matches(&p).as_deref(),
                Some("RocketLeague.exe"),
                "pattern {pat}"
            );
        }
        assert!(Rule::new("Rocket", "x").matches(&p).is_none());
        assert!(Rule::new("League.exe", "x").matches(&p).is_none());
    }

    #[test]
    fn matches_wine_single_string_cmdline_with_spaces() {
        let p = ProcessInfo::new(
            11,
            "RocketLeague.ex",
            &[
                r#"C:\Program Files (x86)\Steam\steamapps\common\rocketleague\Binaries\Win64\RocketLeague.exe -nomovie -log=C:\logs\rl.txt"#,
            ],
        );
        let names = candidate_names(&p);
        assert!(names.contains(&"RocketLeague.exe".to_string()), "{names:?}");
        assert!(Rule::new("RocketLeague.exe", "x").matches(&p).is_some());
    }

    #[test]
    fn matches_truncated_comm() {
        // Some Proton processes have an empty cmdline but a truncated comm.
        let p = ProcessInfo::new(12, "RocketLeague.ex", &[]);
        assert!(Rule::new("RocketLeague.exe", "x").matches(&p).is_some());
        assert!(Rule::new("rocketleague.exe", "x").matches(&p).is_some());
        // Exact-length comm must not prefix-match unrelated longer names.
        let short = ProcessInfo::new(13, "rocket", &[]);
        assert!(Rule::new("rocketleague.exe", "x").matches(&short).is_none());
    }

    #[test]
    fn matches_proton_wrapper_arguments() {
        let p = ProcessInfo::new(
            20,
            "python3",
            &[
                "/usr/bin/python3",
                "/home/u/.steam/steam/steamapps/common/Proton 9.0/proton",
                "waitforexitandrun",
                "/home/u/.steam/steam/steamapps/common/rocketleague/Binaries/Win64/RocketLeague.exe",
            ],
        );
        assert!(Rule::new("RocketLeague.exe", "x").matches(&p).is_some());
        let wine = ProcessInfo::new(21, "wine", &["wine", "RocketLeague.exe"]);
        assert!(Rule::new("RocketLeague.exe", "x").matches(&wine).is_some());
    }

    #[test]
    fn ignores_bare_words_in_unrelated_commands() {
        let grep = ProcessInfo::new(30, "grep", &["grep", "-i", "RocketLeague.exe"]);
        assert!(Rule::new("RocketLeague.exe", "x").matches(&grep).is_none());
        let cli = ProcessInfo::new(
            31,
            "controlled",
            &[
                "controlled",
                "watch",
                "--rule",
                "RocketLeague.exe=rl-pro-square",
            ],
        );
        assert!(Rule::new("RocketLeague.exe", "x").matches(&cli).is_none());
    }

    #[test]
    fn ignores_shell_scripts_that_mention_the_game() {
        let sh = ProcessInfo::new(
            32,
            "bash",
            &["/bin/bash", "-c", "cp /usr/bin/sleep /tmp/Win64/RocketLeague.exe && \"/tmp/Win64/RocketLeague.exe\" 5; sleep 9"],
        );
        assert!(Rule::new("RocketLeague.exe", "x").matches(&sh).is_none());
        assert!(Rule::new("win64/rocketleague", "x").matches(&sh).is_none());
        // Non-wrapper path args only match by their whole basename.
        let tail = ProcessInfo::new(
            33,
            "python3",
            &[
                "/usr/bin/python3",
                "/opt/x/run.py --exe /games/RocketLeague.exe --log /tmp/l",
            ],
        );
        assert!(Rule::new("RocketLeague.exe", "x").matches(&tail).is_none());
        // A shell *is* matchable by its own name.
        assert!(Rule::new("bash", "x").matches(&sh).is_some());
    }

    #[test]
    fn path_patterns_match_cmdline_substring() {
        let p = proton_rl(40);
        assert!(Rule::new("rocketleague/binaries/win64", "x")
            .matches(&p)
            .is_some());
        assert!(Rule::new(r"rocketleague\Binaries", "x")
            .matches(&p)
            .is_some());
        assert!(Rule::new("someothergame/bin", "x").matches(&p).is_none());
    }

    #[test]
    fn glob() {
        assert!(glob_match("rocket*", "rocketleague.exe"));
        assert!(glob_match("*league*", "rocketleague.exe"));
        assert!(glob_match("r?cket", "rocket"));
        assert!(!glob_match("r?cket", "rockket"));
        assert!(glob_match("*", ""));
        assert!(!glob_match("a*b", "acd"));
    }

    #[test]
    fn priority_order_first_rule_wins() {
        let procs = vec![
            shell(1),
            ProcessInfo::new(2, "steam", &["/usr/bin/steam"]),
            proton_rl(3),
        ];
        let m = rules().best_match(&procs, None).unwrap();
        assert_eq!(m.rule_index, 0);
        assert_eq!(m.profile_id, "rl-pro-square");
        assert_eq!(m.pid, 3);

        let reversed = RuleSet::new(rules().rules().iter().rev().cloned().collect());
        assert_eq!(
            reversed.best_match(&procs, None).unwrap().profile_id,
            "desktop"
        );
    }

    #[test]
    fn ignores_own_pid() {
        let procs = vec![proton_rl(77)];
        assert!(rules().best_match(&procs, Some(77)).is_none());
        assert!(rules().best_match(&procs, Some(78)).is_some());
    }

    fn rl_match() -> Match {
        rules().best_match(&[proton_rl(5)], None).unwrap()
    }

    #[test]
    fn launch_then_fallback_revert_on_exit() {
        let mut c = SwitchController::new(
            Debounce {
                launch_scans: 1,
                exit_scans: 2,
            },
            Some("default".into()),
            Some("default".into()),
        );
        assert_eq!(c.tick(None), None, "already on fallback");

        let a = c.tick(Some(&rl_match())).expect("switch on launch");
        assert_eq!(a.profile_id, "rl-pro-square");
        assert!(matches!(a.reason, Reason::Launched { pid: 5, .. }));
        c.mark_applied(&a.profile_id);
        assert_eq!(c.tick(Some(&rl_match())), None, "steady state");

        assert_eq!(c.tick(None), None, "first missing scan is debounced");
        let a = c.tick(None).expect("revert after exit_scans");
        assert_eq!(a.profile_id, "default");
        assert_eq!(
            a.reason,
            Reason::Idle {
                previous_pattern: Some("RocketLeague.exe".into())
            }
        );
        c.mark_applied("default");
        assert_eq!(c.tick(None), None);
    }

    #[test]
    fn debounce_bridges_brief_disappearance() {
        let mut c = SwitchController::new(
            Debounce {
                launch_scans: 1,
                exit_scans: 3,
            },
            Some("default".into()),
            Some("default".into()),
        );
        let a = c.tick(Some(&rl_match())).unwrap();
        c.mark_applied(&a.profile_id);
        assert_eq!(c.tick(None), None);
        assert_eq!(c.tick(None), None);
        // Game came back (launcher → game restart): no flapping.
        assert_eq!(c.tick(Some(&rl_match())), None);
        assert_eq!(c.tick(None), None);
        assert_eq!(c.tick(None), None);
        assert!(c.game_active());
        assert_eq!(c.tick(None).unwrap().profile_id, "default");
    }

    #[test]
    fn launch_debounce_requires_consecutive_scans() {
        let mut c = SwitchController::new(
            Debounce {
                launch_scans: 2,
                exit_scans: 1,
            },
            None,
            None,
        );
        assert_eq!(c.tick(Some(&rl_match())), None);
        assert_eq!(c.tick(None), None, "flicker resets the candidate");
        assert_eq!(c.tick(Some(&rl_match())), None);
        assert_eq!(
            c.tick(Some(&rl_match())).unwrap().profile_id,
            "rl-pro-square"
        );
    }

    #[test]
    fn failed_activation_is_retried() {
        let mut c = SwitchController::new(
            Debounce::default(),
            Some("default".into()),
            Some("default".into()),
        );
        let a = c.tick(Some(&rl_match())).unwrap();
        // Caller failed to reach the daemon: no mark_applied.
        assert_eq!(c.tick(Some(&rl_match())), Some(a.clone()));
        c.mark_applied(&a.profile_id);
        assert_eq!(c.tick(Some(&rl_match())), None);
    }

    #[test]
    fn startup_enforces_fallback_and_no_fallback_leaves_profile() {
        let mut c = SwitchController::new(
            Debounce::default(),
            Some("default".into()),
            Some("manual".into()),
        );
        let a = c.tick(None).unwrap();
        assert_eq!(a.profile_id, "default");
        assert_eq!(
            a.reason,
            Reason::Idle {
                previous_pattern: None
            }
        );

        let mut c = SwitchController::new(Debounce::default(), None, Some("manual".into()));
        assert_eq!(c.tick(None), None);
        let a = c.tick(Some(&rl_match())).unwrap();
        c.mark_applied(&a.profile_id);
        assert_eq!(c.tick(None), None);
        assert_eq!(c.tick(None), None, "no fallback: keep game profile");
        assert_eq!(c.shutdown_action(), None);
    }

    #[test]
    fn higher_priority_game_takes_over_and_hands_back() {
        let steam = ProcessInfo::new(2, "steam", &["/usr/bin/steam"]);
        let mut w = Watcher::new(
            SequenceScanner::new(vec![
                vec![shell(1), steam.clone()],
                vec![shell(1), steam.clone(), proton_rl(3)],
                vec![shell(1), steam.clone()],
                vec![shell(1), steam.clone()],
                vec![shell(1)],
                vec![shell(1)],
            ]),
            rules(),
            SwitchController::new(
                Debounce::default(),
                Some("default".into()),
                Some("default".into()),
            ),
        );
        w.ignore_pid = None;
        let mut applied = Vec::new();
        for _ in 0..6 {
            let (_, action) = w.step().unwrap();
            if let Some(a) = action {
                w.controller.mark_applied(&a.profile_id);
                applied.push(a.profile_id);
            }
        }
        // Game→game transitions use launch_scans, so the hand-back to steam is immediate.
        assert_eq!(
            applied,
            vec!["desktop", "rl-pro-square", "desktop", "default"]
        );
    }

    #[test]
    fn shutdown_restores_fallback_only_when_needed() {
        let mut c = SwitchController::new(
            Debounce::default(),
            Some("default".into()),
            Some("default".into()),
        );
        assert_eq!(c.shutdown_action(), None);
        let a = c.tick(Some(&rl_match())).unwrap();
        c.mark_applied(&a.profile_id);
        let a = c.shutdown_action().unwrap();
        assert_eq!(a.profile_id, "default");
        assert_eq!(
            a.to_string(),
            "RocketLeague.exe exited → reverting to 'default'"
        );
    }

    #[test]
    fn split_cmdline_handles_nul_layout() {
        assert_eq!(split_cmdline(b""), Vec::<String>::new());
        assert_eq!(
            split_cmdline(b"/usr/bin/a\0-x\0\0y\0"),
            vec!["/usr/bin/a", "-x", "", "y"]
        );
        assert_eq!(
            split_cmdline(b"single string no nul"),
            vec!["single string no nul"]
        );
    }

    #[test]
    fn procfs_scanner_reads_fake_proc_tree() {
        let root = std::env::temp_dir().join(format!("controlled-cli-proc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mk = |pid: &str, comm: &str, cmdline: &[u8]| {
            let d = root.join(pid);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("comm"), format!("{comm}\n")).unwrap();
            std::fs::write(d.join("cmdline"), cmdline).unwrap();
        };
        mk("1", "systemd", b"/usr/lib/systemd/systemd\0--user\0");
        mk(
            "4242",
            "RocketLeague.ex",
            b"Z:\\games\\rocketleague\\Binaries\\Win64\\RocketLeague.exe\0-nomovie\0",
        );
        mk("99", "kworker/0:1", b"");
        std::fs::create_dir_all(root.join("self-not-a-pid")).unwrap();
        std::fs::create_dir_all(root.join("1234")).unwrap(); // vanished process: no comm

        let procs = ProcFsScanner::with_root(&root).scan().unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(
            procs.iter().map(|p| p.pid).collect::<Vec<_>>(),
            vec![1, 99, 4242]
        );
        assert_eq!(procs[1].comm, "kworker/0:1");
        assert!(procs[1].cmdline.is_empty());
        let m = rules().best_match(&procs, None).unwrap();
        assert_eq!(
            (m.pid, m.profile_id.as_str(), m.process_name.as_str()),
            (4242, "rl-pro-square", "RocketLeague.exe")
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn real_proc_scan_sees_ourselves() {
        let procs = ProcFsScanner::default().scan().unwrap();
        assert!(procs.iter().any(|p| p.pid == std::process::id()));
    }
}
