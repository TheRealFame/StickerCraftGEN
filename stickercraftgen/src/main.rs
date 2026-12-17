mod compositor;
mod crafting;
mod csgo_api;
mod inventory;
mod library;
mod profiles;
mod vlm_client;
mod vpk_extractor;

use anyhow::Result;
use base64::Engine;
use crafting::{apply_nudge, build_gen_command, color_distance, initial_layout_for_mode, score_sticker_for_prompt};
use csgo_api::CsgoCatalog;
use inventory::InventoryItem;
use library::{LibraryStore, SavedCraft, StickerSlot};
use profiles::{default_profile, CraftMode};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::WindowBuilder;
use tiny_http::{Header, Method, Request, Response, Server};
use vlm_client::VlmClient;
use wry::WebViewBuilder;

const INDEX_HTML: &str = include_str!("../ui/index.html");
const STYLE_CSS: &str = include_str!("../ui/style.css");
const GLB_VIEWER_JS: &str = include_str!("../ui/glb_viewer.js");
const APP_JS: &str = include_str!("../ui/app.js");

#[derive(Debug, Clone, Copy)]
enum WindowAction {
    Minimize,
    MaximizeToggle,
    Close,
    StartDrag,
}

struct AppState {
    base_dir: PathBuf,
    catalog: CsgoCatalog,
    library: LibraryStore,
    vlm: VlmClient,
    runtime: tokio::runtime::Runtime,
    active_inventory: Vec<InventoryItem>,
    inventory_label: String,
}

fn query_params(url: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Some((_, q)) = url.split_once('?') {
        for pair in q.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                map.insert(
                    urlencoding::decode(k).unwrap_or_default().into_owned(),
                    urlencoding::decode(v).unwrap_or_default().into_owned(),
                );
            }
        }
    }
    map
}

fn json_response(val: serde_json::Value) -> Response<Cursor<Vec<u8>>> {
    let bytes = serde_json::to_vec(&val).unwrap_or_else(|_| b"{}".to_vec());
    Response::from_data(bytes).with_header(
        Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..]).unwrap(),
    )
}

fn read_body_string(req: &mut Request) -> String {
    let mut s = String::new();
    let _ = req.as_reader().read_to_string(&mut s);
    s
}

fn decode_data_url_png(data_url: &str) -> Option<Vec<u8>> {
    let (_, b64) = data_url.split_once("base64,")?;
    base64::engine::general_purpose::STANDARD.decode(b64).ok()
}

fn encode_png_data_url(img: &image::RgbaImage) -> Result<String> {
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Png)?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(buf.into_inner());
    Ok(format!("data:image/png;base64,{b64}"))
}

fn load_sticker_images(
    state: &AppState,
    slots: &[StickerSlot],
) -> Vec<(StickerSlot, Option<image::RgbaImage>)> {
    slots
        .iter()
        .map(|s| {
            let img = state
                .catalog
                .get_sticker_by_def(s.def_index)
                .and_then(|st| state.runtime.block_on(state.catalog.ensure_sticker_png(st)).ok())
                .and_then(|p| image::open(p).ok().map(|i| i.to_rgba8()));
            (s.clone(), img)
        })
        .collect()
}

