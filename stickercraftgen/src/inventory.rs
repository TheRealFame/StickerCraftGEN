use crate::csgo_api::CsgoCatalog;
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InventoryItem {
    pub is_sticker: bool,
    pub stattrak: bool,
    pub rarity: String,
    pub rarity_color: String,
    pub collection: String,
    pub weapon: String,
    pub skin: String,
    pub wear: String,
    pub count: u32,
    pub weapon_id: u32,
    pub skin_id: Option<String>,
    pub def_index: Option<u32>,
    #[serde(default = "default_true")]
    pub included: bool,
}

/// Sort inventory so Stickers appear FIRST, followed by weapon skins sorted by weapon & skin.
pub fn sort_inventory_items(items: &mut [InventoryItem]) {
    items.sort_by(|a, b| {
        b.is_sticker
            .cmp(&a.is_sticker)
            .then_with(|| a.weapon.cmp(&b.weapon))
            .then_with(|| a.skin.cmp(&b.skin))
    });
}

pub fn wear_to_float(wear: &str) -> f32 {
    match wear.trim().to_ascii_uppercase().as_str() {
        "FN" | "FACTORY NEW" => 0.03,
        "MW" | "MINIMAL WEAR" => 0.10,
        "FT" | "FIELD-TESTED" => 0.22,
        "WW" | "WELL-WORN" => 0.40,
        "BS" | "BATTLE-SCARRED" => 0.65,
        _ => 0.15,
    }
}

/// Normalize hyphens/spaces so "five seven", "five-seven", "fiveseven" all match "Five-SeveN".
pub fn weapon_matches_prompt(weapon_name: &str, prompt_lower: &str) -> bool {
    let norm = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .flat_map(|c| c.to_lowercase())
            .collect()
    };
    let wn = norm(weapon_name);
    let pn = norm(prompt_lower);
    if wn.is_empty() || pn.is_empty() {
        return false;
    }
    if pn.contains(&wn) {
        return true;
    }
    // Common CS2 community aliases
    match wn.as_str() {
        "ak47" => pn.contains("ak47") || prompt_lower.split_whitespace().any(|w| w == "ak"),
        "m4a1s" => pn.contains("m4a1"),
        "usps" => pn.contains("usp"),
        "ssg08" => pn.contains("scout"),
        "cz75auto" => pn.contains("cz75") || prompt_lower.split_whitespace().any(|w| w == "cz"),
        "r8revolver" => pn.contains("r8") || pn.contains("revolver"),
        "ppbizon" => pn.contains("bizon"),
        "dualberettas" => pn.contains("dualies") || pn.contains("berettas"),
        "desert" | "deserteagle" => pn.contains("deagle"),
        _ => false,
    }
}

fn short_wear(ext: &str) -> String {
    match ext.trim() {
        "Factory New" => "FN".into(),
        "Minimal Wear" => "MW".into(),
        "Field-Tested" => "FT".into(),
        "Well-Worn" => "WW".into(),
        "Battle-Scarred" => "BS".into(),
        other => other.to_string(),
    }
}

fn rarity_color_for_name(rarity: &str) -> String {
    let low = rarity.to_ascii_lowercase();
    if low.contains("consumer") {
        "#b0c3d9".into()
    } else if low.contains("industrial") {
        "#5e98d9".into()
    } else if low.contains("mil-spec") {
        "#4b69ff".into()
    } else if low.contains("restricted") {
        "#8847ff".into()
    } else if low.contains("classified") {
        "#d32ce6".into()
    } else if low.contains("covert") {
        "#eb4b4b".into()
    } else if low.contains("contraband") {
        "#e4ae39".into()
    } else {
        "#b0c3d9".into()
    }
}

fn resolve_skin_in_catalog(
    catalog: &CsgoCatalog,
    weapon: &str,
    skin_name: &str,
) -> (u32, Option<String>, String) {
    let target = format!("{weapon} | {skin_name}").to_ascii_lowercase();
    if let Some(s) = catalog
        .skins
        .iter()
        .find(|s| s.name.to_ascii_lowercase() == target)
    {
        let wid = s.weapon.weapon_id;
        let col = s
            .rarity
            .as_ref()
            .and_then(|r| r.color.clone())
            .unwrap_or_else(|| "#b0c3d9".into());
        return (wid, Some(s.id.clone()), col);
    }
    // Fallback: match weapon + skin substring
    let w_low = weapon.to_ascii_lowercase();
    let sk_low = skin_name.to_ascii_lowercase();
    if let Some(s) = catalog.skins.iter().find(|s| {
        let wn = s.weapon.name.to_ascii_lowercase();
        wn == w_low && s.name.to_ascii_lowercase().contains(&sk_low)
    }) {
        let wid = s.weapon.weapon_id;
        let col = s
            .rarity
            .as_ref()
            .and_then(|r| r.color.clone())
            .unwrap_or_else(|| "#b0c3d9".into());
        return (wid, Some(s.id.clone()), col);
    }
    (0, None, "#b0c3d9".into())
}

