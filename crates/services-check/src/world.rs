use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use api::encoding::{Amount, Hex32, HexBytes, encode_hex};
use api::pool::{Order, Spend, SpendCall};
use client::context::{PoolContext, StellarAddress, keccak};
use client::request::{binding, limbs};
use ed25519_dalek::SigningKey;
use p3_field::{PrimeCharacteristicRing, PrimeField32};
use p3_koala_bear::KoalaBear;
use rand::TryRng;
use rand::rngs::SysRng;
use serde_json::{Value, json};
use services::call::invocation;
use services::xdr::{
    AccountId, AlphaNum12, Asset, AssetCode12, ChangeTrustAsset, ContractExecutable, ContractIdPreimage,
    ContractIdPreimageFromAddress, CreateContractArgs, CreateContractArgsV2, HostFunction, InvokeContractArgs,
    PublicKey, ScAddress, ScVal, Uint256,
};
use spec::note::{decode_digest, encode_digest};
use statement::layout::PublicStatement;
use stub_verifier::STUB_MARKER;

use crate::ledger::{FIRST_LEDGER, Ledger, network};
use crate::mock::Mock;
use crate::process::Service;

pub const XLM: u32 = 1;
pub const TOKEN: u32 = 2;
pub const ENVELOPE_BYTES: usize = 1217;
pub const PROOF_BYTES: usize = 84_000;
pub const SWAP_RATE: u64 = 2;
pub const RPC_KEY: &str = "rpc-api-key-0f1e2d3c";
const PROOF_PREFIX_BYTES: usize = 32;
const TOKEN_CODE: &str = "TUSDC";
const DECIMALS: u32 = 7;
const PAIR_FUNDS: u64 = 10_000_000_000;
const SETTINGS: &str = "spike-notes/measurements/settings-testnet.json";
const ARTIFACTS: &str = "target/wasm32v1-none/contract";
pub const SHIPPED_DEPLOYMENT: &str = "deployments/testnet.json";
const POLICY: &str = "scripts/relayer-policy.json";
const BINARIES: &str = "target/release";

pub static SECRETS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
static STARTS: AtomicU32 = AtomicU32::new(0);

pub fn secret(name: &str, value: String) {
    assert!(value.len() >= 16, "{name} is too short to search for");
    SECRETS.lock().expect("secrets").push((name.to_owned(), value));
}

pub fn random<const LENGTH: usize>() -> [u8; LENGTH] {
    let mut bytes = [0; LENGTH];
    SysRng.try_fill_bytes(&mut bytes).expect("system randomness");
    bytes
}

pub fn random_digest() -> Hex32 {
    let elements = random::<64>();
    let (words, _) = elements.as_chunks::<8>();
    Hex32(encode_digest(&core::array::from_fn(|index| {
        KoalaBear::from_u64(u64::from_le_bytes(words[index]))
    })))
}

pub struct Key(pub SigningKey);

impl Key {
    pub fn new() -> Self {
        Self(SigningKey::from_bytes(&random()))
    }

    pub fn id(&self) -> AccountId {
        AccountId(PublicKey::PublicKeyTypeEd25519(Uint256(
            self.0.verifying_key().to_bytes(),
        )))
    }

    pub fn address(&self) -> String {
        ScAddress::Account(self.id()).to_string()
    }

    pub fn secret(&self) -> String {
        stellar_strkey::ed25519::PrivateKey(self.0.to_bytes())
            .as_unredacted()
            .to_string()
            .to_string()
    }

    pub fn channel(&self, index: u8) -> Self {
        let mut seed = [0; 32];
        hkdf::Hkdf::<sha2::Sha256>::new(Some(b"pqswap/relayer/channel/v1"), self.0.as_bytes())
            .expand(&[index], &mut seed)
            .expect("short output");
        Self(SigningKey::from_bytes(&seed))
    }

    pub fn hide(&self, name: &str) {
        secret(name, self.secret());
        secret(name, encode_hex(self.0.as_bytes()));
    }
}

