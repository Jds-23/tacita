use std::time::Instant;

use fixture::Fixture;
use p3_uni_stark::verify as upstream_verify;
use proof_system::config::verifier_config;
use proof_system::spend::SPEND_SHAPE;
use proof_system::verifier::verify as driver_verify;
use proof_system::wire::decode;
use prover::{Input, ProveError, SpendProof, Witness, WitnessError, prove, verify};
use soroban_sdk::Error;
use spec::note::ELEMENT_BYTES;
use statement::air::SpendAir;
use statement::layout::PUBLIC_VALUES;

use crate::audit;
use crate::forgery;
use crate::harness::{Case, Deployment, case, public_bytes};
use crate::laboratory::{LaboratoryProof, prove_unchecked};
use crate::leak;
use crate::limbs;
use crate::mutation;
use crate::security;
use crate::vectors;

const ERROR_PUBLIC_VALUES_LENGTH: u32 = 1;
const ERROR_PROOF_LENGTH: u32 = 2;
const ERROR_TRUNCATED: u32 = 3;
const ERROR_TRAILING_BYTES: u32 = 4;
const ERROR_NON_CANONICAL: u32 = 5;
pub const ERROR_PROOF_REJECTED: u32 = 8;
pub const ERROR_LIMB_OUT_OF_RANGE: u32 = 9;
const PROOF_BYTES_LIMIT: usize = 131_072;
const WASM_BYTES_LIMIT: usize = 131_072;
const WASM_BYTES_MARGIN: usize = 4_096;
const TAMPERED_POSITIONS: usize = 96;
const DRIVER_TAMPERED_POSITIONS: usize = 1_024;
const PROVEN_SECURITY_TARGET_BITS: usize = 100;
const OLDER_BOUND_TARGET_BITS: f64 = 100.0;
const TRACE_COMMITMENT_BYTES: usize = 32 * 3;
const EQUAL_BYTES_LIMIT_PERCENT: usize = 5;

pub fn assert_rejected(deployment: &Deployment, public: &[u8], proof: &[u8], codes: &[u32]) {
    let outcome = deployment.execute(public, proof).outcome;
    let error = outcome.expect_err("tampered input must be rejected");
    assert!(
        codes.iter().any(|code| error == Error::from_contract_error(*code)),
        "unexpected error {error:?}"
    );
}

fn check_accepts(deployment: &Deployment, name: &str, fixture: &Fixture) {
    let case = case(fixture);
    let air = SpendAir::new();
    let LaboratoryProof {
        bytes,
        decoded,
        elapsed,
    } = prove_unchecked(&case);
    upstream_verify(&verifier_config(), &air, &decoded, &case.public).expect("upstream verifier accepts");
    let public = public_bytes(&case.public);
    let execution = deployment.execute(&public, &bytes);
    assert!(
        execution.outcome.is_ok(),
        "{name} must be accepted: {:?}",
        execution.outcome
    );
    println!(
        "accept {name}: cpu_instructions={} memory_bytes={} proof_bytes={} public_bytes={} prove_ms={}",
        execution.cpu_instructions,
        execution.memory_bytes,
        bytes.len(),
        public.len(),
        elapsed.as_millis()
    );
}

fn check_prover_api(deployment: &Deployment) -> SpendProof {
    let witness = fixture::spend().witness;
    let started = Instant::now();
    let first = prove(&witness).expect("fixture is a valid spend");
    let elapsed = started.elapsed();
    let second = prove(&witness).expect("fixture is a valid spend");
    assert_eq!(first.statement, second.statement);
    let equal = first
        .bytes
        .iter()
        .zip(&second.bytes)
        .filter(|(left, right)| left == right)
        .count();
    let compared = first.bytes.len().min(second.bytes.len());
    assert!(equal * 100 < compared * EQUAL_BYTES_LIMIT_PERCENT);
    for proof in [&first, &second] {
        verify(&proof.statement, &proof.bytes).expect("prover API accepts its proof");
        let execution = deployment.execute(&proof.statement.to_bytes(), &proof.bytes);
        assert!(execution.outcome.is_ok());
    }
    println!(
        "two proofs of one witness differ: equal_bytes={equal} compared_bytes={compared} api_prove_ms={}",
        elapsed.as_millis()
    );
    first
}

