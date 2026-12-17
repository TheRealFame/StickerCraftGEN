mod engine;
mod model_manager;
mod profiles;
mod protocol;

use anyhow::Result;
use clap::{Parser, Subcommand};
use engine::VlmEngine;
use model_manager::{ensure_models, expected_model_paths, DEFAULT_MODEL_FILE};
use protocol::{CraftMode, IpcRequest, IpcResponse};
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "stickercraftgen-vlm", about = "Sub-1B Vulkan VLM sidecar for StickerCraftGEN")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Run JSON-lines IPC server over stdin/stdout
    Serve {
        #[arg(long, default_value = "./models")]
        models_dir: PathBuf,
    },
    /// Download Qwen3.5-0.8B-Q4_0 + mmproj into models_dir
    Download {
        #[arg(long, default_value = "./models")]
        models_dir: PathBuf,
    },
    /// Single-shot test inference against an image render
    Steer {
        #[arg(long)]
        image: PathBuf,
        #[arg(long, default_value = "SHOWCASE")]
        mode: String,
        #[arg(long, default_value = "clean aligned craft")]
        prompt: String,
        #[arg(long, default_value = "")]
        state: String,
        #[arg(long, default_value_t = 0)]
        step: u32,
        #[arg(long, default_value = "./models")]
        models_dir: PathBuf,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Download { models_dir } => {
            let paths = ensure_models(&models_dir).await?;
            println!(
                "{}",
                serde_json::to_string(&serde_json::json!({
                    "ok": true,
                    "model_gguf": paths.model_gguf,
                    "mmproj_gguf": paths.mmproj_gguf
                }))?
            );
        }
        Commands::Steer {
            image,
            mode,
            prompt,
            state,
            step,
            models_dir,
        } => {
            let craft_mode = if mode.eq_ignore_ascii_case("wacky") {
                CraftMode::Wacky
            } else {
                CraftMode::Showcase
            };
            let paths = ensure_models(&models_dir).await?;
            let mut engine = VlmEngine::load(&paths)?;
            let (nudge, raw) = engine.steer(&image, craft_mode, None, &prompt, &state, step)?;
            println!(
                "{}",
                serde_json::to_string(&IpcResponse {
                    ok: true,
                    status: Some("ok".into()),
                    model: Some(engine.model_name),
                    backend: Some(engine.backend_name),
                    nudge: Some(nudge),
                    error: None,
                    raw: Some(raw),
                })?
            );
        }
        Commands::Serve { models_dir } => {
            let mut engine: Option<VlmEngine> = None;
            let stdin = io::stdin();
            let mut stdout = io::stdout();

            for line in stdin.lock().lines() {
                let line = match line {
                    Ok(l) => l,
                    Err(_) => break,
                };
                if line.trim().is_empty() {
                    continue;
                }

                let req: IpcRequest = match serde_json::from_str(&line) {
                    Ok(r) => r,
                    Err(e) => {
                        let resp = IpcResponse::err(format!("invalid request json: {e}"));
                        writeln!(stdout, "{}", serde_json::to_string(&resp)?)?;
                        stdout.flush()?;
                        continue;
                    }
                };

                let resp = match req.cmd.as_str() {
                    "status" => {
                        let paths = expected_model_paths(&models_dir);
                        IpcResponse {
                            ok: true,
                            status: Some(if engine.is_some() {
                                "loaded".into()
                            } else if paths.exists() {
                                "model_cached".into()
                            } else {
                                "ready_to_download".into()
                            }),
                            model: Some(DEFAULT_MODEL_FILE.into()),
                            backend: Some("vulkan".into()),
                            nudge: None,
                            error: None,
                            raw: None,
                        }
                    }
                    "steer" => {
                        if engine.is_none() {
                            match ensure_models(&models_dir).await {
                                Ok(paths) => match VlmEngine::load(&paths) {
                                    Ok(eng) => engine = Some(eng),
                                    Err(e) => {
                                        let r = IpcResponse::err(format!("model load failed: {e}"));
                                        writeln!(stdout, "{}", serde_json::to_string(&r)?)?;
                                        stdout.flush()?;
                                        continue;
                                    }
                                },
                                Err(e) => {
                                    let r = IpcResponse::err(format!("model download failed: {e}"));
                                    writeln!(stdout, "{}", serde_json::to_string(&r)?)?;
                                    stdout.flush()?;
                                    continue;
                                }
                            }
                        }

                        let img_path = match req.image_path.as_deref() {
                            Some(p) => PathBuf::from(p),
                            None => {
                                let r = IpcResponse::err("missing image_path");
                                writeln!(stdout, "{}", serde_json::to_string(&r)?)?;
                                stdout.flush()?;
                                continue;
                            }
                        };
                        let mode = req.mode.unwrap_or(CraftMode::Showcase);
                        let eng = engine.as_mut().unwrap();
                        match eng.steer(
                            &img_path,
                            mode,
                            req.system_prompt.as_deref(),
                            req.user_prompt.as_deref().unwrap_or(""),
                            req.state_summary.as_deref().unwrap_or(""),
                            req.step_index.unwrap_or(0),
                        ) {
                            Ok((nudge, raw)) => IpcResponse {
                                ok: true,
                                status: Some("ok".into()),
                                model: Some(eng.model_name.clone()),
                                backend: Some(eng.backend_name.clone()),
                                nudge: Some(nudge),
                                error: None,
                                raw: Some(raw),
                            },
                            Err(e) => IpcResponse::err(format!("steer failed: {e}")),
                        }
                    }
                    "quit" => {
                        break;
                    }
                    other => IpcResponse::err(format!("unknown cmd: {other}")),
                };

                writeln!(stdout, "{}", serde_json::to_string(&resp)?)?;
                stdout.flush()?;
            }
        }
    }

    Ok(())
}