pub fn address(text: &str) -> ScVal {
    ScVal::Address(text.parse().expect("address"))
}

fn call(contract: &str, function: &str, arguments: Vec<ScVal>) -> HostFunction {
    HostFunction::InvokeContract(InvokeContractArgs {
        contract_address: contract.parse().expect("contract"),
        function_name: function.try_into().expect("function"),
        args: arguments.try_into().expect("arguments"),
    })
}

fn wide(value: u64) -> ScVal {
    ScVal::I128(services::xdr::Int128Parts { hi: 0, lo: value })
}

fn artifact(name: &str) -> Vec<u8> {
    let path = Path::new(ARTIFACTS).join(name).with_extension("wasm");
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn created(value: Result<ScVal, String>) -> String {
    match value {
        Ok(ScVal::Address(address)) => address.to_string(),
        other => panic!("contract was not created: {other:?}"),
    }
}

fn install(ledger: &mut Ledger, admin: &AccountId, name: &str) -> services::xdr::Hash {
    let code = artifact(name).try_into().expect("code fits");
    match ledger.invoke(admin, HostFunction::UploadContractWasm(code)) {
        Ok(ScVal::Bytes(hash)) => services::xdr::Hash(hash.as_slice().try_into().expect("hash")),
        other => panic!("{name} was not installed: {other:?}"),
    }
}

fn deploy(ledger: &mut Ledger, admin: &AccountId, name: &str, arguments: Vec<ScVal>) -> String {
    let code = install(ledger, admin, name);
    let preimage = ContractIdPreimage::Address(ContractIdPreimageFromAddress {
        address: ScAddress::Account(admin.clone()),
        salt: Uint256(random()),
    });
    created(ledger.invoke(
        admin,
        HostFunction::CreateContractV2(CreateContractArgsV2 {
            contract_id_preimage: preimage,
            executable: ContractExecutable::Wasm(code),
            constructor_args: arguments.try_into().expect("arguments"),
        }),
    ))
}

fn deploy_token(ledger: &mut Ledger, admin: &AccountId, asset: Asset) -> String {
    created(ledger.invoke(
        admin,
        HostFunction::CreateContract(CreateContractArgs {
            contract_id_preimage: ContractIdPreimage::Asset(asset),
            executable: ContractExecutable::StellarAsset,
        }),
    ))
}

pub struct Site {
    pub mock: Mock,
    pub directory: PathBuf,
    pub deployment: PathBuf,
    pub context: PoolContext,
    pub pool: String,
    pub adapter: String,
    pub router: String,
    pub pair: String,
    pub tokens: [String; 2],
    pub user: Key,
    pub servers: Vec<String>,
}

struct Deployed {
    pool: String,
    verifier: String,
    adapter: String,
    router: String,
    pair: String,
    tokens: [String; 2],
}

fn set_up(ledger: &mut Ledger, admin: &Key, user: &Key, verifier: &str) -> Deployed {
    let source = admin.id();
    ledger.fund(&source);
    ledger.fund(&user.id());
    let code = AssetCode12(core::array::from_fn(|index| {
        TOKEN_CODE.as_bytes().get(index).copied().unwrap_or(0)
    }));
    let issued = AlphaNum12 {
        asset_code: code,
        issuer: source.clone(),
    };
    let trusted = ChangeTrustAsset::CreditAlphanum12(issued.clone());
    ledger.trust(&user.id(), &trusted).expect("user trusts the token");
    let tokens = [
        deploy_token(ledger, &source, Asset::Native),
        deploy_token(ledger, &source, Asset::CreditAlphanum12(issued)),
    ];
    let verifier = deploy(ledger, &source, verifier, Vec::new());
    let pool = deploy(
        ledger,
        &source,
        "pool",
        vec![address(&admin.address()), address(&verifier)],
    );
    let router = deploy(ledger, &source, "hostile", Vec::new());
    let pair = deploy(ledger, &source, "hostile", Vec::new());
    let adapter = deploy(ledger, &source, "adapter", vec![address(&router)]);
    let mut run = |from: &Key, contract: &str, function: &str, arguments| {
        ledger
            .invoke(&from.id(), call(contract, function, arguments))
            .unwrap_or_else(|error| panic!("{function}: {error}"))
    };
    run(admin, &router, "configure_router", vec![address(&pair), wide(0)]);
    for token in &tokens {
        run(admin, &pool, "list_asset", vec![address(token)]);
    }
    run(admin, &pool, "set_adapter", vec![address(&adapter), ScVal::Bool(true)]);
    let native = vec![address(&user.address()), address(&pair), wide(PAIR_FUNDS)];
    run(user, &tokens[0], "transfer", native);
    for holder in [&user.address(), &pair] {
        run(admin, &tokens[1], "mint", vec![address(holder), wide(PAIR_FUNDS)]);
    }
    Deployed {
        pool,
        verifier,
        adapter,
        router,
        pair,
        tokens,
    }
}

impl Site {
    pub async fn new(root: &Path, name: &str, verifier: &'static str) -> Self {
        let settings = std::fs::read_to_string(SETTINGS).expect("network settings");
        let mock = Mock::start(settings).await;
        let (admin, user) = (Key::new(), Key::new());
        let issuer = admin.address();
        let (deployed, user) = mock
            .run(move |ledger| (set_up(ledger, &admin, &user, verifier), user))
            .await;
        let directory = root.join(name);
        std::fs::create_dir_all(&directory).expect("check directory");
        let deployment = directory.join("deployment.json");
        let description = json!({
            "network": "testnet",
            "network_passphrase": services::deployment::TESTNET_PASSPHRASE,
            "network_id": encode_hex(&network()),
            "rpc_url": mock.url,
            "pool": deployed.pool, "deployed_ledger": FIRST_LEDGER,
            "verifier": deployed.verifier, "adapter": deployed.adapter, "admin": issuer,
            "soroswap": { "router": deployed.router, "pair": deployed.pair },
            "assets": [
                { "id": XLM, "code": "XLM", "contract": deployed.tokens[0], "decimals": DECIMALS },
                { "id": TOKEN, "code": TOKEN_CODE, "issuer": issuer, "contract": deployed.tokens[1],
                  "decimals": DECIMALS },
            ],
            "wasm_hashes": {},
        });
        std::fs::write(&deployment, description.to_string()).expect("deployment file");
        let parse = |text: &str| StellarAddress::parse_contract(text).expect("contract address");
        Self {
            context: PoolContext {
                network: network(),
                pool: parse(&deployed.pool),
                verifier: parse(&deployed.verifier),
            },
            servers: vec![format!("{}/?key={RPC_KEY}", mock.url)],
            mock,
            directory,
            deployment,
            pool: deployed.pool,
            adapter: deployed.adapter,
            router: deployed.router,
            pair: deployed.pair,
            tokens: deployed.tokens,
            user,
        }
    }

    pub fn friendbot_url(&self) -> String {
        format!("{}/friendbot", self.mock.url)
    }

    pub fn rpc_url(&self) -> String {
        self.servers.join(" ")
    }

    pub async fn invoke(&self, contract: &str, function: &str, arguments: Vec<ScVal>) -> Result<ScVal, String> {
        let (source, call) = (self.user.id(), call(contract, function, arguments));
        self.mock.run(move |ledger| ledger.invoke(&source, call)).await
    }

    pub async fn deposit(&self, asset: u32, amount: u64) -> Hex32 {
        let inner = random_digest();
        self.deposit_note(asset, amount, inner).await;
        inner
    }

    pub async fn deposit_note(&self, asset: u32, amount: u64, inner: Hex32) {
        let arguments = vec![
            address(&self.user.address()),
            ScVal::U32(asset),
            ScVal::U64(amount),
            ScVal::Bytes(inner.0.to_vec().try_into().expect("digest")),
        ];
        self.invoke(&self.pool, "deposit", arguments)
            .await
            .expect("deposit is valid");
    }

    pub async fn withhold(&self, amount: u64) {
        let arguments = vec![address(&self.pair), wide(amount)];
        self.invoke(&self.router, "configure_router", arguments)
            .await
            .expect("router is configured");
    }

    pub async fn apply(&self, call: &SpendCall) -> Result<ScVal, String> {
        let source: ScAddress = call.spend().relayer.parse().expect("relayer");
        let ScAddress::Account(source) = source else {
            panic!("relayer is an account");
        };
        let invocation = invocation(&self.pool.parse().expect("pool"), call).expect("call encodes");
        self.mock
            .run(move |ledger| ledger.invoke(&source, HostFunction::InvokeContract(invocation)))
            .await
    }

    pub async fn view(&self, function: &str) -> ScVal {
        self.invoke(&self.pool, function, Vec::new()).await.expect("view works")
    }

    pub async fn next_index(&self) -> u32 {
        match self.view("next_index").await {
            ScVal::U32(value) => value,
            other => panic!("next_index is {other:?}"),
        }
    }

    pub async fn root(&self) -> Hex32 {
        match self.view("root").await {
            ScVal::Bytes(value) => Hex32(value.as_slice().try_into().expect("root")),
            other => panic!("root is {other:?}"),
        }
    }

    pub async fn balance(&self, asset: u32, holder: &str) -> u64 {
        let token = &self.tokens[asset as usize - 1];
        match self.invoke(token, "balance", vec![address(holder)]).await {
            Ok(ScVal::I128(value)) => value.lo,
            other => panic!("balance is {other:?}"),
        }
    }

    pub async fn sequence(&self) -> u32 {
        self.mock.run(|ledger| ledger.sequence).await
    }

    pub async fn pause(&self) {
        self.mock
            .run(|ledger| {
                ledger.close();
                ledger.is_closing = false;
            })
            .await;
    }

    pub async fn resume(&self) {
        self.mock.run(|ledger| ledger.is_closing = true).await;
    }

    pub fn log_path(&self, name: &str) -> PathBuf {
        let start = STARTS.fetch_add(1, Ordering::Relaxed);
        self.directory.join(format!("{name}-{start}.log"))
    }

    pub async fn start_indexer(&self, database: &Path) -> Result<Service, String> {
        let environment = [
            ("PQSWAP_DEPLOYMENT", self.deployment.display().to_string()),
            ("PQSWAP_RPC_URL", self.rpc_url()),
            ("PQSWAP_INDEXER_LISTEN", "127.0.0.1:0".to_owned()),
            ("PQSWAP_INDEXER_DATABASE", database.display().to_string()),
            ("PQSWAP_INDEXER_POLL_MS", "100".to_owned()),
        ];
        Service::try_start(&binary("indexer"), &self.log_path("indexer"), &environment).await
    }

    pub fn proven(&self, mut call: SpendCall) -> SpendCall {
        let spend = call.spend();
        let digest = |value: &Hex32| decode_digest(&value.0).expect("check digests are canonical");
        let public = PublicStatement {
            root: digest(&spend.root),
            nullifiers: spend.nullifiers.each_ref().map(digest),
            commitments: spend.commitments.each_ref().map(digest),
            deposit: 0,
            withdrawal: spend.withdrawal.0,
            asset: KoalaBear::from_u32(spend.asset),
            binding: limbs(&binding(&self.context, &call).expect("call binds")),
        };
        let message = [STUB_MARKER.as_bytes(), &encode_public(&public)].concat();
        let mut proof = vec![0xa5; PROOF_BYTES];
        proof[..PROOF_PREFIX_BYTES].copy_from_slice(&keccak(&message));
        proof[PROOF_PREFIX_BYTES..2 * PROOF_PREFIX_BYTES].copy_from_slice(&random::<PROOF_PREFIX_BYTES>());
        secret("proof", encode_hex(&proof[..PROOF_PREFIX_BYTES]));
        call.spend_mut().proof = HexBytes(proof);
        call
    }

    pub fn approval(&self, call: &SpendCall) -> [u8; 32] {
        let spend = call.spend();
        let mut bytes = spend.root.0.to_vec();
        for digest in spend.nullifiers.iter().chain(&spend.commitments) {
            bytes.extend(digest.0);
        }
        let mut elements = vec![0u32; 4];
        elements.extend((0..4).map(|limb| (spend.withdrawal.0 >> (16 * limb)) as u32 & 0xffff));
        elements.push(spend.asset);
        let binding = binding(&self.context, call).expect("call binds");
        let (limbs, _) = binding.as_chunks::<2>();
        elements.extend(limbs.iter().map(|limb| u32::from(u16::from_be_bytes(*limb))));
        bytes.extend(elements.iter().flat_map(|element| element.to_le_bytes()));
        keccak(&bytes)
    }

    pub async fn spend(&self, terms: &Terms, withdrawal: u64, asset: u32) -> Spend {
        Spend {
            proof: HexBytes(Vec::new()),
            root: self.root().await,
            nullifiers: [random_digest(), random_digest()],
            commitments: [random_digest(), random_digest()],
            withdrawal: Amount(withdrawal),
            asset,
            expiry_ledger: terms.expiry_ledger,
            relayer: terms.relayer.clone(),
            fee: Amount(terms.fee),
        }
    }

    pub async fn transfer(&self, terms: &Terms) -> SpendCall {
        let spend = self
            .spend(
                &Terms {
                    fee: 0,
                    ..terms.clone()
                },
                0,
                0,
            )
            .await;
        self.proven(SpendCall::Transfer {
            spend,
            envelopes: [(); 2].map(|()| HexBytes(random::<ENVELOPE_BYTES>().to_vec())),
        })
    }

    pub async fn withdraw(&self, terms: &Terms, asset: u32, amount: u64, recipient: &str) -> SpendCall {
        let spend = self.spend(terms, amount, asset).await;
        self.proven(SpendCall::Withdraw {
            spend,
            recipient: recipient.to_owned(),
        })
    }

    pub fn route(&self, assets: &[u32]) -> HexBytes {
        let hops = assets.iter().flat_map(|asset| {
            match stellar_strkey::Strkey::from_string(&self.tokens[*asset as usize - 1]) {
                Ok(stellar_strkey::Strkey::Contract(contract)) => contract.0,
                _ => panic!("token is a contract"),
            }
        });
        HexBytes(hops.collect())
    }

    pub fn order(&self, sold: u32, bought: u32, minimum_out: u64) -> Order {
        Order {
            adapter: self.adapter.clone(),
            asset_out: bought,
            minimum_out: Amount(minimum_out),
            inner_out: random_digest(),
            route: self.route(&[sold, bought]),
        }
    }

    pub async fn swap(&self, terms: &Terms, amount: u64) -> SpendCall {
        let spend = self.spend(terms, amount, XLM).await;
        let minimum = (amount - terms.fee) * SWAP_RATE;
        self.proven(SpendCall::Swap {
            spend,
            order: self.order(XLM, TOKEN, minimum),
        })
    }
}

fn encode_public(statement: &PublicStatement) -> Vec<u8> {
    let elements = statement.to_elements();
    elements
        .iter()
        .flat_map(|element| element.as_canonical_u32().to_le_bytes())
        .collect()
}

#[derive(Clone)]
pub struct Terms {
    pub relayer: String,
    pub fee: u64,
    pub expiry_ledger: u32,
}

pub fn binary(name: &str) -> PathBuf {
    Path::new(BINARIES).join(name)
}

pub fn shipped_policy() -> Value {
    let text = std::fs::read_to_string(POLICY).expect("shipped policy");
    serde_json::from_str(&text).expect("shipped policy is JSON")
}
