use std::path::Path;

use prover::prove;
use serde_json::{Value, json};
use spec::hash::Digest;
use spec::note::encode_digest;
use statement::witness::{Input, Witness};

use crate::harness::Deployment;

const TAMPERED_BYTE: usize = 40_000;
const HEX_RADIX: u32 = 16;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    assert_eq!(text.len() % 2, 0);
    (0..text.len() / 2)
        .map(|index| u8::from_str_radix(&text[2 * index..2 * index + 2], HEX_RADIX).expect("file is hexadecimal"))
        .collect()
}

fn write(directory: &Path, name: &str, content: &str) {
    std::fs::write(directory.join(name), content).expect("output file is writable");
}

fn witness_json(witness: &Witness) -> Value {
    let digest = |digest: &Digest| hex(&encode_digest(digest));
    let inputs = witness.inputs.each_ref().map(|input| match input {
        Input::Dummy { .. } => json!({ "kind": "dummy" }),
        Input::Note {
            secrets,
            value,
            membership,
        } => json!({
            "kind": "note",
            "spendKey": digest(&secrets.spend_key),
            "nullifierKey": digest(&secrets.nullifier_key),
            "blinding": digest(&secrets.blinding),
            "value": value.to_string(),
            "leafIndex": membership.leaf_index,
            "siblings": membership.siblings.each_ref().map(digest),
        }),
    });
    let outputs = witness.outputs.each_ref().map(|output| {
        json!({
            "owner": digest(&output.owner),
            "value": output.value.to_string(),
            "blinding": digest(&output.blinding),
        })
    });
    json!({
        "inputs": inputs,
        "outputs": outputs,
        "root": digest(&witness.root),
        "withdrawal": witness.withdrawal.to_string(),
        "asset": witness.asset,
        "binding": hex(&witness.binding),
    })
}

pub fn run(directory: &str) {
    let directory = Path::new(directory);
    std::fs::create_dir_all(directory).expect("output directory is writable");
    let spend = fixture::spend().witness;
    let proof = prove(&spend).expect("fixture is a valid spend");
    let mut tampered = proof.bytes.clone();
    tampered[TAMPERED_BYTE] ^= 1;
    write(directory, "public.hex", &hex(&proof.statement.to_bytes()));
    write(directory, "proof.hex", &hex(&proof.bytes));
    write(directory, "tampered.hex", &hex(&tampered));
    write(directory, "spend.json", &witness_json(&spend).to_string());
    let transfer = fixture::transfer().witness;
    write(directory, "transfer.json", &witness_json(&transfer).to_string());
    println!("exported to {}", directory.display());
}

pub fn accept(wasm_path: &str, public_path: &str, proof_path: &str) {
    let read = |path: &str| unhex(std::fs::read_to_string(path).expect("input file is readable").trim());
    let execution = Deployment::new(wasm_path).execute(&read(public_path), &read(proof_path));
    assert!(execution.outcome.is_ok(), "{:?}", execution.outcome);
    println!(
        "contract accepts {proof_path}: cpu_instructions={}",
        execution.cpu_instructions
    );
}
