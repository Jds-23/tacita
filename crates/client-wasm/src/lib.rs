#![forbid(unsafe_code)]

mod view;

use core::any::Any;

use api::encoding::{Amount, encode_hex};
use api::pool::SpendCall;
use client::address::{Address, AddressError};
use client::context::StellarAddress;
use client::history::memo_from_text;
use client::keys::{AccountRoot, Keys, PublicAccount, SEED_BYTES, Seed, SpendKey, ViewingKey};
use client::pending::{Intent, MAXIMUM_EXPIRY_LEDGERS, Pending, PendingSpend};
use client::request::RequestError;
use client::select::Selection;
use client::wallet::Batch;
use client_prover::SpendProver;
use serde::Serialize;
use serde::de::DeserializeOwned;
use wasm_bindgen::prelude::*;
use zeroize::Zeroizing;

#[wasm_bindgen(typescript_custom_section)]
const TYPES: &str = include_str!("types.ts");

pub struct Failure(JsValue);

impl From<Failure> for JsValue {
    fn from(failure: Failure) -> Self {
        failure.0
    }
}

fn code(error: &dyn Any) -> Option<&'static str> {
    if let Some(error) = error.downcast_ref::<AddressError>() {
        return match error {
            AddressError::WrongPool => Some("wrong_pool"),
            AddressError::Version => Some("old_address"),
            _ => Some("invalid_address"),
        };
    }
    match error.downcast_ref::<RequestError>()? {
        RequestError::AnotherPool => Some("wrong_pool"),
        RequestError::Unresolved { .. } => Some("unresolved"),
        RequestError::Restored { .. } => Some("restored"),
        RequestError::UnknownRetry => Some("unknown_retry"),
        RequestError::ExpiryTooFar => Some("expiry_too_far"),
        RequestError::NotesReserved => Some("notes_reserved"),
        RequestError::NeedsConsolidation { .. } => Some("needs_consolidation"),
        RequestError::Insufficient { .. } => Some("insufficient"),
        _ => None,
    }
}

impl<E: std::error::Error + 'static> From<E> for Failure {
    fn from(error: E) -> Self {
        let value: JsValue = js_sys::Error::new(&error.to_string()).into();
        if let Some(code) = code(&error) {
            let _ = js_sys::Reflect::set(&value, &"code".into(), &code.into());
        }
        Self(value)
    }
}

fn read<T: DeserializeOwned>(value: JsValue) -> Result<T, Failure> {
    Ok(serde_wasm_bindgen::from_value(value)?)
}

fn write<T: Serialize>(value: &T) -> Result<JsValue, Failure> {
    Ok(value.serialize(&serde_wasm_bindgen::Serializer::json_compatible())?)
}

fn amount(text: &str) -> Result<u64, Failure> {
    let value: u64 = text.parse()?;
    if Amount(value).0.to_string() == text {
        Ok(value)
    } else {
        Err(message("amount is not canonical"))
    }
}

fn message(text: &str) -> Failure {
    Failure(js_sys::Error::new(text).into())
}

#[wasm_bindgen(js_name = generateSeed)]
pub fn generate_seed() -> Result<String, Failure> {
    let mut bytes = Zeroizing::new([0u8; SEED_BYTES]);
    getrandom::fill(bytes.as_mut_slice()).map_err(|_| message("operating system randomness is unavailable"))?;
    Ok(Seed::new(*bytes).to_text().to_string())
}

#[wasm_bindgen(js_name = addressId)]
pub fn address_id(
    #[wasm_bindgen(unchecked_param_type = "PoolConfig")] config: JsValue,
    address: &str,
) -> Result<String, Failure> {
    let context = read::<view::PoolConfig>(config)?.context()?;
    Ok(encode_hex(Address::from_text(address, &context)?.id()))
}

#[wasm_bindgen(js_name = maximumExpiryLedgers)]
pub fn maximum_expiry_ledgers() -> u32 {
    MAXIMUM_EXPIRY_LEDGERS
}

