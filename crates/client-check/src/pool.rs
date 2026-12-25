use std::collections::{BTreeMap, BTreeSet, VecDeque};

use api::encoding::{Amount, Hex32};
use api::pool::{DepositCall, EventBody, PoolEvent, SpendCall};
use client::context::{PoolContext, StellarAddress, keccak};
use client::envelope::ENVELOPE_BYTES;
use client::note::commit;
use client::request::{InputWitness, Prover, SpendWitness, Statement, limbs};
use client::tree::{Tree, root_from_path};
use client::wallet::Batch;
use p3_field::{PrimeCharacteristicRing, PrimeField32};
use p3_koala_bear::KoalaBear;
use spec::binding::{Context, Hash, Operation, swap_body, transfer_body};
use spec::hash::Digest;
use spec::note::{self, PRIVATE_ASSET, decode_digest, encode_digest};

pub const POOL: &str = "CAAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQC526";
pub const OTHER_POOL: &str = "CABAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAFNSZ";
pub const VERIFIER: &str = "CABQGAYDAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDAMBQGCK3";
pub const ADAPTER: &str = "CACAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAIBAEAQCAINCW";
pub const RELAYER: &str = "GACQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKBIFAUCQKG7N";
pub const RECIPIENT: &str = "GADAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDAMBQGAYDANWXK";
pub const ASSETS: u32 = 3;
pub const ROUTE: &[u8] = b"route";

const ROOT_HISTORY: usize = 256;
const STUB_DOMAIN: &[u8] = b"stub proof";
const SWAP_NUMERATOR: u64 = 3;
const SWAP_DENOMINATOR: u64 = 2;