/// Parse the trade-up summary text format (or simple `Weapon | Skin (Wear) xN` lines).
pub fn parse_tradeup_text(text: &str, catalog: &CsgoCatalog) -> Vec<InventoryItem> {
    let mut items = Vec::new();
    let mut cur_rarity = "Mil-Spec Grade".to_string();
    let mut cur_collection = String::new();
    let mut cur_stattrak = false;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("===") {
            continue;
        }
        if line.eq_ignore_ascii_case("STATTRAK (11 trade-up eligible weapons)")
            || line.starts_with("STATTRAK")
        {
            cur_stattrak = true;
            continue;
        }
        if line.starts_with("NORMAL") || line.starts_with("STICKERS") {
            cur_stattrak = false;
            cur_collection.clear();
            continue;
        }
        if line.starts_with("--- ") && line.ends_with(" ---") {
            let inner = line.trim_start_matches("--- ").trim_end_matches(" ---");
            cur_rarity = inner
                .split('(')
                .next()
                .unwrap_or(inner)
                .trim()
                .to_string();
            continue;
        }
        if line.starts_with('[') && line.contains(']') {
            if let Some(end) = line.find(']') {
                cur_collection = line[1..end].trim().to_string();
            }
            continue;
        }
        // Item line: e.g. "AK-47 | Slate (FT) x3" or "StatTrak™ P90 | Freight (WW)"
        if let Some((left_w, right_s)) = line.split_once('|') {
            let mut w_part = left_w.trim().to_string();
            let mut st = cur_stattrak;
            if w_part.starts_with("StatTrak™ ") {
                st = true;
                w_part = w_part.trim_start_matches("StatTrak™ ").trim().to_string();
            }
            let mut rest = right_s.trim().to_string();
            let mut count = 1_u32;
            if let Some((before_x, mult)) = rest.rsplit_once(" x") {
                if let Ok(n) = mult.trim().parse::<u32>() {
                    count = n.max(1);
                    rest = before_x.trim().to_string();
                }
            }
            if w_part.eq_ignore_ascii_case("Sticker") {
                let def_index = catalog
                    .stickers
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(&format!("Sticker | {rest}")) || s.name.eq_ignore_ascii_case(&rest))
                    .map(|s| s.def_index_u32());
                items.push(InventoryItem {
                    is_sticker: true,
                    stattrak: false,
                    rarity: cur_rarity.clone(),
                    rarity_color: rarity_color_for_name(&cur_rarity),
                    collection: cur_collection.clone(),
                    weapon: "Sticker".into(),
                    skin: rest,
                    wear: String::new(),
                    count,
                    weapon_id: 0,
                    skin_id: None,
                    def_index,
                    included: true,
                });
                continue;
            }
            let mut wear = String::new();
            let mut skin_name = rest.clone();
            if let Some(op) = rest.rfind('(') {
                if rest.ends_with(')') {
                    wear = rest[op + 1..rest.len() - 1].trim().to_string();
                    skin_name = rest[..op].trim().to_string();
                }
            }
            let (weapon_id, skin_id, cat_col) = resolve_skin_in_catalog(catalog, &w_part, &skin_name);
            let rarity_color = if cat_col != "#b0c3d9" {
                cat_col
            } else {
                rarity_color_for_name(&cur_rarity)
            };
            items.push(InventoryItem {
                is_sticker: false,
                stattrak: st,
                rarity: cur_rarity.clone(),
                rarity_color,
                collection: cur_collection.clone(),
                weapon: w_part,
                skin: skin_name,
                wear,
                count,
                weapon_id,
                skin_id,
                def_index: None,
                included: true,
            });
        }
    }
    sort_inventory_items(&mut items);
    items
}

fn parse_csv_row(line: &str) -> Vec<String> {
    let mut cols = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == ',' {
            cols.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
    }
    cols.push(cur.trim().to_string());
    cols
}

