use std::cell::{Cell, RefCell};

use hostile::HostileClient;
use p3_field::{PrimeCharacteristicRing, PrimeField32};
use p3_koala_bear::KoalaBear;
use pool::{ENVELOPE_BYTES, Order, PoolClient, PoolError, Spend};
use soroban_sdk::testutils::cost_estimate::NetworkInvocationResourceLimits;
use soroban_sdk::testutils::{
    Address as _, EnvTestConfig, Ledger as _, MockAuth, MockAuthInvoke, cost_estimate::InvocationResourceLimits,
};
use soroban_sdk::token::{StellarAssetClient, TokenClient};
use soroban_sdk::xdr::ToXdr;
use soroban_sdk::{Address, Bytes, BytesN, Env, IntoVal, InvokeError, Val, Vec as HostVec};
use spec::binding::{AddressText, Context, Hash, Operation, swap_body, transfer_body};
use spec::note::{commitment, encode_digest};
use stub_verifier::STUB_MARKER;

use crate::reference::{Digest, ReferenceTree};

pub const PROOF_BYTES: usize = 84_000;
pub const ASSET_A: u32 = 1;
pub const ASSET_B: u32 = 2;
pub const ASSET_HOSTILE: u32 = 3;
pub const UNLISTED_ASSET: u32 = 4;
pub const START_LEDGER: u32 = 6_430_000;
pub const EXPIRY: u32 = START_LEDGER + 100;
pub const SUPPLY: i128 = 1 << 100;
const MINIMUM_PERSISTENT_TTL: u32 = 2_073_600;
const MAXIMUM_TTL: u32 = 3_110_400;
const TESTNET_PASSPHRASE: &str = "Test SDF Network ; September 2015";

pub struct Artifacts {
    pub pool: Vec<u8>,
    pub adapter: Vec<u8>,
    pub hostile: Vec<u8>,
    pub stub: Vec<u8>,
}

pub struct World {
    pub env: Env,
    pub user: Address,
    pub relayer: Address,
    pub verifier: Address,
    pub pool: Address,
    pub adapter: Address,
    pub hostile_adapter: Address,
    pub router: Address,
    pub pair: Address,
    pub tokens: [Address; 3],
    pub reference: RefCell<ReferenceTree>,
    pub leaves: RefCell<Vec<Digest>>,
    seed: Cell<u64>,
}

#[derive(Clone)]
pub enum Action {
    Transfer((Bytes, Bytes)),
    Withdraw(Address),
    Swap(Order),
}

impl Action {
    pub fn operation(&self) -> Operation {
        match self {
            Self::Transfer(_) => Operation::Transfer,
            Self::Withdraw(_) => Operation::Withdraw,
            Self::Swap(_) => Operation::Swap,
        }
    }

    pub fn function(&self) -> &'static str {
        match self {
            Self::Transfer(_) => "transfer",
            Self::Withdraw(_) => "withdraw",
            Self::Swap(_) => "swap",
        }
    }
}

pub type Outcome = Result<u64, PoolError>;

pub fn outcome<T, U, E: core::fmt::Debug>(
    result: Result<Result<T, E>, Result<PoolError, InvokeError>>,
    convert: impl Fn(T) -> U,
) -> Result<U, PoolError> {
    match result {
        Ok(Ok(value)) => Ok(convert(value)),
        Ok(Err(error)) => panic!("unexpected return value {error:?}"),
        Err(Ok(error)) => Err(error),
        Err(Err(error)) => panic!("contract trapped: {error:?}"),
    }
}

pub fn text(address: &Address) -> AddressText {
    let string = address.to_string();
    let mut bytes = [0u8; 56];
    string.copy_into_slice(&mut bytes);
    bytes
}

