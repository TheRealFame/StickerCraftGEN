use anyhow::{Context, Result};
use hf_hub::api::tokio::ApiBuilder;
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_HF_REPO: &str = "ggml-org/Qwen3.5-0.8B-GGUF";
pub const DEFAULT_MODEL_FILE: &str = "Qwen3.5-0.8B-Q4_0.gguf";
pub const DEFAULT_MMPROJ_FILE: &str = "mmproj-Qwen3.5-0.8B-Q8_0.gguf";

#[derive(Debug, Clone)]
pub struct ModelPaths {
    pub model_gguf: PathBuf,
    pub mmproj_gguf: PathBuf,
}

impl ModelPaths {
    pub fn exists(&self) -> bool {
        self.model_gguf.exists() && self.mmproj_gguf.exists()
    }
}

pub fn expected_model_paths(models_dir: &Path) -> ModelPaths {
    ModelPaths {
        model_gguf: models_dir.join(DEFAULT_MODEL_FILE),
        mmproj_gguf: models_dir.join(DEFAULT_MMPROJ_FILE),
    }
}

/// Auto-download the <= 1B parameter 4-bit quantized VLM GGUF + mmproj.gguf into `./models/` via `hf-hub`.
pub async fn ensure_models(models_dir: &Path) -> Result<ModelPaths> {
    fs::create_dir_all(models_dir)?;
    let target = expected_model_paths(models_dir);
    if target.exists() {
        return Ok(target);
    }

    let api = ApiBuilder::new()
        .with_progress(true)
        .build()
        .context("Initializing hf-hub API client")?;
    let repo = api.model(DEFAULT_HF_REPO.to_string());

    if !target.model_gguf.exists() {
        eprintln!(
            "[stickercraftgen-vlm] Downloading {}/{} -> {}",
            DEFAULT_HF_REPO,
            DEFAULT_MODEL_FILE,
            target.model_gguf.display()
        );
        let cached = repo
            .get(DEFAULT_MODEL_FILE)
            .await
            .with_context(|| format!("Downloading {DEFAULT_MODEL_FILE}"))?;
        copy_or_link(&cached, &target.model_gguf)?;
    }

    if !target.mmproj_gguf.exists() {
        eprintln!(
            "[stickercraftgen-vlm] Downloading {}/{} -> {}",
            DEFAULT_HF_REPO,
            DEFAULT_MMPROJ_FILE,
            target.mmproj_gguf.display()
        );
        let cached = repo
            .get(DEFAULT_MMPROJ_FILE)
            .await
            .with_context(|| format!("Downloading {DEFAULT_MMPROJ_FILE}"))?;
        copy_or_link(&cached, &target.mmproj_gguf)?;
    }

    Ok(target)
}

fn copy_or_link(src: &Path, dst: &Path) -> Result<()> {
    if dst.exists() {
        return Ok(());
    }
    let real_src = fs::canonicalize(src).unwrap_or_else(|_| src.to_path_buf());
    if dst.symlink_metadata().is_ok() {
        let _ = fs::remove_file(dst);
    }
    if fs::hard_link(&real_src, dst).is_ok() {
        return Ok(());
    }
    fs::copy(&real_src, dst)
        .with_context(|| format!("Copying {} to {}", real_src.display(), dst.display()))?;
    Ok(())
}