pub fn context(tag: u8) -> PoolContext {
    let pool = if tag == 1 { POOL } else { OTHER_POOL };
    PoolContext {
        network: keccak(b"simulated network"),
        pool: StellarAddress::parse_contract(pool).expect("pool"),
        verifier: StellarAddress::parse_contract(VERIFIER).expect("verifier"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolError {
    Asset,
    Amount,
    Canonical,
    Duplicate,
    Expired,
    Root,
    Spent,
    Fee,
    Proof,
    Address,
    Envelope,
    Held,
    Output,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnsatisfiedRelation(&'static str);

pub struct StubProver;

struct Public<'a> {
    root: &'a Digest,
    nullifiers: &'a [Digest; 2],
    commitments: &'a [Digest; 2],
    withdrawal: u64,
    asset: u32,
    binding: &'a Hash,
}

impl Public<'_> {
    fn proof(&self) -> Vec<u8> {
        let mut bytes = STUB_DOMAIN.to_vec();
        bytes.extend(encode_digest(self.root));
        bytes.extend(self.nullifiers.iter().flat_map(encode_digest));
        bytes.extend(self.commitments.iter().flat_map(encode_digest));
        bytes.extend(self.withdrawal.to_be_bytes());
        bytes.extend(self.asset.to_be_bytes());
        bytes.extend(self.binding);
        keccak(&bytes).to_vec()
    }
}

fn require(condition: bool, name: &'static str) -> Result<(), UnsatisfiedRelation> {
    if condition {
        Ok(())
    } else {
        Err(UnsatisfiedRelation(name))
    }
}

fn check_input(
    input: &InputWitness,
    (owner, nullifier_key): (&Digest, &Digest),
    asset: KoalaBear,
    root: &Digest,
) -> Result<Digest, UnsatisfiedRelation> {
    let inner = note::inner(owner, &input.blinding.expose());
    let commitment = note::commitment(&inner, input.value, asset);
    if input.dummy {
        require(input.value == 0, "dummy value")?;
    } else {
        let computed = root_from_path(&commitment, input.leaf_index as usize, &input.path);
        require(computed == *root, "membership")?;
    }
    Ok(note::nullifier(nullifier_key, &commitment))
}

impl Prover for StubProver {
    type Error = UnsatisfiedRelation;

    fn prove(&self, statement: &Statement, witness: &SpendWitness) -> Result<Vec<u8>, UnsatisfiedRelation> {
        let asset = KoalaBear::from_u32(witness.asset);
        let nullifier_key = witness.nullifier_key.expose();
        let owner = note::owner(&note::authority(&witness.spend_key.expose()), &nullifier_key);
        for (input, nullifier) in witness.inputs.iter().zip(&statement.nullifiers) {
            let computed = check_input(input, (&owner, &nullifier_key), asset, &statement.root)?;
            require(computed == *nullifier, "nullifier")?;
        }
        for (output, commitment) in witness.outputs.iter().zip(&statement.commitments) {
            let inner = note::inner(&output.owner, &output.blinding.expose());
            require(
                note::commitment(&inner, output.value, asset) == *commitment,
                "output commitment",
            )?;
        }
        let received: u128 = witness.inputs.iter().map(|input| u128::from(input.value)).sum();
        let sent: u128 = witness.outputs.iter().map(|output| u128::from(output.value)).sum();
        require(received == sent + u128::from(statement.withdrawal), "conservation")?;
        let public_asset = if statement.withdrawal == 0 {
            PRIVATE_ASSET
        } else {
            witness.asset
        };
        require(statement.asset == public_asset, "public asset")?;
        let binding: Vec<u8> = limbs(&statement.binding)
            .iter()
            .flat_map(|limb| limb.to_be_bytes())
            .collect();
        require(binding == statement.binding, "binding limbs")?;
        Ok(Public {
            root: &statement.root,
            nullifiers: &statement.nullifiers,
            commitments: &statement.commitments,
            withdrawal: statement.withdrawal,
            asset: statement.asset,
            binding: &statement.binding,
        }
        .proof())
    }
}

pub struct SimulatedPool {
    context: PoolContext,
    tree: Tree,
    roots: VecDeque<(u32, Digest)>,
    spent: BTreeSet<Hex32>,
    recorded: BTreeSet<[u8; 32]>,
    held: BTreeMap<u32, u64>,
    pub ledger: u32,
    pub events: Vec<PoolEvent>,
}

fn decode(value: &Hex32) -> Result<Digest, PoolError> {
    decode_digest(&value.0).map_err(|_| PoolError::Canonical)
}

fn address(text: &str) -> Result<StellarAddress, PoolError> {
    StellarAddress::parse(text).map_err(|_| PoolError::Address)
}

fn listed(asset: u32) -> bool {
    (1..=ASSETS).contains(&asset)
}

pub fn quote(sold: u64) -> u64 {
    sold / SWAP_DENOMINATOR * SWAP_NUMERATOR
}

impl SimulatedPool {
    pub fn new() -> Self {
        Self::with_context(context(1))
    }

    pub fn with_context(context: PoolContext) -> Self {
        let tree = Tree::new();
        Self {
            context,
            roots: VecDeque::from([(1, tree.root())]),
            tree,
            spent: BTreeSet::new(),
            recorded: BTreeSet::new(),
            held: BTreeMap::new(),
            ledger: 1,
            events: Vec::new(),
        }
    }

    pub fn held(&self, asset: u32) -> u64 {
        self.held.get(&asset).copied().unwrap_or(0)
    }

    pub fn batch(&self, from: u32) -> Batch {
        Batch {
            events: self
                .events
                .iter()
                .filter(|event| event.first_leaf >= from)
                .cloned()
                .collect(),
            next_index: self.next_index(),
            root: Hex32(encode_digest(&self.tree.root())),
            ledger: self.ledger,
        }
    }

    pub fn leaf(&self, index: u32) -> Option<&Digest> {
        self.tree.leaf(index as usize)
    }

    pub fn next_index(&self) -> u32 {
        u32::try_from(self.tree.len()).expect("simulated tree is small")
    }

    fn insert(&mut self, commitments: &[Digest], unchecked: &[Digest]) -> Result<u32, PoolError> {
        let first = self.next_index();
        let encoded: Vec<_> = commitments.iter().map(encode_digest).collect();
        for (index, commitment) in encoded.iter().enumerate() {
            if self.recorded.contains(commitment) || encoded[..index].contains(commitment) {
                return Err(PoolError::Duplicate);
            }
        }
        self.recorded.extend(encoded);
        self.tree.append(commitments).expect("simulated tree has room");
        self.tree.append(unchecked).expect("simulated tree has room");
        let root = self.tree.root();
        match self.roots.back_mut() {
            Some((ledger, stored)) if *ledger == self.ledger => *stored = root,
            _ => self.roots.push_back((self.ledger, root)),
        }
        while self.roots.len() > ROOT_HISTORY {
            self.roots.pop_front();
        }
        Ok(first)
    }

    fn emit(&mut self, first_leaf: u32, body: EventBody) {
        let mut transaction = [0; 32];
        transaction[..4].copy_from_slice(&first_leaf.to_be_bytes());
        self.events.push(PoolEvent {
            first_leaf,
            ledger: self.ledger,
            transaction: Hex32(transaction),
            body,
        });
    }

    pub fn deposit(&mut self, call: &DepositCall) -> Result<u32, PoolError> {
        if !listed(call.asset) {
            return Err(PoolError::Asset);
        }
        let held = self.held(call.asset).checked_add(call.amount.0);
        let held = held.filter(|_| call.amount.0 > 0).ok_or(PoolError::Amount)?;
        let commitment = commit(&decode(&call.inner)?, call.amount.0, call.asset).ok_or(PoolError::Asset)?;
        let first = self.insert(&[commitment], &[])?;
        self.held.insert(call.asset, held);
        self.emit(
            first,
            EventBody::Deposit {
                asset: call.asset,
                amount: call.amount,
                inner: call.inner,
                commitment: Hex32(encode_digest(&commitment)),
            },
        );
        Ok(first)
    }

    fn binding(&self, call: &SpendCall) -> Result<Hash, PoolError> {
        let (operation, body) = match call {
            SpendCall::Transfer { envelopes, .. } => {
                let hashes = [keccak(&envelopes[0].0), keccak(&envelopes[1].0)];
                (Operation::Transfer, transfer_body(&hashes).to_vec())
            }
            SpendCall::Withdraw { recipient, .. } => (Operation::Withdraw, address(recipient)?.text().to_vec()),
            SpendCall::Swap { order, .. } => (
                Operation::Swap,
                swap_body(
                    address(&order.adapter)?.text(),
                    order.asset_out,
                    order.minimum_out.0,
                    &order.inner_out.0,
                    &keccak(&order.route.0),
                )
                .to_vec(),
            ),
        };
        let spend = call.spend();
        let relayer = address(&spend.relayer)?;
        let context = Context {
            network: &self.context.network,
            pool: self.context.pool.text(),
            verifier: self.context.verifier.text(),
            operation,
            expiry_ledger: spend.expiry_ledger,
            relayer: relayer.text(),
            fee: spend.fee.0,
            body: &keccak(&body),
        };
        Ok(keccak(&context.encode()))
    }

    pub fn accept_proof(&self, call: &SpendCall) -> Result<SpendCall, PoolError> {
        let spend = call.spend();
        let mut accepted = call.clone();
        accepted.spend_mut().proof.0 = Public {
            root: &decode(&spend.root)?,
            nullifiers: &[decode(&spend.nullifiers[0])?, decode(&spend.nullifiers[1])?],
            commitments: &[decode(&spend.commitments[0])?, decode(&spend.commitments[1])?],
            withdrawal: spend.withdrawal.0,
            asset: spend.asset,
            binding: &self.binding(call)?,
        }
        .proof();
        Ok(accepted)
    }

    pub fn check(&self, call: &SpendCall) -> Result<[Digest; 2], PoolError> {
        let spend = call.spend();
        let root = decode(&spend.root)?;
        let nullifiers = [decode(&spend.nullifiers[0])?, decode(&spend.nullifiers[1])?];
        let commitments = [decode(&spend.commitments[0])?, decode(&spend.commitments[1])?];
        if self.ledger > spend.expiry_ledger {
            return Err(PoolError::Expired);
        }
        if !self.roots.iter().any(|(_, known)| *known == root) {
            return Err(PoolError::Root);
        }
        if nullifiers[0] == nullifiers[1] || spend.nullifiers.iter().any(|value| self.spent.contains(value)) {
            return Err(PoolError::Spent);
        }
        if let SpendCall::Transfer { envelopes, .. } = call {
            if spend.withdrawal.0 != 0 || spend.fee.0 != 0 || spend.asset != PRIVATE_ASSET {
                return Err(PoolError::Fee);
            }
            if envelopes.iter().any(|envelope| envelope.0.len() != ENVELOPE_BYTES) {
                return Err(PoolError::Envelope);
            }
        } else {
            if spend.fee.0 >= spend.withdrawal.0 {
                return Err(PoolError::Fee);
            }
            if !listed(spend.asset) || spend.asset >= KoalaBear::ORDER_U32 {
                return Err(PoolError::Asset);
            }
            if self.held(spend.asset) < spend.withdrawal.0 {
                return Err(PoolError::Held);
            }
        }
        let expected = Public {
            root: &root,
            nullifiers: &nullifiers,
            commitments: &commitments,
            withdrawal: spend.withdrawal.0,
            asset: spend.asset,
            binding: &self.binding(call)?,
        }
        .proof();
        if expected == spend.proof.0 {
            Ok(commitments)
        } else {
            Err(PoolError::Proof)
        }
    }

    pub fn spend(&mut self, call: &SpendCall) -> Result<u32, PoolError> {
        let commitments = self.check(call)?;
        let spend = call.spend();
        let mut output = Vec::new();
        let mut bought = None;
        if let SpendCall::Swap { order, .. } = call {
            if !listed(order.asset_out) || order.asset_out == spend.asset {
                return Err(PoolError::Asset);
            }
            let got = quote(spend.withdrawal.0 - spend.fee.0);
            if got == 0 || got < order.minimum_out.0 {
                return Err(PoolError::Output);
            }
            let held = self.held(order.asset_out).checked_add(got).ok_or(PoolError::Held)?;
            let inner = decode(&order.inner_out)?;
            output.push(commit(&inner, got, order.asset_out).ok_or(PoolError::Asset)?);
            bought = Some((order, got, held));
        }
        let first = self.insert(&commitments, &output)?;
        self.spent.extend(spend.nullifiers);
        if spend.withdrawal.0 > 0 {
            *self.held.get_mut(&spend.asset).expect("checked") -= spend.withdrawal.0;
        }
        let body = match call {
            SpendCall::Transfer { envelopes, .. } => EventBody::Transfer {
                nullifiers: spend.nullifiers,
                commitments: spend.commitments,
                envelopes: envelopes.clone(),
            },
            SpendCall::Withdraw { recipient, .. } => EventBody::Withdraw {
                nullifiers: spend.nullifiers,
                commitments: spend.commitments,
                asset: spend.asset,
                withdrawal: spend.withdrawal,
                fee: spend.fee,
                recipient: recipient.clone(),
            },
            SpendCall::Swap { .. } => {
                let (order, got, held) = bought.expect("swap was priced");
                self.held.insert(order.asset_out, held);
                EventBody::Swap {
                    nullifiers: spend.nullifiers,
                    commitments: [
                        spend.commitments[0],
                        spend.commitments[1],
                        Hex32(encode_digest(&output[0])),
                    ],
                    asset_in: spend.asset,
                    asset_out: order.asset_out,
                    withdrawal: spend.withdrawal,
                    fee: spend.fee,
                    got: Amount(got),
                    inner_out: order.inner_out,
                }
            }
        };
        self.emit(first, body);
        Ok(first)
    }
}
