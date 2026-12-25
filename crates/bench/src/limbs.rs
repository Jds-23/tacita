use p3_field::{PrimeCharacteristicRing, PrimeField32};
use p3_koala_bear::KoalaBear;
use p3_uni_stark::verify as upstream_verify;
use proof_system::config::verifier_config;
use proof_system::spend::{SPEND_SHAPE, SpendError, verify_spend};
use proof_system::verifier::verify as driver_verify;
use prover::{SpendProof, verify_encoded};
use spec::binding::HASH_BYTES;
use spec::hash::DIGEST_ELEMENTS;
use spec::note::VALUE_LIMBS;
use statement::air::SpendAir;
use statement::layout::*;
use statement::schedule::{INPUT_NOTES, OUTPUT_NOTES, TRACE_ROWS};

use crate::audit;
use crate::check::{ERROR_LIMB_OUT_OF_RANGE, ERROR_PROOF_REJECTED, assert_rejected};
use crate::forgery::settle_carries;
use crate::harness::{Case, Deployment, case, public_bytes};
use crate::laboratory::{LaboratoryProof, prove_unchecked};

const LARGEST_LIMB: u32 = u16::MAX as u32;
const REFUSED_LIMBS: [u32; 2] = [LARGEST_LIMB + 1, KoalaBear::ORDER_U32 - 1];
const LIMB_POSITIONS: usize = 2 * VALUE_LIMBS + BINDING_ELEMENTS;

fn limb_positions() -> Vec<usize> {
    let statement = |amount: u64, limb: u16| {
        PublicStatement {
            root: [KoalaBear::ZERO; DIGEST_ELEMENTS],
            nullifiers: [[KoalaBear::ZERO; DIGEST_ELEMENTS]; INPUT_NOTES],
            commitments: [[KoalaBear::ZERO; DIGEST_ELEMENTS]; OUTPUT_NOTES],
            deposit: amount,
            withdrawal: amount,
            asset: KoalaBear::ZERO,
            binding: [limb; BINDING_ELEMENTS],
        }
        .to_elements()
    };
    let (empty, full) = (statement(0, 0), statement(u64::MAX, u16::MAX));
    let positions: Vec<usize> = (0..PUBLIC_VALUES)
        .filter(|index| empty[*index] != full[*index])
        .collect();
    assert_eq!(positions.len(), LIMB_POSITIONS);
    positions
}

fn check_positions(deployment: &Deployment, spend: &SpendProof) {
    let honest = spend.statement.to_elements();
    let positions = limb_positions();
    for position in &positions {
        let changed = |limb: u32| {
            let mut public = honest.clone();
            public[*position] = KoalaBear::from_u32(limb);
            public
        };
        let largest = changed(LARGEST_LIMB);
        assert_ne!(largest, honest);
        assert!(matches!(
            verify_encoded(&public_bytes(&largest), &spend.bytes),
            Err(SpendError::Rejected(_))
        ));
        assert_rejected(
            deployment,
            &public_bytes(&largest),
            &spend.bytes,
            &[ERROR_PROOF_REJECTED],
        );
        for limb in REFUSED_LIMBS {
            let public = public_bytes(&changed(limb));
            assert_eq!(
                verify_encoded(&public, &spend.bytes),
                Err(SpendError::LimbOutOfRange),
                "host, public value {position}"
            );
            assert_rejected(deployment, &public, &spend.bytes, &[ERROR_LIMB_OUT_OF_RANGE]);
        }
    }
    println!(
        "host and contract range-check public limbs: {} positions, {LARGEST_LIMB} passes the range check, {REFUSED_LIMBS:?} refused",
        positions.len()
    );
}

fn check_largest_limbs(deployment: &Deployment) {
    let mut fixture = fixture::deposit();
    fixture.deposit = u64::MAX;
    fixture.witness.withdrawal = u64::MAX;
    fixture.witness.binding = [u8::MAX; HASH_BYTES];
    for output in &mut fixture.witness.outputs {
        output.value = 0;
    }
    let honest = case(&fixture);
    for position in limb_positions() {
        assert_eq!(honest.public[position].as_canonical_u32(), LARGEST_LIMB);
    }
    let LaboratoryProof { bytes, .. } = prove_unchecked(&honest);
    verify_spend(&honest.public, &bytes).expect("host accepts the largest limbs");
    let outcome = deployment.execute(&public_bytes(&honest.public), &bytes).outcome;
    assert!(outcome.is_ok(), "contract must accept the largest limbs: {outcome:?}");
    println!("accept honest proof with every public limb at {LARGEST_LIMB}");
}

fn minting_case(start: usize, sign: KoalaBear) -> Case {
    let mut fixture = fixture::deposit();
    fixture.deposit = 0;
    assert_eq!(fixture.witness.withdrawal, 0);
    for output in &mut fixture.witness.outputs {
        output.value = u64::MAX;
    }
    let Case { mut trace, mut public } = case(&fixture);
    let last_row = &mut trace.values[(TRACE_ROWS - 1) * TRACE_COLUMNS..];
    for limb in 0..VALUE_LIMBS {
        public[start + limb] = sign * last_row[COLUMN_BALANCE + limb];
    }
    public[PUBLIC_ASSET] = KoalaBear::from_u32(fixture.witness.asset);
    settle_carries(last_row, &public);
    Case { trace, public }
}

fn check_minting(deployment: &Deployment) {
    let (config, air) = (verifier_config(), SpendAir::new());
    for (name, start, sign) in [
        ("withdrawal", PUBLIC_WITHDRAWAL, KoalaBear::ONE),
        ("deposit", PUBLIC_DEPOSIT, KoalaBear::NEG_ONE),
    ] {
        let forged = minting_case(start, sign);
        let limbs: Vec<u32> = forged.public[start..start + VALUE_LIMBS]
            .iter()
            .map(PrimeField32::as_canonical_u32)
            .collect();
        assert!(audit::violated_rows(&forged.trace, &forged.public).is_empty());
        let LaboratoryProof { bytes, decoded, .. } = prove_unchecked(&forged);
        upstream_verify(&config, &air, &decoded, &forged.public).expect("the constraints alone allow the mint");
        driver_verify(&config, &air, &SPEND_SHAPE, &decoded, &forged.public)
            .expect("the constraints alone allow the mint");
        assert_eq!(verify_spend(&forged.public, &bytes), Err(SpendError::LimbOutOfRange));
        let outcome = deployment.execute(&public_bytes(&forged.public), &bytes).outcome;
        assert!(
            outcome.is_err(),
            "contract accepts a mint through public {name} limbs {limbs:?}"
        );
        assert_rejected(
            deployment,
            &public_bytes(&forged.public),
            &bytes,
            &[ERROR_LIMB_OUT_OF_RANGE],
        );
        println!("reject mint through public {name} limbs {limbs:?}: valid proof, refused for range");
    }
}

pub fn check(deployment: &Deployment, spend: &SpendProof) {
    check_minting(deployment);
    check_positions(deployment, spend);
    check_largest_limbs(deployment);
}