pub fn parse_inventory_csv(text: &str, catalog: &CsgoCatalog) -> Vec<InventoryItem> {
    let mut items = Vec::new();
    for (idx, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let cols = parse_csv_row(line);
        if idx == 0 && cols.first().map(|c| c.eq_ignore_ascii_case("type")).unwrap_or(false) {
            continue;
        }
        if cols.len() < 7 {
            continue;
        }
        let is_sticker = cols[0].eq_ignore_ascii_case("sticker");
        let stattrak = cols[1].eq_ignore_ascii_case("true") || cols[1] == "1";
        let rarity = cols[2].clone();
        let collection = cols[3].clone();
        let weapon = cols[4].clone();
        let skin = cols[5].clone();
        let wear = cols[6].clone();
        let count = cols.get(7).and_then(|s| s.parse().ok()).unwrap_or(1);
        let mut weapon_id = cols.get(8).and_then(|s| s.parse().ok()).unwrap_or(0);
        let mut skin_id = cols.get(9).filter(|s| !s.is_empty()).cloned();
        let mut def_index = cols.get(10).and_then(|s| s.parse().ok());
        let included = cols
            .get(11)
            .map(|s| !s.eq_ignore_ascii_case("false") && s != "0")
            .unwrap_or(true);

        let mut rarity_color = rarity_color_for_name(&rarity);
        if is_sticker {
            if def_index.is_none() {
                def_index = catalog
                    .stickers
                    .iter()
                    .find(|s| s.name.eq_ignore_ascii_case(&format!("Sticker | {skin}")) || s.name.eq_ignore_ascii_case(&skin))
                    .map(|s| s.def_index_u32());
            }
        } else if weapon_id == 0 || skin_id.is_none() {
            let (wid, sid, col) = resolve_skin_in_catalog(catalog, &weapon, &skin);
            if weapon_id == 0 {
                weapon_id = wid;
            }
            if skin_id.is_none() {
                skin_id = sid;
            }
            if col != "#b0c3d9" {
                rarity_color = col;
            }
        }
        items.push(InventoryItem {
            is_sticker,
            stattrak,
            rarity,
            rarity_color,
            collection,
            weapon,
            skin,
            wear,
            count,
            weapon_id,
            skin_id,
            def_index,
            included,
        });
    }
    sort_inventory_items(&mut items);
    items
}

pub fn import_inventory_any(text: &str, catalog: &CsgoCatalog) -> Vec<InventoryItem> {
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    if first.to_ascii_lowercase().starts_with("type,stattrak,") || (first.contains(',') && !first.contains('|')) {
        let parsed = parse_inventory_csv(text, catalog);
        if !parsed.is_empty() {
            return parsed;
        }
    }
    parse_tradeup_text(text, catalog)
}

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub fn export_inventory_csv(
    base_dir: &Path,
    label: &str,
    items: &[InventoryItem],
) -> Result<PathBuf> {
    let exp_dir = base_dir.join("exports");
    fs::create_dir_all(&exp_dir)?;
    let safe: String = label
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    let out = exp_dir.join(format!("inventory_{}.csv", if safe.is_empty() { "steam" } else { &safe }));
    let mut csv = String::from("type,stattrak,rarity,collection,weapon,skin,wear,count,weapon_id,skin_id,def_index\n");
    for it in items {
        csv.push_str(&format!(
            "{},{},{},{},{},{},{},{},{},{},{}\n",
            if it.is_sticker { "sticker" } else { "skin" },
            it.stattrak,
            csv_escape(&it.rarity),
            csv_escape(&it.collection),
            csv_escape(&it.weapon),
            csv_escape(&it.skin),
            csv_escape(&it.wear),
            it.count,
            it.weapon_id,
            csv_escape(it.skin_id.as_deref().unwrap_or("")),
            it.def_index.map(|d| d.to_string()).unwrap_or_default(),
        ));
    }
    fs::write(&out, csv)?;
    Ok(out)
}

