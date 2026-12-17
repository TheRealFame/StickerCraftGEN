use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VpkStatus {
    pub cs2_vpk_path: Option<String>,
    pub s2v_cli_path: Option<String>,
    pub has_extracted_model: bool,
    pub model_url: Option<String>,
    pub environment: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaintkitInfo {
    /// 0 = full UV albedo (`albedo_url`), 1 = solid color (`color0`), 2..5 = TEXCOORD_1 pattern + color0..3
    pub style: u32,
    pub albedo_url: Option<String>,
    pub pattern_url: Option<String>,
    pub color0: [f32; 3],
    pub color1: [f32; 3],
    pub color2: [f32; 3],
    pub color3: [f32; 3],
    pub tex_scale: f32,
    pub tex_rot_deg: f32,
    pub tex_offset: [f32; 2],
    pub roughness: f32,
}

/// Auto-detect Steam CS2 `pak01_dir.vpk` across Linux, macOS, and Windows.
pub fn detect_cs2_vpk() -> Option<PathBuf> {
    let mut candidates = Vec::new();

    if let Some(home) = dirs::home_dir() {
        // Standard Linux paths
        candidates.push(home.join(".local/share/Steam"));
        candidates.push(home.join(".steam/steam"));
        candidates.push(home.join(".steam/root"));
        candidates.push(home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
        // Standard macOS path
        candidates.push(home.join("Library/Application Support/Steam"));
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(pf) = std::env::var("ProgramFiles(x86)") {
            candidates.push(PathBuf::from(pf).join("Steam"));
        }
        if let Ok(pf) = std::env::var("ProgramFiles") {
            candidates.push(PathBuf::from(pf).join("Steam"));
        }
        // Parse Steam registry key via `reg query` (no extra crate needed)
        if let Ok(out) = Command::new("reg")
            .args([
                "query",
                r"HKCU\Software\Valve\Steam",
                "/v",
                "SteamPath",
            ])
            .output()
        {
            if let Ok(txt) = String::from_utf8(out.stdout) {
                for line in txt.lines() {
                    if line.contains("SteamPath") {
                        if let Some(path) = line.split_whitespace().last() {
                            candidates.push(PathBuf::from(path));
                        }
                    }
                }
            }
        }
    }

    // Also inspect libraryfolders.vdf inside every discovered Steam root
    let mut all_libs = Vec::new();
    for root in &candidates {
        all_libs.push(root.clone());
        let vdf = root.join("steamapps/libraryfolders.vdf");
        if vdf.exists() {
            if let Ok(content) = fs::read_to_string(&vdf) {
                for line in content.lines() {
                    let trimmed = line.trim();
                    if trimmed.starts_with("\"path\"") {
                        let parts: Vec<&str> = trimmed.split('"').collect();
                        if parts.len() >= 4 {
                            all_libs.push(PathBuf::from(parts[3].replace("\\\\", "\\")));
                        }
                    }
                }
            }
        }
    }

    for lib in all_libs {
        let vpk = lib
            .join("steamapps")
            .join("common")
            .join("Counter-Strike Global Offensive")
            .join("game")
            .join("csgo")
            .join("pak01_dir.vpk");
        if vpk.exists() {
            return Some(vpk);
        }
    }
    None
}

pub fn find_s2v_cli(base_dir: &Path) -> Option<PathBuf> {
    let tools_dir = base_dir.join("tools");
    let exe_name = if cfg!(target_os = "windows") {
        "Source2Viewer-CLI.exe"
    } else {
        "Source2Viewer-CLI"
    };
    let candidate = tools_dir.join(exe_name);
    if candidate.exists() {
        return Some(candidate);
    }
    // Check nested subdirectories if extracted from zip
    if let Ok(entries) = fs::read_dir(&tools_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file() && p.file_name().and_then(|n| n.to_str()) == Some(exe_name) {
                return Some(p);
            }
        }
    }
    None
}

/// Auto-download and cache Source2Viewer-CLI into `./tools/` if missing.
pub async fn ensure_s2v_cli(base_dir: &Path) -> Result<PathBuf> {
    if let Some(existing) = find_s2v_cli(base_dir) {
        return Ok(existing);
    }
    let tools_dir = base_dir.join("tools");
    fs::create_dir_all(&tools_dir)?;

    let asset_name = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "cli-linux-x64.zip"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "cli-linux-arm64.zip"
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        "cli-windows-x64.zip"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "cli-macos-arm64.zip"
    } else {
        "cli-linux-x64.zip"
    };

    let client = reqwest::Client::builder()
        .user_agent("stickercraftgen/0.1")
        .timeout(std::time::Duration::from_secs(120))
        .build()?;

    let rel: serde_json::Value = client
        .get("https://api.github.com/repos/ValveResourceFormat/ValveResourceFormat/releases/latest")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let download_url = rel["assets"]
        .as_array()
        .and_then(|arr| {
            arr.iter()
                .find(|a| a["name"].as_str() == Some(asset_name))
                .and_then(|a| a["browser_download_url"].as_str())
        })
        .context("Could not find matching Source2Viewer-CLI release asset")?
        .to_string();

    let zip_bytes = client
        .get(&download_url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;

    let cursor = std::io::Cursor::new(zip_bytes);
    let mut archive = zip::ZipArchive::new(cursor)?;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i)?;
        let out_path = tools_dir.join(file.name());
        if file.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = fs::File::create(&out_path)?;
            std::io::copy(&mut file, &mut out)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Some(name) = out_path.file_name().and_then(|n| n.to_str()) {
                    if name == "Source2Viewer-CLI" {
                        let mut perms = fs::metadata(&out_path)?.permissions();
                        perms.set_mode(0o755);
                        fs::set_permissions(&out_path, perms)?;
                    }
                }
            }
        }
    }

    find_s2v_cli(base_dir).context("Source2Viewer-CLI binary not found after extraction")
}