impl World {
    pub fn new(artifacts: &Artifacts) -> Self {
        let env = Env::new_with_config(EnvTestConfig {
            capture_snapshot_at_drop: false,
        });
        env.cost_estimate()
            .enforce_resource_limits(InvocationResourceLimits::mainnet());
        env.ledger().set_sequence_number(START_LEDGER);
        env.ledger().set_min_persistent_entry_ttl(MINIMUM_PERSISTENT_TTL);
        env.ledger().set_max_entry_ttl(MAXIMUM_TTL);
        let network: [u8; 32] = env
            .crypto()
            .sha256(&Bytes::from_slice(&env, TESTNET_PASSPHRASE.as_bytes()))
            .to_array();
        env.ledger().set_network_id(network);
        env.mock_all_auths();
        let [admin, user, relayer] = core::array::from_fn(|_| Address::generate(&env));
        let verifier = env.register(artifacts.stub.as_slice(), ());
        let pool = env.register(artifacts.pool.as_slice(), (&admin, &verifier));
        let hostile = || env.register(artifacts.hostile.as_slice(), ());
        let [pair, router, hostile_adapter, hostile_token] = core::array::from_fn(|_| hostile());
        HostileClient::new(&env, &router).configure_router(&pair, &0);
        let adapter = env.register(artifacts.adapter.as_slice(), (&router,));
        let tokens = [
            env.register_stellar_asset_contract_v2(admin.clone()).address(),
            env.register_stellar_asset_contract_v2(admin.clone()).address(),
            hostile_token,
        ];
        let client = PoolClient::new(&env, &pool);
        for (index, token) in tokens.iter().enumerate() {
            for holder in [&user, &pair, &hostile_adapter] {
                if index + 1 == ASSET_HOSTILE as usize {
                    HostileClient::new(&env, token).mint(holder, &SUPPLY);
                } else {
                    StellarAssetClient::new(&env, token).mint(holder, &SUPPLY);
                }
            }
            assert_eq!(client.list_asset(token), index as u32 + 1);
        }
        for allowed in [&adapter, &hostile_adapter] {
            client.set_adapter(allowed, &true);
        }
        env.set_auths(&[]);
        Self {
            env,
            user,
            relayer,
            verifier,
            pool,
            adapter,
            hostile_adapter,
            router,
            pair,
            tokens,
            reference: RefCell::new(ReferenceTree::new()),
            leaves: RefCell::new(Vec::new()),
            seed: Cell::new(1),
        }
    }