async fn resolve_steam_id64(client: &reqwest::Client, raw_query: &str) -> Result<String> {
    let q = raw_query.trim().trim_end_matches('/');
    if q.is_empty() {
        return Err(anyhow!("Enter a SteamID64, profile URL, or vanity name"));
    }
    // Direct SteamID64
    if q.len() == 17 && q.chars().all(|c| c.is_ascii_digit()) {
        return Ok(q.to_string());
    }
    // Profile URL with /profiles/<id64>
    if let Some((_, tail)) = q.split_once("/profiles/") {
        let id = tail.split('/').next().unwrap_or("").trim();
        if id.len() == 17 && id.chars().all(|c| c.is_ascii_digit()) {
            return Ok(id.to_string());
        }
    }
    // Vanity URL /id/<name> or plain vanity username
    let vanity = if let Some((_, tail)) = q.split_once("/id/") {
        tail.split('/').next().unwrap_or("").trim()
    } else {
        q
    };
    let xml_url = format!("https://steamcommunity.com/id/{vanity}/?xml=1");
    let xml = client
        .get(&xml_url)
        .send()
        .await
        .context("Resolving Steam vanity profile")?
        .text()
        .await?;
    if let Some(start) = xml.find("<steamID64>") {
        let rest = &xml[start + 11..];
        if let Some(end) = rest.find("</steamID64>") {
            let id = rest[..end].trim();
            if id.len() == 17 && id.chars().all(|c| c.is_ascii_digit()) {
                return Ok(id.to_string());
            }
        }
    }
    Err(anyhow!("Could not resolve SteamID64 for '{raw_query}'"))
}

#[derive(Deserialize)]
struct SteamAsset {
    classid: String,
    #[serde(default)]
    instanceid: String,
}

#[derive(Deserialize)]
struct SteamTag {
    category: Option<String>,
    localized_tag_name: Option<String>,
}

#[derive(Deserialize)]
struct SteamDesc {
    classid: String,
    #[serde(default)]
    instanceid: String,
    market_hash_name: Option<String>,
    #[serde(default)]
    tags: Vec<SteamTag>,
}

#[derive(Deserialize)]
struct SteamInvResp {
    #[serde(default)]
    assets: Vec<SteamAsset>,
    #[serde(default)]
    descriptions: Vec<SteamDesc>,
    #[serde(default)]
    more_items: Option<u32>,
    #[serde(default)]
    last_assetid: Option<String>,
}

