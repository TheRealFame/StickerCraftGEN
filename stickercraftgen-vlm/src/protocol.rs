use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CraftMode {
    Showcase,
    ColorMatch,
    Budget,
    Wacky,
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

/// Strict GBNF grammar guaranteeing valid single-step steering nudge JSON:
/// {"slot": 0..4, "action": "left" | "right" | "up" | "down" | "rotate_cw" | "rotate_ccw" | "scrape_more" | "done", "step": "small" | "large", "note": "string"}
pub const STEERING_GBNF: &str = r#"root ::= "{" ws "\"slot\":" ws slot "," ws "\"action\":" ws "\"" action "\"," ws "\"step\":" ws "\"" step "\"," ws "\"note\":" ws "\"" note "\"" ws "}"
ws ::= [ \t]*
slot ::= [0-4]
action ::= "left" | "right" | "up" | "down" | "rotate_cw" | "rotate_ccw" | "scrape_more" | "done"
step ::= "small" | "large"
note ::= [^"\\\x00-\x1f]{1,64}
"#;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VlmNudge {
    pub slot: u8,
    pub action: String,
    pub step: String,
    pub note: String,
}

pub const VALID_ACTIONS: &[&str] = &[
    "left",
    "right",
    "up",
    "down",
    "rotate_cw",
    "rotate_ccw",
    "scrape_more",
    "done",
];

impl VlmNudge {
    pub fn validate(&self) -> Result<(), String> {
        if self.slot > 4 {
            return Err(format!("slot out of range 0..4: {}", self.slot));
        }
        if !VALID_ACTIONS.contains(&self.action.as_str()) {
            return Err(format!("invalid action: {}", self.action));
        }
        if self.step != "small" && self.step != "large" {
            return Err(format!("invalid step: {}", self.step));
        }
        if self.note.trim().is_empty() {
            return Err("note cannot be empty".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct IpcRequest {
    pub cmd: String,
    #[serde(default)]
    pub image_path: Option<String>,
    #[serde(default)]
    pub mode: Option<CraftMode>,
    #[serde(default)]
    pub system_prompt: Option<String>,
    #[serde(default)]
    pub user_prompt: Option<String>,
    #[serde(default)]
    pub state_summary: Option<String>,
    #[serde(default)]
    pub step_index: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct IpcResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nudge: Option<VlmNudge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
}

impl IpcResponse {
    pub fn err(msg: impl Into<String>) -> Self {
        Self {
            ok: false,
            status: Some("error".into()),
            model: None,
            backend: None,
            nudge: None,
            error: Some(msg.into()),
            raw: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nudge_validation() {
        let ok = VlmNudge {
            slot: 2,
            action: "scrape_more".into(),
            step: "small".into(),
            note: "strip tournament banner cleanly".into(),
        };
        assert!(ok.validate().is_ok());

        let bad_slot = VlmNudge { slot: 5, ..ok.clone() };
        assert!(bad_slot.validate().is_err());

        let bad_action = VlmNudge { action: "teleport".into(), ..ok.clone() };
        assert!(bad_action.validate().is_err());

        let bad_step = VlmNudge { step: "huge".into(), ..ok.clone() };
        assert!(bad_step.validate().is_err());
    }
}