/// Map weapon_id to CS2 VPK relative .vmdl_c path.
pub fn vmdl_path_for_weapon(weapon_id: u32) -> &'static str {
    match weapon_id {
        1 => "weapons/models/deagle/weapon_pist_deagle.vmdl_c",
        2 => "weapons/models/elite/weapon_pist_elite.vmdl_c",
        3 => "weapons/models/fiveseven/weapon_pist_fiveseven.vmdl_c",
        4 => "weapons/models/glock18/weapon_pist_glock18.vmdl_c",
        7 => "weapons/models/ak47/weapon_rif_ak47.vmdl_c",
        8 => "weapons/models/aug/weapon_rif_aug.vmdl_c",
        9 => "weapons/models/awp/weapon_snip_awp.vmdl_c",
        10 => "weapons/models/famas/weapon_rif_famas.vmdl_c",
        11 => "weapons/models/g3sg1/weapon_snip_g3sg1.vmdl_c",
        13 => "weapons/models/galilar/weapon_rif_galilar.vmdl_c",
        14 => "weapons/models/m249/weapon_mach_m249.vmdl_c",
        16 => "weapons/models/m4a4/weapon_rif_m4a4.vmdl_c",
        17 => "weapons/models/mac10/weapon_smg_mac10.vmdl_c",
        19 => "weapons/models/p90/weapon_smg_p90.vmdl_c",
        23 => "weapons/models/mp5sd/weapon_smg_mp5sd.vmdl_c",
        24 => "weapons/models/ump45/weapon_smg_ump45.vmdl_c",
        25 => "weapons/models/xm1014/weapon_shot_xm1014.vmdl_c",
        26 => "weapons/models/bizon/weapon_smg_bizon.vmdl_c",
        27 => "weapons/models/mag7/weapon_shot_mag7.vmdl_c",
        28 => "weapons/models/negev/weapon_mach_negev.vmdl_c",
        29 => "weapons/models/sawedoff/weapon_shot_sawedoff.vmdl_c",
        30 => "weapons/models/tec9/weapon_pist_tec9.vmdl_c",
        31 => "weapons/models/taser/weapon_pist_taser.vmdl_c",
        32 => "weapons/models/hkp2000/weapon_pist_hkp2000.vmdl_c",
        33 => "weapons/models/mp7/weapon_smg_mp7.vmdl_c",
        34 => "weapons/models/mp9/weapon_smg_mp9.vmdl_c",
        35 => "weapons/models/nova/weapon_shot_nova.vmdl_c",
        36 => "weapons/models/p250/weapon_pist_p250.vmdl_c",
        38 => "weapons/models/scar20/weapon_snip_scar20.vmdl_c",
        39 => "weapons/models/sg556/weapon_rif_sg556.vmdl_c",
        40 => "weapons/models/ssg08/weapon_snip_ssg08.vmdl_c",
        60 => "weapons/models/m4a1_silencer/weapon_rif_m4a1_silencer.vmdl_c",
        61 => "weapons/models/usp_silencer/weapon_pist_usp_silencer.vmdl_c",
        63 => "weapons/models/cz75a/weapon_pist_cz75a.vmdl_c",
        64 => "weapons/models/revolver/weapon_pist_revolver.vmdl_c",
        _ => "weapons/models/ak47/weapon_rif_ak47.vmdl_c",
    }
}

pub fn model_glb_path(base_dir: &Path, weapon_id: u32) -> PathBuf {
    base_dir
        .join("assets")
        .join("models")
        .join(format!("{weapon_id}.glb"))
}

/// Extract a weapon `.vmdl_c` mesh and UV textures from `pak01_dir.vpk` into `./assets/models/<weapon_id>.glb`.
pub async fn extract_weapon_glb(base_dir: &Path, weapon_id: u32) -> Result<PathBuf> {
    let out_glb = model_glb_path(base_dir, weapon_id);
    if out_glb.exists() {
        return Ok(out_glb);
    }
    let models_dir = base_dir.join("assets").join("models");
    fs::create_dir_all(&models_dir)?;

    let vpk = detect_cs2_vpk().context("CS2 pak01_dir.vpk not found on this machine")?;
    let cli = ensure_s2v_cli(base_dir).await?;
    let vmdl = vmdl_path_for_weapon(weapon_id);

    let status = Command::new(&cli)
        .args([
            "-i",
            vpk.to_str().unwrap_or_default(),
            "-f",
            vmdl,
            "-o",
            out_glb.to_str().unwrap_or_default(),
            "--gltf_export_format",
            "glb",
            "--gltf_export_materials",
            "-d",
        ])
        .output()
        .context("Running Source2Viewer-CLI")?;

    if !out_glb.exists() {
        anyhow::bail!(
            "Source2Viewer-CLI did not produce {} (exit: {:?}, stderr: {})",
            out_glb.display(),
            status.status.code(),
            String::from_utf8_lossy(&status.stderr)
        );
    }
    Ok(out_glb)
}

