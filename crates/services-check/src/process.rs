use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tokio::process::{Child, Command};

const START_LIMIT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(25);
const LISTENING: &str = "listening on ";

pub struct Service {
    child: Child,
    log: PathBuf,
    pub url: String,
}

static RUNNING: Mutex<Vec<u32>> = Mutex::new(Vec::new());

fn send_signal(name: &str, process: u32) {
    let _ = std::process::Command::new("kill")
        .args([name, &process.to_string()])
        .status();
}

pub fn stop_all() {
    if let Ok(running) = RUNNING.lock() {
        for process in running.iter() {
            send_signal("-KILL", *process);
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        if let Some(process) = self.child.id() {
            forget(process);
        }
    }
}

fn forget(process: u32) {
    if let Ok(mut running) = RUNNING.lock() {
        running.retain(|known| *known != process);
    }
}

impl Service {
    pub async fn try_start(binary: &Path, log: &Path, environment: &[(&str, String)]) -> Result<Self, String> {
        let output = std::fs::File::create(log).expect("log file");
        let error_log = log.with_extension("errors");
        let errors = std::fs::File::create(&error_log).expect("error log file");
        let mut child = Command::new(binary)
            .env_clear()
            .envs(environment.iter().map(|(name, value)| (*name, value.as_str())))
            .stdout(output)
            .stderr(errors)
            .kill_on_drop(true)
            .spawn()
            .unwrap_or_else(|error| panic!("{}: {error}", binary.display()));
        let process = child.id().expect("service has a process");
        RUNNING.lock().expect("process list").push(process);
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
                let _ = child.kill().await;
                forget(process);
                return Err(std::fs::read_to_string(&error_log).expect("error log is readable"));
            }
            tokio::time::sleep(POLL).await;
        }
    }

    pub fn log(&self) -> String {
        std::fs::read_to_string(&self.log).expect("log is readable")
    }

    pub async fn kill(mut self) {
        let process = self.child.id().expect("service is running");
        self.child.kill().await.expect("service is killed");
        forget(process);
    }

    pub async fn terminate(mut self) -> ExitStatus {
        let process = self.child.id().expect("service is running");
        send_signal("-TERM", process);
        let status = self.child.wait().await.expect("service stops");
        forget(process);
        status
    }
}
