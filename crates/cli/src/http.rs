use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use api::{ErrorBody, ErrorCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use ureq::Agent;

const TIMEOUT: Duration = Duration::from_secs(60);
const RESPONSE_LIMIT: u64 = 32 * 1024 * 1024;
const LOCAL_PREFIXES: [&str; 2] = ["http://127.0.0.1:", "http://localhost:"];

#[derive(Debug)]
pub struct Refused(pub ErrorCode);

impl std::fmt::Display for Refused {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "the service refused the request: {:?}", self.0)
    }
}

impl std::error::Error for Refused {}

pub struct Http {
    agent: Agent,
    base: String,
}

impl Http {
    pub fn new(base: &str) -> Result<Self> {
        let is_local = LOCAL_PREFIXES.iter().any(|prefix| base.starts_with(prefix));
        ensure!(is_local || base.starts_with("https://"), "{base} must use https");
        let agent = Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .max_redirects(0)
            .user_agent("pqswap")
            .build()
            .into();
        Ok(Self {
            agent,
            base: base.trim_end_matches('/').to_owned(),
        })
    }

    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!("{}{path}", self.base);
        let response = self
            .agent
            .get(&url)
            .call()
            .with_context(|| format!("cannot reach {url}"))?;
        decode(&url, response)
    }

    pub fn post<B: Serialize, T: DeserializeOwned>(&self, path: &str, body: &B) -> Result<T> {
        let url = format!("{}{path}", self.base);
        let response = self
            .agent
            .post(&url)
            .header("content-type", "application/json")
            .send(serde_json::to_vec(body)?.as_slice())
            .with_context(|| format!("cannot reach {url}"))?;
        decode(&url, response)
    }
}

fn decode<T: DeserializeOwned>(url: &str, mut response: ureq::http::Response<ureq::Body>) -> Result<T> {
    let status = response.status();
    let bytes = response.body_mut().with_config().limit(RESPONSE_LIMIT).read_to_vec()?;
    if !status.is_success() {
        match serde_json::from_slice::<ErrorBody>(&bytes) {
            Ok(body) => return Err(Refused(body.error).into()),
            Err(_) => bail!("{url} answered {status}"),
        }
    }
    serde_json::from_slice(&bytes).with_context(|| format!("{url} sent a malformed answer"))
}