fn load_or_build_vmat_index(base_dir: &Path, vpk: &Path, cli: &Path) -> Result<String> {
    let idx_path = base_dir.join("assets").join("cache").join("vpk_vmat_index_v2.txt");
    if idx_path.exists() {
        if let Ok(text) = fs::read_to_string(&idx_path) {
            if !text.is_empty() {
                return Ok(text);
            }
        }
    }
    let list_out = Command::new(cli)
        .args(["-i", vpk.to_str().unwrap_or_default(), "--vpk_list"])
        .output()
        .context("Listing CS2 VPK vmat/vcompmat entries")?;
    let listing = String::from_utf8_lossy(&list_out.stdout);
    let mut filtered = String::new();
    for line in listing.lines() {
        if let Some(entry) = line.split_whitespace().next() {
            let low = entry.to_ascii_lowercase();
            if (low.ends_with(".vmat_c") && low.contains("paints/vmats/"))
                || (low.ends_with(".vcompmat_c") && low.starts_with("weapons/paints/"))
            {
                filtered.push_str(entry);
                filtered.push('\n');
            }
        }
    }
    if let Some(parent) = idx_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(&idx_path, &filtered);
    Ok(filtered)
}

fn parse_kv_vec3(val: &str) -> Option<[f32; 3]> {
    let inner = val.trim().trim_start_matches('[').trim_end_matches(']');
    let nums: Vec<f32> = inner
        .split_whitespace()
        .filter_map(|s| s.parse::<f32>().ok())
        .collect();
    if nums.len() >= 3 {
        Some([nums[0], nums[1], nums[2]])
    } else {
        None
    }
}

fn parse_kv_vec2(val: &str) -> Option<[f32; 2]> {
    let inner = val.trim().trim_start_matches('[').trim_end_matches(']');
    let nums: Vec<f32> = inner
        .split_whitespace()
        .filter_map(|s| s.parse::<f32>().ok())
        .collect();
    if nums.len() >= 2 {
        Some([nums[0], nums[1]])
    } else {
        None
    }
}

fn extract_vtex_to_rgb_png(
    vpk: &Path,
    cli: &Path,
    vtex_entry: &str,
    out_png: &Path,
    tmp_dir: &Path,
) -> Result<()> {
    let _ = fs::remove_dir_all(tmp_dir);
    fs::create_dir_all(tmp_dir)?;
    let _ = Command::new(cli)
        .args([
            "-i",
            vpk.to_str().unwrap_or_default(),
            "-f",
            vtex_entry,
            "-o",
            tmp_dir.to_str().unwrap_or_default(),
            "-d",
        ])
        .output()
        .context("Extracting paintkit vtex_c")?;
    let mut found_png = None;
    fn find_png(dir: &Path, out: &mut Option<PathBuf>) {
        if out.is_some() {
            return;
        }
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    find_png(&p, out);
                } else if p.extension().and_then(|x| x.to_str()) == Some("png") {
                    *out = Some(p);
                    return;
                }
            }
        }
    }
    find_png(tmp_dir, &mut found_png);
    let extracted = found_png.context("No PNG produced from vtex_c")?;
    if let Ok(img) = image::open(&extracted) {
        let rgb = img.to_rgb8();
        let _ = rgb.save(out_png);
    } else {
        fs::rename(&extracted, out_png).or_else(|_| fs::copy(&extracted, out_png).map(|_| ()))?;
    }
    let _ = fs::remove_dir_all(tmp_dir);
    Ok(())
}

