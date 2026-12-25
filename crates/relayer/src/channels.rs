use core::fmt;
use std::sync::Mutex;

use services::account::Account;
use services::call::BuildError;
use services::network::{Acceptance, Finality, follow, read_accounts, send};
use services::rpc::{Rpc, RpcError};
use services::transaction::{Body, LIFETIME_SECONDS, build, muxed, now, sign};
use services::xdr::{
    AlphaNum4, AlphaNum12, Asset, AssetCode4, AssetCode12, ChangeTrustAsset, ChangeTrustOp, CreateAccountOp, LedgerKey,
    LedgerKeyTrustLine, Operation, OperationBody, PaymentOp, ScAddress, TrustLineAsset,
};
use tokio::sync::{Semaphore, SemaphorePermit};

use crate::policy::Policy;

const SHORT_CODE_BYTES: usize = 4;
const LONG_CODE_BYTES: usize = 12;

#[derive(Debug)]
pub enum FundingError {
    Rpc(RpcError),
    Build(BuildError),
    RelayerMissing,
    AssetCode,
    Refused(&'static str),
}

impl fmt::Display for FundingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rpc(error) => error.fmt(formatter),
            Self::Build(error) => error.fmt(formatter),
            Self::RelayerMissing => formatter.write_str("relayer account does not exist, fund it first"),
            Self::AssetCode => formatter.write_str("deployment has an invalid asset code"),
            Self::Refused(reason) => write!(formatter, "account setup was refused: {reason}"),
        }
    }
}

impl std::error::Error for FundingError {}

impl From<RpcError> for FundingError {
    fn from(error: RpcError) -> Self {
        Self::Rpc(error)
    }
}

impl From<BuildError> for FundingError {
    fn from(error: BuildError) -> Self {
        Self::Build(error)
    }
}

pub struct Channel {
    pub account: Account,
    pub sequence: Option<i64>,
    pub used: i64,
}

pub struct Channels {
    free: Semaphore,
    idle: Mutex<Vec<Channel>>,
}

pub struct Lease<'a> {
    channels: &'a Channels,
    channel: Option<Channel>,
    _permit: SemaphorePermit<'a>,
}

impl Channels {
    pub fn new(relayer: &Account, count: u8) -> Self {
        let idle = (0..count)
            .map(|index| Channel {
                account: relayer.channel(index),
                sequence: None,
                used: 0,
            })
            .collect();
        Self {
            free: Semaphore::new(usize::from(count)),
            idle: Mutex::new(idle),
        }
    }

    pub async fn lease(&self) -> Option<Lease<'_>> {
        let permit = self.free.acquire().await.ok()?;
        let channel = self.idle.lock().ok()?.pop()?;
        Some(Lease {
            channels: self,
            channel: Some(channel),
            _permit: permit,
        })
    }

    pub async fn drain(&self, count: u8) {
        let _ = self.free.acquire_many(u32::from(count)).await;
        self.free.close();
    }
}

impl Lease<'_> {
    pub fn channel(&mut self) -> &mut Channel {
        self.channel
            .as_mut()
            .expect("a lease holds its channel until it is dropped")
    }
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        if let (Some(channel), Ok(mut idle)) = (self.channel.take(), self.channels.idle.lock()) {
            idle.push(channel);
        }
    }
}

struct TrustedAsset {
    line: TrustLineAsset,
    change: ChangeTrustAsset,
}

fn trusted_asset(code: &str, issuer: &str) -> Result<TrustedAsset, FundingError> {
    let ScAddress::Account(issuer) = issuer.parse().map_err(|_| FundingError::AssetCode)? else {
        return Err(FundingError::AssetCode);
    };
    let code = code.as_bytes();
    let padded = |index: usize| code.get(index).copied().unwrap_or(0);
    if code.is_empty() || code.len() > LONG_CODE_BYTES {
        return Err(FundingError::AssetCode);
    }
    Ok(if code.len() <= SHORT_CODE_BYTES {
        let asset = AlphaNum4 {
            asset_code: AssetCode4(core::array::from_fn(padded)),
            issuer,
        };
        TrustedAsset {
            line: TrustLineAsset::CreditAlphanum4(asset.clone()),
            change: ChangeTrustAsset::CreditAlphanum4(asset),
        }
    } else {
        let asset = AlphaNum12 {
            asset_code: AssetCode12(core::array::from_fn(padded)),
            issuer,
        };
        TrustedAsset {
            line: TrustLineAsset::CreditAlphanum12(asset.clone()),
            change: ChangeTrustAsset::CreditAlphanum12(asset),
        }
    })
}