pub async fn fetch_steam_inventory(
    query: &str,
    catalog: &CsgoCatalog,
) -> Result<(String, Vec<InventoryItem>)> {
    let client = reqwest::Client::builder()
        .user_agent("StickerCraftGEN/1.0")
        .build()?;
    let steam_id = resolve_steam_id64(&client, query).await?;

    let mut counts: HashMap<(String, String), u32> = HashMap::new();
    let mut descs: HashMap<(String, String), SteamDesc> = HashMap::new();
    let mut start_asset: Option<String> = None;

    for _page in 0..8 {
        let mut url = format!(
            "https://steamcommunity.com/inventory/{steam_id}/730/2?l=english&count=2000"
        );
        if let Some(ref sa) = start_asset {
            url.push_str(&format!("&start_assetid={sa}"));
        }
        let resp = client.get(&url).send().await?;
        if resp.status().as_u16() == 403 {
            return Err(anyhow!("Steam inventory for {steam_id} is private"));
        }
        if resp.status().as_u16() == 429 {
            return Err(anyhow!("Steam rate-limited inventory request; wait a moment and retry"));
        }
        if !resp.status().is_success() {
            return Err(anyhow!("Steam returned HTTP {}", resp.status()));
        }
        let body: SteamInvResp = resp.json().await.context("Parsing Steam inventory JSON")?;
        for a in body.assets {
            *counts.entry((a.classid, a.instanceid)).or_insert(0) += 1;
        }
        for d in body.descriptions {
            descs.insert((d.classid.clone(), d.instanceid.clone()), d);
        }
        if body.more_items == Some(1) {
            if body.last_assetid.is_some() {
                start_asset = body.last_assetid;
                continue;
            }
        }
        break;
    }

    // Aggregate identical Market Hash Names
    let mut grouped: HashMap<String, InventoryItem> = HashMap::new();
    for (key, cnt) in counts {
        let Some(d) = descs.get(&key) else { continue };
        let Some(mhn) = d.market_hash_name.as_deref() else { continue };
        let tag_of = |cat: &str| -> String {
            d.tags
                .iter()
                .find(|t| t.category.as_deref() == Some(cat))
                .and_then(|t| t.localized_tag_name.clone())
                .unwrap_or_default()
        };
        let item_type = tag_of("Type");
        let rarity = tag_of("Rarity");
        let collection = tag_of("ItemSet");
        let exterior = short_wear(&tag_of("Exterior"));

        if mhn.starts_with("Sticker | ") {
            let st_name = mhn.trim_start_matches("Sticker | ").to_string();
            let def_index = catalog
                .stickers
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case(mhn) || s.name.eq_ignore_ascii_case(&st_name))
                .map(|s| s.def_index_u32());
            let entry = grouped.entry(mhn.to_string()).or_insert(InventoryItem {
                is_sticker: true,
                stattrak: false,
                rarity: if rarity.is_empty() { "High Grade".into() } else { rarity.clone() },
                rarity_color: rarity_color_for_name(&rarity),
                collection: collection.clone(),
                weapon: "Sticker".into(),
                skin: st_name,
                wear: String::new(),
                count: 0,
                weapon_id: 0,
                skin_id: None,
                def_index,
                included: true,
            });
            entry.count += cnt;
            continue;
        }

        // Skip cases, keys, medals, music kits, patches, agents, graffiti
        if !mhn.contains(" | ")
            || item_type == "Container"
            || item_type == "Key"
            || item_type == "Graffiti"
            || item_type == "Agent"
            || item_type == "Collectible"
            || item_type == "Patch"
            || item_type == "Music Kit"
        {
            continue;
        }

        let stattrak = mhn.contains("StatTrak™ ");
        let clean = mhn.replace("StatTrak™ ", "").replace("Souvenir ", "");
        let Some((w_raw, rest_raw)) = clean.split_once(" | ") else { continue };
        let weapon = w_raw.trim().to_string();
        let mut skin_name = rest_raw.trim().to_string();
        let mut wear = exterior.clone();
        if let Some(op) = rest_raw.rfind('(') {
            if rest_raw.ends_with(')') {
                if wear.is_empty() {
                    wear = short_wear(&rest_raw[op + 1..rest_raw.len() - 1]);
                }
                skin_name = rest_raw[..op].trim().to_string();
            }
        }
        let (weapon_id, skin_id, cat_col) = resolve_skin_in_catalog(catalog, &weapon, &skin_name);
        if weapon_id == 0 {
            continue;
        }
        let entry = grouped.entry(mhn.to_string()).or_insert(InventoryItem {
            is_sticker: false,
            stattrak,
            rarity: if rarity.is_empty() { "Mil-Spec Grade".into() } else { rarity.clone() },
            rarity_color: if cat_col != "#b0c3d9" { cat_col } else { rarity_color_for_name(&rarity) },
            collection,
            weapon,
            skin: skin_name,
            wear,
            count: 0,
            weapon_id,
            skin_id,
            def_index: None,
            included: true,
        });
        entry.count += cnt;
    }

    let mut out: Vec<InventoryItem> = grouped.into_values().collect();
    sort_inventory_items(&mut out);
    Ok((steam_id, out))
}

pub const DEFAULT_USER_INVENTORY: &str = r#"========================================
NORMAL (192 trade-up eligible weapons)
========================================

--- Consumer Grade (13 total) ---
  [The Harlequin Collection] — 5/10 (need 5)
    CZ75-Auto | Honey Paisley (FT)
    MP9 | Bee-Tron (FT)
    R8 Revolver | Mauve Aside (MW)
    Sawed-Off | Crimson Batik (FT)
    SG 553 | Safari Print (FT)
  [The Achroma Collection] — 2/10 (need 8)
    P250 | Sleet (MW)
    SSG 08 | Sans Comic (FT)
  [The Ascent Collection] — 2/10 (need 8)
    MP9 | Buff Blue (MW)
    R8 Revolver | Cobalt Grip (MW)
  [The 2018 Nuke Collection] — 1/10 (need 9)
    P250 | Facility Draft (MW)
  [The Italy Collection] — 1/10 (need 9)
    Tec-9 | Groundwater (FT)
  [The Radiant Collection] — 1/10 (need 9)
    PP-Bizon | Wood Block Camo (FT)
  [The Safehouse Collection] — 1/10 (need 9)
    Dual Berettas | Contractor (FT)

