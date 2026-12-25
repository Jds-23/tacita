use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};

const START_LIMIT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(25);
const LISTENING: &str = "listening on ";

pub struct Service {
    child: Child,
    log: PathBuf,
    pub url: String,
}

impl Service {
    pub async fn start(binary: &Path, log: &Path, environment: &[(&str, String)]) -> Self {
        Self::try_start(binary, log, environment)
            .await
            .unwrap_or_else(|text| panic!("{} did not start: {text}", binary.display()))
    }

    pub async fn try_start(binary: &Path, log: &Path, environment: &[(&str, String)]) -> Result<Self, String> {
        let output = std::fs::File::create(log).expect("log file");
        let mut child = Command::new(binary)
            .env_clear()
            .envs(environment.iter().map(|(name, value)| (*name, value.as_str())))
            .stdout(output)
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .expect("service binary runs");
        let started = Instant::now();
        loop {
            let text = std::fs::read_to_string(log).expect("log is readable");
            if let Some(address) = text.split_once(LISTENING).and_then(|(_, rest)| rest.split_once('\n')) {
                return Ok(Self {
                    child,
                    log: log.to_owned(),
                    url: format!("http://{}", address.0),
                });
            }
            if child.try_wait().expect("child status").is_some() || started.elapsed() > START_LIMIT {
                let mut errors = String::new();
                if let Some(mut stream) = child.stderr.take() {
                    let _ = child.start_kill();
                    let _ = stream.read_to_string(&mut errors).await;
                }
                return Err(errors);
            }
            tokio::time::sleep(POLL).await;
        }
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(&self.log).expect("log is readable")
    }

    pub fn id(&self) -> u32 {
        self.child.id().expect("service is running")
    }

    pub async fn kill(mut self) {
        self.child.kill().await.expect("service is killed");
    }
}
