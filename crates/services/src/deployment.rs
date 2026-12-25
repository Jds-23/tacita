use core::fmt;
use std::path::Path;

use client::context::{PoolContext, StellarAddress};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

pub const TESTNET_PASSPHRASE: &str = "Test SDF Network ; September 2015";

#[derive(Debug, Clone, Deserialize)]
pub struct Asset {
    pub id: u32,
    pub code: String,
    pub issuer: Option<String>,
    pub contract: String,
    pub decimals: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Deployment {
    pub network_passphrase: String,
    pub rpc_url: String,
    #[serde(default)]
    pub rpc_urls: Vec<String>,
    pub pool: String,
    pub deployed_ledger: u32,
    pub verifier: String,
    pub adapter: String,
    pub assets: Vec<Asset>,
}

#[derive(Debug)]
pub enum DeploymentError {
    Unreadable(std::io::Error),
    Malformed(serde_json::Error),
    NotTestnet,
    Address,
}

impl fmt::Display for DeploymentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(error) => write!(formatter, "cannot read the deployment: {error}"),
            Self::Malformed(error) => write!(formatter, "malformed deployment: {error}"),
            Self::NotTestnet => formatter.write_str("only testnet is supported"),
            Self::Address => formatter.write_str("deployment has an invalid address"),
        }
    }
}

impl std::error::Error for DeploymentError {}

impl Deployment {
    pub fn load(path: &Path) -> Result<Self, DeploymentError> {
        let text = std::fs::read_to_string(path).map_err(DeploymentError::Unreadable)?;
        let deployment: Self = serde_json::from_str(&text).map_err(DeploymentError::Malformed)?;
        if deployment.network_passphrase != TESTNET_PASSPHRASE {
            return Err(DeploymentError::NotTestnet);
        }
        Ok(deployment)
    }

    pub fn rpc_servers(&self, replacement: Option<&str>) -> Vec<String> {
        match replacement {
            Some(urls) => urls.split_whitespace().map(str::to_owned).collect(),
            None if self.rpc_urls.is_empty() => vec![self.rpc_url.clone()],
            None => self.rpc_urls.clone(),
        }
    }

    pub fn network(&self) -> [u8; 32] {
        Sha256::digest(self.network_passphrase.as_bytes()).into()
    }

    pub fn context(&self) -> Result<PoolContext, DeploymentError> {
        let parse = |text: &str| StellarAddress::parse_contract(text).map_err(|_| DeploymentError::Address);
        Ok(PoolContext {
            network: self.network(),
            pool: parse(&self.pool)?,
            verifier: parse(&self.verifier)?,
        })
    }

    pub fn asset(&self, id: u32) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.id == id)
    }
}