/// Resolve a skin's `pattern_id` via its `.vmat_c` (for exact `TexturePattern`, `F_PAINT_STYLE`,
/// `g_vColor0..3`, scale, rotation, offset) or fallback CS2 `.vtex_c` albedo.
pub async fn resolve_paintkit_info(
    base_dir: &Path,
    pattern_id: &str,
    weapon_id: u32,
) -> Result<PaintkitInfo> {
    let safe_id: String = pattern_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if safe_id.is_empty() {
        anyhow::bail!("empty pattern_id");
    }
    let pk_dir = base_dir.join("assets").join("paintkits");
    fs::create_dir_all(&pk_dir)?;
    let info_path = pk_dir.join(format!("{weapon_id}_{safe_id}.json"));
    if info_path.exists() {
        if let Ok(txt) = fs::read_to_string(&info_path) {
            if let Ok(parsed) = serde_json::from_str::<PaintkitInfo>(&txt) {
                return Ok(parsed);
            }
        }
    }

    let vpk = detect_cs2_vpk().context("CS2 pak01_dir.vpk not found")?;
    let cli = ensure_s2v_cli(base_dir).await?;
    let vmats = load_or_build_vmat_index(base_dir, &vpk, &cli)?;
    let needle = safe_id.to_lowercase();
    let vmat_entry = vmats
        .lines()
        .find(|l| {
            let fname = l.rsplit('/').next().unwrap_or("").to_lowercase();
            fname == format!("{needle}.vmat_c")
        })
        .or_else(|| {
            vmats.lines().find(|l| {
                let fname = l.rsplit('/').next().unwrap_or("").to_lowercase();
                fname == format!("{needle}.vcompmat_c")
            })
        });

    if let Some(vmat_path) = vmat_entry {
        let is_vcompmat = vmat_path.to_ascii_lowercase().ends_with(".vcompmat_c");
        let tmp_vmat_dir = pk_dir.join(format!("_tmp_vmat_dir_{safe_id}"));
        let _ = fs::remove_dir_all(&tmp_vmat_dir);
        let _ = fs::create_dir_all(&tmp_vmat_dir);
        let tmp_vmat = tmp_vmat_dir.join(if is_vcompmat { "out.vcompmat" } else { "out.vmat" });
        let _ = Command::new(&cli)
            .args([
                "-i",
                vpk.to_str().unwrap_or_default(),
                "-f",
                vmat_path,
                "-d",
                "-o",
                tmp_vmat.to_str().unwrap_or_default(),
            ])
            .output();
        if let Ok(vmat_txt) = fs::read_to_string(&tmp_vmat) {
            let _ = fs::remove_dir_all(&tmp_vmat_dir);
            let mut paint_style: u32 = 6;
            let mut c0 = [0.5_f32, 0.5, 0.5];
            let mut c1 = [0.5_f32, 0.5, 0.5];
            let mut c2 = [0.5_f32, 0.5, 0.5];
            let mut c3 = [0.5_f32, 0.5, 0.5];
            let mut has_colors = false;
            let mut scale = 1.0_f32;
            let mut rot = 0.0_f32;
            let mut offset = [0.0_f32, 0.0];
            let mut rough = 0.48_f32;
            let mut tex_pattern: Option<String> = None;
            let mut tex_albedo: Option<String> = None;

            if is_vcompmat {
                let mut cur_name = String::new();
                let mut tmpl = String::new();
                for line in vmat_txt.lines() {
                    let trimmed = line.trim();
                    if trimmed.contains("m_strSpecificContainerMaterial") && trimmed.contains("resource_name:\"") {
                        if let Some(r) = trimmed.split("resource_name:\"").nth(1).and_then(|s| s.split('"').next()) {
                            tmpl = r.to_ascii_lowercase();
                        }
                    } else if let Some(rest) = trimmed.strip_prefix("m_strName = \"") {
                        cur_name = rest.trim_end_matches('"').to_string();
                    } else if trimmed.starts_with("m_cValueColor4 = [") {
                        if let Some(inner) = trimmed.split('[').nth(1).and_then(|s| s.split(']').next()) {
                            let nums: Vec<f32> = inner
                                .split(',')
                                .filter_map(|s| s.trim().parse::<f32>().ok())
                                .collect();
                            if nums.len() >= 3 {
                                let rgb = [nums[0] / 255.0, nums[1] / 255.0, nums[2] / 255.0];
                                match cur_name.as_str() {
                                    "g_vColor0" => { c0 = rgb; has_colors = true; }
                                    "g_vColor1" => { c1 = rgb; has_colors = true; }
                                    "g_vColor2" => { c2 = rgb; has_colors = true; }
                                    "g_vColor3" => { c3 = rgb; has_colors = true; }
                                    _ => {}
                                }
                            }
                        }
                    } else if trimmed.contains("resource_name:\"") {
                        if let Some(r) = trimmed.split("resource_name:\"").nth(1).and_then(|s| s.split('"').next()) {
                            let r_c = format!("{r}_c");
                            if cur_name == "g_tPattern" {
                                tex_pattern = Some(r_c);
                            } else if cur_name.to_lowercase().contains("albedo") {
                                tex_albedo = Some(r_c);
                            }
                        }
                    }
                }
                let pat_low = tex_pattern.as_deref().unwrap_or("").to_ascii_lowercase();
                let is_full_uv_albedo = tex_albedo.is_some()
                    || tmpl.contains("gs_template")
                    || tmpl.contains("custom_template")
                    || tmpl.contains("cu_template")
                    || tmpl.contains("aq_template")
                    || pat_low.contains("albedo_texture")
                    || pat_low.contains("/custom/")
                    || pat_low.contains("/gunsmith/")
                    || pat_low.contains("/antiqued/");
                if is_full_uv_albedo {
                    paint_style = 6; // full UV albedo on TEXCOORD_0
                } else if has_colors {
                    paint_style = 4; // TEXCOORD_1 pattern + color0..3
                }
            } else {
                for line in vmat_txt.lines() {
                    let parts: Vec<&str> = line.split('"').collect();
                    if parts.len() >= 4 {
                        let k = parts[1];
                        let v = parts[3];
                        match k {
                            "F_PAINT_STYLE" => paint_style = v.parse().unwrap_or(6),
                            "g_vColor0" => {
                                if let Some(c) = parse_kv_vec3(v) { c0 = c; }
                            }
                            "g_vColor1" => {
                                if let Some(c) = parse_kv_vec3(v) { c1 = c; }
                            }
                            "g_vColor2" => {
                                if let Some(c) = parse_kv_vec3(v) { c2 = c; }
                            }
                            "g_vColor3" => {
                                if let Some(c) = parse_kv_vec3(v) { c3 = c; }
                            }
                            "g_flPatternTexCoordScale" => scale = v.parse().unwrap_or(1.0),
                            "g_flPatternTexCoordRotation" => rot = v.parse().unwrap_or(0.0),
                            "g_vPatternTexCoordOffset" => {
                                if let Some(o) = parse_kv_vec2(v) { offset = o; }
                            }
                            "g_flPaintRoughness" => rough = v.parse().unwrap_or(0.48),
                            "TexturePattern" => tex_pattern = Some(v.to_string()),
                            _ => {}
                        }
                    }
                }
            }

            let mut extracted_url: Option<String> = None;
            let chosen_tex = tex_albedo.or(tex_pattern);
            if let Some(tp) = chosen_tex {
                let stem = tp
                    .trim_end_matches("_Pattern.png")
                    .trim_end_matches("_Color.png")
                    .to_lowercase();
                let vtex_list = load_or_build_vpk_index(base_dir, &vpk, &cli)?;
                if let Some(vtex_hit) = vtex_list.lines().find(|l| {
                    let ll = l.to_lowercase();
                    ll == stem || ll.starts_with(&stem)
                }) {
                    let out_name = format!("{safe_id}_tex.png");
                    let out_path = pk_dir.join(&out_name);
                    if !out_path.exists() {
                        let tmp_dir = pk_dir.join(format!("_tmp_tex_{safe_id}"));
                        let _ = extract_vtex_to_rgb_png(&vpk, &cli, vtex_hit, &out_path, &tmp_dir);
                    }
                    if out_path.exists() {
                        extracted_url = Some(format!("/assets/paintkits/{out_name}"));
                    }
                }
            }

            let is_pattern_style = (1..=5).contains(&paint_style);
            let info = PaintkitInfo {
                style: if is_pattern_style { paint_style } else { 0 },
                albedo_url: if !is_pattern_style { extracted_url.clone() } else { None },
                pattern_url: if is_pattern_style && paint_style != 1 { extracted_url } else { None },
                color0: c0,
                color1: c1,
                color2: c2,
                color3: c3,
                tex_scale: scale,
                tex_rot_deg: rot,
                tex_offset: offset,
                roughness: rough,
            };
            if let Ok(json_s) = serde_json::to_string(&info) {
                let _ = fs::write(&info_path, json_s);
            }
            return Ok(info);
        }
        let _ = fs::remove_dir_all(&tmp_vmat_dir);
    }

    // Fallback for newer CS2 .vcompmat_c skins (items/assets/paintkits/*_albedo_texture*.vtex_c)
    let albedo_url = extract_paintkit_albedo(base_dir, pattern_id, weapon_id)
        .await
        .ok()
        .and_then(|p| p.file_name().map(|n| format!("/assets/paintkits/{}", n.to_string_lossy())));
    let info = PaintkitInfo {
        style: 0,
        albedo_url,
        pattern_url: None,
        color0: [0.5, 0.5, 0.5],
        color1: [0.5, 0.5, 0.5],
        color2: [0.5, 0.5, 0.5],
        color3: [0.5, 0.5, 0.5],
        tex_scale: 1.0,
        tex_rot_deg: 0.0,
        tex_offset: [0.0, 0.0],
        roughness: 0.45,
    };
    if let Ok(json_s) = serde_json::to_string(&info) {
        let _ = fs::write(&info_path, json_s);
    }
    Ok(info)
}