#[wasm_bindgen]
pub struct Accounts {
    root: AccountRoot,
    public: PublicAccount,
}

#[wasm_bindgen]
impl Accounts {
    #[wasm_bindgen(js_name = fromSeed)]
    pub fn from_seed(
        #[wasm_bindgen(unchecked_param_type = "PoolConfig")] config: JsValue,
        seed: String,
    ) -> Result<Accounts, Failure> {
        let context = read::<view::PoolConfig>(config)?.context()?;
        let seed = Seed::from_text(&Zeroizing::new(seed))?;
        Ok(Self {
            root: AccountRoot::derive(&seed, &context.network),
            public: PublicAccount::derive(&seed, &context.network),
        })
    }

    pub fn secret(&self, index: u32) -> Vec<u8> {
        self.root.secret(index).expose().to_vec()
    }

    #[wasm_bindgen(js_name = publicSecret)]
    pub fn public_secret(&self) -> Vec<u8> {
        self.public.secret().expose().to_vec()
    }
}

#[wasm_bindgen]
pub struct Wallet {
    inner: client::wallet::Wallet,
    spend: Option<SpendKey>,
}

#[wasm_bindgen]
pub struct UnprovenSpend {
    inner: client::request::UnprovenSpend,
}

#[wasm_bindgen]
impl UnprovenSpend {
    #[wasm_bindgen(js_name = callWithoutProof, unchecked_return_type = "SpendCall")]
    pub fn call_without_proof(&self) -> Result<JsValue, Failure> {
        write::<SpendCall>(self.inner.call_without_proof())
    }

    #[wasm_bindgen(unchecked_return_type = "SpendCall")]
    pub fn prove(self) -> Result<JsValue, Failure> {
        write(&self.inner.prove(&SpendProver)?)
    }
}

#[wasm_bindgen]
impl Wallet {
    #[wasm_bindgen(js_name = fromSeed)]
    pub fn from_seed(
        #[wasm_bindgen(unchecked_param_type = "PoolConfig")] config: JsValue,
        seed: String,
    ) -> Result<Wallet, Failure> {
        let context = read::<view::PoolConfig>(config)?.context()?;
        let keys = Keys::derive(&Seed::from_text(&Zeroizing::new(seed))?, &context);
        Ok(Self {
            inner: client::wallet::Wallet::new(context, keys.viewing),
            spend: Some(keys.spend),
        })
    }

    #[wasm_bindgen(js_name = fromViewingKey)]
    pub fn from_viewing_key(
        #[wasm_bindgen(unchecked_param_type = "PoolConfig")] config: JsValue,
        viewing_key: String,
    ) -> Result<Wallet, Failure> {
        let context = read::<view::PoolConfig>(config)?.context()?;
        let viewing = ViewingKey::from_text(&Zeroizing::new(viewing_key), &context)?;
        Ok(Self {
            inner: client::wallet::Wallet::new(context, viewing),
            spend: None,
        })
    }

    #[wasm_bindgen(getter)]
    pub fn address(&self) -> String {
        self.inner.address().to_text()
    }

    #[wasm_bindgen(getter, js_name = addressId)]
    pub fn address_id(&self) -> String {
        encode_hex(self.inner.address().id())
    }

    #[wasm_bindgen(getter, js_name = canSpend)]
    pub fn can_spend(&self) -> bool {
        self.spend.is_some()
    }

    #[wasm_bindgen(getter, js_name = nextIndex)]
    pub fn next_index(&self) -> u32 {
        self.inner.next_index()
    }

    #[wasm_bindgen(getter)]
    pub fn ledger(&self) -> u32 {
        self.inner.ledger()
    }

    #[wasm_bindgen(js_name = exportViewingKey)]
    pub fn export_viewing_key(&self) -> String {
        self.inner.viewing().to_text(self.inner.context()).to_string()
    }

