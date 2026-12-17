use crate::library::StickerSlot;
use anyhow::Result;
use image::imageops::{self, FilterType};
use image::{ImageBuffer, Rgba, RgbaImage};
use std::path::Path;

/// Deterministic CS2-inspired sticker scrape simulation.
/// - For tournament stickers (banner/background surrounding central logo):
///   wear 0.00..0.40 erodes outer corner/banner noise;
///   wear 0.40..0.85 aggressively strips the outer tournament banner/background while preserving
///   the centered high-contrast logo/autograph core;
///   wear 0.85..1.00 gradually breaks up the logo itself with deterministic hash flaking.
/// - For regular stickers: uniform radial + hash-based alpha erosion.
pub fn apply_scrape_mask(src: &RgbaImage, wear: f32, is_tournament: bool, seed: u32) -> RgbaImage {
    let w = src.width();
    let h = src.height();
    let wear = wear.clamp(0.0, 1.0);
    if wear <= 0.005 {
        return src.clone();
    }

    let mut out = src.clone();
    let cx = (w as f32) * 0.5;
    let cy = (h as f32) * 0.48;
    let max_r = (w.min(h) as f32) * 0.5;

    for y in 0..h {
        for x in 0..w {
            let p = out.get_pixel_mut(x, y);
            if p[3] == 0 {
                continue;
            }

            let dx = (x as f32 - cx) / max_r;
            let dy = (y as f32 - cy) / max_r;
            let dist = (dx * dx + dy * dy).sqrt().clamp(0.0, 1.5);

            // Fast deterministic hash noise in [0.0, 1.0]
            let n = det_noise(x, y, seed);
            let lum = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) / 255.0;
            let sat = {
                let mx = p[0].max(p[1]).max(p[2]) as f32;
                let mn = p[0].min(p[1]).min(p[2]) as f32;
                if mx > 0.0 {
                    (mx - mn) / mx
                } else {
                    0.0
                }
            };

            let threshold = if is_tournament {
                // Keep central logo core (dist < 0.58) intact through 0.75-0.85 wear,
                // while stripping outer banners and low-saturation border pixels early.
                let edge_bias = (dist - 0.42).max(0.0) * 1.15;
                let lower_banner = if dy > 0.34 { 0.48 } else { 0.0 };
                let bg_penalty = if sat < 0.22 && lum < 0.32 { 0.28 } else { 0.0 };
                1.0 - (edge_bias + lower_banner + bg_penalty + n * 0.32)
            } else {
                let edge_bias = dist * 0.55;
                1.0 - (edge_bias + n * 0.50)
            };

            // Compare wear against pixel survival threshold with a subtle feathered edge
            let survival = threshold + if is_tournament { 0.18 } else { 0.08 };
            if wear > survival {
                p[3] = 0;
            } else if wear > survival - 0.07 {
                let factor = ((survival - wear) / 0.07).clamp(0.0, 1.0);
                p[3] = (p[3] as f32 * factor) as u8;
            }
        }
    }
    out
}

#[inline]
fn det_noise(x: u32, y: u32, seed: u32) -> f32 {
    let mut h = x
        .wrapping_mul(0x27d4_eb2d)
        .wrapping_add(y.wrapping_mul(0x1656_67b1))
        .wrapping_add(seed.wrapping_mul(0x9e37_79b9));
    h ^= h >> 15;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    // Slight low-frequency clumping for realistic flaking
    let cx = (x / 4).wrapping_mul(0x9e37_79b1);
    let cy = (y / 4).wrapping_mul(0x7f4a_7c15);
    let clump = ((cx ^ cy ^ seed) & 0xff) as f32 / 255.0;
    let fine = (h & 0xff) as f32 / 255.0;
    0.6 * clump + 0.4 * fine
}

/// Rotate an RGBA image around its center using bilinear-style inverse sampling.
pub fn rotate_rgba(src: &RgbaImage, deg: f32) -> RgbaImage {
    let rad = -deg.to_radians();
    if rad.abs() < 0.005 {
        return src.clone();
    }
    let w = src.width();
    let h = src.height();
    let cos = rad.cos();
    let sin = rad.sin();
    let diag = ((w as f32 * w as f32 + h as f32 * h as f32).sqrt().ceil() as u32).max(w.max(h));
    let mut out = RgbaImage::new(diag, diag);
    let ocx = diag as f32 * 0.5;
    let ocy = diag as f32 * 0.5;
    let scx = w as f32 * 0.5;
    let scy = h as f32 * 0.5;

    for y in 0..diag {
        for x in 0..diag {
            let dx = x as f32 - ocx;
            let dy = y as f32 - ocy;
            let sx = dx * cos - dy * sin + scx;
            let sy = dx * sin + dy * cos + scy;
            if sx >= 0.0 && sy >= 0.0 && sx < (w - 1) as f32 && sy < (h - 1) as f32 {
                let x0 = sx.floor() as u32;
                let y0 = sy.floor() as u32;
                let fx = sx - x0 as f32;
                let fy = sy - y0 as f32;
                let p00 = src.get_pixel(x0, y0);
                let p10 = src.get_pixel(x0 + 1, y0);
                let p01 = src.get_pixel(x0, y0 + 1);
                let p11 = src.get_pixel(x0 + 1, y0 + 1);
                let mut px = [0u8; 4];
                for c in 0..4 {
                    let top = p00[c] as f32 * (1.0 - fx) + p10[c] as f32 * fx;
                    let bot = p01[c] as f32 * (1.0 - fx) + p11[c] as f32 * fx;
                    px[c] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
                }
                out.put_pixel(x, y, Rgba(px));
            }
        }
    }
    out
}