fn load_or_build_vpk_index(base_dir: &Path, vpk: &Path, cli: &Path) -> Result<String> {
    let idx_path = base_dir.join("assets").join("cache").join("vpk_vtex_index.txt");
    if idx_path.exists() {
        if let Ok(text) = fs::read_to_string(&idx_path) {
            if !text.is_empty() {
                return Ok(text);
            }
        }
    }
    let list_out = Command::new(cli)
        .args(["-i", vpk.to_str().unwrap_or_default(), "--vpk_list"])
        .output()
        .context("Listing CS2 VPK entries")?;
    let listing = String::from_utf8_lossy(&list_out.stdout);
    let mut filtered = String::new();
    for line in listing.lines() {
        if let Some(entry) = line.split_whitespace().next() {
            if entry.to_ascii_lowercase().ends_with(".vtex_c") {
                filtered.push_str(entry);
                filtered.push('\n');
            }
        }
    }
    if let Some(parent) = idx_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(&idx_path, &filtered);
    Ok(filtered)
}

fn weapon_tag_for_id(weapon_id: u32) -> &'static str {
    match weapon_id {
        1 => "deagle",
        2 => "elite",
        3 => "fiveseven",
        4 => "glock",
        7 => "ak47",
        8 => "aug",
        9 => "awp",
        10 => "famas",
        11 => "g3sg1",
        13 => "galil",
        14 => "m249",
        16 => "m4a4",
        17 => "mac10",
        19 => "p90",
        23 => "mp5",
        24 => "ump",
        25 => "xm1014",
        26 => "bizon",
        27 => "mag7",
        28 => "negev",
        29 => "sawedoff",
        30 => "tec9",
        31 => "taser",
        32 => "hkp2000",
        33 => "mp7",
        34 => "mp9",
        35 => "nova",
        36 => "p250",
        38 => "scar20",
        39 => "sg556",
        40 => "ssg08",
        60 => "m4a1",
        61 => "usp",
        63 => "cz75",
        64 => "revolver",
        _ => "",
    }
}