--- Industrial Grade (59 total) ---
  [The Overpass 2024 Collection] — READY: 1 contract (+2/10)
    Desert Eagle | Tilted (FT) x2
    M4A1-S | Wash me plz (FT) x9
    M4A1-S | Wash me plz (MW)
  [The Italy Collection] — 9/10 (need 1)
    M4A1-S | Boreal Forest (FT) x7
    Nova | Candy Apple (MW)
    UMP-45 | Gunsmoke (FT)
  [The Boreal Collection] — 8/10 (need 2)
    AK-47 | VariCamo Grey (FT) x5
    AK-47 | VariCamo Grey (MW)
    AK-47 | VariCamo Grey (WW)
    SSG 08 | Tiger Tear (FT)
  [The Radiant Collection] — 7/10 (need 3)
    Galil AR | O-Ranger (FT) x2
    Galil AR | O-Ranger (MW)
    Galil AR | O-Ranger (WW)
    M4A4 | Steel Work (FT) x2
    M4A4 | Steel Work (WW)
  [The Train Collection] — 5/10 (need 5)
    M4A4 | Urban DDPAT (FT) x2
    M4A4 | Urban DDPAT (WW) x2
    P250 | Metallic DDPAT (FN)
  [The Dust 2 Collection] — 4/10 (need 6)
    AK-47 | Safari Mesh (BS)
    AK-47 | Safari Mesh (FT)
    Five-SeveN | Orange Peel (FT)
    Tec-9 | VariCamo (FT)
  [The Harlequin Collection] — 4/10 (need 6)
    MP5-SD | Picnic (MW)
    MP7 | Coral Paisley (MW)
    Tec-9 | Banana Leaf (FT)
    XM1014 | XoooM (WW)
  [The 2018 Nuke Collection] — 2/10 (need 8)
    Galil AR | Cold Fusion (FT) x2
  [The Ascent Collection] — 2/10 (need 8)
    Glock-18 | Ocean Topo (FT)
    XM1014 | Gum Wall Camo (MW)
  [The Sport & Field Collection] — 2/10 (need 8)
    AK-47 | Olive Polycam (FT) x2
  [The Achroma Collection] — 1/10 (need 9)
    M4A4 | Aeolian Dark (WW)
  [The Bank Collection] — 1/10 (need 9)
    Nova | Caged Steel (FN)
  [The Graphic Design Collection] — 1/10 (need 9)
    Galil AR | NV (FT)
  [The Lake Collection] — 1/10 (need 9)
    Desert Eagle | Mudder (WW)

--- Mil-Spec Grade (81 total) ---
  [The Dead Hand Collection] — READY: 1 contract (+2/10)
    Five-SeveN | Dark Polymer (FT)
    M4A4 | Zubastick (WW)
    UMP-45 | Fragment (FT)
    UMP-45 | Fragment (WW)
    USP-S | Silent Shot (FT) x6
    USP-S | Silent Shot (MW) x2
  [The Fever Collection] — 9/10 (need 1)
    M4A4 | Choppa (FT)
    M4A4 | Choppa (WW) x4
    MP9 | Nexus (FT)
    MP9 | Nexus (WW)
    P2000 | Sure Grip (FT)
    XM1014 | Mockingbird (FT)
  [The Revolution Collection] — 9/10 (need 1)
    MAG-7 | Insomnia (BS)
    MAG-7 | Insomnia (FT)
    MAG-7 | Insomnia (WW)
    MP5-SD | Liquidation (FT)
    MP9 | Featherweight (FT)
    SCAR-20 | Fragments (FT)
    SG 553 | Cyberforce (FT) x2
    Tec-9 | Rebel (WW)
  [The Fracture Collection] — 8/10 (need 2)
    P2000 | Gnarled (BS)
    P2000 | Gnarled (FT)
    P2000 | Gnarled (MW)
    P250 | Cassette (FT)
    P90 | Freight (MW)
    PP-Bizon | Runic (FN)
    PP-Bizon | Runic (WW)
    SSG 08 | Mainframe 001 (FT)
  [The Kilowatt Collection] — 8/10 (need 2)
    Dual Berettas | Hideout (FT) x2
    MAC-10 | Light Box (BS)
    MAC-10 | Light Box (FT) x2
    MAC-10 | Light Box (WW)
    Tec-9 | Slag (BS)
    UMP-45 | Motorized (BS)
  [The Ascent Collection] — 5/10 (need 5)
    Desert Eagle | Mint Fan (WW) x2
    P2000 | Royal Baroque (FT) x3
  [The Gallery Collection] — 5/10 (need 5)
    Desert Eagle | Calligraffiti (FT) x3
    USP-S | 27 (MW) x2
  [The Recoil Collection] — 4/10 (need 6)
    Galil AR | Destroyer (FT)
    Galil AR | Destroyer (WW)
    M4A4 | Poly Mag (MW)
    MAC-10 | Monkeyflage (FT)
  [The Radiant Collection] — 3/10 (need 7)
    Glock-18 | Coral Bloom (FT)
    Glock-18 | Coral Bloom (MW) x2
  [The Snakebite Collection] — 3/10 (need 7)
    CZ75-Auto | Circaetus (BS)
    CZ75-Auto | Circaetus (WW)
    Nova | Windblown (FT)
  [The Dreams & Nightmares Collection] — 2/10 (need 8)
    Five-SeveN | Scrawl (WW)
    Sawed-Off | Spirit Board (FN)
  [The Breakout Collection] — 1/10 (need 9)
    MP7 | Urban Hazard (MW)
  [The Chroma 2 Collection] — 1/10 (need 9)
    AK-47 | Elite Build (MW)
  [The Chroma 3 Collection] — 1/10 (need 9)
    Dual Berettas | Ventilators (FT)
  [The Falchion Collection] — 1/10 (need 9)
    Glock-18 | Bunsen Burner (MW)
  [The Gamma 2 Collection] — 1/10 (need 9)
    UMP-45 | Briefing (FT)
  [The Harlequin Collection] — 1/10 (need 9)
    Galil AR | Sky Mandala (MW)
  [The Overpass 2024 Collection] — 1/10 (need 9)
    Nova | Wurst Hölle (MW)
  [The Phoenix Collection] — 1/10 (need 9)
    Tec-9 | Sandstorm (FT)
  [The Prisma 2 Collection] — 1/10 (need 9)
    AWP | Capillary (FT)
  [The Revolver Case Collection] — 1/10 (need 9)
    AUG | Ricochet (FT)
  [The Safehouse Collection] — 1/10 (need 9)
    FAMAS | Teardown (MW)
  [The Shadow Collection] — 1/10 (need 9)
    FAMAS | Survivor Z (WW)
  [The Train 2025 Collection] — 1/10 (need 9)
    UMP-45 | Late Night Transit (FT)

