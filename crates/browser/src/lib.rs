use p3_field::PrimeField32;
use prover::{Digest, Input, Membership, Output, Secrets, Witness, random_secrets};
use spec::binding::HASH_BYTES;
use spec::note::{DIGEST_BYTES, TREE_DEPTH, decode_digest, encode_digest};
use wasm_bindgen::prelude::*;

const NOTES_PER_SIDE: usize = 2;
const PATH_BYTES: usize = TREE_DEPTH * DIGEST_BYTES;

#[wasm_bindgen]
pub struct SpendRequest {
    inputs: Vec<Input>,
    outputs: Vec<Output>,
    root: Digest,
    withdrawal: u64,
    asset: u32,
    binding: [u8; HASH_BYTES],
}

#[wasm_bindgen]
pub struct SpendResult {
    proof: Vec<u8>,
    public_values: Vec<u8>,
    nullifiers: Vec<u8>,
    commitments: Vec<u8>,
    public_asset: u32,
}

fn failure(message: impl core::fmt::Display) -> JsError {
    JsError::new(&message.to_string())
}

fn sized<const LENGTH: usize>(name: &str, bytes: &[u8]) -> Result<[u8; LENGTH], JsError> {
    bytes
        .try_into()
        .map_err(|_| failure(format_args!("{name} must be {LENGTH} bytes, got {}", bytes.len())))
}

fn digest(name: &str, bytes: &[u8]) -> Result<Digest, JsError> {
    decode_digest(&sized(name, bytes)?).map_err(|_| failure(format_args!("{name} is not a canonical digest")))
}

fn pair<T>(name: &str, items: Vec<T>) -> Result<[T; NOTES_PER_SIDE], JsError> {
    let count = items.len();
    items
        .try_into()
        .map_err(|_| failure(format_args!("a spend needs {NOTES_PER_SIDE} {name}, got {count}")))
}

fn encode_pair(digests: &[Digest; NOTES_PER_SIDE]) -> Vec<u8> {
    digests.iter().flat_map(encode_digest).collect()
}

#[wasm_bindgen]
impl SpendRequest {
    #[wasm_bindgen(constructor)]
    pub fn new(root: &[u8], withdrawal: u64, asset: u32, binding: &[u8]) -> Result<SpendRequest, JsError> {
        Ok(Self {
            inputs: Vec::with_capacity(NOTES_PER_SIDE),
            outputs: Vec::with_capacity(NOTES_PER_SIDE),
            root: digest("root", root)?,
            withdrawal,
            asset,
            binding: sized("binding", binding)?,
        })
    }

    #[wasm_bindgen(js_name = addNote)]
    pub fn add_note(
        &mut self,
        spend_key: &[u8],
        nullifier_key: &[u8],
        blinding: &[u8],
        value: u64,
        leaf_index: u32,
        siblings: &[u8],
    ) -> Result<(), JsError> {
        let path: [u8; PATH_BYTES] = sized("siblings", siblings)?;
        let mut membership = Membership {
            leaf_index,
            siblings: [Digest::default(); TREE_DEPTH],
        };
        for (sibling, bytes) in membership.siblings.iter_mut().zip(path.chunks_exact(DIGEST_BYTES)) {
            *sibling = digest("sibling", bytes)?;
        }
        let secrets = Secrets {
            spend_key: digest("spendKey", spend_key)?,
            nullifier_key: digest("nullifierKey", nullifier_key)?,
            blinding: digest("blinding", blinding)?,
        };
        self.inputs.push(Input::Note {
            secrets,
            value,
            membership,
        });
        Ok(())
    }

    #[wasm_bindgen(js_name = addDummy)]
    pub fn add_dummy(&mut self) -> Result<(), JsError> {
        let secrets = random_secrets().map_err(failure)?;
        self.inputs.push(Input::Dummy { secrets });
        Ok(())
    }

    #[wasm_bindgen(js_name = addOutput)]
    pub fn add_output(&mut self, owner: &[u8], value: u64, blinding: &[u8]) -> Result<(), JsError> {
        self.outputs.push(Output {
            owner: digest("owner", owner)?,
            value,
            blinding: digest("blinding", blinding)?,
        });
        Ok(())
    }

    pub fn prove(self) -> Result<SpendResult, JsError> {
        let witness = Witness {
            inputs: pair("inputs", self.inputs)?,
            outputs: pair("outputs", self.outputs)?,
            root: self.root,
            withdrawal: self.withdrawal,
            asset: self.asset,
            binding: self.binding,
        };
        let spend = prover::prove(&witness).map_err(failure)?;
        Ok(SpendResult {
            public_values: spend.statement.to_bytes().to_vec(),
            nullifiers: encode_pair(&spend.statement.nullifiers),
            commitments: encode_pair(&spend.statement.commitments),
            public_asset: spend.statement.asset.as_canonical_u32(),
            proof: spend.bytes,
        })
    }
}

#[wasm_bindgen]
impl SpendResult {
    #[wasm_bindgen(getter)]
    pub fn proof(&self) -> Vec<u8> {
        self.proof.clone()
    }

    #[wasm_bindgen(getter, js_name = publicValues)]
    pub fn public_values(&self) -> Vec<u8> {
        self.public_values.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn nullifiers(&self) -> Vec<u8> {
        self.nullifiers.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn commitments(&self) -> Vec<u8> {
        self.commitments.clone()
    }

    #[wasm_bindgen(getter, js_name = publicAsset)]
    pub fn public_asset(&self) -> u32 {
        self.public_asset
    }
}

#[wasm_bindgen]
pub fn verify(public_values: &[u8], proof: &[u8]) -> Result<(), JsError> {
    prover::verify_encoded(public_values, proof).map_err(failure)
}
