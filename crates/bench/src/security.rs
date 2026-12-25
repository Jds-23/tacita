use p3_air::symbolic::AirLayout;
use p3_field::PrimeCharacteristicRing;
use p3_field::coset::TwoAdicMultiplicativeCoset;
use p3_uni_stark::{ConjecturedSecurity, LegacySecurity, OpeningShape, ProvenSecurity, StarkSecurityParams};
use proof_system::config::{Challenge, EXTENSION_DEGREE, Parameters, RANDOM_CODEWORDS, Val};
use statement::air::SpendAir;
use statement::schedule::LOG_TRACE_ROWS;

const CHALLENGE_FIELD_BITS: usize = 154;
const KECCAK_COLLISION_BITS: usize = 128;
const OPENED_ROTATIONS: usize = 2;
const HIDING_POINTS: usize = 2;

pub struct SecurityBits {
    pub proven: usize,
    pub conjectured: usize,
    pub refuted_capacity: usize,
}

pub fn hiding_rows_required(parameters: &Parameters) -> usize {
    2 * (parameters.queries + EXTENSION_DEGREE * HIDING_POINTS)
}

pub fn evaluate(parameters: &Parameters) -> SecurityBits {
    assert!(hiding_rows_required(parameters) <= 1 << LOG_TRACE_ROWS);
    let air = SpendAir::new();
    let fri = parameters.fri(());
    let grinding = p3_uni_stark::GrindingSites {
        batch_combination: parameters.batch_grinding_bits,
        out_of_domain: parameters.point_grinding_bits,
        ..p3_uni_stark::GrindingSites::NONE
    };
    let security = StarkSecurityParams::from_air::<Val, Challenge, _>(
        fri.security_regime(),
        &air,
        AirLayout::from_air::<Val>(&air),
        TwoAdicMultiplicativeCoset::new(Val::ONE, LOG_TRACE_ROWS).expect("trace fits the two-adic subgroup"),
        CHALLENGE_FIELD_BITS,
        KECCAK_COLLISION_BITS,
        OPENED_ROTATIONS,
        OpeningShape::hiding(RANDOM_CODEWORDS),
        grinding,
    );
    let degree_bits = LOG_TRACE_ROWS + 1;
    SecurityBits {
        proven: ProvenSecurity::compute_from_proof(degree_bits, &security).security_bits(),
        conjectured: ConjecturedSecurity::compute_from_params(&security, degree_bits).security_bits,
        refuted_capacity: LegacySecurity::compute_from_params(&security, degree_bits).security_bits,
    }
}

pub fn sweep(base: &Parameters) {
    for log_blowup in 4..=10 {
        for queries in [16, 20, 22, 24, 26, 28, 30, 32, 36, 40, 44, 48, 54] {
            let parameters = Parameters {
                log_blowup,
                queries,
                ..*base
            };
            let bits = evaluate(&parameters);
            println!(
                "log_blowup={log_blowup} queries={queries} grinding={} proven={} conjectured={} capacity={}",
                parameters.query_grinding_bits, bits.proven, bits.conjectured, bits.refuted_capacity
            );
        }
    }
}