pub struct Treasury<'a> {
    pub rpc: &'a Rpc,
    pub network: [u8; 32],
    pub relayer: &'a Account,
    pub policy: &'a Policy,
    pub issued: Vec<(String, String)>,
}

fn operation(body: OperationBody) -> Operation {
    Operation {
        source_account: None,
        body,
    }
}

impl Treasury<'_> {
    pub async fn maintain(&self) -> Result<usize, FundingError> {
        let mut accounts = vec![self.relayer.id()];
        accounts.extend((0..self.policy.channels).map(|index| self.relayer.channel(index).id()));
        let found = read_accounts(self.rpc, &accounts).await?;
        let relayer = found.first().cloned().flatten().ok_or(FundingError::RelayerMissing)?;
        let mut operations = Vec::new();
        for (account, entry) in accounts.iter().zip(&found).skip(1) {
            match entry {
                None => operations.push(operation(OperationBody::CreateAccount(CreateAccountOp {
                    destination: account.clone(),
                    starting_balance: self.policy.channel_target_stroops,
                }))),
                Some(entry) if entry.balance < self.policy.channel_minimum_stroops => {
                    operations.push(operation(OperationBody::Payment(PaymentOp {
                        destination: muxed(account),
                        asset: Asset::Native,
                        amount: self.policy.channel_target_stroops - entry.balance,
                    })));
                }
                Some(_) => {}
            }
        }
        operations.extend(self.missing_trustlines().await?);
        if operations.is_empty() {
            return Ok(0);
        }
        let count = operations.len();
        self.submit(relayer.seq_num.0 + 1, operations).await?;
        Ok(count)
    }

    async fn missing_trustlines(&self) -> Result<Vec<Operation>, FundingError> {
        let assets = self
            .issued
            .iter()
            .map(|(code, issuer)| trusted_asset(code, issuer))
            .collect::<Result<Vec<_>, _>>()?;
        if assets.is_empty() {
            return Ok(Vec::new());
        }
        let keys: Vec<_> = assets
            .iter()
            .map(|asset| {
                LedgerKey::Trustline(LedgerKeyTrustLine {
                    account_id: self.relayer.id(),
                    asset: asset.line.clone(),
                })
            })
            .collect();
        let entries = self.rpc.entries(&keys).await?;
        Ok(assets
            .into_iter()
            .zip(&keys)
            .filter(|(_, key)| entries.get(key).is_none())
            .map(|(asset, _)| {
                operation(OperationBody::ChangeTrust(ChangeTrustOp {
                    line: asset.change,
                    limit: i64::MAX,
                }))
            })
            .collect())
    }

    async fn submit(&self, sequence: i64, operations: Vec<Operation>) -> Result<(), FundingError> {
        let deadline = now() + LIFETIME_SECONDS;
        let count = u32::try_from(operations.len()).map_err(|_| BuildError)?;
        let body = Body {
            operations,
            sequence,
            fee: self.policy.inclusion_fee_stroops.checked_mul(count).ok_or(BuildError)?,
            last_ledger: None,
            soroban: None,
        };
        let transaction = build(&self.relayer.id(), body, deadline)?;
        let signed = sign(transaction, self.network, deadline, &[self.relayer])?;
        if let Acceptance::Refused(reason) = send(self.rpc, &signed).await? {
            return Err(FundingError::Refused(reason));
        }
        match follow(self.rpc, &signed.hash, signed.deadline).await {
            Finality::Succeeded => Ok(()),
            Finality::Failed(reason) => Err(FundingError::Refused(reason)),
            Finality::Expired => Err(FundingError::Refused("expired")),
        }
    }
}