fn handle_request(
    mut req: Request,
    shared: &Arc<Mutex<AppState>>,
    win_proxy: &EventLoopProxy<WindowAction>,
) {
    let raw_url = req.url().to_string();
    let path = raw_url.split('?').next().unwrap_or("/").to_string();
    let method = req.method().clone();

    // Static embedded frontend
    if method == Method::Get {
        match path.as_str() {
            "/" | "/index.html" => {
                let r = Response::from_string(INDEX_HTML).with_header(
                    Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..])
                        .unwrap(),
                );
                let _ = req.respond(r);
                return;
            }
            "/style.css" => {
                let r = Response::from_string(STYLE_CSS).with_header(
                    Header::from_bytes(&b"Content-Type"[..], &b"text/css; charset=utf-8"[..])
                        .unwrap(),
                );
                let _ = req.respond(r);
                return;
            }
            "/glb_viewer.js" => {
                let r = Response::from_string(GLB_VIEWER_JS).with_header(
                    Header::from_bytes(
                        &b"Content-Type"[..],
                        &b"application/javascript; charset=utf-8"[..],
                    )
                    .unwrap(),
                );
                let _ = req.respond(r);
                return;
            }
            "/app.js" => {
                let r = Response::from_string(APP_JS).with_header(
                    Header::from_bytes(
                        &b"Content-Type"[..],
                        &b"application/javascript; charset=utf-8"[..],
                    )
                    .unwrap(),
                );
                let _ = req.respond(r);
                return;
            }
            _ => {}
        }

        // Serve library thumbnails
        if let Some(file_name) = path.strip_prefix("/library/") {
            let safe = Path::new(file_name)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            let p = {
                let st = shared.lock().unwrap();
                st.library.thumbnail_path(safe)
            };
            if let Ok(bytes) = std::fs::read(&p) {
                let r = Response::from_data(bytes).with_header(
                    Header::from_bytes(&b"Content-Type"[..], &b"image/png"[..]).unwrap(),
                );
                let _ = req.respond(r);
                return;
            }
            let _ = req.respond(Response::from_string("not found").with_status_code(404));
            return;
        }

        if let Some(rest) = path.strip_prefix("/api/map_asset/") {
            let mut parts = rest.splitn(2, '/');
            let map_name = parts.next().unwrap_or("");
            let file_name = parts.next().unwrap_or("");
            let allowed_maps = ["dust2", "mirage", "nuke", "vertigo", "italy_sunset"];
            let safe_file = Path::new(file_name)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            if allowed_maps.contains(&map_name) && !safe_file.is_empty() {
                let cache_root = dirs::cache_dir()
                    .unwrap_or_else(|| PathBuf::from("/tmp"))
                    .join("stickercraftgen")
                    .join("cs2_assets");
                let p = cache_root.join("maps").join(map_name).join(safe_file);
                if let Ok(bytes) = std::fs::read(&p) {
                    let ctype: &[u8] = if safe_file.ends_with(".png") {
                        b"image/png"
                    } else if safe_file.ends_with(".jpg") || safe_file.ends_with(".jpeg") {
                        b"image/jpeg"
                    } else {
                        b"model/gltf-binary"
                    };
                    let _ = req.respond(
                        Response::from_data(bytes)
                            .with_header(Header::from_bytes(&b"Content-Type"[..], ctype).unwrap())
                            .with_header(
                                Header::from_bytes(&b"Cache-Control"[..], &b"public, max-age=86400"[..])
                                    .unwrap(),
                            ),
                    );
                    return;
                }
            }
            let _ = req.respond(Response::from_string("map asset not found").with_status_code(404));
            return;
        }

        // Serve extracted paintkit textures
        if let Some(file_name) = path.strip_prefix("/assets/paintkits/") {
            let safe = Path::new(file_name)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            let p = {
                let st = shared.lock().unwrap();
                st.base_dir.join("assets/paintkits").join(safe)
            };
            if let Ok(bytes) = std::fs::read(&p) {
                let _ = req.respond(
                    Response::from_data(bytes).with_header(
                        Header::from_bytes(&b"Content-Type"[..], &b"image/png"[..]).unwrap(),
                    ),
                );
                return;
            }
            let _ = req.respond(Response::from_string("not found").with_status_code(404));
            return;
        }

        // Serve extracted GLB models
        if let Some(file_name) = path.strip_prefix("/assets/models/") {
            let safe = Path::new(file_name)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            let p = {
                let st = shared.lock().unwrap();
                st.base_dir.join("assets/models").join(safe)
            };
            if let Ok(bytes) = std::fs::read(&p) {
                let ctype: &[u8] = if safe.ends_with(".png") {
                    b"image/png"
                } else {
                    b"model/gltf-binary"
                };
                let r = Response::from_data(bytes).with_header(
                    Header::from_bytes(&b"Content-Type"[..], ctype).unwrap(),
                );
                let _ = req.respond(r);
                return;
            }
            let _ = req.respond(Response::from_string("not found").with_status_code(404));
            return;
        }
    }

    let params = query_params(&raw_url);
    let resp = match (method, path.as_str()) {
        (Method::Get, "/api/init") => {
            let st = shared.lock().unwrap();
            let weapons = st.catalog.weapons();
            let lib_count = st.library.list().map(|v| v.len()).unwrap_or(0);
            let vlm_status = st.vlm.status().ok();
            let cs2_vpk = vpk_extractor::detect_cs2_vpk().map(|p| p.to_string_lossy().to_string());
            let profiles = json!({
                "COLOR_MATCH": default_profile(CraftMode::ColorMatch),
                "SHOWCASE": default_profile(CraftMode::Showcase),
                "BUDGET": default_profile(CraftMode::Budget),
                "WACKY": default_profile(CraftMode::Wacky),
            });
            json_response(json!({
                "ok": true,
                "skin_count": st.catalog.skins.len(),
                "sticker_count": st.catalog.stickers.len(),
                "weapons": weapons,
                "library_count": lib_count,
                "vlm_status": vlm_status,
                "cs2_vpk": cs2_vpk,
                "profiles": profiles,
            }))
        }
        (Method::Get, "/api/skins") => {
            let wid: u32 = params
                .get("weapon_id")
                .and_then(|s| s.parse().ok())
                .unwrap_or(7);
            let q = params.get("q").map(|s| s.as_str()).unwrap_or("");
            let st = shared.lock().unwrap();
            let skins = st.catalog.skins_for_weapon(wid, q);
            json_response(json!({ "ok": true, "skins": skins }))
        }
        (Method::Get, "/api/stickers") => {
            let q = params.get("q").map(|s| s.as_str()).unwrap_or("");
            let limit: usize = params
                .get("limit")
                .and_then(|s| s.parse().ok())
                .unwrap_or(20);
            let st = shared.lock().unwrap();
            let stickers = st.catalog.search_stickers(q, limit.min(60));
            json_response(json!({ "ok": true, "stickers": stickers }))
        }
        (Method::Get, "/api/skin_png") => {
            let skin_id = params.get("skin_id").map(|s| s.as_str()).unwrap_or("");
            let st = shared.lock().unwrap();
            let result = st
                .catalog
                .get_skin(skin_id)
                .and_then(|sk| st.runtime.block_on(st.catalog.ensure_skin_png(sk)).ok())
                .and_then(|p| std::fs::read(p).ok());
            match result {
                Some(bytes) => Response::from_data(bytes).with_header(
                    Header::from_bytes(&b"Content-Type"[..], &b"image/png"[..]).unwrap(),
                ),
                None => Response::from_string("skin image not found").with_status_code(404),
            }
        }
        (Method::Get, "/api/sticker_png") => {
            let def_index: u32 = params
                .get("def_index")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let st = shared.lock().unwrap();
            let result = st
                .catalog
                .get_sticker_by_def(def_index)
                .and_then(|stk| st.runtime.block_on(st.catalog.ensure_sticker_png(stk)).ok())
                .and_then(|p| std::fs::read(p).ok());
            match result {
                Some(bytes) => Response::from_data(bytes).with_header(
                    Header::from_bytes(&b"Content-Type"[..], &b"image/png"[..]).unwrap(),
                ),
                None => Response::from_string("sticker image not found").with_status_code(404),
            }
        }
        (Method::Get, "/api/sticker_scratches_png") => {
            let base_dir = shared.lock().unwrap().base_dir.clone();
            let cached = base_dir.join("assets").join("png").join("sticker_scratches.png");
            let path = if cached.exists() {
                Ok(cached)
            } else {
                let rt = tokio::runtime::Runtime::new();
                match rt {
                    Ok(rt) => rt.block_on(vpk_extractor::extract_sticker_scratches_png(&base_dir)),
                    Err(e) => Err(anyhow::anyhow!("{e}")),
                }
            };
            match path.and_then(|p| std::fs::read(p).map_err(Into::into)) {
                Ok(bytes) => Response::from_data(bytes).with_header(
                    Header::from_bytes(&b"Content-Type"[..], &b"image/png"[..]).unwrap(),
                ),
                Err(_) => Response::from_string("not found").with_status_code(404),
            }
        }
        (Method::Get, "/api/sticker_vpk_png") => {
            let def_index: u32 = params
                .get("def_index")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let (base_dir, inv_opt) = {
                let st = shared.lock().unwrap();
                let inv = st
                    .catalog
                    .get_sticker_by_def(def_index)
                    .and_then(|stk| stk.original.as_ref())
                    .and_then(|o| o.image_inventory.clone());
                (st.base_dir.clone(), inv)
            };
            // Fast path: cached VPK wear-mask sticker PNG on disk
            let cached = base_dir
                .join("assets")
                .join("png")
                .join("stickers")
                .join(format!("vpk_sticker_{def_index}.png"));
            if cached.exists() {
                if let Ok(bytes) = std::fs::read(&cached) {
                    let _ = req.respond(
                        Response::from_data(bytes)
                            .with_header(
                                Header::from_bytes(&b"Content-Type"[..], &b"image/png"[..]).unwrap(),
                            )
                            .with_header(
                                Header::from_bytes(&b"X-Wear-Mask"[..], &b"vpk"[..]).unwrap(),
                            ),
                    );
                    return;
                }
            }
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            let vpk_bytes = match (inv_opt, rt) {
                (Some(inv), Ok(r)) => r
                    .block_on(vpk_extractor::extract_sticker_vpk_png(&base_dir, def_index, &inv))
                    .ok()
                    .and_then(|p| std::fs::read(p).ok()),
                _ => None,
            };
            if let Some(bytes) = vpk_bytes {
                Response::from_data(bytes)
                    .with_header(
                        Header::from_bytes(&b"Content-Type"[..], &b"image/png"[..]).unwrap(),
                    )
                    .with_header(Header::from_bytes(&b"X-Wear-Mask"[..], &b"vpk"[..]).unwrap())
            } else {
                // Graceful fallback to Steam CDN sticker PNG if not found in VPK
                let st = shared.lock().unwrap();
                let fb = st
                    .catalog
                    .get_sticker_by_def(def_index)
                    .and_then(|stk| st.runtime.block_on(st.catalog.ensure_sticker_png(stk)).ok())
                    .and_then(|p| std::fs::read(p).ok());
                match fb {
                    Some(bytes) => Response::from_data(bytes).with_header(
                        Header::from_bytes(&b"Content-Type"[..], &b"image/png"[..]).unwrap(),
                    ),
                    None => Response::from_string("sticker not found").with_status_code(404),
                }
            }
        }
        (Method::Get, "/api/backdrop_png") => {
            let name = params.get("name").map(|s| s.as_str()).unwrap_or("");
            let allowed = ["dust2", "mirage", "nuke", "vertigo", "italy_sunset"];
            if !allowed.contains(&name) {
                let _ = req.respond(Response::from_string("invalid backdrop").with_status_code(404));
                return;
            }
            let cache_root = dirs::cache_dir()
                .unwrap_or_else(|| PathBuf::from("/tmp"))
                .join("stickercraftgen")
                .join("cs2_assets");
            let p = cache_root.join("backdrops").join(format!("{name}.png"));
            match std::fs::read(&p) {
                Ok(bytes) => Response::from_data(bytes)
                    .with_header(
                        Header::from_bytes(&b"Content-Type"[..], &b"image/png"[..]).unwrap(),
                    )
                    .with_header(
                        Header::from_bytes(&b"Cache-Control"[..], &b"public, max-age=86400"[..])
                            .unwrap(),
                    ),
                Err(_) => Response::from_string("backdrop not extracted").with_status_code(404),
            }
        }
        (Method::Get, "/api/paintkit_info") => {
            let pattern_id = params.get("pattern_id").map(|s| s.as_str()).unwrap_or("");
            let weapon_id: u32 = params
                .get("weapon_id")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let base_dir = {
                let st = shared.lock().unwrap();
                st.base_dir.clone()
            };
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            match rt.ok().and_then(|r| {
                r.block_on(vpk_extractor::resolve_paintkit_info(&base_dir, pattern_id, weapon_id)).ok()
            }) {
                Some(info) => json_response(json!({ "ok": true, "info": info })),
                None => json_response(json!({ "ok": false })),
            }
        }
        (Method::Get, "/api/paintkit_png") => {
            let pattern_id = params.get("pattern_id").map(|s| s.as_str()).unwrap_or("");
            let weapon_id: u32 = params
                .get("weapon_id")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let base_dir = {
                let st = shared.lock().unwrap();
                st.base_dir.clone()
            };
            // Fast path: already cached on disk -> serve instantly without touching runtime or mutex
            let safe_id: String = pattern_id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            let cache_name = if weapon_id > 0 {
                format!("{weapon_id}_{safe_id}.png")
            } else {
                format!("{safe_id}.png")
            };
            let cached = base_dir.join("assets").join("paintkits").join(&cache_name);
            if cached.exists() {
                if let Ok(bytes) = std::fs::read(&cached) {
                    let _ = req.respond(
                        Response::from_data(bytes).with_header(
                            Header::from_bytes(&b"Content-Type"[..], &b"image/png"[..]).unwrap(),
                        ),
                    );
                    return;
                }
            }
            // Release global mutex while running Source2Viewer-CLI so UI never freezes
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            let res = rt
                .ok()
                .and_then(|r| {
                    r.block_on(vpk_extractor::extract_paintkit_albedo(&base_dir, pattern_id, weapon_id))
                        .ok()
                })
                .and_then(|p| std::fs::read(p).ok());
            match res {
                Some(bytes) => Response::from_data(bytes)
                    .with_header(
                        Header::from_bytes(&b"Content-Type"[..], &b"image/png"[..]).unwrap(),
                    )
                    .with_header(
                        Header::from_bytes(&b"Cache-Control"[..], &b"public, max-age=86400"[..])
                            .unwrap(),
                    ),
                None => Response::from_string("paintkit not found in VPK").with_status_code(404),
            }
        }
        (Method::Get, "/api/vpk_status") => {
            let wid: u32 = params
                .get("weapon_id")
                .and_then(|s| s.parse().ok())
                .unwrap_or(7);
            let st = shared.lock().unwrap();
            let status = vpk_extractor::get_status(&st.base_dir, wid);
            json_response(serde_json::to_value(status).unwrap_or(json!({})))
        }
        (Method::Post, "/api/extract_vpk") => {
            let body: serde_json::Value =
                serde_json::from_str(&read_body_string(&mut req)).unwrap_or(json!({}));
            let wid = body["weapon_id"].as_u64().unwrap_or(7) as u32;
            let base_dir = {
                let st = shared.lock().unwrap();
                st.base_dir.clone()
            };
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            match rt.ok().and_then(|r| {
                Some(r.block_on(vpk_extractor::extract_weapon_glb(&base_dir, wid)))
            }) {
                Some(Ok(p)) => json_response(json!({ "ok": true, "path": p.to_string_lossy() })),
                Some(Err(e)) => json_response(json!({ "ok": false, "error": e.to_string() })),
                None => json_response(json!({ "ok": false, "error": "tokio runtime failed" })),
            }
        }
        (Method::Post, "/api/render_2d") => {
            #[derive(Deserialize)]
            struct RenderReq {
                skin_id: String,
                stickers: Vec<StickerSlot>,
            }
            let body: RenderReq = match serde_json::from_str(&read_body_string(&mut req)) {
                Ok(b) => b,
                Err(e) => {
                    let _ = req.respond(json_response(json!({ "ok": false, "error": e.to_string() })));
                    return;
                }
            };
            let st = shared.lock().unwrap();
            let skin_png = st
                .catalog
                .get_skin(&body.skin_id)
                .and_then(|sk| st.runtime.block_on(st.catalog.ensure_skin_png(sk)).ok())
                .unwrap_or_default();
            let pairs = load_sticker_images(&st, &body.stickers);
            match compositor::composite_weapon_2d(&skin_png, &pairs, 1280, 640)
                .and_then(|img| encode_png_data_url(&img))
            {
                Ok(url) => json_response(json!({ "ok": true, "image_data_url": url })),
                Err(e) => json_response(json!({ "ok": false, "error": e.to_string() })),
            }
        }
        (Method::Post, "/api/save_pngs") => {
            #[derive(Deserialize)]
            struct ExportReq {
                weapon_id: u32,
                skin_id: String,
                stickers: Vec<StickerSlot>,
            }
            let body: ExportReq = match serde_json::from_str(&read_body_string(&mut req)) {
                Ok(b) => b,
                Err(e) => {
                    let _ = req.respond(json_response(json!({ "ok": false, "error": e.to_string() })));
                    return;
                }
            };
            let st = shared.lock().unwrap();
            let export_dir = st.base_dir.join("exports");
            let _ = std::fs::create_dir_all(&export_dir);
            let skin_png = st
                .catalog
                .get_skin(&body.skin_id)
                .and_then(|sk| st.runtime.block_on(st.catalog.ensure_skin_png(sk)).ok())
                .unwrap_or_default();
            let pairs = load_sticker_images(&st, &body.stickers);
            let stamp = chrono::Utc::now().format("%Y%m%d_%H%M%S");
            let flat_path = export_dir.join(format!("craft_{}_{}_2d.png", body.weapon_id, stamp));
            let uv_path = export_dir.join(format!("craft_{}_{}_uv.png", body.weapon_id, stamp));
            match compositor::composite_weapon_2d(&skin_png, &pairs, 1280, 640) {
                Ok(flat) => {
                    let _ = flat.save(&flat_path);
                    let uv = compositor::composite_uv_texture(
                        if skin_png.exists() { Some(skin_png.as_path()) } else { None },
                        &pairs,
                        1024,
                    );
                    let _ = uv.save(&uv_path);
                    json_response(json!({ "ok": true, "path": flat_path.to_string_lossy() }))
                }
                Err(e) => json_response(json!({ "ok": false, "error": e.to_string() })),
            }
        }
        (Method::Post, "/api/craft") => {
            #[derive(Deserialize)]
            struct CraftReq {
                weapon_id: u32,
                skin_id: String,
                mode: CraftMode,
                user_prompt: String,
                system_prompt: String,
                steps: u32,
                existing_slots: Vec<StickerSlot>,
                #[serde(default)]
                use_inventory: bool,
            }
            let body: CraftReq = match serde_json::from_str(&read_body_string(&mut req)) {
                Ok(b) => b,
                Err(e) => {
                    let _ = req.respond(json_response(json!({ "ok": false, "error": e.to_string() })));
                    return;
                }
            };
            let st = shared.lock().unwrap();
            let mut logs: Vec<String> = Vec::new();
            let mut active_weapon_id = body.weapon_id;
            let mut active_skin_id = body.skin_id.clone();
            let mut active_float: Option<f32> = None;

            // If Inventory Craft is enabled and an inventory is loaded, pick the best matching included skin
            if body.use_inventory {
                let owned_skins: Vec<&InventoryItem> = st
                    .active_inventory
                    .iter()
                    .filter(|it| it.included && !it.is_sticker && it.weapon_id > 0 && it.skin_id.is_some())
                    .collect();
                if owned_skins.is_empty() {
                    logs.push(format!(
                        "INVENTORY ({}): 0 weapon skins owned — crafting on selected default weapon.",
                        st.inventory_label
                    ));
                } else {
                    let pl = body.user_prompt.to_ascii_lowercase();
                    let best_item = owned_skins
                        .iter()
                        .max_by(|a, b| {
                            let score_inv = |it: &&InventoryItem| -> f32 {
                                let mut sc = 0.0_f32;
                                let mut prompt_matched = false;
                                let sl = it.skin.to_ascii_lowercase();
                                if inventory::weapon_matches_prompt(&it.weapon, &pl) {
                                    sc += 500.0;
                                    prompt_matched = true;
                                }
                                for tok in sl.split_whitespace().filter(|t| t.len() >= 3) {
                                    if pl.contains(tok) {
                                        sc += 140.0;
                                        prompt_matched = true;
                                    }
                                }
                                if pl.contains("stattrak") && it.stattrak { sc += 60.0; }
                                if !prompt_matched {
                                    if it.weapon_id == body.weapon_id { sc += 250.0; }
                                    if it.skin_id.as_deref() == Some(body.skin_id.as_str()) { sc += 300.0; }
                                }
                                let rl = it.rarity.to_ascii_lowercase();
                                if rl.contains("covert") { sc += 45.0; }
                                else if rl.contains("classified") { sc += 38.0; }
                                else if rl.contains("restricted") { sc += 26.0; }
                                else if rl.contains("mil-spec") { sc += 14.0; }
                                sc
                            };
                            score_inv(a).partial_cmp(&score_inv(b)).unwrap_or(std::cmp::Ordering::Equal)
                        })
                        .copied();
                    if let Some(chosen) = best_item {
                        active_weapon_id = chosen.weapon_id;
                        if let Some(ref sid) = chosen.skin_id {
                            active_skin_id = sid.clone();
                        }
                        let fl = inventory::wear_to_float(&chosen.wear);
                        active_float = Some(fl);
                        logs.push(format!(
                            "INVENTORY ({}): Selected {} | {} ({}) [float {:.2}]",
                            st.inventory_label, chosen.weapon, chosen.skin, chosen.wear, fl
                        ));
                    }
                }
            }

            let skin_opt = st.catalog.get_skin(&active_skin_id);
            let skin_png = skin_opt
                .and_then(|sk| st.runtime.block_on(st.catalog.ensure_skin_png(sk)).ok())
                .unwrap_or_default();
            let skin_rgb = if skin_png.exists() {
                image::open(&skin_png)
                    .map(|i| compositor::dominant_rgb(&i.to_rgba8()))
                    .unwrap_or([120.0, 140.0, 170.0])
            } else {
                [120.0, 140.0, 170.0]
            };

            let mut slots = if body.existing_slots.len() >= 5 {
                Vec::new()
            } else {
                body.existing_slots.clone()
            };

            // Deterministic sticker selection: when INV LOCK is ON, strictly use owned included stickers ONLY,
            // and cap each sticker's placements by its owned quantity!
            let mut owned_sticker_counts: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
            if body.use_inventory {
                for it in st.active_inventory.iter().filter(|it| it.included && it.is_sticker) {
                    if let Some(def) = it.def_index {
                        *owned_sticker_counts.entry(def).or_insert(0) += it.count.max(1);
                    }
                }
            }
            if body.use_inventory && owned_sticker_counts.is_empty() && slots.len() < 5 {
                let _ = req.respond(json_response(json!({
                    "ok": false,
                    "error": "INVENTORY LOCK: 0 owned/included stickers in loaded inventory. Fetch your Steam inventory or import a CSV/TXT containing stickers in the Steam Inventory tab, or turn INV LOCK OFF."
                })));
                return;
            } else if slots.len() < 5 && !st.catalog.stickers.is_empty() {
                let prompt_lower = body.user_prompt.to_lowercase();
                let seed_hash = prompt_lower
                    .bytes()
                    .chain(active_skin_id.bytes())
                    .fold(1469598103934665603u64, |h, b| (h ^ b as u64).wrapping_mul(1099511628211));
                let mut candidates: Vec<(f32, &csgo_api::Sticker)> = st
                    .catalog
                    .stickers
                    .iter()
                    .filter(|stk| {
                        !body.use_inventory || owned_sticker_counts.contains_key(&stk.def_index_u32())
                    })
                    .map(|stk| {
                        // Use real cached sticker PNG dominant RGB when available on disk (zero network delay)
                        let cached_p = st.catalog.sticker_png_path(stk.def_index_u32());
                        let stk_rgb = if cached_p.exists() {
                            image::open(&cached_p)
                                .map(|i| compositor::dominant_rgb(&i.to_rgba8()))
                                .unwrap_or([128.0, 128.0, 128.0])
                        } else {
                            // Infer rough neutral distance until sampled below
                            [128.0, 128.0, 128.0]
                        };
                        let dist = color_distance(skin_rgb, stk_rgb);
                        let mut sc = score_sticker_for_prompt(
                            &stk.name,
                            &prompt_lower,
                            body.mode,
                            stk.is_tournament_sticker(),
                            dist,
                        );
                        let h = seed_hash ^ (stk.def_index_u32() as u64).wrapping_mul(0x9e3779b97f4a7c15);
                        sc += ((h & 0xff) as f32) * 0.06;
                        (sc, stk)
                    })
                    .collect();
                candidates.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

                // In COLOR_MATCH / BUDGET: download/sample the real dominant RGB of top 16 candidates
                // so selection genuinely matches the active skin's colors!
                if matches!(body.mode, CraftMode::ColorMatch | CraftMode::Budget) {
                    let mut reranked: Vec<(f32, &csgo_api::Sticker)> = Vec::new();
                    for (base_sc, stk) in candidates.iter().take(18) {
                        let stk_rgb = st
                            .runtime
                            .block_on(st.catalog.ensure_sticker_png(stk))
                            .ok()
                            .and_then(|p| image::open(p).ok())
                            .map(|i| compositor::dominant_rgb(&i.to_rgba8()))
                            .unwrap_or([128.0, 128.0, 128.0]);
                        let dist = color_distance(skin_rgb, stk_rgb);
                        let bonus = (300.0 - dist.min(300.0)) * 0.65;
                        reranked.push((*base_sc + bonus, *stk));
                    }
                    reranked.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
                    for (i, item) in reranked.into_iter().enumerate() {
                        candidates[i] = item;
                    }
                }

                // In SHOWCASE (CLEAN SET): prefer stickers sharing the anchor sticker's tournament/team!
                let anchor_tourn = candidates
                    .first()
                    .and_then(|(_, s)| s.tournament.as_ref())
                    .and_then(|t| t.name.clone());
                let anchor_team = candidates
                    .first()
                    .and_then(|(_, s)| s.team.as_ref())
                    .and_then(|t| t.name.clone());
                if body.mode == CraftMode::Showcase && (anchor_tourn.is_some() || anchor_team.is_some()) {
                    let mut cohesive: Vec<(f32, &csgo_api::Sticker)> = candidates
                        .iter()
                        .take(1200)
                        .map(|(sc, stk)| {
                            let mut b = *sc;
                            if anchor_tourn.is_some()
                                && stk.tournament.as_ref().and_then(|t| t.name.as_ref()) == anchor_tourn.as_ref()
                            {
                                b += 55.0;
                            }
                            if anchor_team.is_some()
                                && stk.team.as_ref().and_then(|t| t.name.as_ref()) == anchor_team.as_ref()
                            {
                                b += 35.0;
                            }
                            (b, *stk)
                        })
                        .collect();
                    cohesive.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
                    candidates = cohesive;
                }

                // Build REAL CS2 duplicate-aware compositions (never 5 random unrelated stickers!):
                // - CLEAN SET (SHOWCASE): 1x centerpiece + 4x matching support (or 5x identical) like classic Redline crafts!
                // - COLOR MATCH: 2x + 2x + 1x symmetrical motif using the top 3 true color-matched stickers like Shinobu!
                // - BUDGET: 4x/5x cohesive affordable color-matched stickers
                // - WACKY: 2x eyes/anchors + meme mashup with chaotic overlap & rotation
                let top_picks: Vec<&csgo_api::Sticker> = candidates
                    .iter()
                    .map(|(_, s)| *s)
                    .filter(|s| !slots.iter().any(|existing| existing.def_index == s.def_index_u32()))
                    .take(5)
                    .collect();

                if !top_picks.is_empty() {
                    let pick = |i: usize| top_picks[i.min(top_picks.len() - 1)];
                    let pattern: [usize; 5] = match body.mode {
                        // Classic 1x centerpiece + 4x identical matching team/event sticker (Redline-style)
                        CraftMode::Showcase => [0, 1, 1, 1, 1],
                        // Symmetrical 2x + 2x + 1x motif (Shinobu-style)
                        CraftMode::ColorMatch => [0, 1, 2, 1, 0],
                        // Clean 5x affordable matching craft
                        CraftMode::Budget => [0, 0, 0, 0, 0],
                        // Cursed overlapping combo (2x matching eyes + 3 meme chaos stickers)
                        CraftMode::Wacky => [0, 0, 1, 2, 3],
                    };
                    let mut used_counts: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
                    for existing in &slots {
                        *used_counts.entry(existing.def_index).or_insert(0) += 1;
                    }
                    let has_capacity = |def: u32, used: &std::collections::HashMap<u32, u32>| -> bool {
                        if !body.use_inventory {
                            return true;
                        }
                        let owned = owned_sticker_counts.get(&def).copied().unwrap_or(0);
                        used.get(&def).copied().unwrap_or(0) < owned
                    };
                    for idx in 0..5 {
                        if slots.iter().any(|s| s.slot == idx) {
                            continue;
                        }
                        let mut stk = pick(pattern[idx]);
                        if !has_capacity(stk.def_index_u32(), &used_counts) {
                            if let Some((_, alt)) = candidates
                                .iter()
                                .find(|(_, c)| has_capacity(c.def_index_u32(), &used_counts))
                            {
                                stk = *alt;
                            } else {
                                break;
                            }
                        }
                        let def = stk.def_index_u32();
                        *used_counts.entry(def).or_insert(0) += 1;
                        let is_tourn = stk.is_tournament_sticker();
                        let (x, y, rot, wear) =
                            initial_layout_for_mode(idx, body.mode, is_tourn);
                        slots.push(StickerSlot {
                            slot: idx,
                            def_index: def,
                            name: stk.name.clone(),
                            image_url: stk.image.clone(),
                            rarity_color: stk.rarity_color().to_string(),
                            x_offset: x,
                            y_offset: y,
                            rotation: rot,
                            wear,
                            scale: 1.0,
                            is_tournament: is_tourn,
                        });
                    }
                    slots.sort_by_key(|s| s.slot);
                    let layout_name = match body.mode {
                        CraftMode::Showcase => "1x centerpiece + 4x matching set",
                        CraftMode::ColorMatch => "2x + 2x + 1x symmetrical color-match",
                        CraftMode::Budget => "5x cohesive budget craft",
                        CraftMode::Wacky => "2x cursed motif + 3x meme overlap",
                    };
                    logs.push(format!(
                        "Planned {} ({layout_name}) matched to skin RGB [{:.0},{:.0},{:.0}].",
                        body.mode.as_str(),
                        skin_rgb[0],
                        skin_rgb[1],
                        skin_rgb[2]
                    ));
                }
            }

            // VLM visual steering loop (uses offscreen 2D PNG renders)
            if slots.is_empty() {
                logs.push("Skipped VLM visual steering (0 stickers placed).".into());
            } else {
            let tmp_dir = st.base_dir.join("assets").join("tmp");
            let _ = std::fs::create_dir_all(&tmp_dir);
            let tmp_render = tmp_dir.join("vlm_step.png");
            let sys_prompt = if body.system_prompt.trim().is_empty() {
                default_profile(body.mode).system_prompt
            } else {
                body.system_prompt
            };

            let steps = body.steps.clamp(1, 12);
            for step in 0..steps {
                let pairs = load_sticker_images(&st, &slots);
                if let Ok(img) = compositor::composite_weapon_2d(&skin_png, &pairs, 640, 320) {
                    let _ = img.save(&tmp_render);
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
                            "s{}=\"{}\"(x={:.2},y={:.2},rot={:.0},w={:.2})",
                            s.slot, s.name.replace("Sticker | ", ""), s.x_offset, s.y_offset, s.rotation, s.wear
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                let state_summary = format!(
                    "Weapon: {weapon_label} | Skin: {skin_label} (Finish: {pattern_label}, Float: {:.2}, Dominant RGB: [{:.0},{:.0},{:.0}]) | Slots: {slots_desc}",
                    active_float.unwrap_or(0.01),
                    skin_rgb[0],
                    skin_rgb[1],
                    skin_rgb[2],
                );

                match st.vlm.steer_step(
                    &tmp_render,
                    body.mode,
                    &sys_prompt,
                    &body.user_prompt,
                    &state_summary,
                    step,
                ) {
                    Ok(resp) if resp.ok => {
                        if let Some(nudge) = resp.nudge {
                            logs.push(format!(
                                "Step {step}: slot={} action={} step={} — {}",
                                nudge.slot, nudge.action, nudge.step, nudge.note
                            ));
                            if nudge.action == "done" {
                                break;
                            }
                            apply_nudge(&mut slots, &nudge, body.mode);
                        }
                    }
                    Ok(resp) => {
                        logs.push(format!(
                            "Step {step}: VLM sidecar unavailable ({}), stopping visual steering.",
                            resp.error.unwrap_or_default()
                        ));
                        break;
                    }
                    Err(e) => {
                        logs.push(format!("Step {step}: VLM error ({e}), keeping deterministic craft."));
                        break;
                    }
                }
            }
            }

            let paint_idx = skin_opt.map(|s| s.paint_index_u32()).unwrap_or(0);
            let gen_cmd = build_gen_command(
                active_weapon_id,
                paint_idx,
                420,
                active_float.unwrap_or(0.01),
                &slots,
            );
            json_response(json!({
                "ok": true,
                "slots": slots,
                "gen_command": gen_cmd,
                "logs": logs,
                "selected_weapon_id": active_weapon_id,
                "selected_skin_id": active_skin_id,
                "selected_float": active_float,
            }))
        }
        (Method::Get, "/api/inventory/current") => {
            let st = shared.lock().unwrap();
            json_response(json!({
                "ok": true,
                "label": st.inventory_label,
                "items": st.active_inventory,
            }))
        }
        (Method::Post, "/api/inventory/import_default") => {
            let mut st = shared.lock().unwrap();
            let items = inventory::parse_tradeup_text(inventory::DEFAULT_USER_INVENTORY, &st.catalog);
            let csv_path = inventory::export_inventory_csv(&st.base_dir, "my_inventory", &items)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            st.inventory_label = "my_inventory".into();
            st.active_inventory = items.clone();
            json_response(json!({
                "ok": true,
                "label": st.inventory_label,
                "csv_path": csv_path,
                "items": items,
            }))
        }
        (Method::Post, "/api/inventory/import_text") => {
            let body: serde_json::Value =
                serde_json::from_str(&read_body_string(&mut req)).unwrap_or(json!({}));
            let text = body["text"].as_str().unwrap_or("");
            let mut st = shared.lock().unwrap();
            let items = inventory::parse_tradeup_text(text, &st.catalog);
            let csv_path = inventory::export_inventory_csv(&st.base_dir, "imported", &items)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            st.inventory_label = "imported".into();
            st.active_inventory = items.clone();
            json_response(json!({
                "ok": true,
                "label": st.inventory_label,
                "csv_path": csv_path,
                "items": items,
            }))
        }
        (Method::Post, "/api/inventory/fetch") => {
            let body: serde_json::Value =
                serde_json::from_str(&read_body_string(&mut req)).unwrap_or(json!({}));
            let query = body["query"].as_str().unwrap_or("").to_string();
            let mut st = shared.lock().unwrap();
            let res = st
                .runtime
                .block_on(inventory::fetch_steam_inventory(&query, &st.catalog));
            match res {
                Ok((steam_id, items)) => {
                    let csv_path = inventory::export_inventory_csv(&st.base_dir, &steam_id, &items)
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_default();
                    st.inventory_label = steam_id.clone();
                    st.active_inventory = items.clone();
                    json_response(json!({
                        "ok": true,
                        "label": steam_id,
                        "csv_path": csv_path,
                        "items": items,
                    }))
                }
                Err(e) => json_response(json!({ "ok": false, "error": e.to_string() })),
            }
        }
        (Method::Post, "/api/inventory/import_file") => {
            let body: serde_json::Value =
                serde_json::from_str(&read_body_string(&mut req)).unwrap_or(json!({}));
            let content = body["content"].as_str().unwrap_or("");
            let filename = body["filename"].as_str().unwrap_or("imported");
            let label = Path::new(filename)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("imported")
                .to_string();
            let mut st = shared.lock().unwrap();
            let items = inventory::import_inventory_any(content, &st.catalog);
            let csv_path = inventory::export_inventory_csv(&st.base_dir, &label, &items)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            st.inventory_label = label.clone();
            st.active_inventory = items.clone();
            json_response(json!({
                "ok": true,
                "label": label,
                "csv_path": csv_path,
                "items": items,
            }))
        }
        (Method::Post, "/api/inventory/toggle") => {
            let body: serde_json::Value =
                serde_json::from_str(&read_body_string(&mut req)).unwrap_or(json!({}));
            let mut st = shared.lock().unwrap();
            if let Some(all_val) = body["all"].as_bool() {
                for it in &mut st.active_inventory {
                    it.included = all_val;
                }
            } else if let Some(idx) = body["index"].as_u64().map(|n| n as usize) {
                if let Some(it) = st.active_inventory.get_mut(idx) {
                    it.included = body["included"].as_bool().unwrap_or(!it.included);
                }
            }
            json_response(json!({
                "ok": true,
                "items": st.active_inventory,
            }))
        }
        (Method::Post, "/api/inventory/export_csv") => {
            let st = shared.lock().unwrap();
            match inventory::export_inventory_csv(&st.base_dir, &st.inventory_label, &st.active_inventory) {
                Ok(p) => json_response(json!({ "ok": true, "csv_path": p.to_string_lossy() })),
                Err(e) => json_response(json!({ "ok": false, "error": e.to_string() })),
            }
        }
        (Method::Post, "/api/window/minimize") => {
            let _ = win_proxy.send_event(WindowAction::Minimize);
            json_response(json!({ "ok": true }))
        }
        (Method::Post, "/api/window/maximize") => {
            let _ = win_proxy.send_event(WindowAction::MaximizeToggle);
            json_response(json!({ "ok": true }))
        }
        (Method::Post, "/api/window/close") => {
            let _ = win_proxy.send_event(WindowAction::Close);
            json_response(json!({ "ok": true }))
        }
        (Method::Post, "/api/window/drag") => {
            let _ = win_proxy.send_event(WindowAction::StartDrag);
            json_response(json!({ "ok": true }))
        }
        (Method::Post, "/api/vlm_restart") => {
            let st = shared.lock().unwrap();
            match st.vlm.restart() {
                Ok(()) => json_response(json!({ "ok": true })),
                Err(e) => json_response(json!({ "ok": false, "error": e.to_string() })),
            }
        }
        (Method::Get, "/api/library/list") => {
            let st = shared.lock().unwrap();
            match st.library.list() {
                Ok(crafts) => json_response(json!({ "ok": true, "crafts": crafts })),
                Err(e) => json_response(json!({ "ok": false, "error": e.to_string() })),
            }
        }
        (Method::Post, "/api/library/delete") => {
            #[derive(Deserialize)]
            struct DelReq {
                id: String,
            }
            let body: DelReq = match serde_json::from_str(&read_body_string(&mut req)) {
                Ok(b) => b,
                Err(e) => {
                    let _ = req.respond(json_response(json!({ "ok": false, "error": e.to_string() })));
                    return;
                }
            };
            let st = shared.lock().unwrap();
            match st.library.delete(&body.id) {
                Ok(removed) => {
                    let count = st.library.list().map(|v| v.len()).unwrap_or(0);
                    json_response(json!({ "ok": removed, "count": count }))
                }
                Err(e) => json_response(json!({ "ok": false, "error": e.to_string() })),
            }
        }
        (Method::Post, "/api/library/save") => {
            #[derive(Deserialize)]
            struct SaveReq {
                title: String,
                weapon_id: u32,
                weapon_name: String,
                skin_id: String,
                skin_name: String,
                paint_index: u32,
                rarity_color: String,
                float_val: f32,
                pattern_seed: u32,
                craft_mode: CraftMode,
                gen_command: String,
                stickers: Vec<StickerSlot>,
                user_prompt: String,
                thumbnail_data_url: Option<String>,
            }
            let body: SaveReq = match serde_json::from_str(&read_body_string(&mut req)) {
                Ok(b) => b,
                Err(e) => {
                    let _ = req.respond(json_response(json!({ "ok": false, "error": e.to_string() })));
                    return;
                }
            };
            let thumb_bytes = body
                .thumbnail_data_url
                .as_deref()
                .and_then(decode_data_url_png);
            let craft = SavedCraft {
                id: String::new(),
                title: body.title,
                created_at: String::new(),
                weapon_id: body.weapon_id,
                weapon_name: body.weapon_name,
                skin_id: body.skin_id,
                skin_name: body.skin_name,
                paint_index: body.paint_index,
                rarity_color: body.rarity_color,
                float_val: body.float_val,
                pattern_seed: body.pattern_seed,
                craft_mode: body.craft_mode,
                gen_command: body.gen_command,
                stickers: body.stickers,
                thumbnail_file: String::new(),
                user_prompt: body.user_prompt,
            };
            let st = shared.lock().unwrap();
            match st.library.save(craft, thumb_bytes.as_deref()) {
                Ok(saved) => {
                    let count = st.library.list().map(|v| v.len()).unwrap_or(0);
                    json_response(json!({ "ok": true, "craft": saved, "count": count }))
                }
                Err(e) => json_response(json!({ "ok": false, "error": e.to_string() })),
            }
        }
        _ => Response::from_string("not found").with_status_code(404),
    };

    let _ = req.respond(resp);
}

