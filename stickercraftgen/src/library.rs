use crate::profiles::CraftMode;
use anyhow::{Context, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StickerSlot {
    pub slot: usize,
    pub def_index: u32,
    pub name: String,
    pub image_url: String,
    pub rarity_color: String,
    /// Normalized offset in [-1.0, 1.0] relative to weapon receiver center
    pub x_offset: f32,
    pub y_offset: f32,
    /// Degrees in [-180.0, 180.0]
    pub rotation: f32,
    /// Scrape wear in [0.0, 1.0]
    pub wear: f32,
    #[serde(default = "default_scale")]
    pub scale: f32,
    #[serde(default)]
    pub is_tournament: bool,
}

fn default_scale() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedCraft {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub weapon_id: u32,
    pub weapon_name: String,
    pub skin_id: String,
    pub skin_name: String,
    pub paint_index: u32,
    pub rarity_color: String,
    pub float_val: f32,
    pub pattern_seed: u32,
    pub craft_mode: CraftMode,
    pub gen_command: String,
    pub stickers: Vec<StickerSlot>,
    pub thumbnail_file: String,
    #[serde(default)]
    pub user_prompt: String,
}

#[derive(Debug, Clone)]
pub struct LibraryStore {
    dir: PathBuf,
}

impl LibraryStore {
    pub fn new(base_dir: &Path) -> Result<Self> {
        let dir = base_dir.join("library");
        fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    pub fn list(&self) -> Result<Vec<SavedCraft>> {
        let mut crafts = Vec::new();
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json") {
                if let Ok(bytes) = fs::read(&path) {
                    if let Ok(craft) = serde_json::from_slice::<SavedCraft>(&bytes) {
                        crafts.push(craft);
                    }
                }
            }
        }
        crafts.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(crafts)
    }

    pub fn save(&self, mut craft: SavedCraft, thumbnail_png: Option<&[u8]>) -> Result<SavedCraft> {
        if craft.id.is_empty() {
            craft.id = Uuid::new_v4().to_string();
        }
        if craft.created_at.is_empty() {
            craft.created_at = Utc::now().to_rfc3339();
        }
        if craft.thumbnail_file.is_empty() {
            craft.thumbnail_file = format!("{}.png", craft.id);
        }

        if let Some(bytes) = thumbnail_png {
            let thumb_path = self.dir.join(&craft.thumbnail_file);
            fs::write(&thumb_path, bytes)
                .with_context(|| format!("Saving thumbnail {}", thumb_path.display()))?;
        }

        let json_path = self.dir.join(format!("{}.json", craft.id));
        let data = serde_json::to_vec_pretty(&craft)?;
        fs::write(&json_path, data)
            .with_context(|| format!("Saving craft JSON {}", json_path.display()))?;
        Ok(craft)
    }

    pub fn delete(&self, id: &str) -> Result<bool> {
        let safe_id: String = id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        if safe_id.is_empty() {
            return Ok(false);
        }
        let json_path = self.dir.join(format!("{safe_id}.json"));
        let mut removed = false;
        if json_path.exists() {
            if let Ok(bytes) = fs::read(&json_path) {
                if let Ok(craft) = serde_json::from_slice::<SavedCraft>(&bytes) {
                    if !craft.thumbnail_file.is_empty() {
                        let safe_thumb = Path::new(&craft.thumbnail_file)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("");
                        if !safe_thumb.is_empty() {
                            let _ = fs::remove_file(self.dir.join(safe_thumb));
                        }
                    }
                }
            }
            fs::remove_file(&json_path)?;
            removed = true;
        }
        let fallback_png = self.dir.join(format!("{safe_id}.png"));
        if fallback_png.exists() {
            let _ = fs::remove_file(fallback_png);
        }
        Ok(removed)
    }

    pub fn thumbnail_path(&self, file_name: &str) -> PathBuf {
        self.dir.join(file_name)
    }
}