const WEAPON_TOKENS: &[&str] = &[
    "ak47", "m4a4", "m4a1_silencer", "m4a1", "awp", "deagle", "glock", "usp_silencer", "usp",
    "p90", "mag7", "mp9", "mp7", "mp5sd", "mp5", "nova", "xm1014", "xm_", "cz75", "tec9", "tec09",
    "p250", "p2000", "hkp2000", "fiveseven", "elite", "galilar", "galil", "famas", "aug", "sg556",
    "ssg08", "scar20", "g3sg1", "mac10", "ump45", "ump", "bizon", "sawedoff", "m249", "negev",
    "revolver", "taser",
];

/// Extract a real CS2 paint-kit albedo texture `.vtex_c` matching `pattern_id` from `pak01_dir.vpk`
/// into `./assets/paintkits/<weapon_id>_<pattern_id>.png`.
pub async fn extract_paintkit_albedo(base_dir: &Path, pattern_id: &str, weapon_id: u32) -> Result<PathBuf> {
    let safe_id: String = pattern_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if safe_id.is_empty() {
        anyhow::bail!("empty pattern_id");
    }
    let pk_dir = base_dir.join("assets").join("paintkits");
    fs::create_dir_all(&pk_dir)?;
    let cache_name = if weapon_id > 0 {
        format!("{weapon_id}_{safe_id}.png")
    } else {
        format!("{safe_id}.png")
    };
    let out_png = pk_dir.join(&cache_name);
    if out_png.exists() {
        return Ok(out_png);
    }

    let vpk = detect_cs2_vpk().context("CS2 pak01_dir.vpk not found")?;
    let cli = ensure_s2v_cli(base_dir).await?;

    // Cached VPK .vtex_c index (built once, instant O(N) string scan afterwards)
    let listing = load_or_build_vpk_index(base_dir, &vpk, &cli)?;
    let needle = safe_id.to_lowercase().replace('-', "_");
    // CS:GO-era pattern IDs use prefixes like `aq_`, `cu_`, `gs_`, `hy_`, `sp_`, `so_`, `aa_`, `an_`, `am_`
    // that are omitted from the actual VPK paintkit texture path.
    let stripped = needle
        .strip_prefix("aq_")
        .or_else(|| needle.strip_prefix("cu_"))
        .or_else(|| needle.strip_prefix("gs_"))
        .or_else(|| needle.strip_prefix("hy_"))
        .or_else(|| needle.strip_prefix("sp_"))
        .or_else(|| needle.strip_prefix("so_"))
        .or_else(|| needle.strip_prefix("aa_"))
        .or_else(|| needle.strip_prefix("an_"))
        .or_else(|| needle.strip_prefix("am_"))
        .unwrap_or(&needle);
    let wtag = weapon_tag_for_id(weapon_id);
    let core = if wtag.is_empty() {
        stripped.replace("_bravo", "")
    } else {
        stripped.replace("_bravo", "").replace(&format!("_{wtag}"), "")
    };

    let mut best: Option<(&str, i32)> = None;
    for entry in listing.lines() {
        let low = entry.to_lowercase();
        // Only search actual CS2 weapon paintkit directories (never gloves, props, or Panorama icons)
        let in_paintkits = low.starts_with("items/assets/paintkits/")
            || low.starts_with("materials/models/weapons/customization/paints/");
        if !in_paintkits {
            continue;
        }
        // Skip channel masks, normals, roughness, AO, grunge, and non-workshop pattern masks
        if low.contains("normal")
            || low.contains("rough")
            || low.contains("mask")
            || low.contains("paint_by_number")
            || low.contains("_ao_")
            || low.contains("ambient_occlusion")
            || low.contains("metalness")
            || low.contains("_metal_")
            || low.contains("grunge")
            || low.contains("wear")
            || low.contains("scratches")
        {
            continue;
        }
        let is_pattern_mask_dir = (low.contains("/anodized_multi/")
            || low.contains("/anodized/")
            || low.contains("/hydrographic/")
            || low.contains("/spraypaint/")
            || low.contains("/solid/"))
            && !low.contains("/workshop/");
        if is_pattern_mask_dir {
            continue;
        }
        let fname = low.rsplit('/').next().unwrap_or("");
        let exact_match = low.contains(&needle);
        // Reject textures explicitly named for a different weapon unless exact_match
        if !exact_match && !wtag.is_empty() {
            let other_weapon = WEAPON_TOKENS.iter().any(|&wt| {
                fname.contains(wt) && !wt.contains(wtag) && !wtag.contains(wt)
            });
            if other_weapon {
                continue;
            }
        }
        let token_hit = |tok: &str| {
            tok.len() >= 5
                && (low.contains(&format!("/{tok}_"))
                    || low.contains(&format!("_{tok}_"))
                    || low.contains(&format!("/{tok}."))
                    || low.contains(&format!("_{tok}.")))
        };
        let stripped_match = token_hit(stripped) || (core.len() >= 6 && token_hit(&core));
        if !exact_match && !stripped_match {
            continue;
        }
        let mut score = 0;
        if exact_match {
            score += 40;
        }
        if !wtag.is_empty() && fname.contains(wtag) {
            score += 25;
        }
        if low.starts_with("items/assets/paintkits/") {
            score += 30;
        } else if low.starts_with("materials/models/weapons/customization/paints/") {
            score += 25;
        }
        if low.contains("albedo") {
            score += 20;
        } else if low.contains("color") {
            score += 12;
        }
        if best.map(|(_, s)| score > s).unwrap_or(true) {
            best = Some((entry, score));
        }
    }

    let target = best
        .map(|(e, _)| e)
        .with_context(|| format!("No VPK paintkit texture found for {safe_id}"))?;
    let tmp_dir = pk_dir.join(format!("_tmp_{safe_id}"));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir)?;

    let _ = Command::new(&cli)
        .args([
            "-i",
            vpk.to_str().unwrap_or_default(),
            "-f",
            target,
            "-o",
            tmp_dir.to_str().unwrap_or_default(),
            "-d",
        ])
        .output()
        .context("Extracting paintkit texture via Source2Viewer-CLI")?;

    // Locate the exported .png inside tmp_dir
    let mut found_png = None;
    fn find_png(dir: &Path, out: &mut Option<PathBuf>) {
        if out.is_some() {
            return;
        }
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    find_png(&p, out);
                } else if p.extension().and_then(|x| x.to_str()) == Some("png") {
                    *out = Some(p);
                    return;
                }
            }
        }
    }
    find_png(&tmp_dir, &mut found_png);

    let extracted = found_png.with_context(|| format!("Source2Viewer-CLI produced no PNG for {target}"))?;
    // CS2 paint-kit textures often store wear/metalness masks in the alpha channel (e.g. AK-47 Slate
    // has alpha 30..80). Strip alpha to opaque RGB so WebGL/Canvas never premultiplies it to black!
    if let Ok(img) = image::open(&extracted) {
        let rgb = img.to_rgb8();
        let _ = rgb.save(&out_png);
    } else {
        fs::rename(&extracted, &out_png).or_else(|_| fs::copy(&extracted, &out_png).map(|_| ()))?;
    }
    let _ = fs::remove_dir_all(&tmp_dir);
    Ok(out_png)
}

