use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::util::crypto::{format_uuid, parse_uuid};

use super::protocol::ServerPlacement;

#[derive(Default)]
pub struct PlacementStorage {
    placements: HashMap<String, ServerPlacement>,
}

impl PlacementStorage {
    pub fn load(placements_path: &Path) -> Result<Self, String> {
        let bak_path = backup_path(placements_path);
        let raw = if placements_path.exists() {
            match fs::read_to_string(placements_path) {
                Ok(s) => Some(s),
                Err(primary_err) if bak_path.exists() => {
                    log::warn!(
                        "failed to read {}: {primary_err}; falling back to backup",
                        placements_path.display()
                    );
                    Some(fs::read_to_string(&bak_path).map_err(|be| {
                        format!(
                            "failed to read {} ({primary_err}) and backup {} ({be})",
                            placements_path.display(),
                            bak_path.display()
                        )
                    })?)
                }
                Err(e) => {
                    return Err(format!(
                        "failed to read {}: {e}",
                        placements_path.display()
                    ))
                }
            }
        } else if bak_path.exists() {
            Some(fs::read_to_string(&bak_path).map_err(|be| {
                format!("failed to read backup {}: {be}", bak_path.display())
            })?)
        } else {
            None
        };

        let Some(raw_json) = raw else {
            return Ok(Self::default());
        };

        let parsed: Vec<ServerPlacement> = serde_json::from_str(&raw_json).or_else(|e| {
            if bak_path.exists() && placements_path.exists() {
                let bak_raw = fs::read_to_string(&bak_path)
                    .map_err(|be| format!("corrupted placements.json ({e}) and unreadable backup ({be})"))?;
                serde_json::from_str(&bak_raw)
                    .map_err(|be| format!("corrupted placements.json ({e}) and backup ({be})"))
            } else {
                Err(format!("failed to parse placements.json: {e}"))
            }
        })?;

        let mut placements = HashMap::with_capacity(parsed.len());
        for p in parsed {
            if parse_uuid(&p.id).is_none() || parse_uuid(&p.hash).is_none() {
                log::warn!(
                    "[syncmatica] skipping corrupt placement entry with invalid UUID (id={:?}, hash={:?})",
                    p.id,
                    p.hash
                );
                continue;
            }
            placements.insert(p.id.clone(), p);
        }
        Ok(Self { placements })
    }

    pub fn save(&self, placements_path: &Path) -> Result<(), String> {
        if let Some(parent) = placements_path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "failed to create syncmatica storage directory {}: {e}",
                    parent.display()
                )
            })?;
        }
        let mut list: Vec<&ServerPlacement> = self.placements.values().collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        let json = serde_json::to_string_pretty(&list)
            .map_err(|e| format!("failed to serialize placements.json: {e}"))?;

        let new_path = temp_new_path(placements_path);
        let bak_path = backup_path(placements_path);
        {
            let mut f = File::create(&new_path).map_err(|e| {
                format!(
                    "failed to create temp placements file {}: {e}",
                    new_path.display()
                )
            })?;
            f.write_all(json.as_bytes()).map_err(|e| {
                format!(
                    "failed to write temp placements file {}: {e}",
                    new_path.display()
                )
            })?;
            f.sync_all().map_err(|e| {
                format!(
                    "failed to sync temp placements file {}: {e}",
                    new_path.display()
                )
            })?;
        }

        if placements_path.exists() {
            fs::copy(placements_path, &bak_path).map_err(|e| {
                format!(
                    "failed to backup {} -> {}: {e}",
                    placements_path.display(),
                    bak_path.display()
                )
            })?;
        }
        fs::rename(&new_path, placements_path).map_err(|e| {
            format!(
                "failed to commit {} -> {}: {e}",
                new_path.display(),
                placements_path.display()
            )
        })?;
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.placements.len()
    }

    pub fn is_empty(&self) -> bool {
        self.placements.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&ServerPlacement> {
        self.placements.get(id)
    }

    pub fn get_mut(&mut self, id: &str) -> Option<&mut ServerPlacement> {
        self.placements.get_mut(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &ServerPlacement> {
        self.placements.values()
    }

    pub fn insert(&mut self, placement: ServerPlacement) {
        self.placements.insert(placement.id.clone(), placement);
    }

    pub fn remove(&mut self, id: &str) -> Option<ServerPlacement> {
        self.placements.remove(id)
    }

    pub fn is_hash_referenced(&self, hash: &str) -> bool {
        self.placements.values().any(|p| p.hash == hash)
    }

    pub fn litematic_path(syncmatics_dir: &Path, hash_str: &str) -> Option<PathBuf> {
        let uuid = parse_uuid(hash_str)?;
        Some(syncmatics_dir.join(format!("{}.litematic", format_uuid(uuid))))
    }

    pub fn has_litematic_file(syncmatics_dir: &Path, hash_str: &str) -> bool {
        Self::litematic_path(syncmatics_dir, hash_str).is_some_and(|p| p.is_file())
    }
}

fn temp_new_path(base: &Path) -> PathBuf {
    let mut os = base.as_os_str().to_os_string();
    os.push(".new");
    PathBuf::from(os)
}

fn backup_path(base: &Path) -> PathBuf {
    let mut os = base.as_os_str().to_os_string();
    os.push(".bak");
    PathBuf::from(os)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::syncmatica::protocol::{
        BlockPosition, Mirror, PlayerIdentity, Rotation, SubRegionPlacement,
    };

    #[test]
    fn placements_json_atomic_save_backup_and_reload() {
        let tmp = std::env::temp_dir().join(format!(
            "akai_syncmatica_store_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let path = tmp.join("placements.json");

        let mut storage = PlacementStorage::default();
        storage.insert(ServerPlacement {
            id: "11111111-2222-3333-4444-555555555555".to_string(),
            file_name: "storage_hall".to_string(),
            display_name: "Storage Hall".to_string(),
            hash: "aaaaaaaa-bbbb-3ccc-8ddd-eeeeeeeeeeee".to_string(),
            owner: PlayerIdentity {
                uuid: "00000000-0000-0000-0000-000000000001".to_string(),
                name: "Alice".to_string(),
            },
            last_modified_by: PlayerIdentity {
                uuid: "00000000-0000-0000-0000-000000000001".to_string(),
                name: "Alice".to_string(),
            },
            litematic_version: Some(7),
            data_version: Some(4189),
            origin: BlockPosition {
                dimension: "minecraft:overworld".to_string(),
                position: [10, 64, -20],
            },
            rotation: Rotation::Clockwise180,
            mirror: Mirror::None,
            sub_region_data: vec![SubRegionPlacement {
                name: "Main".to_string(),
                position: [0, 0, 0],
                rotation: Rotation::None,
                mirror: Mirror::None,
            }],
            file_size_bytes: 4096,
            created_at_ms: 12345,
        });
        storage.save(&path).unwrap();
        // Second save produces `.bak`.
        storage.save(&path).unwrap();
        assert!(path.exists());
        assert!(backup_path(&path).exists());

        // Corrupt primary; load recovers from `.bak`.
        fs::write(&path, "{not valid json").unwrap();
        let reloaded = PlacementStorage::load(&path).unwrap();
        assert_eq!(reloaded.len(), 1);
        assert_eq!(
            reloaded
                .get("11111111-2222-3333-4444-555555555555")
                .unwrap()
                .file_name,
            "storage_hall"
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}