    pub fn client(&self) -> PoolClient<'_> {
        PoolClient::new(&self.env, &self.pool)
    }

    pub fn token(&self, asset: u32) -> TokenClient<'_> {
        TokenClient::new(&self.env, &self.tokens[asset as usize - 1])
    }

    pub fn advance(&self, ledgers: u32) {
        let sequence = self.env.ledger().sequence();
        self.env.ledger().set_sequence_number(sequence + ledgers);
    }

    pub fn bytes(&self, digest: &Digest) -> BytesN<32> {
        BytesN::from_array(&self.env, &encode_digest(digest))
    }

    pub fn random(&self) -> Digest {
        core::array::from_fn(|_| {
            let state = self.seed.get().wrapping_add(0x9e37_79b9_7f4a_7c15);
            self.seed.set(state);
            let mixed = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            KoalaBear::from_u64(mixed ^ (mixed >> 31))
        })
    }

    pub fn random_bytes(&self) -> BytesN<32> {
        self.bytes(&self.random())
    }

    pub fn envelope(&self, fill: u8) -> Bytes {
        Bytes::from_slice(&self.env, &vec![fill; ENVELOPE_BYTES as usize])
    }

    fn keccak(&self, bytes: &[u8]) -> Hash {
        self.env
            .crypto()
            .keccak256(&Bytes::from_slice(&self.env, bytes))
            .to_array()
    }

    pub fn authorize(&self, address: &Address, function: &str, arguments: HostVec<Val>, nested: &[MockAuthInvoke]) {
        self.env.mock_auths(&[MockAuth {
            address,
            invoke: &MockAuthInvoke {
                contract: &self.pool,
                fn_name: function,
                args: arguments,
                sub_invokes: nested,
            },
        }]);
    }

    pub fn deposit(&self, asset: u32, amount: u64, inner: &BytesN<32>) -> Result<u32, PoolError> {
        let arguments = (&self.user, asset, amount, inner).into_val(&self.env);
        let token = self.tokens.get(asset as usize - 1).unwrap_or(&self.tokens[0]);
        let nested = MockAuthInvoke {
            contract: token,
            fn_name: "transfer",
            args: (&self.user, &self.pool, i128::from(amount)).into_val(&self.env),
            sub_invokes: &[],
        };
        self.authorize(&self.user, "deposit", arguments, &[nested]);
        let result = outcome(self.client().try_deposit(&self.user, &asset, &amount, inner), |index| {
            index
        })?;
        let digest = spec::note::decode_digest(&inner.to_array()).expect("accepted inner is canonical");
        self.track(result, &[commitment(&digest, amount, KoalaBear::from_u32(asset))]);
        Ok(result)
    }

    pub fn fund(&self, asset: u32, amount: u64) {
        self.deposit(asset, amount, &self.random_bytes())
            .expect("funding deposit is valid");
    }

    pub fn track(&self, first_index: u32, digests: &[Digest]) {
        let mut leaves = self.leaves.borrow_mut();
        assert_eq!(first_index as usize, leaves.len());
        for digest in digests {
            self.reference.borrow_mut().plant(0, leaves.len() as u64, *digest);
            leaves.push(*digest);
        }
    }

    pub fn body(&self, action: &Action) -> Hash {
        match action {
            Action::Transfer((first, second)) => {
                let hashes = [first, second].map(|envelope| self.env.crypto().keccak256(envelope).to_array());
                self.keccak(&transfer_body(&hashes))
            }
            Action::Withdraw(recipient) => self.keccak(&text(recipient)),
            Action::Swap(order) => self.keccak(&swap_body(
                &text(&order.adapter),
                order.asset_out,
                order.minimum_out,
                &order.inner_out.to_array(),
                &self.env.crypto().keccak256(&order.route).to_array(),
            )),
        }
    }

    pub fn public_values(&self, spend: &Spend, action: &Action, pool: &Address, verifier: &Address) -> Vec<u8> {
        let context = Context {
            network: &self.env.ledger().network_id().to_array(),
            pool: &text(pool),
            verifier: &text(verifier),
            operation: action.operation(),
            expiry_ledger: spend.expiry_ledger,
            relayer: &text(&spend.relayer),
            fee: spend.fee,
            body: &self.body(action),
        };
        let binding = self.keccak(&context.encode());
        let mut elements = Vec::new();
        elements.extend([0u32; 4]);
        elements.extend((0..4).map(|limb| (spend.withdrawal >> (16 * limb)) as u32 & 0xffff));
        elements.push(spend.asset);
        elements.extend(
            binding
                .chunks_exact(2)
                .map(|pair| u32::from(pair[0]) << 8 | u32::from(pair[1])),
        );
        let digests = [
            &spend.root,
            &spend.nullifiers.0,
            &spend.nullifiers.1,
            &spend.commitments.0,
            &spend.commitments.1,
        ];
        let mut bytes: Vec<u8> = digests.iter().flat_map(|digest| digest.to_array()).collect();
        bytes.extend(elements.iter().flat_map(|element| element.to_le_bytes()));
        assert_eq!(bytes.len(), 65 * 4);
        bytes
    }

    pub fn prove(&self, spend: &mut Spend, action: &Action) {
        self.prove_as(spend, action, &self.pool, &self.verifier);
    }

    pub fn prove_as(&self, spend: &mut Spend, action: &Action, pool: &Address, verifier: &Address) {
        let mut message = STUB_MARKER.as_bytes().to_vec();
        message.extend(self.public_values(spend, action, pool, verifier));
        let mut proof = vec![0xa5; PROOF_BYTES];
        proof[..32].copy_from_slice(&self.keccak(&message));
        spend.proof = Bytes::from_slice(&self.env, &proof);
    }

    pub fn unsigned(&self, withdrawal: u64, asset: u32, fee: u64) -> Spend {
        Spend {
            proof: Bytes::new(&self.env),
            root: self.client().root(),
            nullifiers: (self.random_bytes(), self.random_bytes()),
            commitments: (self.random_bytes(), self.random_bytes()),
            withdrawal,
            asset,
            expiry_ledger: EXPIRY,
            relayer: self.relayer.clone(),
            fee,
        }
    }

    pub fn proven(&self, withdrawal: u64, asset: u32, fee: u64, action: &Action) -> Spend {
        let mut spend = self.unsigned(withdrawal, asset, fee);
        self.prove(&mut spend, action);
        spend
    }

    pub fn transfer_action(&self) -> Action {
        Action::Transfer((self.envelope(1), self.envelope(2)))
    }

    pub fn withdraw_action(&self) -> Action {
        Action::Withdraw(self.user.clone())
    }

    pub fn route(&self, path: &[u32]) -> Bytes {
        let mut route = Bytes::new(&self.env);
        for asset in path {
            let encoded = self.tokens[*asset as usize - 1].clone().to_xdr(&self.env);
            route.append(&encoded.slice(encoded.len() - 32..));
        }
        route
    }

    pub fn order(&self, adapter: &Address, asset_in: u32, asset_out: u32, minimum_out: u64) -> Order {
        Order {
            adapter: adapter.clone(),
            asset_out,
            minimum_out,
            inner_out: self.random_bytes(),
            route: self.route(&[asset_in, asset_out]),
        }
    }

    pub fn authorize_relayer(&self, spend: &Spend, action: &Action) {
        self.approve(&spend.relayer, spend, action);
    }

    pub fn approve(&self, signer: &Address, spend: &Spend, action: &Action) {
        let public_values = self.public_values(spend, action, &self.pool, &self.verifier);
        let approval = BytesN::from_array(&self.env, &self.keccak(&public_values));
        self.authorize(signer, action.function(), (approval,).into_val(&self.env), &[]);
    }

    pub fn call(&self, spend: &Spend, action: &Action) -> Outcome {
        let client = self.client();
        match action {
            Action::Transfer(envelopes) => outcome(client.try_transfer(spend, envelopes), u64::from),
            Action::Withdraw(recipient) => outcome(client.try_withdraw(spend, recipient), u64::from),
            Action::Swap(order) => outcome(client.try_swap(spend, order), |got| got),
        }
    }

    pub fn submit(&self, spend: &Spend, action: &Action) -> Outcome {
        self.authorize_relayer(spend, action);
        let result = self.call(spend, action)?;
        let decode = |bytes: &BytesN<32>| spec::note::decode_digest(&bytes.to_array()).expect("accepted digests");
        let mut inserted = vec![decode(&spend.commitments.0), decode(&spend.commitments.1)];
        if let Action::Swap(order) = action {
            inserted.push(commitment(
                &decode(&order.inner_out),
                result,
                KoalaBear::from_u32(order.asset_out),
            ));
        }
        let first_index = self.leaves.borrow().len() as u32;
        if !matches!(action, Action::Swap(_)) {
            assert_eq!(result, u64::from(first_index));
        }
        self.track(first_index, &inserted);
        Ok(result)
    }

    pub fn fingerprint(&self) -> Vec<u8> {
        let client = self.client();
        let mut bytes = client.root().to_array().to_vec();
        bytes.extend(client.next_index().to_le_bytes());
        for asset in 1..=client.asset_count() {
            bytes.extend(client.held(&asset).to_le_bytes());
            bytes.extend(self.token(asset).balance(&self.pool).to_le_bytes());
        }
        bytes
    }

    pub fn rejects(&self, name: &str, expected: PoolError, spend: &Spend, action: &Action) {
        let before = self.fingerprint();
        let result = self.submit(spend, action);
        assert_eq!(result, Err(expected), "{name}");
        assert_eq!(self.fingerprint(), before, "{name} changed state");
        println!("reject {name}: {expected:?}");
    }

    pub fn rejects_fresh(&self, name: &str, expected: PoolError, spend: &Spend, action: &Action) {
        self.rejects(name, expected, spend, action);
        assert!(!self.client().is_spent(&spend.nullifiers.0), "{name}");
        assert!(!self.client().is_spent(&spend.nullifiers.1), "{name}");
    }

    pub fn accepts(&self, name: &str, spend: &Spend, action: &Action) -> u64 {
        let result = self
            .submit(spend, action)
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));
        self.report(name);
        assert!(self.client().is_spent(&spend.nullifiers.0));
        assert!(self.client().is_spent(&spend.nullifiers.1));
        self.matches_reference();
        self.advance(1);
        result
    }

    pub fn report(&self, name: &str) {
        let used = self.env.cost_estimate().resources();
        println!(
            "accept {name}: cpu_instructions={} memory_bytes={} ledger_entries={} write_entries={} write_bytes={} event_bytes={}",
            used.instructions,
            used.mem_bytes,
            used.memory_read_entries + used.disk_read_entries,
            used.write_entries,
            used.write_bytes,
            used.contract_events_size_bytes,
        );
    }

    pub fn matches_reference(&self) {
        assert_eq!(self.client().next_index() as usize, self.leaves.borrow().len());
        assert_eq!(
            self.client().root(),
            self.bytes(&self.reference.borrow().root()),
            "root differs from the reference"
        );
    }
}

pub fn non_canonical(env: &Env) -> BytesN<32> {
    let mut bytes = [0u8; 32];
    bytes[28..].copy_from_slice(&KoalaBear::ORDER_U32.to_le_bytes());
    BytesN::from_array(env, &bytes)
}
