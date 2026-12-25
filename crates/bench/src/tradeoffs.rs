use p3_field::PrimeCharacteristicRing;
use p3_koala_bear::KoalaBear;
use proof_system::config::{Parameters, SPEND_PARAMETERS};
use proof_system::wire::encode;
use statement::air::SpendAir;
use statement::baseline::{FibonacciAir, generate};

use crate::harness::{Case, Deployment, case, prove_case, public_bytes};
use crate::security;

const CONFIGURATIONS: [(usize, usize); 14] = [
    (4, 22),
    (6, 14),
    (8, 11),
    (4, 42),
    (5, 34),
    (6, 28),
    (7, 24),
    (8, 22),
    (8, 24),
    (9, 20),
    (6, 32),
    (5, 44),
    (4, 54),
    (8, 28),
];
const SHORT_CHAIN: u32 = 100;
const LONG_CHAIN: u32 = 1000;

pub fn run(tunable_path: &str, baseline_path: &str) {
    let tunable = Deployment::new(tunable_path, false);
    let spend = case(&fixture::spend());
    let public = public_bytes(&spend.public);
    println!("log_blowup,queries,proven_bits,conjectured_bits,cpu_instructions,memory_bytes,proof_bytes,prove_ms");
    for (log_blowup, queries) in CONFIGURATIONS {
        let parameters = Parameters {
            log_blowup,
            queries,
            ..SPEND_PARAMETERS
        };
        let bits = security::evaluate(&parameters);
        let (proof, elapsed) = prove_case(&parameters, &SpendAir::new(), &spend);
        let bytes = encode(&proof);
        let prefix = [log_blowup as u32, queries as u32];
        let execution = tunable.execute("verify_with", &prefix, &public, &bytes);
        assert!(execution.outcome.is_ok());
        println!(
            "{log_blowup},{queries},{},{},{},{},{},{}",
            bits.proven,
            bits.conjectured,
            execution.cpu_instructions,
            execution.memory_bytes,
            bytes.len(),
            elapsed.as_millis()
        );
    }
    let per_compression =
        (tunable.hash_chain(LONG_CHAIN) - tunable.hash_chain(SHORT_CHAIN)) / i64::from(LONG_CHAIN - SHORT_CHAIN);
    println!("poseidon2 compression cpu_instructions={per_compression}");
    let baseline = Deployment::new(baseline_path, true);
    let (trace, public) = generate(KoalaBear::ONE, KoalaBear::TWO);
    let small = Case { trace, public };
    let (proof, elapsed) = prove_case(&SPEND_PARAMETERS, &FibonacciAir, &small);
    let bytes = encode(&proof);
    let execution = baseline.execute("verify", &[], &public_bytes(&small.public), &bytes);
    assert!(execution.outcome.is_ok());
    println!(
        "baseline two-column air: cpu_instructions={} memory_bytes={} proof_bytes={} wasm_bytes={} prove_ms={}",
        execution.cpu_instructions,
        execution.memory_bytes,
        bytes.len(),
        baseline.wasm_bytes(),
        elapsed.as_millis()
    );
}