/// Extract a real CS2 sticker `.vtex_c` RGBA texture (preserving Valve's artist-authored wear-mask alpha channel!)
/// from `pak01_dir.vpk` into `./assets/png/stickers/vpk_sticker_<def_index>.png`.
pub async fn extract_sticker_vpk_png(
    base_dir: &Path,
    def_index: u32,
    image_inventory: &str,
) -> Result<PathBuf> {
    let out_dir = base_dir.join("assets").join("png").join("stickers");
    fs::create_dir_all(&out_dir)?;
    let out_png = out_dir.join(format!("vpk_sticker_{def_index}.png"));
    if out_png.exists() {
        return Ok(out_png);
    }

    let vpk = detect_cs2_vpk().context("CS2 pak01_dir.vpk not found")?;
    let cli = ensure_s2v_cli(base_dir).await?;
    let listing = load_or_build_vpk_index(base_dir, &vpk, &cli)?;

    // Map `econ/stickers/cluj2015/g2_foil` -> folder=`stickers/cluj2015/`, stem=`g2`
    let rel = image_inventory
        .trim_start_matches("econ/")
        .to_ascii_lowercase();
    let (folder, raw_stem) = match rel.rsplit_once('/') {
        Some((f, s)) => (format!("{f}/"), s),
        None => ("stickers/".to_string(), rel.as_str()),
    };
    let clean_stem = raw_stem
        .trim_end_matches("_foil")
        .trim_end_matches("_holo")
        .trim_end_matches("_glitter")
        .trim_end_matches("_gold")
        .trim_end_matches("_lenticular")
        .to_string();

    let mut best: Option<(&str, i32)> = None;
    for entry in listing.lines() {
        let low = entry.to_ascii_lowercase();
        if low.starts_with("panorama/")
            || low.contains("_normal")
            || low.contains("_mask")
            || low.contains("holomask")
            || low.contains("glittermask")
            || low.contains("_rough")
            || low.contains("_ao")
            || low.contains("_holo_mask")
            || low.contains("_glitter_mask")
        {
            continue;
        }
        if !low.contains(&folder) {
            continue;
        }
        let fname = low.rsplit('/').next().unwrap_or("");
        let exact = fname.starts_with(&format!("{raw_stem}_"))
            || fname.starts_with(&format!("{raw_stem}."))
            || fname.starts_with(&format!("sticker_{raw_stem}_"));
        let shared = !clean_stem.is_empty()
            && (fname.starts_with(&format!("{clean_stem}_"))
                || fname.starts_with(&format!("{clean_stem}."))
                || fname.starts_with(&format!("sticker_{clean_stem}_")));
        if !exact && !shared {
            continue;
        }
        let mut score = 0;
        if exact { score += 50; }
        if shared { score += 30; }
        if low.starts_with("stickers/") { score += 20; }
        if low.starts_with("items/assets/stickers/") { score += 15; }
        if low.contains("color") || low.contains("albedo") { score += 10; }
        let wanted_finish = if raw_stem.ends_with("_gold") {
            Some("_gold")
        } else if raw_stem.ends_with("_holo") {
            Some("_holo")
        } else if raw_stem.ends_with("_foil") {
            Some("_foil")
        } else if raw_stem.ends_with("_glitter") {
            Some("_glitter")
        } else if raw_stem.ends_with("_lenticular") {
            Some("_lenticular")
        } else {
            None
        };
        if let Some(wf) = wanted_finish {
            if fname.contains(wf) {
                score += 80;
            } else {
                score -= 60;
            }
        } else {
            if fname.contains("_paper") { score += 45; }
            for non_paper in ["_gold", "_holo", "_foil", "_glitter", "_lenticular"] {
                if fname.contains(non_paper) {
                    score -= 100;
                }
            }
        }
        if best.map(|(_, s)| score > s).unwrap_or(true) {
            best = Some((entry, score));
        }
    }

    let target = best
        .map(|(e, _)| e)
        .with_context(|| format!("No VPK sticker texture found for {image_inventory}"))?;

    let tmp_dir = out_dir.join(format!("_tmp_st_{def_index}"));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir)?;

    let _ = Command::new(&cli)
        .args([
            "-i",
            vpk.to_str().unwrap_or_default(),
            "-f",
            target,
            "-o",
            tmp_dir.to_str().unwrap_or_default(),
            "-d",
        ])
        .output()
        .context("Extracting sticker wear-mask texture via Source2Viewer-CLI")?;

    let mut found_png = None;
    fn find_png(dir: &Path, out: &mut Option<PathBuf>) {
        if out.is_some() { return; }
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() { find_png(&p, out); }
                else if p.extension().and_then(|x| x.to_str()) == Some("png") {
                    *out = Some(p);
                    return;
                }
            }
        }
    }
    find_png(&tmp_dir, &mut found_png);

    let extracted = found_png.with_context(|| format!("No PNG produced for sticker {target}"))?;
    // Preserve raw RGBA wear-mask alpha channel untouched!
    fs::rename(&extracted, &out_png).or_else(|_| fs::copy(&extracted, &out_png).map(|_| ()))?;
    let _ = fs::remove_dir_all(&tmp_dir);
    Ok(out_png)
}

