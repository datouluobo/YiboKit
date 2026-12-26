//! FlowKeys profile persistence.
//!
//! Profiles (all of them, plus the active profile id) live in the active
//! user's data dir as `key_profiles.json`. The hook remap table is derived
//! from this file at startup and on every save/user switch, so mappings apply
//! even when the FlowKeys page is never opened (e.g. autostart `--minimized`).

use log::{error, info};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

use crate::hook_manager::KeyRemapEntry;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct KeyProfilesState {
    /// Profiles as stored by the UI: `{ id, name, active, mappings: [...] }`.
    #[serde(default)]
    pub profiles: Vec<serde_json::Value>,
    #[serde(default)]
    pub active_profile_id: Option<String>,
}

pub fn key_profiles_path() -> PathBuf {
    let mut path = crate::local_auth::get_active_user_dir();
    path.push("key_profiles.json");
    path
}

/// Returns `None` when nothing has been persisted yet (lets the UI migrate
/// legacy localStorage data exactly once).
pub fn load() -> Option<KeyProfilesState> {
    let path = key_profiles_path();
    if !path.exists() {
        return None;
    }
    match fs::read_to_string(&path) {
        Ok(content) => match serde_json::from_str::<KeyProfilesState>(&content) {
            Ok(state) => Some(state),
            Err(e) => {
                error!("[FlowKeys] Failed to parse {}: {}", path.display(), e);
                None
            }
        },
        Err(e) => {
            error!("[FlowKeys] Failed to read {}: {}", path.display(), e);
            None
        }
    }
}

pub fn save(state: &KeyProfilesState) -> Result<(), String> {
    let path = key_profiles_path();
    let json = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| format!("Failed to write {}: {}", path.display(), e))?;
    apply(state);
    Ok(())
}

fn str_field(v: &serde_json::Value, key: &str) -> String {
    v.get(key)
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .to_string()
}

fn bool_field(v: &serde_json::Value, key: &str) -> bool {
    v.get(key).and_then(|x| x.as_bool()).unwrap_or(false)
}

/// Expand enabled mappings of all active profiles into hook remap entries
/// (bidirectional mappings produce a reverse entry without modifiers).
pub fn expand(state: &KeyProfilesState) -> Vec<KeyRemapEntry> {
    let mut out = Vec::new();
    for profile in state.profiles.iter().filter(|p| bool_field(p, "active")) {
        let Some(mappings) = profile.get("mappings").and_then(|m| m.as_array()) else {
            continue;
        };
        for m in mappings.iter().filter(|m| bool_field(m, "enabled")) {
            let source_key = str_field(m, "source_key");
            let source_key_id = str_field(m, "source_key_id");
            let target_key = str_field(m, "target_key");
            let target_key_id = str_field(m, "target_key_id");
            let target_modifiers = m
                .get("target_modifiers")
                .and_then(|x| x.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            if bool_field(m, "bidirectional") {
                out.push(KeyRemapEntry {
                    source_key: target_key.clone(),
                    source_key_id: target_key_id.clone(),
                    target_key: source_key.clone(),
                    target_key_id: source_key_id.clone(),
                    target_modifiers: Vec::new(),
                    enabled: true,
                });
            }
            out.push(KeyRemapEntry {
                source_key,
                source_key_id,
                target_key,
                target_key_id,
                target_modifiers,
                enabled: true,
            });
        }
    }
    out
}

pub fn apply(state: &KeyProfilesState) {
    crate::hook_manager::update_key_remap_table(expand(state));
}

/// Load the active user's profiles and push them into the hook.
/// Clears the table when the user has none.
pub fn reload() {
    let state = load().unwrap_or_default();
    let entries = expand(&state);
    info!(
        "[FlowKeys] Loaded {} profile(s), {} remap entries from {}",
        state.profiles.len(),
        entries.len(),
        key_profiles_path().display()
    );
    crate::hook_manager::update_key_remap_table(entries);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn expand_respects_active_enabled_and_bidirectional() {
        let state = KeyProfilesState {
            profiles: vec![
                json!({"id":"a","active":true,"mappings":[
                    {"source_key":"CapsLock","source_key_id":"CapsLock","target_key":"Esc","target_key_id":"Escape","target_modifiers":[],"enabled":true,"bidirectional":true},
                    {"source_key":"F1","source_key_id":"F1","target_key":"F2","target_key_id":"F2","target_modifiers":["Ctrl"],"enabled":false,"bidirectional":false}
                ]}),
                json!({"id":"b","active":false,"mappings":[
                    {"source_key":"F3","source_key_id":"F3","target_key":"F4","target_key_id":"F4","target_modifiers":[],"enabled":true,"bidirectional":false}
                ]}),
            ],
            active_profile_id: Some("a".into()),
        };
        let entries = expand(&state);
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().any(|e| e.source_key_id == "Escape" && e.target_key_id == "CapsLock"));
        assert!(entries.iter().any(|e| e.source_key_id == "CapsLock" && e.target_key_id == "Escape"));
    }
}
