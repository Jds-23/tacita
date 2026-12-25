use std::sync::Mutex;

use p3_uni_stark::prove;
use proof_system::config::{SPEND_PARAMETERS, build};
use proof_system::verifier::verify;
use proof_system::wire::{Shape, decode, encode};
use rand::SeedableRng;
use rand::rngs::StdRng;
use statement::air::SpendAir;
use statement::layout::TRACE_COLUMNS;
use statement::schedule::LOG_TRACE_ROWS;
use statement::witness::generate;

const SEED_BYTES: usize = 32;
const SEEDS: usize = 2;
const QUOTIENT_CHUNKS: usize = 8;

static SEED: Mutex<[u8; SEED_BYTES * SEEDS]> = Mutex::new([0; SEED_BYTES * SEEDS]);
static PROOF: Mutex<Vec<u8>> = Mutex::new(Vec::new());

fn randomness() -> [StdRng; SEEDS] {
    let seed = SEED.lock().expect("single-threaded");
    core::array::from_fn(|index| {
        let start = index * SEED_BYTES;
        StdRng::from_seed(
            seed[start..start + SEED_BYTES]
                .try_into()
                .expect("seed length is fixed"),
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn seed_pointer() -> *mut u8 {
    SEED.lock().expect("single-threaded").as_mut_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn prove_fixture() -> usize {
    let fixture = fixture::spend();
    let (trace, statement) = generate(
        &fixture.witness,
        fixture.root,
        fixture.deposit,
        fixture.withdrawal,
        fixture.binding,
    )
    .expect("fixture is a valid spend");
    let config = build(&SPEND_PARAMETERS, randomness());
    let proof = prove(&config, &SpendAir::new(), trace, &statement.to_elements()).expect("budget holds");
    let bytes = encode(&proof);
    let length = bytes.len();
    *PROOF.lock().expect("single-threaded") = bytes;
    length
}

#[unsafe(no_mangle)]
pub extern "C" fn verify_fixture() -> u32 {
    let fixture = fixture::spend();
    let (_, statement) = generate(
        &fixture.witness,
        fixture.root,
        fixture.deposit,
        fixture.withdrawal,
        fixture.binding,
    )
    .expect("fixture is a valid spend");
    verify_proof(&statement.to_elements())
}

#[inline(never)]
fn verify_proof(public: &[proof_system::config::Val]) -> u32 {
    let shape = Shape {
        parameters: SPEND_PARAMETERS,
        trace_columns: TRACE_COLUMNS,
        quotient_chunks: QUOTIENT_CHUNKS,
        log_trace_rows: LOG_TRACE_ROWS,
    };
    let bytes = PROOF.lock().expect("single-threaded");
    let Ok(proof) = decode(&bytes, &shape) else { return 0 };
    let config = build(&SPEND_PARAMETERS, randomness());
    u32::from(verify(&config, &SpendAir::new(), &shape, &proof, public).is_ok())
}