    pub fn apply(&mut self, #[wasm_bindgen(unchecked_param_type = "Batch")] batch: JsValue) -> Result<(), Failure> {
        Ok(self.inner.apply(&read::<Batch>(batch)?)?)
    }

    #[wasm_bindgen(unchecked_return_type = "Balance[]")]
    pub fn balances(&self) -> Result<JsValue, Failure> {
        let balances: Vec<view::Balance> = self.inner.balances().into_iter().map(Into::into).collect();
        write(&balances)
    }

    #[wasm_bindgen(unchecked_return_type = "HistoryEntry[]")]
    pub fn history(&self) -> Result<JsValue, Failure> {
        let entries: Vec<view::HistoryEntry> = self.inner.history().iter().map(Into::into).collect();
        write(&entries)
    }

    #[wasm_bindgen(js_name = anonymityUpperBound)]
    pub fn anonymity_upper_bound(&self, asset: u32) -> f64 {
        self.inner.anonymity_upper_bound(asset) as f64
    }

    #[wasm_bindgen(unchecked_return_type = "Funding")]
    pub fn funding(
        &self,
        asset: u32,
        units: &str,
        #[wasm_bindgen(unchecked_optional_param_type = "Intent")] intent: JsValue,
    ) -> Result<JsValue, Failure> {
        let intent = read::<Option<Intent>>(intent)?.unwrap_or_default();
        write(&match self.inner.select(asset, amount(units)?, &intent)? {
            Selection::Single(_) | Selection::Pair(_) => view::Funding::Ready,
            Selection::Consolidate { transfers, .. } => view::Funding::Consolidate { transfers },
            Selection::Insufficient { available } => view::Funding::Insufficient {
                available: available.to_string(),
            },
        })
    }

    #[wasm_bindgen(getter, unchecked_return_type = "Pending")]
    pub fn pending(&self) -> Result<JsValue, Failure> {
        write(self.inner.pending())
    }

    #[wasm_bindgen(js_name = restorePending)]
    pub fn restore_pending(
        &mut self,
        #[wasm_bindgen(unchecked_param_type = "Pending")] pending: JsValue,
    ) -> Result<(), Failure> {
        self.inner.restore_pending(read::<Pending>(pending)?);
        Ok(())
    }

    #[wasm_bindgen(js_name = verifyProof)]
    pub fn verify_proof(
        &self,
        #[wasm_bindgen(unchecked_param_type = "SpendCall")] call: JsValue,
    ) -> Result<(), Failure> {
        Ok(client_prover::verify(self.inner.context(), &read::<SpendCall>(call)?)?)
    }

    #[wasm_bindgen(js_name = markRestored)]
    pub fn mark_restored(&mut self) {
        self.inner.mark_restored();
    }

    pub fn restart(&mut self) {
        self.inner = self.inner.restarted();
    }

    #[wasm_bindgen(js_name = reserveSpend, unchecked_return_type = "PendingSpend")]
    pub fn reserve_spend(
        &mut self,
        #[wasm_bindgen(unchecked_param_type = "SpendCall")] call: JsValue,
    ) -> Result<JsValue, Failure> {
        write(&self.inner.reserve_spend(&read::<SpendCall>(call)?)?)
    }

    #[wasm_bindgen(js_name = discardUnsent)]
    pub fn discard_unsent(
        &mut self,
        #[wasm_bindgen(unchecked_param_type = "PendingSpend")] spend: JsValue,
    ) -> Result<(), Failure> {
        self.inner.discard_unsent(&read::<PendingSpend>(spend)?);
        Ok(())
    }

    #[wasm_bindgen(js_name = spendStatus, unchecked_return_type = "SpendStatus")]
    pub fn spend_status(
        &self,
        #[wasm_bindgen(unchecked_param_type = "PendingSpend")] spend: JsValue,
    ) -> Result<JsValue, Failure> {
        write(&view::SpendStatus::from(
            self.inner.status(&read::<PendingSpend>(spend)?),
        ))
    }