fn check_witness_errors() {
    let spend = fixture::spend().witness;
    let change = |edit: fn(&mut Witness)| {
        let mut witness = spend.clone();
        edit(&mut witness);
        prove(&witness).err()
    };
    let repeat: fn(&mut Witness) = |witness| {
        let dummy = Input::Dummy {
            secrets: witness.inputs[0].secrets().clone(),
        };
        witness.inputs = [dummy.clone(), dummy];
        witness.withdrawal = 0;
        for output in &mut witness.outputs {
            output.value = 0;
        }
    };
    let cases: [(fn(&mut Witness), WitnessError); 6] = [
        (|witness| witness.asset = 0, WitnessError::ReservedAsset),
        (|witness| witness.asset = u32::MAX, WitnessError::AssetOutOfRange),
        (|witness| witness.withdrawal += 1, WitnessError::BalanceMismatch),
        (|witness| witness.asset += 1, WitnessError::RootMismatch { input: 0 }),
        (
            |witness| {
                if let Input::Note { membership, .. } = &mut witness.inputs[1] {
                    membership.leaf_index ^= 1;
                }
            },
            WitnessError::RootMismatch { input: 1 },
        ),
        (repeat, WitnessError::RepeatedNullifier),
    ];
    let count = cases.len();
    for (edit, expected) in cases {
        assert_eq!(change(edit), Some(ProveError::Witness(expected)));
    }
    println!("prover API refuses invalid witnesses: {count} typed errors");
}

fn check_tampering(deployment: &Deployment, spend: &SpendProof) {
    let public = spend.statement.to_bytes().to_vec();
    let proof = &spend.bytes;
    let step = proof.len() / TAMPERED_POSITIONS;
    for position in (0..TAMPERED_POSITIONS).map(|index| index * step) {
        let mut tampered = proof.clone();
        tampered[position] ^= 1;
        assert_rejected(
            deployment,
            &public,
            &tampered,
            &[
                ERROR_PROOF_REJECTED,
                ERROR_NON_CANONICAL,
                ERROR_TRUNCATED,
                ERROR_TRAILING_BYTES,
            ],
        );
    }
    println!("contract rejects one flipped proof bit: {TAMPERED_POSITIONS} positions");
    for index in 0..PUBLIC_VALUES {
        let mut tampered = public.clone();
        tampered[index * ELEMENT_BYTES] ^= 1;
        assert_rejected(
            deployment,
            &tampered,
            proof,
            &[ERROR_PROOF_REJECTED, ERROR_NON_CANONICAL],
        );
    }
    println!("contract rejects one changed public value: {PUBLIC_VALUES} positions");
    let mut overflowing = proof.clone();
    overflowing[TRACE_COMMITMENT_BYTES..TRACE_COMMITMENT_BYTES + ELEMENT_BYTES].fill(u8::MAX);
    let mut overflowing_public = public.clone();
    overflowing_public[..ELEMENT_BYTES].fill(u8::MAX);
    let malformed: [(&[u8], &[u8], &[u32]); 10] = [
        (&public, &proof[..proof.len() - 1], &[ERROR_TRUNCATED]),
        (&public, &[], &[ERROR_TRUNCATED]),
        (&public, &[proof, &[0u8][..]].concat(), &[ERROR_TRAILING_BYTES]),
        (&public, &vec![0; PROOF_BYTES_LIMIT + 1], &[ERROR_PROOF_LENGTH]),
        (
            &public,
            &vec![0; proof.len()],
            &[ERROR_PROOF_REJECTED, ERROR_TRAILING_BYTES],
        ),
        (&public[1..], proof, &[ERROR_PUBLIC_VALUES_LENGTH]),
        (&[], proof, &[ERROR_PUBLIC_VALUES_LENGTH]),
        (
            &[&public[..], &[0u8; ELEMENT_BYTES][..]].concat(),
            proof,
            &[ERROR_PUBLIC_VALUES_LENGTH],
        ),
        (&public, &overflowing, &[ERROR_NON_CANONICAL]),
        (&overflowing_public, proof, &[ERROR_NON_CANONICAL]),
    ];
    for (public, proof, codes) in malformed {
        assert_rejected(deployment, public, proof, codes);
    }
    println!("contract rejects malformed encodings: {} cases", malformed.len());
}

