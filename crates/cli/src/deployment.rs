use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use client::context::{PoolContext, StellarAddress};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use crate::amount;

const MAXIMUM_DECIMALS: u32 = 18;
const MAXIMUM_CODE: usize = 32;

pub const TESTNET_PASSPHRASE: &str = "Test SDF Network ; September 2015";

#[derive(Debug, Clone, Deserialize)]
pub struct Asset {
    pub id: u32,
    pub code: String,
    pub contract: String,
    pub decimals: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Deployment {
    pub network_passphrase: String,
    pub rpc_url: String,
    pub pool: String,
    pub verifier: String,
    pub adapter: String,
    pub deployed_ledger: u32,
    pub assets: Vec<Asset>,
}

impl Deployment {
    pub fn read(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        let deployment: Self =
            serde_json::from_str(&text).with_context(|| format!("{} is not a deployment", path.display()))?;
        ensure!(
            deployment.network_passphrase == TESTNET_PASSPHRASE,
            "this prototype only runs on testnet"
        );
        for asset in &deployment.assets {
            ensure!(
                asset.decimals <= MAXIMUM_DECIMALS,
                "asset {} has too many decimals",
                asset.id
            );
            let is_plain = asset.code.bytes().all(|byte| byte.is_ascii_alphanumeric());
            ensure!(
                is_plain && (1..=MAXIMUM_CODE).contains(&asset.code.len()),
                "asset {} has an unusable code",
                asset.id
            );
        }
        Ok(deployment)
    }

    pub fn context(&self) -> Result<PoolContext> {
        Ok(PoolContext {
            network: Sha256::digest(self.network_passphrase.as_bytes()).into(),
            pool: StellarAddress::parse_contract(&self.pool).context("pool address")?,
            verifier: StellarAddress::parse_contract(&self.verifier).context("verifier address")?,
        })
    }

    pub fn asset(&self, name: &str) -> Result<&Asset> {
        let mut found = self
            .assets
            .iter()
            .filter(|asset| asset.code.eq_ignore_ascii_case(name) || asset.id.to_string() == name);
        match (found.next(), found.next()) {
            (Some(asset), None) => Ok(asset),
            (Some(_), Some(_)) => bail!("asset {name} is ambiguous, use its number"),
            (None, _) => {
                let known: Vec<_> = self.assets.iter().map(|asset| asset.code.as_str()).collect();
                bail!("asset {name} is not listed, choose one of {}", known.join(", "))
            }
        }
    }

    pub fn contract(&self, id: u32) -> Result<&str> {
        let listed = self.assets.iter().find(|asset| asset.id == id);
        Ok(&listed.context("the asset is not listed")?.contract)
    }

    pub fn describe(&self, id: u32, units: u128) -> String {
        match self.assets.iter().find(|asset| asset.id == id) {
            Some(asset) => format!("{} {}", amount::format(units, asset.decimals), asset.code),
            None => format!("{units} units of asset {id}"),
        }
    }
}