    #[wasm_bindgen(getter, unchecked_return_type = "PendingSpend[]")]
    pub fn unresolved(&self) -> Result<JsValue, Failure> {
        write(&self.inner.unresolved().collect::<Vec<_>>())
    }

    #[wasm_bindgen(js_name = reserveDeposit)]
    pub fn reserve_deposit(&mut self, counter: u32, expiry_ledger: u32) {
        self.inner.reserve_deposit(counter, expiry_ledger);
    }

    #[wasm_bindgen(js_name = prepareDeposit, unchecked_return_type = "PreparedDeposit")]
    pub fn prepare_deposit(&self, asset: u32, units: &str) -> Result<JsValue, Failure> {
        write(&view::Deposit::from(self.inner.prepare_deposit(asset, amount(units)?)?))
    }

    #[wasm_bindgen(js_name = prepareTransfer)]
    pub fn prepare_transfer(
        &self,
        recipient: &str,
        asset: u32,
        units: &str,
        memo: &str,
        #[wasm_bindgen(unchecked_param_type = "Terms")] terms: JsValue,
    ) -> Result<UnprovenSpend, Failure> {
        let recipient = Address::from_text(recipient, self.inner.context())?;
        let memo = memo_from_text(memo).ok_or_else(|| message("memo is longer than 36 bytes"))?;
        let terms = read::<view::Terms>(terms)?.parse()?;
        self.unproven(|wallet, spend| {
            wallet
                .prepare_transfer(spend, &recipient, (asset, amount(units)?), &memo, &terms)
                .map_err(Failure::from)
        })
    }

    #[wasm_bindgen(js_name = prepareConsolidation)]
    pub fn prepare_consolidation(
        &self,
        asset: u32,
        units: &str,
        #[wasm_bindgen(unchecked_param_type = "Terms")] terms: JsValue,
    ) -> Result<UnprovenSpend, Failure> {
        let terms = read::<view::Terms>(terms)?.parse()?;
        self.unproven(|wallet, spend| {
            wallet
                .prepare_consolidation(spend, (asset, amount(units)?), &terms)?
                .ok_or_else(|| message("no consolidation is needed"))
        })
    }

    #[wasm_bindgen(js_name = prepareWithdraw)]
    pub fn prepare_withdraw(
        &self,
        recipient: &str,
        asset: u32,
        units: &str,
        #[wasm_bindgen(unchecked_param_type = "Terms")] terms: JsValue,
    ) -> Result<UnprovenSpend, Failure> {
        let recipient = StellarAddress::parse(recipient)?;
        let terms = read::<view::Terms>(terms)?.parse()?;
        self.unproven(|wallet, spend| {
            wallet
                .prepare_withdraw(spend, (asset, amount(units)?), &recipient, &terms)
                .map_err(Failure::from)
        })
    }

    #[wasm_bindgen(js_name = prepareSwap)]
    pub fn prepare_swap(
        &self,
        #[wasm_bindgen(unchecked_param_type = "SwapOrder")] order: JsValue,
        asset: u32,
        units: &str,
        #[wasm_bindgen(unchecked_param_type = "Terms")] terms: JsValue,
    ) -> Result<UnprovenSpend, Failure> {
        let order = read::<view::SwapOrder>(order)?.parse()?;
        let terms = read::<view::Terms>(terms)?.parse()?;
        self.unproven(|wallet, spend| {
            wallet
                .prepare_swap(spend, (asset, amount(units)?), &order, &terms)
                .map_err(Failure::from)
        })
    }

    fn unproven(
        &self,
        build: impl FnOnce(&client::wallet::Wallet, &SpendKey) -> Result<client::request::UnprovenSpend, Failure>,
    ) -> Result<UnprovenSpend, Failure> {
        let spend = self.spend.as_ref().ok_or(RequestError::WrongSpendKey)?;
        build(&self.inner, spend).map(|inner| UnprovenSpend { inner })
    }
}
