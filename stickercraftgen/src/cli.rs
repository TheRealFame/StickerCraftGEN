#![allow(dead_code, unused_assignments)]

mod compositor;
mod crafting;
mod csgo_api;
mod inventory;
mod library;
mod profiles;
mod vlm_client;
mod vpk_extractor;

use anyhow::{anyhow, Result};
use crafting::{apply_nudge, build_gen_command, color_distance, initial_layout_for_mode, score_sticker_for_prompt};
use csgo_api::CsgoCatalog;
use inventory::InventoryItem;
use library::StickerSlot;
use profiles::{default_profile, CraftMode};
use std::collections::HashSet;
use std::path::PathBuf;
use vlm_client::VlmClient;

fn print_usage() {
    println!(
        r#"stickercraftgen-cli — CS2 Sticker Craft & Steam Inventory CLI

USAGE:
  stickercraftgen-cli fetch <steam_id_or_url_or_vanity> [--out <path.csv>]
  stickercraftgen-cli import <file.csv|file.txt> [--out <path.csv>]
  stickercraftgen-cli my-inv [--out <path.csv>]
  stickercraftgen-cli craft --prompt "<text>" [OPTIONS]

CRAFT OPTIONS:
  --mode <COLOR_MATCH|SHOWCASE|BUDGET|WACKY>   Craft profile (default: COLOR_MATCH)
  --inv <my|file.csv|file.txt|steam_query>     Lock crafting to included inventory items
  --exclude "<pat1,pat2>"                      Exclude matching skins/stickers (highlight off)
  --weapon-id <id>                             Target weapon_id when not locked (default: 7)
  --skin-id <id>                               Target skin_id when not locked
  --steps <1..12>                              VLM steering steps (default: 4)
  --out-png <path.png>                         Optional 2D composite PNG output path
"#
    );
}

fn print_inventory(label: &str, items: &[InventoryItem]) {
    let stickers: Vec<&InventoryItem> = items.iter().filter(|i| i.is_sticker).collect();
    let weapons: Vec<&InventoryItem> = items.iter().filter(|i| !i.is_sticker).collect();
    println!("=== INVENTORY: {label} ({} stickers, {} weapon entries) ===", stickers.len(), weapons.len());
    if !stickers.is_empty() {
        println!("\n--- STICKERS (shown first) ---");
        for s in stickers {
            let tag = if s.included { "ON " } else { "OFF" };
            println!("  [{tag}] Sticker | {} x{} (def_index={:?})", s.skin, s.count, s.def_index);
        }
    }
    println!("\n--- WEAPONS ---");
    for w in weapons {
        let tag = if w.included { "ON " } else { "OFF" };
        let st = if w.stattrak { "StatTrak™ " } else { "" };
        let wr = if w.wear.is_empty() { String::new() } else { format!(" ({})", w.wear) };
        println!(
            "  [{tag}] {}{} | {}{} x{} [{}] (wid={}, skin={})",
            st,
            w.weapon,
            w.skin,
            wr,
            w.count,
            w.rarity,
            w.weapon_id,
            w.skin_id.as_deref().unwrap_or("-")
        );
    }
}

fn apply_excludes(items: &mut [InventoryItem], exclude_csv: &str) {
    let pats: Vec<String> = exclude_csv
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if pats.is_empty() {
        return;
    }
    for it in items {
        let full = format!("{} | {} ({}) {}", it.weapon, it.skin, it.wear, it.collection).to_ascii_lowercase();
        if pats.iter().any(|p| full.contains(p)) {
            it.included = false;
        }
    }
}

