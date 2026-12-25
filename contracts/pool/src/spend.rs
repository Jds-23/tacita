use p3_field::{PrimeCharacteristicRing, PrimeField32};
use p3_koala_bear::KoalaBear;
use soroban_sdk::{Address, Bytes, BytesN, Env, IntoVal};
use spec::binding::{ADDRESS_BYTES, AddressText, Context, Hash, Operation};
use spec::hash::Digest;
use spec::note::{PRIVATE_ASSET, decode_digest};
use statement::layout::{BINDING_ELEMENTS, PublicStatement};

use crate::error::PoolError;
use crate::storage;
use crate::tree;
use crate::types::{Spend, VerifierClient};

const ACCOUNT_PREFIX: u8 = b'G';
const CONTRACT_PREFIX: u8 = b'C';
const NO_DEPOSIT: u64 = 0;

pub fn digest(bytes: &BytesN<32>) -> Result<Digest, PoolError> {
    Ok(decode_digest(&bytes.to_array())?)
}

pub fn address_text(address: &Address) -> Result<AddressText, PoolError> {
    let text = address.to_string();
    if text.len() as usize != ADDRESS_BYTES {
        return Err(PoolError::UnsupportedAddress);
    }
    let mut bytes = [0u8; ADDRESS_BYTES];
    text.copy_into_slice(&mut bytes);
    if bytes[0] != ACCOUNT_PREFIX && bytes[0] != CONTRACT_PREFIX {
        return Err(PoolError::UnsupportedAddress);
    }
    Ok(bytes)
}

pub fn keccak(env: &Env, bytes: &Bytes) -> Hash {
    env.crypto().keccak256(bytes).to_array()
}

pub fn keccak_slice(env: &Env, bytes: &[u8]) -> Hash {
    keccak(env, &Bytes::from_slice(env, bytes))
}

fn binding(env: &Env, spend: &Spend, operation: Operation, body: &[u8]) -> Result<Hash, PoolError> {
    let context = Context {
        network: &env.ledger().network_id().to_array(),
        pool: &address_text(&env.current_contract_address())?,
        verifier: &address_text(&storage::verifier(env))?,
        operation,
        expiry_ledger: spend.expiry_ledger,
        relayer: &address_text(&spend.relayer)?,
        fee: spend.fee,
        body: &keccak_slice(env, body),
    };
    Ok(keccak_slice(env, &context.encode()))
}

fn binding_limbs(binding: &Hash) -> [u16; BINDING_ELEMENTS] {
    core::array::from_fn(|index| u16::from_be_bytes([binding[2 * index], binding[2 * index + 1]]))
}

fn encode(env: &Env, statement: &PublicStatement) -> Bytes {
    let mut bytes = Bytes::new(env);
    for element in statement.to_elements() {
        bytes.extend_from_array(&element.as_canonical_u32().to_le_bytes());
    }
    bytes
}

pub fn require_public_amount(spend: &Spend) -> Result<(), PoolError> {
    if spend.withdrawal == 0 {
        return Err(PoolError::ZeroAmount);
    }
    if spend.fee >= spend.withdrawal {
        return Err(PoolError::FeeNotBelowWithdrawal);
    }
    if spend.asset == PRIVATE_ASSET {
        return Err(PoolError::UnknownAsset);
    }
    Ok(())
}

pub fn require_private(spend: &Spend) -> Result<(), PoolError> {
    if spend.withdrawal != 0 || spend.fee != 0 || spend.asset != PRIVATE_ASSET {
        return Err(PoolError::TransferNotPrivate);
    }
    Ok(())
}

pub fn authorize(env: &Env, spend: &Spend, operation: Operation, body: &[u8]) -> Result<[Digest; 2], PoolError> {
    if env.ledger().sequence() > spend.expiry_ledger {
        return Err(PoolError::Expired);
    }
    let statement = PublicStatement {
        root: digest(&spend.root)?,
        nullifiers: [digest(&spend.nullifiers.0)?, digest(&spend.nullifiers.1)?],
        commitments: [digest(&spend.commitments.0)?, digest(&spend.commitments.1)?],
        deposit: NO_DEPOSIT,
        withdrawal: spend.withdrawal,
        asset: KoalaBear::from_u32(spend.asset),
        binding: binding_limbs(&binding(env, spend, operation, body)?),
    };
    let public_values = encode(env, &statement);
    let approval = BytesN::from_array(env, &keccak(env, &public_values));
    spend.relayer.require_auth_for_args((approval,).into_val(env));
    if spend.nullifiers.0 == spend.nullifiers.1 {
        return Err(PoolError::EqualNullifiers);
    }
    if !tree::load(env).is_known_root(&spend.root) {
        return Err(PoolError::UnknownRoot);
    }
    storage::spend_nullifier(env, &spend.nullifiers.0)?;
    storage::spend_nullifier(env, &spend.nullifiers.1)?;
    let verifier = VerifierClient::new(env, &storage::verifier(env));
    match verifier.try_verify(&public_values, &spend.proof) {
        Ok(Ok(())) => Ok(statement.commitments),
        _ => Err(PoolError::ProofRejected),
    }
}
