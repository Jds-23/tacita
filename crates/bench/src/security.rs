use p3_air::symbolic::AirLayout;
use p3_field::PrimeCharacteristicRing;
use p3_field::coset::TwoAdicMultiplicativeCoset;
use p3_security::shape::StarkAirParams;
use p3_uni_stark::{ConjecturedSecurity, OpeningShape, ProvenSecurity, StarkSecurityParams};
use proof_system::config::*;
use statement::air::{QUOTIENT_CHUNKS, SpendAir};
use statement::layout::TRACE_COLUMNS;
use statement::schedule::LOG_TRACE_ROWS;

const CHALLENGE_FIELD_BITS: usize = 154;
const KECCAK_COLLISION_BITS: usize = 128;
const OPENED_ROTATIONS: usize = 2;
const HIDING_POINTS: usize = 2;
const MULTIPLICITY_STEPS_PER_UNIT: usize = 100;
const MULTIPLICITY_MINIMUM: usize = 3;
const MULTIPLICITY_MAXIMUM: usize = 20;
const KOALA_BEAR_ORDER: f64 = 2_130_706_433.0;

pub struct SecurityBits {
    pub proven: usize,
    pub proven_older_bound: f64,
    pub conjectured: usize,
}

pub fn hiding_rows_required() -> usize {
    2 * (SPEND_PARAMETERS.queries + EXTENSION_DEGREE * HIDING_POINTS)
}

fn trace_domain() -> TwoAdicMultiplicativeCoset<Val> {
    TwoAdicMultiplicativeCoset::new(Val::ONE, LOG_TRACE_ROWS).expect("trace fits the two-adic subgroup")
}

fn older_bound_at(multiplicity: f64, constraints: f64, degree: f64) -> f64 {
    let parameters = &SPEND_PARAMETERS;
    let field_bits = EXTENSION_DEGREE as f64 * KOALA_BEAR_ORDER.log2();
    let rate = (-(parameters.log_blowup as f64)).exp2();
    let extended_rows = f64::from(1u32 << (LOG_TRACE_ROWS + 1));
    let codeword = extended_rows / rate;
    let batched = (OPENED_ROTATIONS * (TRACE_COLUMNS + RANDOM_CODEWORDS)
        + (QUOTIENT_CHUNKS + 1) * (EXTENSION_DEGREE + RANDOM_CODEWORDS)) as f64;
    let proximity_gap =
        |size: f64| ((multiplicity + 0.5).powi(7) / (3.0 * rate.powf(1.5)) * size * size).log2() - field_bits;
    let list = (multiplicity + 0.5) / rate.sqrt();
    let arity = f64::from(1u32 << parameters.log_arity);
    let agreement = rate.sqrt() * (1.0 + 1.0 / (2.0 * multiplicity));
    [
        field_bits - (list * constraints).log2(),
        field_bits - (list * (degree * (extended_rows - 1.0) + extended_rows) * 2.0).log2(),
        parameters.batch_grinding_bits as f64 - (batched - 1.0).log2() - proximity_gap(codeword),
        parameters.commit_grinding_bits as f64 - (arity - 1.0).log2() - proximity_gap(codeword),
        parameters.query_grinding_bits as f64 - parameters.queries as f64 * agreement.log2(),
    ]
    .into_iter()
    .fold(f64::INFINITY, f64::min)
}

fn older_bound(constraints: usize, degree: usize) -> f64 {
    (MULTIPLICITY_MINIMUM * MULTIPLICITY_STEPS_PER_UNIT..=MULTIPLICITY_MAXIMUM * MULTIPLICITY_STEPS_PER_UNIT)
        .map(|step| step as f64 / MULTIPLICITY_STEPS_PER_UNIT as f64)
        .map(|multiplicity| older_bound_at(multiplicity, constraints as f64, degree as f64))
        .fold(0.0, f64::max)
}

pub fn evaluate() -> SecurityBits {
    assert!(hiding_rows_required() <= 1 << LOG_TRACE_ROWS);
    let air = SpendAir::new();
    let layout = AirLayout::from_air::<Val>(&air);
    let shape = StarkAirParams::from_air::<Val, Challenge, _>(&air, layout, trace_domain(), OPENED_ROTATIONS, true);
    assert_eq!(shape.num_quotient_chunks, QUOTIENT_CHUNKS);
    let fri = SPEND_PARAMETERS.fri(());
    let security = StarkSecurityParams::from_air::<Val, Challenge, _>(
        fri.security_regime(),
        &air,
        layout,
        trace_domain(),
        CHALLENGE_FIELD_BITS,
        KECCAK_COLLISION_BITS,
        OPENED_ROTATIONS,
        OpeningShape::hiding(RANDOM_CODEWORDS),
        p3_uni_stark::GrindingSites {
            out_of_domain: SPEND_PARAMETERS.point_grinding_bits,
            ..fri.grinding_sites()
        },
    );
    let degree_bits = LOG_TRACE_ROWS + 1;
    SecurityBits {
        proven: ProvenSecurity::compute_from_proof(degree_bits, &security).security_bits(),
        proven_older_bound: older_bound(shape.num_constraints, shape.max_constraint_degree),
        conjectured: ConjecturedSecurity::compute_from_params(&security, degree_bits).security_bits,
    }
}
