use crate::library::StickerSlot;
use crate::profiles::CraftMode;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VlmNudge {
    pub slot: u8,
    pub action: String,
    pub step: String,
    #[serde(default)]
    pub note: String,
}

/// Generate a CS2 inspect-server `!gen` command string.
/// Format: `!gen <defindex> <paintkit> <seed> <float> <s0> <w0> <s1> <w1> <s2> <w2> <s3> <w3> <s4> <w4>`
pub fn build_gen_command(
    weapon_id: u32,
    paint_index: u32,
    pattern_seed: u32,
    float_val: f32,
    stickers: &[StickerSlot],
) -> String {
    let mut parts = vec![
        "!gen".to_string(),
        weapon_id.to_string(),
        paint_index.to_string(),
        pattern_seed.to_string(),
        format!("{:.4}", float_val.clamp(0.0, 1.0)),
    ];
    for idx in 0..5 {
        if let Some(s) = stickers.iter().find(|s| s.slot == idx) {
            parts.push(s.def_index.to_string());
            parts.push(format!("{:.2}", s.wear.clamp(0.0, 1.0)));
        } else {
            parts.push("0".to_string());
            parts.push("0".to_string());
        }
    }
    parts.join(" ")
}

/// Apply a single VLM steering nudge to a sticker slot with safe receiver bounds.
pub fn apply_nudge(slots: &mut [StickerSlot], nudge: &VlmNudge, mode: CraftMode) {
    let idx = (nudge.slot as usize).min(4);
    let other_xs: Vec<f32> = slots
        .iter()
        .filter(|other| other.slot != idx && other.def_index > 0)
        .map(|other| other.x_offset)
        .collect();
    let Some(s) = slots.iter_mut().find(|s| s.slot == idx) else {
        return;
    };
    let is_large = nudge.step.eq_ignore_ascii_case("large");
    let (dx, dy, drot, dwear) = match mode {
        CraftMode::Wacky => {
            if is_large {
                (0.16, 0.12, 28.0, 0.22)
            } else {
                (0.06, 0.05, 10.0, 0.10)
            }
        }
        _ => {
            if is_large {
                (0.10, 0.06, 12.0, 0.18)
            } else {
                (0.04, 0.025, 4.0, 0.08)
            }
        }
    };

    // Enforce real CS2 valid receiver/handguard placement bounds (no barrel, trigger, mag bottom, or empty air)
    let (x_min, x_max, y_min, y_max) = (-0.82f32, 0.82f32, -0.45f32, 0.45f32);

    match nudge.action.as_str() {
        "left" => {
            let next_x = (s.x_offset - dx).clamp(x_min, x_max);
            if matches!(mode, CraftMode::Wacky) || other_xs.iter().all(|ox| (next_x - *ox).abs() >= 0.24) {
                s.x_offset = next_x;
            }
        }
        "right" => {
            let next_x = (s.x_offset + dx).clamp(x_min, x_max);
            if matches!(mode, CraftMode::Wacky) || other_xs.iter().all(|ox| (next_x - *ox).abs() >= 0.24) {
                s.x_offset = next_x;
            }
        }
        "up" => s.y_offset = (s.y_offset - dy).clamp(y_min, y_max),
        "down" => s.y_offset = (s.y_offset + dy).clamp(y_min, y_max),
        "rotate_cw" => {
            s.rotation += drot;
            if s.rotation > 180.0 {
                s.rotation -= 360.0;
            }
        }
        "rotate_ccw" => {
            s.rotation -= drot;
            if s.rotation < -180.0 {
                s.rotation += 360.0;
            }
        }
        "scrape_more" => {
            let max_w = if matches!(mode, CraftMode::Wacky) { 0.95 } else { 0.85 };
            s.wear = (s.wear + dwear).clamp(0.0, max_w);
        }
        _ => {}
    }
}

