use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const SKINS_URL: &str =
    "https://raw.githubusercontent.com/ByMykel/CSGO-API/main/public/api/en/skins.json";
pub const STICKERS_URL: &str =
    "https://raw.githubusercontent.com/ByMykel/CSGO-API/main/public/api/en/stickers.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaponInfo {
    pub id: String,
    pub weapon_id: u32,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryInfo {
    pub id: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatternInfo {
    pub id: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RarityInfo {
    pub id: Option<String>,
    pub name: Option<String>,
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WearInfo {
    pub id: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NamedImageRef {
    pub id: Option<String>,
    pub name: Option<String>,
    pub image: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamInfo {
    #[serde(default)]
    pub id: Option<serde_json::Value>,
    pub tag: Option<String>,
    pub geo: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TournamentInfo {
    #[serde(default)]
    pub id: Option<serde_json::Value>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerInfo {
    #[serde(default)]
    pub id: Option<serde_json::Value>,
    #[serde(default)]
    pub name: Option<serde_json::Value>,
    #[serde(default)]
    pub code: Option<serde_json::Value>,
    pub dob: Option<String>,
    pub geo: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OriginalSkin {
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OriginalSticker {
    pub name: Option<String>,
    pub image_inventory: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Skin {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub weapon: WeaponInfo,
    #[serde(default)]
    pub category: Option<CategoryInfo>,
    #[serde(default)]
    pub pattern: Option<PatternInfo>,
    #[serde(default)]
    pub min_float: Option<f32>,
    #[serde(default)]
    pub max_float: Option<f32>,
    #[serde(default)]
    pub rarity: Option<RarityInfo>,
    #[serde(default)]
    pub stattrak: bool,
    #[serde(default)]
    pub souvenir: Option<bool>,
    #[serde(default)]
    pub paint_index: Option<String>,
    #[serde(default)]
    pub wears: Option<Vec<WearInfo>>,
    #[serde(default)]
    pub collections: Option<Vec<NamedImageRef>>,
    #[serde(default)]
    pub crates: Option<Vec<NamedImageRef>>,
    #[serde(default)]
    pub phase: Option<String>,
    #[serde(default)]
    pub team: Option<TeamInfo>,
    #[serde(default)]
    pub legacy_model: bool,
    pub image: String,
    #[serde(default)]
    pub original: Option<OriginalSkin>,
}

impl Skin {
    pub fn paint_index_u32(&self) -> u32 {
        self.paint_index
            .as_deref()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0)
    }

    pub fn is_firearm(&self) -> bool {
        let cat_id = self
            .category
            .as_ref()
            .and_then(|c| c.id.as_deref())
            .unwrap_or("");
        !cat_id.contains("knives") && !cat_id.contains("gloves")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sticker {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub def_index: String,
    #[serde(default)]
    pub rarity: Option<RarityInfo>,
    #[serde(default)]
    pub crates: Option<Vec<NamedImageRef>>,
    #[serde(default)]
    pub collections: Option<Vec<NamedImageRef>>,
    #[serde(rename = "type", default)]
    pub sticker_type: Option<String>,
    #[serde(default)]
    pub market_hash_name: Option<String>,
    #[serde(default)]
    pub effect: Option<String>,
    #[serde(default)]
    pub tournament: Option<TournamentInfo>,
    #[serde(default)]
    pub team: Option<TeamInfo>,
    #[serde(default)]
    pub player: Option<PlayerInfo>,
    pub image: String,
    #[serde(default)]
    pub original: Option<OriginalSticker>,
}

impl Sticker {
    pub fn def_index_u32(&self) -> u32 {
        self.def_index.parse::<u32>().unwrap_or(0)
    }

    pub fn rarity_color(&self) -> &str {
        self.rarity
            .as_ref()
            .and_then(|r| r.color.as_deref())
            .unwrap_or("#4b69ff")
    }

    pub fn is_tournament_sticker(&self) -> bool {
        self.tournament.is_some()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WeaponSummary {
    pub weapon_id: u32,
    pub id: String,
    pub name: String,
    pub skin_count: usize,
}

#[derive(Debug)]
pub struct CsgoCatalog {
    pub skins: Vec<Skin>,
    pub stickers: Vec<Sticker>,
    pub cache_dir: PathBuf,
    pub png_dir: PathBuf,
    client: reqwest::Client,
    skin_by_id: HashMap<String, usize>,
    sticker_by_def: HashMap<u32, usize>,
}

impl CsgoCatalog {
    pub fn new(base_dir: &Path) -> Result<Self> {
        let cache_dir = base_dir.join("assets").join("cache");
        let png_dir = base_dir.join("assets").join("png");
        fs::create_dir_all(&cache_dir)?;
        fs::create_dir_all(png_dir.join("skins"))?;
        fs::create_dir_all(png_dir.join("stickers"))?;

        let client = reqwest::Client::builder()
            .user_agent("stickercraftgen/0.1")
            .timeout(std::time::Duration::from_secs(60))
            .build()?;

        Ok(Self {
            skins: Vec::new(),
            stickers: Vec::new(),
            cache_dir,
            png_dir,
            client,
            skin_by_id: HashMap::new(),
            sticker_by_def: HashMap::new(),
        })
    }

    pub async fn ensure_loaded(&mut self) -> Result<()> {
        let skins_path = self.cache_dir.join("skins.json");
        let stickers_path = self.cache_dir.join("stickers.json");

        if !skins_path.exists() {
            let bytes = self
                .client
                .get(SKINS_URL)
                .send()
                .await
                .context("Failed to fetch CSGO-API skins.json")?
                .error_for_status()?
                .bytes()
                .await?;
            fs::write(&skins_path, &bytes)?;
        }

        if !stickers_path.exists() {
            let bytes = self
                .client
                .get(STICKERS_URL)
                .send()
                .await
                .context("Failed to fetch CSGO-API stickers.json")?
                .error_for_status()?
                .bytes()
                .await?;
            fs::write(&stickers_path, &bytes)?;
        }

        let skins_data = fs::read(&skins_path).context("Reading cached skins.json")?;
        let stickers_data = fs::read(&stickers_path).context("Reading cached stickers.json")?;

        let skins: Vec<Skin> =
            serde_json::from_slice(&skins_data).context("Parsing cached skins.json")?;
        let stickers: Vec<Sticker> =
            serde_json::from_slice(&stickers_data).context("Parsing cached stickers.json")?;

        self.skin_by_id.clear();
        for (i, s) in skins.iter().enumerate() {
            self.skin_by_id.insert(s.id.clone(), i);
        }

        self.sticker_by_def.clear();
        for (i, st) in stickers.iter().enumerate() {
            self.sticker_by_def.insert(st.def_index_u32(), i);
        }

        self.skins = skins;
        self.stickers = stickers;
        Ok(())
    }

    pub fn load_cached_only(&mut self) -> Result<()> {
        let skins_path = self.cache_dir.join("skins.json");
        let stickers_path = self.cache_dir.join("stickers.json");
        if skins_path.exists() {
            let data = fs::read(&skins_path)?;
            self.skins = serde_json::from_slice(&data)?;
            self.skin_by_id.clear();
            for (i, s) in self.skins.iter().enumerate() {
                self.skin_by_id.insert(s.id.clone(), i);
            }
        }
        if stickers_path.exists() {
            let data = fs::read(&stickers_path)?;
            self.stickers = serde_json::from_slice(&data)?;
            self.sticker_by_def.clear();
            for (i, st) in self.stickers.iter().enumerate() {
                self.sticker_by_def.insert(st.def_index_u32(), i);
            }
        }
        Ok(())
    }

    pub fn weapons(&self) -> Vec<WeaponSummary> {
        let mut map: HashMap<u32, WeaponSummary> = HashMap::new();
        for s in &self.skins {
            if !s.is_firearm() {
                continue;
            }
            let entry = map.entry(s.weapon.weapon_id).or_insert_with(|| WeaponSummary {
                weapon_id: s.weapon.weapon_id,
                id: s.weapon.id.clone(),
                name: s.weapon.name.clone(),
                skin_count: 0,
            });
            entry.skin_count += 1;
        }
        let mut list: Vec<WeaponSummary> = map.into_values().collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        list
    }

    pub fn skins_for_weapon(&self, weapon_id: u32, query: &str) -> Vec<&Skin> {
        let q = query.trim().to_lowercase();
        self.skins
            .iter()
            .filter(|s| {
                s.weapon.weapon_id == weapon_id
                    && (q.is_empty() || s.name.to_lowercase().contains(&q))
            })
            .collect()
    }

    pub fn search_stickers(&self, query: &str, limit: usize) -> Vec<&Sticker> {
        let q = query.trim().to_lowercase();
        let mut out = Vec::with_capacity(limit);
        for st in &self.stickers {
            if q.is_empty()
                || st.name.to_lowercase().contains(&q)
                || st.def_index.contains(&q)
                || st
                    .team
                    .as_ref()
                    .and_then(|t| t.name.as_deref())
                    .map(|n| n.to_lowercase().contains(&q))
                    .unwrap_or(false)
            {
                out.push(st);
                if out.len() >= limit {
                    break;
                }
            }
        }
        out
    }

    pub fn get_skin(&self, skin_id: &str) -> Option<&Skin> {
        self.skin_by_id.get(skin_id).map(|&i| &self.skins[i])
    }

    pub fn get_sticker_by_def(&self, def_index: u32) -> Option<&Sticker> {
        self.sticker_by_def
            .get(&def_index)
            .map(|&i| &self.stickers[i])
    }

    pub fn skin_png_path(&self, weapon_id: u32, paint_index: u32) -> PathBuf {
        self.png_dir
            .join("skins")
            .join(format!("{weapon_id}_{paint_index}.png"))
    }

    pub fn sticker_png_path(&self, def_index: u32) -> PathBuf {
        self.png_dir
            .join("stickers")
            .join(format!("sticker_{def_index}.png"))
    }

    pub async fn ensure_skin_png(&self, skin: &Skin) -> Result<PathBuf> {
        let path = self.skin_png_path(skin.weapon.weapon_id, skin.paint_index_u32());
        if path.exists() {
            return Ok(path);
        }
        let bytes = self
            .client
            .get(&skin.image)
            .send()
            .await
            .with_context(|| format!("Downloading skin PNG {}", skin.name))?
            .error_for_status()?
            .bytes()
            .await?;
        let img = image::load_from_memory(&bytes)
            .with_context(|| format!("Decoding skin image {}", skin.name))?;
        img.save(&path)?;
        Ok(path)
    }

    pub async fn ensure_sticker_png(&self, sticker: &Sticker) -> Result<PathBuf> {
        let path = self.sticker_png_path(sticker.def_index_u32());
        if path.exists() {
            return Ok(path);
        }
        let bytes = self
            .client
            .get(&sticker.image)
            .send()
            .await
            .with_context(|| format!("Downloading sticker PNG {}", sticker.name))?
            .error_for_status()?
            .bytes()
            .await?;
        let img = image::load_from_memory(&bytes)
            .with_context(|| format!("Decoding sticker image {}", sticker.name))?;
        img.save(&path)?;
        Ok(path)
    }
}
