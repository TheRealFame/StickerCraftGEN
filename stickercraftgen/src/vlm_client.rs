use crate::crafting::VlmNudge;
use crate::profiles::CraftMode;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize)]
struct IpcRequest<'a> {
    cmd: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    image_path: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<CraftMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    system_prompt: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_prompt: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    state_summary: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    step_index: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcResponse {
    pub ok: bool,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub backend: Option<String>,
    #[serde(default)]
    pub nudge: Option<VlmNudge>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub raw: Option<String>,
}

struct SidecarProc {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

#[derive(Clone)]
pub struct VlmClient {
    inner: Arc<Mutex<Option<SidecarProc>>>,
    binary_path: PathBuf,
    models_dir: PathBuf,
}

impl VlmClient {
    pub fn new(base_dir: &Path) -> Self {
        let exe_name = if cfg!(target_os = "windows") {
            "stickercraftgen-vlm.exe"
        } else {
            "stickercraftgen-vlm"
        };
        // Prefer sibling binary next to current executable, fallback to target/release or target/debug
        let binary_path = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join(exe_name)))
            .filter(|p| p.exists())
            .or_else(|| {
                let r = base_dir.join("target/release").join(exe_name);
                if r.exists() { Some(r) } else { None }
            })
            .or_else(|| {
                let d = base_dir.join("target/debug").join(exe_name);
                if d.exists() { Some(d) } else { None }
            })
            .unwrap_or_else(|| base_dir.join(exe_name));

        let models_dir = base_dir.join("models");
        Self {
            inner: Arc::new(Mutex::new(None)),
            binary_path,
            models_dir,
        }
    }

    pub fn binary_exists(&self) -> bool {
        self.binary_path.exists()
    }

    pub fn ensure_started(&self) -> Result<()> {
        let mut guard = self.inner.lock().unwrap();
        if let Some(ref mut proc) = *guard {
            if let Ok(None) = proc.child.try_wait() {
                return Ok(());
            }
        }
        *guard = None;

        if !self.binary_path.exists() {
            anyhow::bail!(
                "VLM sidecar binary not found at {}",
                self.binary_path.display()
            );
        }

        let mut cmd = Command::new(&self.binary_path);
        cmd.args([
                "serve",
                "--models-dir",
                self.models_dir.to_str().unwrap_or("./models"),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(dir) = self.binary_path.parent() {
            #[cfg(target_os = "linux")]
            cmd.env("LD_LIBRARY_PATH", dir);
        }
        let mut child = cmd
            .spawn()
            .with_context(|| format!("Spawning {}", self.binary_path.display()))?;

        let stdin = child.stdin.take().context("Sidecar stdin missing")?;
        let stdout = BufReader::new(child.stdout.take().context("Sidecar stdout missing")?);
        *guard = Some(SidecarProc {
            child,
            stdin,
            stdout,
        });
        Ok(())
    }

    pub fn restart(&self) -> Result<()> {
        self.stop();
        self.ensure_started()
    }

    pub fn stop(&self) {
        let mut guard = self.inner.lock().unwrap();
        if let Some(mut proc) = guard.take() {
            let _ = proc.child.kill();
            let _ = proc.child.wait();
        }
    }

    fn send_req(&self, req: &IpcRequest<'_>) -> Result<IpcResponse> {
        self.ensure_started()?;
        let mut guard = self.inner.lock().unwrap();
        let proc = guard.as_mut().context("Sidecar not running")?;

        let mut line = serde_json::to_string(req)?;
        line.push('\n');
        proc.stdin.write_all(line.as_bytes())?;
        proc.stdin.flush()?;

        let mut resp_line = String::new();
        let n = proc.stdout.read_line(&mut resp_line)?;
        if n == 0 {
            anyhow::bail!("VLM sidecar closed stdout unexpectedly");
        }
        let resp: IpcResponse = serde_json::from_str(resp_line.trim())
            .with_context(|| format!("Invalid JSON from VLM sidecar: {}", resp_line.trim()))?;
        Ok(resp)
    }

    pub fn status(&self) -> Result<IpcResponse> {
        if !self.binary_exists() {
            return Ok(IpcResponse {
                ok: false,
                status: Some("sidecar_missing".into()),
                model: Some("Qwen3.5-0.8B-Q4_0".into()),
                backend: Some("vulkan".into()),
                nudge: None,
                error: Some(format!("Binary missing: {}", self.binary_path.display())),
                raw: None,
            });
        }
        self.send_req(&IpcRequest {
            cmd: "status",
            image_path: None,
            mode: None,
            system_prompt: None,
            user_prompt: None,
            state_summary: None,
            step_index: None,
        })
    }

    pub fn steer_step(
        &self,
        image_path: &Path,
        mode: CraftMode,
        system_prompt: &str,
        user_prompt: &str,
        state_summary: &str,
        step_index: u32,
    ) -> Result<IpcResponse> {
        self.send_req(&IpcRequest {
            cmd: "steer",
            image_path: Some(image_path.to_str().unwrap_or_default()),
            mode: Some(mode),
            system_prompt: Some(system_prompt),
            user_prompt: Some(user_prompt),
            state_summary: Some(state_summary),
            step_index: Some(step_index),
        })
    }
}

impl Drop for VlmClient {
    fn drop(&mut self) {
        if Arc::strong_count(&self.inner) == 1 {
            self.stop();
        }
    }
}