/// Compute initial receiver-safe starting coordinates based on craft mode.
pub fn initial_layout_for_mode(slot_idx: usize, mode: CraftMode, is_tournament: bool) -> (f32, f32, f32, f32) {
    match mode {
        CraftMode::Wacky => {
            // Community "Cursed Face / Meme Cluster": tight overlapping receiver cluster with chaotic tilts
            let xs = [-0.22, -0.06, 0.08, 0.22, 0.02];
            let ys = [-0.08, 0.10, -0.10, 0.08, 0.00];
            let rots = [-24.0, 32.0, -48.0, 18.0, 165.0];
            let wears = [0.0, 0.18, 0.0, 0.32, 0.0];
            let i = slot_idx.min(4);
            (xs[i], ys[i], rots[i], wears[i])
        }
        CraftMode::Showcase => {
            // Community "Clean Set": crisp symmetrical receiver lineup at 100% condition
            let xs = [-0.68, -0.34, 0.0, 0.34, 0.68];
            (xs[slot_idx.min(4)], 0.0, 0.0, 0.0)
        }
        CraftMode::ColorMatch => {
            // Community "5x Color Gradient": evenly spaced receiver flow at 100% condition
            let xs = [-0.68, -0.34, 0.0, 0.34, 0.68];
            (xs[slot_idx.min(4)], 0.0, 0.0, 0.0)
        }
        CraftMode::Budget => {
            // Community "Budget Craft": evenly spaced receiver lineup at 100% condition
            let xs = [-0.68, -0.34, 0.0, 0.34, 0.68];
            let _ = is_tournament;
            (xs[slot_idx.min(4)], 0.0, 0.0, 0.0)
        }
    }
}

/// Euclidean color distance between two RGB triples.
pub fn color_distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dr = a[0] - b[0];
    let dg = a[1] - b[1];
    let db = a[2] - b[2];
    (dr * dr + dg * dg + db * db).sqrt()
}

/// Score a sticker name deterministically against user prompt & mode.
pub fn score_sticker_for_prompt(
    name: &str,
    prompt_lower: &str,
    mode: CraftMode,
    is_tournament: bool,
    rgb_dist: f32,
) -> f32 {
    let n = name.to_lowercase();
    let mut score = 0.0f32;
    let is_expensive = n.contains("katowice 2014")
        || n.contains("katowice 2015")
        || n.contains("dreamhack 2014")
        || n.contains("cologne 2014")
        || n.contains("(gold)")
        || n.contains("(foil)")
        || n.contains("howling dawn")
        || n.contains("crown (foil)");
    let is_clean_major = n.contains("stockholm 2021")
        || n.contains("antwerp 2022")
        || n.contains("paris 2023")
        || n.contains("copenhagen 2024")
        || n.contains("shanghai 2024")
        || n.contains("katowice 2019");

    // Keyword token overlap from prompt (skip generic filler words)
    let stop = ["make", "random", "sticker", "craft", "some", "good", "nice", "with", "that", "this", "for", "and", "the"];
    for tok in prompt_lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 3 && !stop.contains(t))
    {
        if n.contains(tok) {
            score += 42.0;
        }
    }

    match mode {
        CraftMode::ColorMatch => {
            // Pure color harmony first — NO blind bonus for Gold/Foil/Kato!
            score += (320.0 - rgb_dist.min(320.0)) * 0.42;
            if n.contains("holo") || n.contains("glitter") {
                score += 6.0;
            }
        }
        CraftMode::Showcase => {
            // Cohesive team/tournament sets (Stockholm/Antwerp/Paris/Copenhagen/Shanghai/Kato19 Holos)
            score += (280.0 - rgb_dist.min(280.0)) * 0.25;
            if is_tournament {
                score += 18.0;
            }
            if is_clean_major {
                score += 16.0;
            }
            if n.contains("(holo)") || n.contains("(glitter)") {
                score += 10.0;
            }
        }
        CraftMode::Budget => {
            // Penalize overpriced Kato 2014/2015, Gold, Foil; reward cheap modern Glitters/Papers!
            score += (320.0 - rgb_dist.min(320.0)) * 0.36;
            if is_expensive {
                score -= 110.0;
            }
            if is_clean_major && !n.contains("(gold)") && !n.contains("(foil)") {
                score += 14.0;
            }
            if !is_tournament || n.contains("(glitter)") {
                score += 10.0;
            }
        }
        CraftMode::Wacky => {
            let meme_words = [
                "banana", "chicken", "frog", "cat", "dog", "eye", "face", "teeth", "smile",
                "clown", "skull", "alien", "duck", "crab", "fish", "brain", "poop", "boom",
                "surf", "taco", "pizza", "goblin", "monster", "baby", "panic", "derp", "sus",
                "bomb", "fire", "hot", "egg", "silly", "happy", "angry", "evil", "witch",
                "chompers", "blinky", "ouchie", "bolt", "cheese", "googly", "lick", "tongue",
                "mustache", "glasses", "kiss",
            ];
            for w in meme_words {
                if n.contains(w) {
                    score += 28.0;
                }
            }
            score += (rgb_dist.min(220.0)) * 0.08;
        }
    }

    score
}
