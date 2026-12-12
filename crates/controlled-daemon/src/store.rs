//! JSON profile persistence (`~/.config/controlled/profiles/*.json`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use controlled_math::presets::{builtin_presets, PRESET_IDS};
use controlled_math::vdf::slugify;
use controlled_math::Profile;
use controlled_watcher::Rule;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

#[derive(Debug, Default, Serialize, Deserialize)]
struct StateFile {
    active_profile_id: Option<String>,
    #[serde(default)]
    routes: Vec<Rule>,
    /// Built-in presets the user deleted; never re-seeded.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    dismissed_presets: BTreeSet<String>,
}

/// In-memory profile store backed by one JSON file per profile.
#[derive(Debug)]
pub struct ProfileStore {
    root: PathBuf,
    profiles: BTreeMap<String, Profile>,
    active_id: String,
    routed_id: Option<String>,
    routes: Vec<Rule>,
    dismissed: BTreeSet<String>,
}

/// A profile id is a non-empty slug of `[a-z0-9_-]`, at most 64 chars.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

impl ProfileStore {
    /// Default config root: `~/.config/controlled` (or `$CONTROLLED_CONFIG_DIR`).
    pub fn default_root() -> PathBuf {
        if let Ok(dir) = std::env::var("CONTROLLED_CONFIG_DIR") {
            return PathBuf::from(dir);
        }
        dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("controlled")
    }

