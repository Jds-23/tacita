use std::path::Path;

use proof_system::config::SPEND_PARAMETERS;
use proof_system::wire::encode;
use statement::air::SpendAir;

use crate::harness::{case, prove_case, public_bytes};

const TAMPERED_BYTE: usize = 40_000;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn run(directory: &str) {
    let directory = Path::new(directory);
    std::fs::create_dir_all(directory).expect("output directory is writable");
    let spend = case(&fixture::spend());
    let (proof, _) = prove_case(&SPEND_PARAMETERS, &SpendAir::new(), &spend);
    let bytes = encode(&proof);
    let mut tampered = bytes.clone();
    tampered[TAMPERED_BYTE] ^= 1;
    for (name, content) in [
        ("public", public_bytes(&spend.public)),
        ("proof", bytes),
        ("tampered", tampered),
    ] {
        std::fs::write(directory.join(name).with_extension("hex"), hex(&content)).expect("output file is writable");
    }
    println!("exported to {}", directory.display());
}