pub fn get_status(base_dir: &Path, weapon_id: u32) -> VpkStatus {
    let cs2_vpk_path = detect_cs2_vpk().map(|p| p.to_string_lossy().to_string());
    let s2v_cli_path = find_s2v_cli(base_dir).map(|p| p.to_string_lossy().to_string());
    let glb = model_glb_path(base_dir, weapon_id);
    let has_extracted_model = glb.exists();
    let model_url = if has_extracted_model {
        Some(format!("/assets/models/{weapon_id}.glb"))
    } else {
        None
    };
    let environment = if has_extracted_model {
        "cs2_vpk_extracted".into()
    } else {
        "studio_parametric_fallback".into()
    };
    VpkStatus {
        cs2_vpk_path,
        s2v_cli_path,
        has_extracted_model,
        model_url,
        environment,
    }
}

/// Extract CS2's tiling `sticker_default_scratches_psd` texture from the user's local VPK
/// and normalize its red scratch channel into an opaque grayscale PNG for WebGL / 2D scraping.
pub async fn extract_sticker_scratches_png(base_dir: &Path) -> Result<PathBuf> {
    let out_dir = base_dir.join("assets").join("png");
    tokio::fs::create_dir_all(&out_dir).await?;
    let out_png = out_dir.join("sticker_scratches.png");
    if out_png.exists() {
        return Ok(out_png);
    }
    let vpk = detect_cs2_vpk()
        .ok_or_else(|| anyhow::anyhow!("CS2 pak01_dir.vpk not found"))?;
    let cli = ensure_s2v_cli(base_dir).await?;
    let listing = load_or_build_vpk_index(base_dir, &vpk, &cli)?;
    let entry = listing
        .lines()
        .find(|l| l.to_ascii_lowercase().contains("sticker_default_scratches"))
        .ok_or_else(|| anyhow::anyhow!("sticker_default_scratches not found in VPK"))?
        .to_string();

    let tmp_out = out_dir.join("sticker_scratches_raw.png");
    let status = Command::new(&cli)
        .arg("--input")
        .arg(&vpk)
        .arg("--vpk_filepath")
        .arg(&entry)
        .arg("-d")
        .arg("-o")
        .arg(&tmp_out)
        .status()?;
    if !status.success() || !tmp_out.exists() {
        anyhow::bail!("Failed to extract sticker_default_scratches");
    }
    let mut img = image::open(&tmp_out)?.to_rgba8();
    for p in img.pixels_mut() {
        let r = p.0[0];
        p.0 = [r, r, r, 255];
    }
    img.save(&out_png)?;
    let _ = std::fs::remove_file(&tmp_out);
    Ok(out_png)
}