fn check_driver_agreement(spend: &SpendProof) {
    let config = verifier_config();
    let air = SpendAir::new();
    let public = spend.statement.to_elements();
    let mut undecodable = 0;
    for index in 0..DRIVER_TAMPERED_POSITIONS {
        let bit = index * (spend.bytes.len() * 8 / DRIVER_TAMPERED_POSITIONS);
        let mut tampered = spend.bytes.clone();
        tampered[bit / 8] ^= 1 << (bit % 8);
        assert!(verify(&spend.statement, &tampered).is_err());
        match decode(&tampered, &SPEND_SHAPE) {
            Ok(proof) => {
                assert!(upstream_verify(&config, &air, &proof, &public).is_err());
                assert!(driver_verify(&config, &air, &SPEND_SHAPE, &proof, &public).is_err());
            }
            Err(_) => undecodable += 1,
        }
    }
    println!(
        "driver and upstream both reject flipped bits: {} positions, {undecodable} more stopped by the decoder",
        DRIVER_TAMPERED_POSITIONS - undecodable
    );
}

fn check_forgeries(deployment: &Deployment) {
    for fixture in [fixture::spend(), fixture::transfer(), fixture::deposit()] {
        forgery::assert_settling_keeps_honest_trace(&fixture);
    }
    let forgeries = forgery::all();
    for forgery in &forgeries {
        let forged = forgery.case();
        let violated = audit::violated_rows(&forged.trace, &forged.public);
        assert_eq!(violated, forgery.violated, "{}", forgery.name);
        reject_forged_proof(deployment, &forged);
        println!("reject {}: violated_rows={violated:?}", forgery.name);
    }
    println!("cheating witnesses rejected: {}", forgeries.len());
}

fn reject_forged_proof(deployment: &Deployment, forged: &Case) {
    let config = verifier_config();
    let air = SpendAir::new();
    let LaboratoryProof { bytes, decoded, .. } = prove_unchecked(forged);
    assert!(upstream_verify(&config, &air, &decoded, &forged.public).is_err());
    assert!(driver_verify(&config, &air, &SPEND_SHAPE, &decoded, &forged.public).is_err());
    assert_rejected(
        deployment,
        &public_bytes(&forged.public),
        &bytes,
        &[ERROR_PROOF_REJECTED],
    );
}

fn check_security() {
    let bits = security::evaluate();
    println!(
        "security bits: proven={} proven_under_bciks20={:.2} conjectured={} hiding_rows_required={}",
        bits.proven,
        bits.proven_older_bound,
        bits.conjectured,
        security::hiding_rows_required()
    );
    assert!(bits.proven >= PROVEN_SECURITY_TARGET_BITS);
    assert!(bits.proven_older_bound >= OLDER_BOUND_TARGET_BITS);
}

fn check_permutation() {
    use p3_field::PrimeCharacteristicRing;
    use p3_koala_bear::{KoalaBear, default_koalabear_poseidon2_16};
    use p3_symmetric::Permutation;
    let input: spec::hash::State = core::array::from_fn(KoalaBear::from_usize);
    let mut recorded = input;
    spec::hash::permute_recorded(&mut recorded, |_| {});
    assert_eq!(recorded, default_koalabear_poseidon2_16().permute(input));
    println!("poseidon2 permutation matches plonky3");
}

fn check_constraints() {
    for (name, fixture) in [("spend", fixture::spend()), ("transfer", fixture::transfer())] {
        let case = case(&fixture);
        let cells = audit::mutate_every_cell(&case.trace, &case.public);
        println!("constraint audit of {name}: constrained_cells={cells}");
    }
    let spend = case(&fixture::spend());
    let public = audit::mutate_every_public_value(&spend.trace, &spend.public);
    println!("constraint audit of spend: constrained_public_values={public}");
}

pub fn run(wasm_path: &str, vectors_path: &str) {
    let deployment = Deployment::new(wasm_path);
    println!("verifier wasm_bytes={}", deployment.wasm_bytes());
    assert!(deployment.wasm_bytes() + WASM_BYTES_MARGIN <= WASM_BYTES_LIMIT);
    check_permutation();
    vectors::check(vectors_path);
    check_security();
    check_constraints();
    check_accepts(&deployment, "two inputs with withdrawal", &fixture::spend());
    check_accepts(&deployment, "deposit with two dummy inputs", &fixture::deposit());
    check_accepts(
        &deployment,
        "private transfer with one dummy input",
        &fixture::transfer(),
    );
    let spend = check_prover_api(&deployment);
    limbs::check(&deployment, &spend);
    check_witness_errors();
    check_tampering(&deployment, &spend);
    mutation::check(&spend);
    check_driver_agreement(&spend);
    leak::check();
    check_forgeries(&deployment);
    println!("circuit check passed");
}