    /// Open (and on first boot, seed) the store rooted at `root`.
    pub fn open(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        let dir = root.join("profiles");
        fs::create_dir_all(&dir)?;

        let mut profiles = BTreeMap::new();
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            match fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|s| {
                serde_json::from_str::<Profile>(&s).map_err(|e| e.to_string())
            }) {
                Ok(mut p) => {
                    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
                    if !valid_id(&p.id) {
                        p.id = stem;
                    }
                    profiles.insert(p.id.clone(), p);
                }
                Err(e) => warn!("skipping unreadable profile {}: {e}", path.display()),
            }
        }

        let mut store = Self { root, profiles, routes: Vec::new(), routed_id: None, active_id: String::new(), dismissed: BTreeSet::new() };
        let state: StateFile = fs::read_to_string(store.state_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        store.routes = state.routes.into_iter().filter(|r| store.contains(&r.profile)).collect();
        store.dismissed = state.dismissed_presets;

        // First boot seeds every built-in; later boots add built-ins introduced
        // by an update (unless the user deleted them), never overwriting edits.
        let missing: Vec<Profile> = builtin_presets()
            .into_iter()
            .filter(|p| !store.profiles.contains_key(&p.id) && !store.dismissed.contains(&p.id))
            .collect();
        if !missing.is_empty() {
            info!("seeding {} built-in Rocket League presets into {}", missing.len(), dir.display());
            for p in missing {
                store.save(p)?;
            }
        }

        store.active_id = state
            .active_profile_id
            .filter(|id| store.profiles.contains_key(id))
            .unwrap_or_else(|| store.first_id());
        Ok(store)
    }

    fn first_id(&self) -> String {
        PRESET_IDS
            .iter()
            .find(|id| self.profiles.contains_key(**id))
            .map(|s| s.to_string())
            .or_else(|| self.profiles.keys().next().cloned())
            .unwrap_or_default()
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn profile_path(&self, id: &str) -> PathBuf {
        self.root.join("profiles").join(format!("{id}.json"))
    }

    fn state_path(&self) -> PathBuf {
        self.root.join("state.json")
    }

    fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, data)?;
        fs::rename(&tmp, path)
    }

    /// Profiles ordered: built-in presets first (in preset order), then by name.
    pub fn list(&self) -> Vec<Profile> {
        let mut out: Vec<Profile> = PRESET_IDS.iter().filter_map(|id| self.profiles.get(*id).cloned()).collect();
        let mut rest: Vec<&Profile> =
            self.profiles.values().filter(|p| !PRESET_IDS.contains(&p.id.as_str())).collect();
        rest.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
        out.extend(rest.into_iter().cloned());
        out
    }

    pub fn get(&self, id: &str) -> Option<&Profile> {
        self.profiles.get(id)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.profiles.contains_key(id)
    }

    pub fn active_id(&self) -> &str {
        self.routed_id.as_deref().unwrap_or(&self.active_id)
    }

    pub fn routes(&self) -> &[Rule] {
        &self.routes
    }

    pub fn set_routes(&mut self, routes: Vec<Rule>) -> io::Result<()> {
        let mut seen = BTreeSet::new();
        for rule in &routes {
            rule.validate().map_err(|msg| io::Error::new(io::ErrorKind::InvalidInput, msg))?;
            if !self.contains(&rule.profile) || !seen.insert(rule.process.trim().to_lowercase()) {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "Unknown profile or duplicate application"));
            }
        }
        let old = std::mem::replace(&mut self.routes, routes);
        self.persist_state().inspect_err(|_| self.routes = old)
    }

    // Routing never replaces the saved manual selection, even across restarts.
    pub fn route(&mut self, id: Option<String>) -> Option<Profile> {
        let previous = self.active_id().to_owned();
        self.routed_id = id.filter(|id| self.contains(id));
        (self.active_id() != previous).then(|| self.active())
    }

    /// The active profile (falls back to defaults if the store is empty).
    pub fn active(&self) -> Profile {
        self.profiles.get(self.active_id()).cloned().unwrap_or_default()
    }

    /// Insert or replace a profile and write it to disk.
    pub fn save(&mut self, profile: Profile) -> io::Result<Profile> {
        if !valid_id(&profile.id) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("invalid profile id '{}'", profile.id)));
        }
        let json = serde_json::to_vec_pretty(&profile).map_err(io::Error::other)?;
        Self::write_atomic(&self.profile_path(&profile.id), &json)?;
        self.profiles.insert(profile.id.clone(), profile.clone());
        if self.active_id.is_empty() {
            self.active_id = profile.id.clone();
        }
        Ok(profile)
    }

    /// Delete a profile. If it was active, the first remaining profile becomes active.
    pub fn delete(&mut self, id: &str) -> io::Result<bool> {
        if self.profiles.remove(id).is_none() {
            return Ok(false);
        }
        match fs::remove_file(self.profile_path(id)) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        self.routes.retain(|r| r.profile != id);
        if self.routed_id.as_deref() == Some(id) {
            self.routed_id = None;
        }
        let builtin = PRESET_IDS.contains(&id);
        if builtin {
            self.dismissed.insert(id.to_string());
        }
        if self.active_id == id {
            self.active_id = self.first_id();
        }
        if builtin || self.active_id != id {
            self.persist_state()?;
        }
        Ok(true)
    }

    pub fn set_active(&mut self, id: &str) -> io::Result<Profile> {
        let p = self
            .profiles
            .get(id)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("profile '{id}' not found")))?;
        self.routed_id = None;
        self.active_id = id.to_string();
        self.persist_state()?;
        Ok(p)
    }

    fn persist_state(&self) -> io::Result<()> {
        let state = StateFile { routes: self.routes.clone(), active_profile_id: Some(self.active_id.clone()), dismissed_presets: self.dismissed.clone() };
        let json = serde_json::to_vec_pretty(&state).map_err(io::Error::other)?;
        Self::write_atomic(&self.state_path(), &json)
    }

    /// Derive a free id for a new profile from its name (`name`, `name-2`, ...).
    pub fn unique_id(&self, name: &str) -> String {
        let base = slugify(name);
        let base: String = base.chars().take(56).collect();
        if !self.contains(&base) {
            return base;
        }
        (2..).map(|n| format!("{base}-{n}")).find(|id| !self.contains(id)).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("controlled-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn seeds_presets_and_persists_active() {
        let root = tmp("seed");
        let mut s = ProfileStore::open(&root).unwrap();
        assert_eq!(s.list().len(), PRESET_IDS.len());
        assert_eq!(s.active_id(), "steam-square");
        assert!(root.join("profiles/octagonal-gate.json").exists());
        s.set_active("anti-drift-relaxed").unwrap();
        drop(s);
        let s = ProfileStore::open(&root).unwrap();
        assert_eq!(s.active_id(), "anti-drift-relaxed");
        assert_eq!(s.list().len(), PRESET_IDS.len());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn new_builtins_reach_existing_installs_but_deleted_ones_stay_gone() {
        let root = tmp("upgrade");
        let mut s = ProfileStore::open(&root).unwrap();
        // Simulate an older install that lacks a newer preset, and a user edit.
        assert!(s.delete("diagonal-lock").unwrap());
        let mut edited = s.get("steam-square").unwrap().clone();
        edited.description = "mine".into();
        s.save(edited).unwrap();
        fs::write(root.join("state.json"), r#"{"active_profile_id":"steam-square"}"#).unwrap();
        drop(s);
        let mut s = ProfileStore::open(&root).unwrap();
        assert!(s.contains("diagonal-lock"), "re-seeded after upgrade");
        assert_eq!(s.get("steam-square").unwrap().description, "mine", "edits kept");
        // An explicit delete is remembered.
        assert!(s.delete("aerial-precision").unwrap());
        drop(s);
        let s = ProfileStore::open(&root).unwrap();
        assert!(!s.contains("aerial-precision"));
        assert_eq!(s.list().len(), PRESET_IDS.len() - 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn crud_and_active_fallback() {
        let root = tmp("crud");
        let mut s = ProfileStore::open(&root).unwrap();
        let p = Profile { id: s.unique_id("Steam Square"), name: "Mine".into(), ..Profile::default() };
        assert_eq!(p.id, "steam-square-2");
        s.save(p.clone()).unwrap();
        s.set_active(&p.id).unwrap();
        assert!(s.delete(&p.id).unwrap());
        assert_eq!(s.active_id(), "steam-square");
        assert!(!s.delete("nope").unwrap());
        assert!(s.save(Profile { id: "../evil".into(), ..Profile::default() }).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn ids() {
        assert!(valid_id("steam-square"));
        assert!(!valid_id(""));
        assert!(!valid_id("Upper"));
        assert!(!valid_id("a/b"));
    }
}