/// Composite up to 5 stickers onto a flat 2D weapon skin PNG (or UV atlas canvas).
pub fn composite_weapon_2d(
    base_weapon_png: &Path,
    stickers: &[(StickerSlot, Option<RgbaImage>)],
    out_w: u32,
    out_h: u32,
) -> Result<RgbaImage> {
    let mut canvas = ImageBuffer::from_fn(out_w, out_h, |x, y| {
        // Subtle CS2 neutral studio gradient backdrop
        let t = y as f32 / out_h.max(1) as f32;
        let r = (24.0 + 18.0 * t) as u8;
        let g = (28.0 + 20.0 * t) as u8;
        let b = (34.0 + 24.0 * t) as u8;
        let grid = if x % 48 == 0 || y % 48 == 0 { 4 } else { 0 };
        Rgba([r.saturating_add(grid), g.saturating_add(grid), b.saturating_add(grid), 255])
    });

    let mut base_mask: Option<RgbaImage> = None;
    let mut rx_center = out_w as f32 * 0.50;
    let mut ry_center = out_h as f32 * 0.44;
    let mut rx_span = out_w as f32 * 0.24;
    let mut ry_span = out_h as f32 * 0.08;
    let mut base_sticker_px = (out_h as f32 * 0.16).round().max(28.0);

    if base_weapon_png.exists() {
        let base = image::open(base_weapon_png)?.to_rgba8();
        let scale = (out_w as f32 * 0.90 / base.width() as f32)
            .min(out_h as f32 * 0.86 / base.height() as f32);
        let nw = (base.width() as f32 * scale).max(1.0) as u32;
        let nh = (base.height() as f32 * scale).max(1.0) as u32;
        let resized = imageops::resize(&base, nw, nh, FilterType::Lanczos3);
        let ox = ((out_w as i64 - nw as i64) / 2) as i64;
        let oy = ((out_h as i64 - nh as i64) / 2) as i64;

        // Compute exact opaque weapon silhouette bounding box from alpha channel
        let mut min_x = out_w;
        let mut max_x = 0u32;
        let mut min_y = out_h;
        let mut max_y = 0u32;
        let mut mask = RgbaImage::new(out_w, out_h);
        imageops::overlay(&mut mask, &resized, ox, oy);
        for y in 0..out_h {
            for x in 0..out_w {
                if mask.get_pixel(x, y)[3] > 90 {
                    if x < min_x { min_x = x; }
                    if x > max_x { max_x = x; }
                    if y < min_y { min_y = y; }
                    if y > max_y { max_y = y; }
                }
            }
        }
        if max_x > min_x + 20 && max_y > min_y + 20 {
            let bw = (max_x - min_x) as f32;
            let bh = (max_y - min_y) as f32;
            // Stay inside the valid CS2 receiver / handguard zone (avoid barrel tip & buttpad)
            rx_center = min_x as f32 + bw * 0.52;
            ry_center = min_y as f32 + bh * 0.36;
            rx_span = bw * 0.24;
            ry_span = bh * 0.08;
            base_sticker_px = (bh * 0.28).round().clamp(26.0, 96.0);
        }
        imageops::overlay(&mut canvas, &resized, ox, oy);
        base_mask = Some(mask);
    }

    for (slot, img_opt) in stickers {
        let Some(raw) = img_opt else { continue };
        let target_px = (base_sticker_px * slot.scale.clamp(0.4, 1.8)).round() as u32;
        let scaled = imageops::resize(raw, target_px, target_px, FilterType::Lanczos3);
        let scraped = apply_scrape_mask(&scaled, slot.wear, slot.is_tournament, slot.def_index);
        let rotated = rotate_rgba(&scraped, slot.rotation);

        let cx = rx_center + slot.x_offset.clamp(-1.0, 1.0) * rx_span;
        let cy = ry_center + slot.y_offset.clamp(-1.0, 1.0) * ry_span;
        let ox = (cx - rotated.width() as f32 * 0.5).round() as i64;
        let oy = (cy - rotated.height() as f32 * 0.5).round() as i64;

        // Alpha-clip every sticker pixel against the real weapon silhouette so nothing floats in air!
        if let Some(ref mask) = base_mask {
            for sy in 0..rotated.height() {
                let dy = oy + sy as i64;
                if dy < 0 || dy >= out_h as i64 {
                    continue;
                }
                for sx in 0..rotated.width() {
                    let dx = ox + sx as i64;
                    if dx < 0 || dx >= out_w as i64 {
                        continue;
                    }
                    let mask_a = mask.get_pixel(dx as u32, dy as u32)[3];
                    if mask_a < 64 {
                        continue;
                    }
                    let src_px = rotated.get_pixel(sx, sy);
                    if src_px[3] == 0 {
                        continue;
                    }
                    let a = (src_px[3] as f32 / 255.0) * (mask_a as f32 / 255.0);
                    let dst_px = canvas.get_pixel_mut(dx as u32, dy as u32);
                    for c in 0..3 {
                        dst_px[c] = (src_px[c] as f32 * a + dst_px[c] as f32 * (1.0 - a))
                            .round()
                            .clamp(0.0, 255.0) as u8;
                    }
                }
            }
        } else {
            imageops::overlay(&mut canvas, &rotated, ox, oy);
        }
    }

    Ok(canvas)
}

