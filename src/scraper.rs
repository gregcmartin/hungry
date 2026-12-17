use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

pub struct ScraperClient {
    inner: Mutex<ProcessState>,
    scraper_dir: PathBuf,
    headless: bool,
    python: Option<String>,
}

#[derive(Default)]
struct ProcessState {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    stdout: Option<BufReader<ChildStdout>>,
    next_id: u64,
}

impl ScraperClient {
    pub fn new(scraper_dir: PathBuf, headless: bool, python: Option<String>) -> Arc<Self> {
        // Resolve relative paths up front: the sidecar is launched with
        // `current_dir(scraper_dir)`, so a relative interpreter path would
        // otherwise be resolved against the wrong directory.
        let scraper_dir = if scraper_dir.is_absolute() {
            scraper_dir
        } else {
            std::fs::canonicalize(&scraper_dir).unwrap_or(scraper_dir)
        };
        Arc::new(Self {
            inner: Mutex::new(ProcessState::default()),
            scraper_dir,
            headless,
            python,
        })
    }

    pub async fn call(&self, action: &str, params: Value) -> Result<Value> {
        let timeout = match action {
            "ping" => Duration::from_secs(90),
            "uber_eats_search" | "uber_eats_menu" | "reviews" | "actual_price" | "start_order" => {
                Duration::from_secs(300)
            }
            "login" => Duration::from_secs(420),
            "login_start" => Duration::from_secs(120),
            "login_status" => Duration::from_secs(90),
            "login_cancel" => Duration::from_secs(30),
            "order_status" => Duration::from_secs(60),
            _ => Duration::from_secs(180),
        };
        let mut state = self.inner.lock().await;
        if state.child.is_none() {
            self.spawn(&mut state)?;
        }
        state.next_id += 1;
        let id = state.next_id;
        let request = json!({ "id": id, "action": action, "params": params });
        let read_result = tokio::time::timeout(timeout, async {
            {
                let stdin = state
                    .stdin
                    .as_mut()
                    .ok_or_else(|| anyhow!("scraper stdin is closed"))?;
                let line = serde_json::to_string(&request)?;
                stdin.write_all(line.as_bytes()).await?;
                stdin.write_all(b"\n").await?;
                stdin.flush().await?;
            }
            let stdout = state
                .stdout
                .as_mut()
                .ok_or_else(|| anyhow!("scraper stdout is closed"))?;
            let mut line = String::new();
            loop {
                line.clear();
                let bytes = stdout.read_line(&mut line).await?;
                if bytes == 0 {
                    bail!("scraper process exited unexpectedly");
                }
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let response: Value = match serde_json::from_str(trimmed) {
                    Ok(value) => value,
                    Err(_) => continue,
                };
                if response.get("id").and_then(Value::as_u64) != Some(id) {
                    continue;
                }
                if response.get("ok").and_then(Value::as_bool) == Some(false) {
                    let message = response
                        .get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown scraper error");
                    bail!("{message}");
                }
                return Ok(response.get("data").cloned().unwrap_or(Value::Null));
            }
        })
        .await;

        match read_result {
            Ok(Ok(data)) => Ok(data),
            Ok(Err(error)) => {
                self.reset(&mut state).await;
                Err(error.context(format!("scraper action '{action}' failed")))
            }
            Err(_) => {
                self.reset(&mut state).await;
                Err(anyhow!(
                    "scraper action '{action}' timed out after {}s",
                    timeout.as_secs()
                ))
            }
        }
    }

    fn spawn(&self, state: &mut ProcessState) -> Result<()> {
        let dir = &self.scraper_dir;
        if !dir.exists() {
            bail!(
                "scraper directory '{}' not found (set HUNGRY_SCRAPER_DIR)",
                dir.display()
            );
        }
        let log_path = dir.join(".hungry-scraper.log");
        let stderr = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .map(Stdio::from)
            .unwrap_or_else(|_| Stdio::null());

        let mut command = if let Some(python) = self.python.clone() {
            let mut cmd = Command::new(python);
            cmd.args(["-m", "hungry_scraper"]);
            cmd
        } else if let Some(venv_python) = venv_python_path(dir) {
            let mut cmd = Command::new(venv_python);
            cmd.args(["-m", "hungry_scraper"]);
            cmd
        } else {
            let mut cmd = Command::new("uv");
            cmd.args([
                "run",
                "--quiet",
                "--project",
                ".",
                "python",
                "-m",
                "hungry_scraper",
            ]);
            cmd
        };
        command
            .arg("--headless")
            .arg(if self.headless { "1" } else { "0" });
        command
            .current_dir(dir)
            .env("HUNGRY_HEADLESS", if self.headless { "1" } else { "0" })
            .env("PYTHONUNBUFFERED", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr);

        let mut child = command
            .spawn()
            .with_context(|| format!("failed to start scraper sidecar in {}", dir.display()))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow!("scraper stdin missing"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow!("scraper stdout missing"))?;
        state.child = Some(child);
        state.stdin = Some(stdin);
        state.stdout = Some(BufReader::new(stdout));
        Ok(())
    }

    async fn reset(&self, state: &mut ProcessState) {
        // Closing stdin sends EOF, so the Python sidecar exits its loop and
        // closes the Camoucat browser cleanly before we resort to killing it.
        state.stdin = None;
        state.stdout = None;
        if let Some(mut child) = state.child.take() {
            match tokio::time::timeout(Duration::from_secs(8), child.wait()).await {
                Ok(_) => {}
                Err(_) => {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                }
            }
        }
    }

    pub async fn shutdown(&self) {
        let mut state = self.inner.lock().await;
        self.reset(&mut state).await;
    }
}

fn venv_python_path(dir: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    let candidates = [dir.join(".venv").join("Scripts").join("python.exe")];
    #[cfg(not(windows))]
    let candidates = [dir.join(".venv").join("bin").join("python")];
    candidates.into_iter().find(|path| path.exists())
}
