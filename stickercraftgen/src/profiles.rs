use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CraftMode {
    #[serde(alias = "SHOWCASE")]
    Showcase,
    ColorMatch,
    Budget,
    Wacky,
}

impl Default for CraftMode {
    fn default() -> Self {
        Self::ColorMatch
    }
}

impl CraftMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            CraftMode::Showcase => "SHOWCASE",
            CraftMode::ColorMatch => "COLOR_MATCH",
            CraftMode::Budget => "BUDGET",
            CraftMode::Wacky => "WACKY",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModeProfile {
    pub mode: CraftMode,
    pub label: String,
    pub description: String,
    pub system_prompt: String,
    pub color_harmony_weight: f32,
    pub symmetry_weight: f32,
    pub chaos_weight: f32,
    pub scrape_target_min: f32,
    pub scrape_target_max: f32,
    pub allow_overlap: bool,
}

pub fn default_showcase_profile() -> ModeProfile {
    ModeProfile {
        mode: CraftMode::Showcase,
        label: "CLEAN SET".into(),
        description: "Cohesive 4x/5x matching-team or matching-tournament lineup aligned cleanly along the receiver.".into(),
        system_prompt: r#"You are a CS2 CLEAN SET sticker-craft steering assistant.
Goal: cohesive matching-team / matching-tournament lineup aligned symmetrically along the receiver.
RULES:
- Keep slots 0..4 evenly spaced along the flat receiver rail with zero overlap.
- Prefer keeping the cohesive set intact—nudge with "small" steps for crisp horizontal symmetry.
- Only use "scrape_more" when a tournament banner/border distracts from the logo.
- Output "done" once the lineup looks clean and balanced.
Respond with EXACTLY ONE JSON object:
{"slot": 0..4, "action": "left|right|up|down|rotate_cw|rotate_ccw|scrape_more|done", "step": "small|large", "note": "short reason"}"#.into(),
        color_harmony_weight: 0.75,
        symmetry_weight: 1.0,
        chaos_weight: 0.0,
        scrape_target_min: 0.0,
        scrape_target_max: 0.78,
        allow_overlap: false,
    }
}

pub fn default_color_match_profile() -> ModeProfile {
    ModeProfile {
        mode: CraftMode::ColorMatch,
        label: "COLOR MATCH".into(),
        description: "True hue harmony: matches each sticker's real dominant RGB color to the active weapon skin.".into(),
        system_prompt: r#"You are a CS2 COLOR MATCH sticker-craft steering assistant.
Goal: harmonize sticker colors cleanly with the active weapon finish and keep balanced alignment.
RULES:
- Keep stickers evenly spaced along the receiver so they complement the skin's artwork without covering focal details.
- Use "small" step nudges to align slots horizontally along the rail.
- Only use "scrape_more" if removing a dark border reveals better color match.
- Output "done" once the color flow and spacing look cohesive.
Respond with EXACTLY ONE JSON object:
{"slot": 0..4, "action": "left|right|up|down|rotate_cw|rotate_ccw|scrape_more|done", "step": "small|large", "note": "short reason"}"#.into(),
        color_harmony_weight: 1.0,
        symmetry_weight: 0.9,
        chaos_weight: 0.0,
        scrape_target_min: 0.0,
        scrape_target_max: 0.55,
        allow_overlap: false,
    }
}

pub fn default_budget_profile() -> ModeProfile {
    ModeProfile {
        mode: CraftMode::Budget,
        label: "BUDGET".into(),
        description: "Affordable paper & glitter crafts (skips overpriced Katowice 2014 / Gold / Foil stickers) while still matching the skin.".into(),
        system_prompt: r#"You are a CS2 BUDGET sticker-craft steering assistant.
Goal: sharp, tasteful, affordable build using clean paper/glitter stickers that match the skin finish.
RULES:
- Keep slots cleanly aligned along the receiver with even spacing.
- Prefer keeping affordable stickers crisp at low wear unless a border needs light cleanup.
- Use "small" step nudges to keep the build looking intentional and streamer-clean on a budget.
- Output "done" once aligned.
Respond with EXACTLY ONE JSON object:
{"slot": 0..4, "action": "left|right|up|down|rotate_cw|rotate_ccw|scrape_more|done", "step": "small|large", "note": "short reason"}"#.into(),
        color_harmony_weight: 0.9,
        symmetry_weight: 0.9,
        chaos_weight: 0.0,
        scrape_target_min: 0.0,
        scrape_target_max: 0.4,
        allow_overlap: false,
    }
}

pub fn default_wacky_profile() -> ModeProfile {
    ModeProfile {
        mode: CraftMode::Wacky,
        label: "WACKY".into(),
        description: "Cursed & unhinged overlapping meme crafts with exaggerated angles and goofy mashups.".into(),
        system_prompt: r#"You are a CS2 WACKY cursed sticker-craft steering assistant.
Goal: absurd, funny, unhinged overlapping mashup craft.
RULES:
- Deliberately overlap stickers into cursed faces, monsters, or chaotic clusters.
- Use exaggerated rotation angles (rotate_cw / rotate_ccw) for goofy silhouettes.
- Weird partial scrapes (scrape_more) are encouraged to blend shapes together.
- Do NOT arrange stickers in a neat boring horizontal row.
- Output "done" when the cursed craft looks hilariously complete.
Respond with EXACTLY ONE JSON object:
{"slot": 0..4, "action": "left|right|up|down|rotate_cw|rotate_ccw|scrape_more|done", "step": "small|large", "note": "short funny reason"}"#.into(),
        color_harmony_weight: 0.1,
        symmetry_weight: 0.0,
        chaos_weight: 1.0,
        scrape_target_min: 0.15,
        scrape_target_max: 0.85,
        allow_overlap: true,
    }
}

pub fn default_profile(mode: CraftMode) -> ModeProfile {
    match mode {
        CraftMode::Showcase => default_showcase_profile(),
        CraftMode::ColorMatch => default_color_match_profile(),
        CraftMode::Budget => default_budget_profile(),
        CraftMode::Wacky => default_wacky_profile(),
    }
}