--- Restricted (35 total) ---
  [The Snakebite Collection] — 8/10 (need 2)
    AK-47 | Slate (FT) x3
    AK-47 | Slate (WW)
    Desert Eagle | Trigger Discipline (MW)
    MAC-10 | Button Masher (FT)
    P250 | Cyber Shell (WW) x2
  [The Fracture Collection] — 4/10 (need 6)
    Galil AR | Connexion (FT)
    Tec-9 | Brother (BS)
    Tec-9 | Brother (WW) x2
  [The Dreams & Nightmares Collection] — 3/10 (need 7)
    M4A1-S | Night Terror (BS)
    PP-Bizon | Space Cat (FT)
    USP-S | Ticket to Hell (FT)
  [The Safehouse Collection] — 3/10 (need 7)
    M4A1-S | Nitro (FT) x2
    M4A1-S | Nitro (WW)
  [The Ascent Collection] — 2/10 (need 8)
    AK-47 | Midnight Laminate (FT)
    AK-47 | Midnight Laminate (MW)
  [The Clutch Collection] — 2/10 (need 8)
    Glock-18 | Moonrise (MW)
    UMP-45 | Arctic Wolf (FT)
  [The Prisma 2 Collection] — 2/10 (need 8)
    SG 553 | Darkwing (FT)
    SSG 08 | Fever Dream (FT)
  [The Achroma Collection] — 1/10 (need 9)
    AK-47 | Breakthrough (FT)
  [The Chroma 2 Collection] — 1/10 (need 9)
    MAG-7 | Heat (FT)
  [The Dead Hand Collection] — 1/10 (need 9)
    M4A1-S | Electrum (FT)
  [The Genesis Collection] — 1/10 (need 9)
    UMP-45 | Continuum (BS)
  [The Harlequin Collection] — 1/10 (need 9)
    USP-S | Sleeping Potion (MW)
  [The Italy Collection] — 1/10 (need 9)
    AWP | Pit Viper (FT)
  [The Kilowatt Collection] — 1/10 (need 9)
    Five-SeveN | Hybrid (MW)
  [The Prisma Collection] — 1/10 (need 9)
    UMP-45 | Moonrise (FT)
  [The Recoil Collection] — 1/10 (need 9)
    R8 Revolver | Crazy 8 (MW)
  [The Revolution Collection] — 1/10 (need 9)
    P90 | Neoqueen (FT)
  [The Shattered Web Collection] — 1/10 (need 9)
    AK-47 | Rat Rod (FT)