fn load_inventory_source(
    src: &str,
    catalog: &CsgoCatalog,
    runtime: &tokio::runtime::Runtime,
) -> Result<(String, Vec<InventoryItem>)> {
    if src.eq_ignore_ascii_case("my") {
        let items = inventory::parse_tradeup_text(inventory::DEFAULT_USER_INVENTORY, catalog);
        return Ok(("my_inventory".into(), items));
    }
    let p = PathBuf::from(src);
    if p.exists() {
        let content = std::fs::read_to_string(&p)?;
        let label = p
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("imported")
            .to_string();
        let items = inventory::import_inventory_any(&content, catalog);
        return Ok((label, items));
    }
    runtime.block_on(inventory::fetch_steam_inventory(src, catalog))
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" {
        print_usage();
        return Ok(());
    }

    let base_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let runtime = tokio::runtime::Runtime::new()?;
    let mut catalog = CsgoCatalog::new(&base_dir)?;
    if let Err(e) = runtime.block_on(catalog.ensure_loaded()) {
        eprintln!("[cli] CSGO-API download warning: {e}; using local cache.");
        let _ = catalog.load_cached_only();
    }

    match args[0].as_str() {
        "fetch" => {
            let query = args.get(1).ok_or_else(|| anyhow!("Missing <steam_id_or_url>"))?;
            let (label, items) = runtime.block_on(inventory::fetch_steam_inventory(query, &catalog))?;
            print_inventory(&label, &items);
            let csv_path = if args.get(2).map(|s| s.as_str()) == Some("--out") {
                let p = PathBuf::from(args.get(3).ok_or_else(|| anyhow!("Missing --out path"))?);
                let tmp = inventory::export_inventory_csv(&base_dir, &label, &items)?;
                std::fs::copy(&tmp, &p)?;
                p
            } else {
                inventory::export_inventory_csv(&base_dir, &label, &items)?
            };
            println!("\nExported CSV: {}", csv_path.display());
        }
        "import" => {
            let file = args.get(1).ok_or_else(|| anyhow!("Missing <file.csv|file.txt>"))?;
            let content = std::fs::read_to_string(file)?;
            let label = PathBuf::from(file)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("imported")
                .to_string();
            let items = inventory::import_inventory_any(&content, &catalog);
            print_inventory(&label, &items);
            let csv_path = if args.get(2).map(|s| s.as_str()) == Some("--out") {
                let p = PathBuf::from(args.get(3).ok_or_else(|| anyhow!("Missing --out path"))?);
                let tmp = inventory::export_inventory_csv(&base_dir, &label, &items)?;
                std::fs::copy(&tmp, &p)?;
                p
            } else {
                inventory::export_inventory_csv(&base_dir, &label, &items)?
            };
            println!("\nExported CSV: {}", csv_path.display());
        }
        "my-inv" => {
            let items = inventory::parse_tradeup_text(inventory::DEFAULT_USER_INVENTORY, &catalog);
            print_inventory("my_inventory", &items);
            let csv_path = if args.get(1).map(|s| s.as_str()) == Some("--out") {
                let p = PathBuf::from(args.get(2).ok_or_else(|| anyhow!("Missing --out path"))?);
                let tmp = inventory::export_inventory_csv(&base_dir, "my_inventory", &items)?;
                std::fs::copy(&tmp, &p)?;
                p
            } else {
                inventory::export_inventory_csv(&base_dir, "my_inventory", &items)?
            };
            println!("\nExported CSV: {}", csv_path.display());
        }
        "craft" => {
            let mut prompt = String::from("clean cohesive sticker craft");
            let mut mode = CraftMode::ColorMatch;
            let mut inv_src: Option<String> = None;
            let mut exclude_csv = String::new();
            let mut weapon_id: u32 = 7;
            let mut skin_id = String::new();
            let mut steps: u32 = 4;
            let mut out_png: Option<PathBuf> = None;

            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--prompt" => { i += 1; if i < args.len() { prompt = args[i].clone(); } }
                    "--mode" => {
                        i += 1;
                        if i < args.len() {
                            mode = match args[i].to_ascii_uppercase().as_str() {
                                "SHOWCASE" => CraftMode::Showcase,
                                "BUDGET" => CraftMode::Budget,
                                "WACKY" => CraftMode::Wacky,
                                _ => CraftMode::ColorMatch,
                            };
                        }
                    }
                    "--inv" => { i += 1; if i < args.len() { inv_src = Some(args[i].clone()); } }
                    "--exclude" => { i += 1; if i < args.len() { exclude_csv = args[i].clone(); } }
                    "--weapon-id" => { i += 1; if i < args.len() { weapon_id = args[i].parse().unwrap_or(7); } }
                    "--skin-id" => { i += 1; if i < args.len() { skin_id = args[i].clone(); } }
                    "--steps" => { i += 1; if i < args.len() { steps = args[i].parse().unwrap_or(4); } }
                    "--out-png" => { i += 1; if i < args.len() { out_png = Some(PathBuf::from(&args[i])); } }
                    _ => {}
                }
                i += 1;
            }

            let mut inv_items: Vec<InventoryItem> = Vec::new();
            let mut inv_label = String::new();
            let mut float_val = 0.01_f32;

            if let Some(ref src) = inv_src {
                let (lbl, mut items) = load_inventory_source(src, &catalog, &runtime)?;
                apply_excludes(&mut items, &exclude_csv);
                inv_label = lbl;
                inv_items = items;

                let owned_skins: Vec<&InventoryItem> = inv_items
                    .iter()
                    .filter(|it| it.included && !it.is_sticker && it.weapon_id > 0 && it.skin_id.is_some())
                    .collect();
                if let Some(chosen) = owned_skins.iter().max_by(|a, b| {
                    let pl = prompt.to_ascii_lowercase();
                    let sc_fn = |it: &&InventoryItem| -> f32 {
                        let mut sc = 0.0_f32;
                        if inventory::weapon_matches_prompt(&it.weapon, &pl) { sc += 500.0; }
                        for tok in it.skin.to_ascii_lowercase().split_whitespace().filter(|t| t.len() >= 3) {
                            if pl.contains(tok) { sc += 140.0; }
                        }
                        if pl.contains("stattrak") && it.stattrak { sc += 60.0; }
                        let rl = it.rarity.to_ascii_lowercase();
                        if rl.contains("covert") { sc += 45.0; }
                        else if rl.contains("classified") { sc += 38.0; }
                        else if rl.contains("restricted") { sc += 26.0; }
                        else if rl.contains("mil-spec") { sc += 14.0; }
                        sc
                    };
                    sc_fn(a).partial_cmp(&sc_fn(b)).unwrap_or(std::cmp::Ordering::Equal)
                }) {
                    weapon_id = chosen.weapon_id;
                    if let Some(ref sid) = chosen.skin_id {
                        skin_id = sid.clone();
                    }
                    float_val = inventory::wear_to_float(&chosen.wear);
                    println!(
                        "[INVENTORY:{inv_label}] Selected {} | {} ({}) [float {:.2}]",
                        chosen.weapon, chosen.skin, chosen.wear, float_val
                    );
                }
            }

            if skin_id.is_empty() {
                if let Some(first) = catalog.skins_for_weapon(weapon_id, "").first() {
                    skin_id = first.id.clone();
                }
            }

            let skin_opt = catalog.get_skin(&skin_id);
            let skin_png = skin_opt
                .and_then(|sk| runtime.block_on(catalog.ensure_skin_png(sk)).ok())
                .unwrap_or_default();
            let skin_rgb = if skin_png.exists() {
                image::open(&skin_png)
                    .map(|img| compositor::dominant_rgb(&img.to_rgba8()))
                    .unwrap_or([120.0, 140.0, 170.0])
            } else {
                [120.0, 140.0, 170.0]
            };

            let owned_sticker_defs: HashSet<u32> = if !inv_items.is_empty() {
                inv_items
                    .iter()
                    .filter(|it| it.included && it.is_sticker)
                    .filter_map(|it| it.def_index)
                    .collect()
            } else {
                HashSet::new()
            };

            let pl = prompt.to_lowercase();
            let mut slots: Vec<StickerSlot> = Vec::new();
            if inv_src.is_some() && owned_sticker_defs.is_empty() {
                println!("INVENTORY LOCK: 0 owned stickers in loaded inventory — unowned stickers blocked.");
            } else {
                let mut candidates: Vec<(f32, &csgo_api::Sticker)> = catalog
                    .stickers
                    .iter()
                    .filter(|stk| inv_src.is_none() || owned_sticker_defs.contains(&stk.def_index_u32()))
                    .map(|stk| {
                        let p = catalog.sticker_png_path(stk.def_index_u32());
                        let srgb = if p.exists() {
                            image::open(&p)
                                .map(|img| compositor::dominant_rgb(&img.to_rgba8()))
                                .unwrap_or([128.0, 128.0, 128.0])
                        } else {
                            [128.0, 128.0, 128.0]
                        };
                        let sc = score_sticker_for_prompt(
                            &stk.name,
                            &pl,
                            mode,
                            stk.is_tournament_sticker(),
                            color_distance(skin_rgb, srgb),
                        );
                        (sc, stk)
                    })
                    .collect();
                candidates.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
                candidates.truncate(16);

                let top_picks: Vec<_> = candidates.into_iter().take(5).map(|(_, s)| s).collect();
                slots = (0..5)
                    .filter_map(|slot_idx| {
                        let stk = top_picks.get(slot_idx)?;
                        let (x_offset, y_offset, rotation, wear) =
                            initial_layout_for_mode(slot_idx, mode, stk.is_tournament_sticker());
                        Some(StickerSlot {
                            slot: slot_idx,
                            def_index: stk.def_index_u32(),
                            name: stk.name.clone(),
                            image_url: stk.image.clone(),
                            rarity_color: stk
                                .rarity
                                .as_ref()
                                .and_then(|r| r.color.clone())
                                .unwrap_or_else(|| "#4b69ff".into()),
                            x_offset,
                            y_offset,
                            rotation,
                            wear,
                            scale: 1.0,
                            is_tournament: stk.is_tournament_sticker(),
                        })
                    })
                    .collect();
            }

            let sys_prompt = default_profile(mode).system_prompt.to_string();
            let vlm = VlmClient::new(&base_dir);
            let tmp_render = base_dir.join("assets").join("cache").join("cli_step.png");
            for step in 0..steps.min(12) {
                let st_imgs: Vec<(StickerSlot, Option<image::RgbaImage>)> = slots
                    .iter()
                    .map(|s| {
                        let img = catalog
                            .get_sticker_by_def(s.def_index)
                            .and_then(|stk| runtime.block_on(catalog.ensure_sticker_png(stk)).ok())
                            .and_then(|p| image::open(p).ok().map(|i| i.to_rgba8()));
                        (s.clone(), img)
                    })
                    .collect();
                if skin_png.exists() {
                    if let Ok(comp) = compositor::composite_weapon_2d(&skin_png, &st_imgs, 1024, 512) {
                        let _ = comp.save(&tmp_render);
                    }
                }
                let weapon_label = skin_opt
                    .map(|sk| sk.weapon.name.as_str())
                    .unwrap_or("Weapon");
                let skin_label = skin_opt
                    .map(|sk| sk.name.as_str())
                    .unwrap_or("Default");
                let pattern_label = skin_opt
                    .and_then(|sk| sk.pattern.as_ref())
                    .and_then(|p| p.name.as_deref())
                    .unwrap_or("Standard");
                let slots_desc = slots
                    .iter()
                    .map(|s| {
                        format!(
                            "s{}=\"{}\"(x={:.2},y={:.2},r={:.0},w={:.2})",
                            s.slot, s.name.replace("Sticker | ", ""), s.x_offset, s.y_offset, s.rotation, s.wear
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                let summary = format!(
                    "Weapon: {weapon_label} | Skin: {skin_label} (Finish: {pattern_label}, Float: {:.2}, Dominant RGB: [{:.0},{:.0},{:.0}]) | Slots: {slots_desc}",
                    float_val,
                    skin_rgb[0],
                    skin_rgb[1],
                    skin_rgb[2],
                );
                match vlm.steer_step(&tmp_render, mode, &sys_prompt, &prompt, &summary, step) {
                    Ok(resp) if resp.ok => {
                        if let Some(nudge) = resp.nudge {
                            println!("VLM step {step}: slot={} action={} step={} — {}", nudge.slot, nudge.action, nudge.step, nudge.note);
                            if nudge.action == "done" { break; }
                            apply_nudge(&mut slots, &nudge, mode);
                        }
                    }
                    _ => break,
                }
            }

            if let Some(out_p) = out_png {
                let st_imgs: Vec<(StickerSlot, Option<image::RgbaImage>)> = slots
                    .iter()
                    .map(|s| {
                        let img = catalog
                            .get_sticker_by_def(s.def_index)
                            .and_then(|stk| runtime.block_on(catalog.ensure_sticker_png(stk)).ok())
                            .and_then(|p| image::open(p).ok().map(|i| i.to_rgba8()));
                        (s.clone(), img)
                    })
                    .collect();
                if skin_png.exists() {
                    let comp = compositor::composite_weapon_2d(&skin_png, &st_imgs, 1280, 640)?;
                    comp.save(&out_p)?;
                    println!("Saved PNG: {}", out_p.display());
                }
            }

            let paint_idx = skin_opt.map(|s| s.paint_index_u32()).unwrap_or(0);
            let gen_cmd = build_gen_command(weapon_id, paint_idx, 420, float_val, &slots);
            let g_cmd = gen_cmd.replacen("!gen", "!g", 1);
            println!("\nSkin: {}", skin_opt.map(|s| s.name.as_str()).unwrap_or("Unknown"));
            for s in &slots {
                println!("  Slot #{}: {} (def_index={}, wear={:.2}, x={:.2}, y={:.2}, rot={:.0})", s.slot, s.name, s.def_index, s.wear, s.x_offset, s.y_offset, s.rotation);
            }
            println!("\n!GEN: {gen_cmd}");
            println!("!G:   {g_cmd}");
        }
        _ => {
            print_usage();
        }
    }
    Ok(())
}
