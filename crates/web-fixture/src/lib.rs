#![forbid(unsafe_code)]

use api::encoding::{Hex32, decode_hex_array, encode_hex};
use api::pool::SpendCall;
use client::context::{PoolContext, StellarAddress};
use client::note::commit;
use client::tree::Tree;
use spec::hash::Digest;
use spec::note::{decode_digest, encode_digest};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct FixtureLedger {
    context: PoolContext,
    tree: Tree,
}

fn failure(message: impl core::fmt::Display) -> JsError {
    JsError::new(&message.to_string())
}

fn digest(text: &str) -> Result<Digest, JsError> {
    decode_digest(&decode_hex_array(text).map_err(failure)?).map_err(|_| failure("digest is not canonical"))
}

#[wasm_bindgen]
impl FixtureLedger {
    #[wasm_bindgen(constructor)]
    pub fn new(network_id: &str, pool: &str, verifier: &str) -> Result<FixtureLedger, JsError> {
        Ok(Self {
            context: PoolContext {
                network: decode_hex_array(network_id).map_err(failure)?,
                pool: StellarAddress::parse_contract(pool)?,
                verifier: StellarAddress::parse_contract(verifier)?,
            },
            tree: Tree::new(),
        })
    }

    #[wasm_bindgen(getter)]
    pub fn root(&self) -> String {
        encode_hex(&encode_digest(&self.tree.root()))
    }

    #[wasm_bindgen(getter, js_name = nextIndex)]
    pub fn next_index(&self) -> usize {
        self.tree.len()
    }

    pub fn commitment(&self, inner: &str, amount: u64, asset: u32) -> Result<String, JsError> {
        let commitment = commit(&digest(inner)?, amount, asset).ok_or_else(|| failure("asset is not valid"))?;
        Ok(encode_hex(&encode_digest(&commitment)))
    }

    pub fn append(&mut self, commitments: Vec<String>) -> Result<(), JsError> {
        let leaves = commitments
            .iter()
            .map(|commitment| digest(commitment))
            .collect::<Result<Vec<_>, _>>()?;
        self.tree.append(&leaves).map_err(|_| failure("tree is full"))
    }

    pub fn verify(&self, call: JsValue) -> Result<(), JsError> {
        let call: SpendCall = serde_wasm_bindgen::from_value(call)?;
        Ok(client_prover::verify(&self.context, &call)?)
    }

    #[wasm_bindgen(js_name = isDigest)]
    pub fn is_digest(text: &str) -> bool {
        decode_hex_array(text).is_ok_and(|bytes| decode_digest(&Hex32(bytes).0).is_ok())
    }
}