fn main() -> Result<()> {
    let base_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let runtime = tokio::runtime::Runtime::new()?;
    let mut catalog = CsgoCatalog::new(&base_dir)?;

    // Attempt loading cache immediately; download skins.json & stickers.json on first launch.
    if let Err(e) = runtime.block_on(catalog.ensure_loaded()) {
        eprintln!("[stickercraftgen] CSGO-API download warning: {e}; trying local cache only.");
        let _ = catalog.load_cached_only();
    }

    let library = LibraryStore::new(&base_dir)?;
    let vlm = VlmClient::new(&base_dir);
    let default_inv = inventory::parse_tradeup_text(inventory::DEFAULT_USER_INVENTORY, &catalog);
    let _ = inventory::export_inventory_csv(&base_dir, "my_inventory", &default_inv);
    let state = Arc::new(Mutex::new(AppState {
        base_dir,
        catalog,
        library,
        vlm,
        runtime,
        active_inventory: default_inv,
        inventory_label: "my_inventory".into(),
    }));

    // Local embedded HTTP server on an ephemeral port
    let server = Server::http("127.0.0.1:0").expect("Failed to bind local UI HTTP server");
    let port = server
        .server_addr()
        .to_ip()
        .expect("Expected IP address")
        .port();
    let url = format!("http://127.0.0.1:{port}/");

    let event_loop = EventLoopBuilder::<WindowAction>::with_user_event().build();
    let win_proxy = event_loop.create_proxy();

    let server_state = Arc::clone(&state);
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            let st = Arc::clone(&server_state);
            let wp = win_proxy.clone();
            std::thread::spawn(move || handle_request(req, &st, &wp));
        }
    });

    // Launch frameless native desktop window via tao + wry (custom CS2 Panorama titlebar)
    let window = WindowBuilder::new()
        .with_title("StickerCraftGEN // CS2 Panorama Workshop")
        .with_decorations(false)
        .with_inner_size(tao::dpi::LogicalSize::new(1400.0, 860.0))
        .build(&event_loop)?;

    #[cfg(target_os = "linux")]
    let _webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window
            .default_vbox()
            .expect("GTK default vbox missing on Linux window");
        WebViewBuilder::new()
            .with_url(&url)
            .build_gtk(vbox)?
    };

    #[cfg(not(target_os = "linux"))]
    let _webview = WebViewBuilder::new()
        .with_url(&url)
        .build(&window)?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(action) => match action {
                WindowAction::Minimize => window.set_minimized(true),
                WindowAction::MaximizeToggle => window.set_maximized(!window.is_maximized()),
                WindowAction::Close => *control_flow = ControlFlow::Exit,
                WindowAction::StartDrag => {
                    let _ = window.drag_window();
                }
            },
            _ => {}
        }
    });
}
