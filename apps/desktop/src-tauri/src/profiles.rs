//! Keybind profiles saved on this computer (profiles.json): the profiles themselves, which one each
//! controller type uses, and per-game choices that switch in automatically when that game runs.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use zeropad_pads::keybinds::Profile;
use zeropad_pads::{default_profile_for, PadKind};

pub const KINDS: [PadKind; 6] =
    [PadKind::SteamController, PadKind::DualSense, PadKind::DualShock4, PadKind::Xbox, PadKind::SwitchPro, PadKind::Other];

pub fn kind_key(k: PadKind) -> String {
    serde_json::to_value(k).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_else(|| "other".into())
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct GameChoice {
    pub name: String,
    /// Controller type → profile name.
    pub by_kind: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Store {
    pub profiles: Vec<Profile>,
    /// Controller type (e.g. "steam-controller") → profile name.
    pub by_kind: BTreeMap<String, String>,
    /// Title id → per-game choices.
    pub by_game: BTreeMap<String, GameChoice>,
}

impl Store {
    pub fn path(dir: &std::path::Path) -> PathBuf {
        dir.join("profiles.json")
    }

    pub fn load(dir: &std::path::Path) -> Store {
        let mut s: Store = std::fs::read_to_string(Self::path(dir)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        s.fill_defaults();
        s
    }

    pub fn save(&self, dir: &std::path::Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let tmp = dir.join("profiles.json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, Self::path(dir)).map_err(|e| e.to_string())
    }

    /// Makes sure every controller type has a profile that exists.
    pub fn fill_defaults(&mut self) {
        for p in self.profiles.iter_mut() {
            p.sanitize();
        }
        for k in KINDS {
            let d = default_profile_for(k);
            let key = kind_key(k);
            let current = self.by_kind.get(&key).cloned();
            if current.as_ref().map(|n| self.get(n).is_none()).unwrap_or(true) {
                if self.get(&d.name).is_none() {
                    self.profiles.push(d.clone());
                }
                self.by_kind.insert(key, d.name.clone());
            }
        }
        if self.profiles.is_empty() {
            self.profiles.push(Profile::default());
        }
    }

    pub fn get(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.name == name)
    }

    /// The profile a controller of this type uses, in this game (if any).
    pub fn resolve(&self, kind: PadKind, title: Option<&str>) -> Profile {
        let key = kind_key(kind);
        let by_game = title.and_then(|t| self.by_game.get(t)).and_then(|g| g.by_kind.get(&key)).and_then(|n| self.get(n));
        by_game
            .or_else(|| self.by_kind.get(&key).and_then(|n| self.get(n)))
            .cloned()
            .unwrap_or_else(|| default_profile_for(kind))
    }

    /// Adds or updates a profile. `original` is its old name when renaming.
    pub fn upsert(&mut self, original: Option<&str>, mut p: Profile) -> Result<(), String> {
        p.name = p.name.trim().to_string();
        if p.name.is_empty() {
            return Err("Give the profile a name".into());
        }
        p.sanitize();
        let old = original.unwrap_or(&p.name).to_string();
        if old != p.name && self.get(&p.name).is_some() {
            return Err(format!("There is already a profile called \"{}\"", p.name));
        }
        match self.profiles.iter_mut().find(|x| x.name == old) {
            Some(x) => *x = p.clone(),
            None => self.profiles.push(p.clone()),
        }
        if old != p.name {
            for v in self.by_kind.values_mut().chain(self.by_game.values_mut().flat_map(|g| g.by_kind.values_mut())) {
                if *v == old {
                    *v = p.name.clone();
                }
            }
        }
        Ok(())
    }

    pub fn delete(&mut self, name: &str) -> Result<(), String> {
        if self.profiles.len() <= 1 {
            return Err("Keep at least one profile".into());
        }
        self.profiles.retain(|p| p.name != name);
        self.by_kind.retain(|_, v| v != name);
        for g in self.by_game.values_mut() {
            g.by_kind.retain(|_, v| v != name);
        }
        self.by_game.retain(|_, g| !g.by_kind.is_empty());
        self.fill_defaults();
        Ok(())
    }

    /// Chooses the profile for a controller type, for all games (`title` None) or for one game.
    /// `name` None removes the game's own choice, going back to the controller type's profile.
    pub fn assign(&mut self, kind: PadKind, name: Option<&str>, title: Option<(&str, &str)>) -> Result<(), String> {
        if let Some(n) = name {
            if self.get(n).is_none() {
                return Err(format!("No profile called \"{n}\""));
            }
        }
        let key = kind_key(kind);
        match (title, name) {
            (None, Some(n)) => {
                self.by_kind.insert(key, n.to_string());
            }
            (None, None) => {}
            (Some((id, game)), Some(n)) => {
                let g = self.by_game.entry(id.to_string()).or_default();
                g.name = game.to_string();
                g.by_kind.insert(key, n.to_string());
            }
            (Some((id, _)), None) => {
                if let Some(g) = self.by_game.get_mut(id) {
                    g.by_kind.remove(&key);
                }
                self.by_game.retain(|_, g| !g.by_kind.is_empty());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_rename_delete_and_games() {
        let dir = std::env::temp_dir().join(format!("zeropad-profiles-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Store::load(&dir);
        assert_eq!(s.resolve(PadKind::SteamController, None).name, "Steam Controller");
        assert_eq!(s.resolve(PadKind::DualSense, None).name, "PlayStation");
        assert_eq!(s.resolve(PadKind::Xbox, None).name, "Default");

        let mut gta = s.resolve(PadKind::SteamController, None);
        gta.name = "GTA aim".into();
        s.upsert(None, gta).unwrap();
        s.assign(PadKind::SteamController, Some("GTA aim"), Some(("7952987a", "GTA VI"))).unwrap();
        assert_eq!(s.resolve(PadKind::SteamController, Some("7952987a")).name, "GTA aim");
        assert_eq!(s.resolve(PadKind::SteamController, Some("other")).name, "Steam Controller");
        assert_eq!(s.resolve(PadKind::DualSense, Some("7952987a")).name, "PlayStation");

        // Renaming keeps the game choice pointing at it.
        let mut p = s.get("GTA aim").unwrap().clone();
        p.name = "GTA".into();
        s.upsert(Some("GTA aim"), p).unwrap();
        assert_eq!(s.resolve(PadKind::SteamController, Some("7952987a")).name, "GTA");
        assert!(s.upsert(Some("GTA"), Profile { name: "Default".into(), ..Default::default() }).is_err(), "names stay unique");

        s.save(&dir).unwrap();
        let mut s = Store::load(&dir);
        assert_eq!(s.by_game["7952987a"].name, "GTA VI");

        // Deleting falls back to the controller type's profile; deleting that one recreates the default.
        s.delete("GTA").unwrap();
        assert!(s.by_game.is_empty());
        s.delete("Steam Controller").unwrap();
        assert_eq!(s.resolve(PadKind::SteamController, None).name, "Steam Controller");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
