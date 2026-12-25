use p3_uni_stark::verify as upstream_verify;
use proof_system::config::{Parameters, SPEND_PARAMETERS};
use proof_system::verifier::verify;
use proof_system::wire::{ELEMENT_BYTES, decode, encode};
use soroban_sdk::Error;
use statement::air::SpendAir;
use statement::layout::{PUBLIC_VALUES, TRACE_COLUMNS};
use statement::witness::{WitnessError, generate};

use crate::audit;
use crate::harness::{Case, Deployment, case, fresh_config, prove_case, public_bytes, shape};
use crate::security;

const ERROR_PUBLIC_VALUES_LENGTH: u32 = 1;
const ERROR_PROOF_LENGTH: u32 = 2;
const ERROR_TRUNCATED: u32 = 3;
const ERROR_TRAILING_BYTES: u32 = 4;
const ERROR_NON_CANONICAL: u32 = 5;
const ERROR_PROOF_REJECTED: u32 = 8;
const PROOF_BYTES_LIMIT: usize = 131_072;
const TAMPERED_POSITIONS: usize = 96;
const PROVEN_SECURITY_TARGET_BITS: usize = 100;
const TRACE_COMMITMENT_BYTES: usize = 32 * 3;

fn assert_rejected(deployment: &Deployment, public: &[u8], proof: &[u8], codes: &[u32]) {
    let outcome = deployment.execute("verify", &[], public, proof).outcome;
    let error = outcome.expect_err("tampered input must be rejected");
    assert!(
        codes.iter().any(|code| error == Error::from_contract_error(*code)),
        "unexpected error {error:?}"
    );
}

fn check_accepts(deployment: &Deployment, name: &str, case: &Case) -> Vec<u8> {
    let parameters = &SPEND_PARAMETERS;
    let air = SpendAir::new();
    let (proof, elapsed) = prove_case(parameters, &air, case);
    upstream_verify(&fresh_config(parameters), &air, &proof, &case.public).expect("upstream verifier accepts");
    let bytes = encode(&proof);
    let decoded = decode(&bytes, &shape(*parameters, TRACE_COLUMNS)).expect("proof decodes");
    assert_eq!(encode(&decoded), bytes);
    let public = public_bytes(&case.public);
    let execution = deployment.execute("verify", &[], &public, &bytes);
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
    bytes
}

fn check_tampering(deployment: &Deployment, case: &Case, proof: &[u8]) {
    let public = public_bytes(&case.public);
    let step = proof.len() / TAMPERED_POSITIONS;
    for position in (0..TAMPERED_POSITIONS).map(|index| index * step) {
        let mut tampered = proof.to_vec();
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
    println!("reject proof with one flipped bit: {TAMPERED_POSITIONS} positions");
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
    println!("reject proof with one changed public value: {PUBLIC_VALUES} positions");
    assert_rejected(deployment, &public, &proof[..proof.len() - 1], &[ERROR_TRUNCATED]);
    assert_rejected(deployment, &public, &[], &[ERROR_TRUNCATED]);
    assert_rejected(deployment, &public, &[proof, &[0]].concat(), &[ERROR_TRAILING_BYTES]);
    assert_rejected(
        deployment,
        &public,
        &vec![0; PROOF_BYTES_LIMIT + 1],
        &[ERROR_PROOF_LENGTH],
    );
    assert_rejected(
        deployment,
        &public,
        &vec![0; proof.len()],
        &[ERROR_PROOF_REJECTED, ERROR_TRAILING_BYTES],
    );
    assert_rejected(deployment, &public[1..], proof, &[ERROR_PUBLIC_VALUES_LENGTH]);
    let mut overflowing = proof.to_vec();
    overflowing[TRACE_COMMITMENT_BYTES..TRACE_COMMITMENT_BYTES + ELEMENT_BYTES].fill(u8::MAX);
    assert_rejected(deployment, &public, &overflowing, &[ERROR_NON_CANONICAL]);
    println!("reject malformed encodings: 7 cases");
}

fn check_cheats(deployment: &Deployment) {
    let cheats = [
        ("inflated output", fixture::inflated(), WitnessError::BalanceMismatch),
        ("wrapped balance", fixture::wrapped(), WitnessError::BalanceMismatch),
        ("note outside the tree", fixture::outsider(), WitnessError::RootMismatch),
        (
            "foreign output asset",
            fixture::foreign_asset(),
            WitnessError::AssetMismatch,
        ),
    ];
    for (name, cheat, expected) in cheats {
        let result = generate(
            &cheat.witness,
            cheat.root,
            cheat.deposit,
            cheat.withdrawal,
            cheat.binding,
        );
        assert_eq!(result.err(), Some(expected));
        check_cheat(deployment, name, &case(&cheat));
    }
    check_cheat(deployment, "dummy with value", &case(&fixture::valued_dummy()));
}

fn check_cheat(deployment: &Deployment, name: &str, case: &Case) {
    let violations = audit::violations(&case.trace, &case.public);
    assert!(violations > 0);
    let (proof, _) = prove_case(&SPEND_PARAMETERS, &SpendAir::new(), case);
    let native = verify(
        &fresh_config(&SPEND_PARAMETERS),
        &SpendAir::new(),
        &shape(SPEND_PARAMETERS, TRACE_COLUMNS),
        &proof,
        &case.public,
    );
    assert!(native.is_err());
    assert_rejected(
        deployment,
        &public_bytes(&case.public),
        &encode(&proof),
        &[ERROR_PROOF_REJECTED],
    );
    println!("reject {name}: violated_constraints={violations}");
}

fn check_security(parameters: &Parameters) {
    let bits = security::evaluate(parameters);
    println!(
        "security bits: proven={} conjectured={} refuted_capacity_formula={} hiding_rows_required={}",
        bits.proven,
        bits.conjectured,
        bits.refuted_capacity,
        security::hiding_rows_required(parameters)
    );
    assert!(bits.proven >= PROVEN_SECURITY_TARGET_BITS);
}

fn check_permutation() {
    use p3_field::PrimeCharacteristicRing;
    use p3_koala_bear::{KoalaBear, default_koalabear_poseidon2_16};
    use p3_symmetric::Permutation;
    let input: statement::hash::State = core::array::from_fn(KoalaBear::from_usize);
    let mut recorded = input;
    statement::hash::permute_recorded(&mut recorded, |_| {});
    assert_eq!(recorded, default_koalabear_poseidon2_16().permute(input));
    println!("poseidon2 permutation matches plonky3");
}

pub fn run(wasm_path: &str) {
    let deployment = Deployment::new(wasm_path, true);
    println!("verifier wasm_bytes={}", deployment.wasm_bytes());
    check_permutation();
    check_security(&SPEND_PARAMETERS);
    let spend = case(&fixture::spend());
    let cells = audit::mutate_every_cell(&spend.trace, &spend.public);
    let public = audit::mutate_every_public_value(&spend.trace, &spend.public);
    println!("constraint audit: constrained_cells={cells} constrained_public_values={public}");
    let proof = check_accepts(&deployment, "two inputs with withdrawal", &spend);
    check_accepts(&deployment, "deposit with two dummy inputs", &case(&fixture::deposit()));
    check_accepts(
        &deployment,
        "private transfer with one dummy input",
        &case(&fixture::transfer()),
    );
    check_tampering(&deployment, &spend, &proof);
    check_cheats(&deployment);
    println!("check passed");
}