/// Generate a UV-mapped sticker atlas texture for the 3D weapon preview.
pub fn composite_uv_texture(
    base_skin_png: Option<&Path>,
    stickers: &[(StickerSlot, Option<RgbaImage>)],
    size: u32,
) -> RgbaImage {
    let mut atlas = RgbaImage::from_fn(size, size, |x, y| {
        let g = if (x / 64 + y / 64) % 2 == 0 { 42 } else { 36 };
        Rgba([g, g + 4, g + 9, 255])
    });

    if let Some(p) = base_skin_png {
        if p.exists() {
            if let Ok(img) = image::open(p) {
                let rgb = img.to_rgba8();
                let resized = imageops::resize(&rgb, size, size, FilterType::Triangle);
                imageops::overlay(&mut atlas, &resized, 0, 0);
            }
        }
    }

    // Stamp stickers across the upper receiver UV band
    let span_x = size as f32 * 0.40;
    let span_y = size as f32 * 0.16;
    let cx0 = size as f32 * 0.50;
    let cy0 = size as f32 * 0.45;
    let st_px = (size as f32 * 0.16).round().max(24.0);

    for (slot, img_opt) in stickers {
        let Some(raw) = img_opt else { continue };
        let scaled = imageops::resize(raw, st_px as u32, st_px as u32, FilterType::Lanczos3);
        let scraped = apply_scrape_mask(&scaled, slot.wear, slot.is_tournament, slot.def_index);
        let rotated = rotate_rgba(&scraped, slot.rotation);
        let cx = cx0 + slot.x_offset.clamp(-1.0, 1.0) * span_x;
        let cy = cy0 + slot.y_offset.clamp(-1.0, 1.0) * span_y;
        let ox = (cx - rotated.width() as f32 * 0.5).round() as i64;
        let oy = (cy - rotated.height() as f32 * 0.5).round() as i64;
        imageops::overlay(&mut atlas, &rotated, ox, oy);
    }

    atlas
}

/// Extract the dominant non-transparent RGB color of an image for deterministic color matching.
pub fn dominant_rgb(img: &RgbaImage) -> [f32; 3] {
    let mut sum = [0.0f64; 3];
    let mut weight_sum = 0.0f64;
    let step = (img.width().min(img.height()) / 24).max(1);
    for y in (0..img.height()).step_by(step as usize) {
        for x in (0..img.width()).step_by(step as usize) {
            let p = img.get_pixel(x, y);
            if p[3] < 40 {
                continue;
            }
            let r = p[0] as f64;
            let g = p[1] as f64;
            let b = p[2] as f64;
            let mx = r.max(g).max(b);
            let mn = r.min(g).min(b);
            let sat = if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
            let w = (p[3] as f64 / 255.0) * (0.35 + sat * 1.65);
            sum[0] += r * w;
            sum[1] += g * w;
            sum[2] += b * w;
            weight_sum += w;
        }
    }
    if weight_sum <= 1e-6 {
        return [180.0, 180.0, 180.0];
    }
    [
        (sum[0] / weight_sum) as f32,
        (sum[1] / weight_sum) as f32,
        (sum[2] / weight_sum) as f32,
    ]
}
