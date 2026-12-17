use crate::model_manager::ModelPaths;
use crate::profiles::default_system_prompt;
use crate::protocol::{CraftMode, VlmNudge, STEERING_GBNF};
use anyhow::{Context, Result};
use llama_cpp_4::context::params::LlamaContextParams;
use llama_cpp_4::llama_backend::LlamaBackend;
use llama_cpp_4::llama_batch::LlamaBatch;
use llama_cpp_4::model::params::LlamaModelParams;
use llama_cpp_4::model::{LlamaModel, Special};
use llama_cpp_4::mtmd::{MtmdBitmap, MtmdContext, MtmdContextParams, MtmdInputChunks, MtmdInputText};
use llama_cpp_4::sampling::LlamaSampler;
use std::num::NonZeroU32;
use std::path::Path;

pub struct VlmEngine {
    backend: LlamaBackend,
    model: LlamaModel,
    mtmd: MtmdContext,
    pub model_name: String,
    pub backend_name: String,
}

impl VlmEngine {
    pub fn load(paths: &ModelPaths) -> Result<Self> {
        let mut backend = LlamaBackend::init().context("Initializing llama.cpp backend")?;
        backend.void_logs();
        MtmdContext::void_logs();
        MtmdContext::void_helper_logs();

        let model_params = LlamaModelParams::default().with_n_gpu_layers(99);
        let model = LlamaModel::load_from_file(&backend, &paths.model_gguf, &model_params)
            .with_context(|| format!("Loading model {}", paths.model_gguf.display()))?;

        let mtmd_params = MtmdContextParams::default()
            .use_gpu(true)
            .print_timings(false)
            .n_threads(4)
            .warmup(false)
            .image_min_tokens(64)
            .image_max_tokens(256);

        let mtmd = MtmdContext::init_from_file(&paths.mmproj_gguf, &model, mtmd_params)
            .with_context(|| format!("Loading mmproj {}", paths.mmproj_gguf.display()))?;

        Ok(Self {
            backend,
            model,
            mtmd,
            model_name: paths
                .model_gguf
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Qwen3.5-0.8B-Q4_0.gguf")
                .to_string(),
            backend_name: "vulkan".to_string(),
        })
    }

    pub fn steer(
        &mut self,
        image_path: &Path,
        mode: CraftMode,
        system_prompt: Option<&str>,
        user_prompt: &str,
        state_summary: &str,
        step_index: u32,
    ) -> Result<(VlmNudge, String)> {
        let sys = system_prompt
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| default_system_prompt(mode));

        let marker = MtmdContext::default_marker();
        let prompt = format!(
            "<|im_start|>system\n{sys}\n<|im_end|>\n<|im_start|>user\n{marker}\nMode: {}\nStep: {step_index}\nGoal: {user_prompt}\nCurrent slots: {state_summary}\nInspect the weapon image and output exactly one steering nudge JSON.<|im_end|>\n<|im_start|>assistant\n",
            mode.as_str()
        );

        let ctx_params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(2048))
            .with_n_batch(512);
        let mut ctx = self
            .model
            .new_context(&self.backend, ctx_params)
            .context("Creating llama context")?;

        // Load image via `image` crate and convert to compact RGB for faster VLM vision encoding
        let img = image::open(image_path)
            .with_context(|| format!("Opening image {}", image_path.display()))?
            .resize(512, 512, image::imageops::FilterType::Triangle)
            .to_rgb8();
        let bitmap = MtmdBitmap::from_rgb(img.width(), img.height(), img.as_raw())
            .context("Creating MtmdBitmap from RGB")?;

        let input_text = MtmdInputText::new(&prompt, true, true);
        let mut chunks = MtmdInputChunks::new();
        self.mtmd
            .tokenize(&input_text, &[&bitmap], &mut chunks)
            .context("Tokenizing multimodal prompt")?;

        let mut n_past: i32 = 0;
        self.mtmd
            .eval_chunks(&mut ctx, &chunks, 0, 0, 512, true, &mut n_past)
            .context("Evaluating multimodal chunks")?;

        let grammar = LlamaSampler::try_grammar(&self.model, STEERING_GBNF, "root")
            .context("Compiling GBNF steering grammar")?;
        let temp = match mode {
            CraftMode::Wacky => 0.72,
            CraftMode::Showcase | CraftMode::ColorMatch | CraftMode::Budget => 0.25,
        };
        let sampler = LlamaSampler::chain_simple([
            grammar,
            LlamaSampler::temp(temp),
            LlamaSampler::dist(step_index.wrapping_add(1337)),
        ]);

        let mut batch = LlamaBatch::new(64, 1);
        let mut generated = String::new();
        let max_tokens = 192;

        for i in 0..max_tokens {
            let tok = sampler
                .try_sample(&ctx, -1)
                .map_err(|e| anyhow::anyhow!("grammar/sampling error: {e}"))?;
            if self.model.is_eog_token(tok) {
                break;
            }
            if let Ok(piece) = self.model.token_to_str(tok, Special::Plaintext) {
                generated.push_str(&piece);
                if generated.trim_end().ends_with('}') {
                    // Check if we already have a complete valid JSON object
                    if serde_json::from_str::<VlmNudge>(generated.trim()).is_ok() {
                        break;
                    }
                }
            }

            batch.clear();
            let pos = n_past + i;
            batch.add(tok, pos, &[0], true)?;
            ctx.decode(&mut batch).context("Decoding next token")?;
        }

        let trimmed = generated.trim().to_string();
        let nudge: VlmNudge = serde_json::from_str(&trimmed)
            .with_context(|| format!("VLM output failed JSON parse: {trimmed}"))?;
        nudge
            .validate()
            .map_err(|e| anyhow::anyhow!("VLM nudge validation failed: {e} ({trimmed})"))?;

        Ok((nudge, trimmed))
    }
}