--- Classified (4 total) ---
  [The Ascent Collection] — 1/10 (need 9)
    M4A1-S | Stratosphere (FT)
  [The Fever Collection] — 1/10 (need 9)
    AK-47 | Searing Rage (FT)
  [The Fracture Collection] — 1/10 (need 9)
    M4A4 | Tooth Fairy (FT)
  [The Prisma Collection] — 1/10 (need 9)
    XM1014 | Incinegator (FT)

========================================
STATTRAK (11 trade-up eligible weapons)
========================================

--- Mil-Spec Grade (6 total) ---
  [The Fracture Collection] — 2/10 (need 8)
    StatTrak™ P90 | Freight (WW)
    StatTrak™ SSG 08 | Mainframe 001 (WW)
  [The Gamma Collection] — 2/10 (need 8)
    StatTrak™ SG 553 | Aerial (FT) x2
  [The Recoil Collection] — 1/10 (need 9)
    StatTrak™ Galil AR | Destroyer (FT)
  [The Snakebite Collection] — 1/10 (need 9)
    StatTrak™ SG 553 | Heavy Metal (WW)

--- Restricted (5 total) ---
  [The Dreams & Nightmares Collection] — 1/10 (need 9)
    StatTrak™ G3SG1 | Dream Glade (FT)
  [The Gamma 2 Collection] — 1/10 (need 9)
    StatTrak™ SCAR-20 | Powercore (FT)
  [The Glove Collection] — 1/10 (need 9)
    StatTrak™ M4A1-S | Flashback (FT)
  [The Recoil Collection] — 1/10 (need 9)
    StatTrak™ SG 553 | Dragon Tech (FT)
  [The Snakebite Collection] — 1/10 (need 9)
    StatTrak™ MAC-10 | Button Masher (FT)

========================================
STICKERS (96 owned)
========================================

--- High Grade (94 total) ---
  Sticker | Batter Up
  Sticker | Blaze Breeze
  Sticker | Boom Blast x2
  Sticker | Boom Detonation x3
  Sticker | broky (Champion) | Antwerp 2022
  Sticker | Clavis x3
  Sticker | Cloud9 | Rio 2022 x2
  Sticker | Complexity Gaming | Copenhagen 2024 x3
  Sticker | Copenhagen Flames | Antwerp 2022 x5
  Sticker | Defusal Sprint x2
  Sticker | Easy For Ricksaw
  Sticker | EliGE | Paris 2023 x3
  Sticker | ENCE | Paris 2023
  Sticker | ENCE | Rio 2022
  Sticker | Fade Mangos x2
  Sticker | fame | Copenhagen 2024
  Sticker | fame | Shanghai 2024 x2
  Sticker | FaZe Clan | Copenhagen 2024
  Sticker | Fluxo | Paris 2023
  Sticker | FURIA | 2020 RMR x4
  Sticker | FURIA | Rio 2022
  Sticker | G2 Esports | Paris 2023
  Sticker | GamerLegion | Copenhagen 2024
  Sticker | Grayhound Gaming | Paris 2023 x2
  Sticker | Heroic | Copenhagen 2024
  Sticker | Legacy | Copenhagen 2024
  Sticker | Lock In x2
  Sticker | Magisk (Champion) | Paris 2023
  Sticker | Monster
  Sticker | MOUZ | Paris 2023 x2
  Sticker | Natus Vincere | 2020 RMR
  Sticker | Natus Vincere | Paris 2023 x2
  Sticker | Ninjas in Pyjamas | 2020 RMR x6
  Sticker | Noble Steed
  Sticker | Renegades | 2020 RMR x4
  Sticker | Retro Zeus
  Sticker | siuhy | Austin 2025
  Sticker | Skull Bunny x2
  Sticker | Spinx (Champion) | Paris 2023
  Sticker | Team Liquid | Paris 2023 x3
  Sticker | Team Liquid | Rio 2022 x4
  Sticker | Terrorist-Tech
  Sticker | The MongolZ | Copenhagen 2024 x2
  Sticker | The MongolZ | Paris 2023 x4
  Sticker | This Is Fine (H)
  Sticker | Virtus.pro | 2020 RMR x2
  Sticker | Vitality | 2020 RMR x4
  Sticker | Vitality | Paris 2023

--- Remarkable (2 total) ---
  Sticker | ENCE (Glitter) | Paris 2023 x2
"#;
