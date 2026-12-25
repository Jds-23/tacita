use alloc::vec;
use alloc::vec::Vec;

use p3_air::Air;
use p3_commit::{CommitmentWithOpeningPoints, Pcs, PeriodicColumns, PolynomialSpace, UnivariateStarkPcs};
use p3_field::Field;
use p3_field::coset::TwoAdicMultiplicativeCoset;
use p3_uni_stark::{
    StarkGenericConfig, StarkShape, StarkVerifierTranscript, VerifierConstraintFolder, recompose_quotient_from_chunks,
    verify_constraints,
};

use crate::config::*;
use crate::randomness::NoRandomness;
use crate::wire::Shape;

pub const ZERO_KNOWLEDGE_BITS: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifyError {
    ShapeMismatch,
    PublicValuesLength,
    PointInDomain,
    TranscriptRejected,
    OpeningRejected,
    ConstraintsRejected,
}

type VerifierPcs = HidingPcs<NoRandomness>;
type Domain = TwoAdicMultiplicativeCoset<Val>;
type Claim = CommitmentWithOpeningPoints<Challenge, <VerifierPcs as Pcs<Challenge, Challenger>>::Commitment, Domain>;

struct Domains {
    base: Domain,
    extended: Domain,
    quotient_chunks: Vec<Domain>,
    quotient_openings: Vec<Domain>,
}

fn domain(pcs: &VerifierPcs, size: usize) -> Domain {
    <VerifierPcs as Pcs<Challenge, Challenger>>::natural_domain_for_degree(pcs, size)
}

impl Domains {
    fn new(pcs: &VerifierPcs, shape: &Shape) -> Self {
        let base_size = 1usize << shape.log_trace_rows;
        let extended = domain(pcs, base_size << ZERO_KNOWLEDGE_BITS);
        let quotient_chunks = extended
            .create_disjoint_domain(base_size * shape.quotient_chunks)
            .split_domains(shape.quotient_chunks);
        let quotient_openings = quotient_chunks
            .iter()
            .map(|chunk| domain(pcs, chunk.size() << ZERO_KNOWLEDGE_BITS))
            .collect();
        Self {
            base: domain(pcs, base_size),
            extended,
            quotient_chunks,
            quotient_openings,
        }
    }
}

fn check_shape(proof: &DecodedProof, shape: &Shape) -> Result<(), VerifyError> {
    let opened = &proof.opened_values;
    let next_matches = opened
        .trace_next
        .as_ref()
        .is_some_and(|row| row.len() == shape.trace_columns);
    let random_matches = opened.random.as_ref().is_some_and(|row| row.len() == EXTENSION_DEGREE);
    let chunks_match = opened.quotient_chunks.len() == shape.quotient_chunks
        && opened
            .quotient_chunks
            .iter()
            .all(|chunk| chunk.len() == EXTENSION_DEGREE);
    let trace_matches = opened.trace_local.len() == shape.trace_columns && opened.preprocessed.is_none();
    let commitments_match = proof.commitments.random.is_some() && proof.degree_bits == shape.degree_bits();
    let witness_matches = shape.parameters.point_grinding_bits > 0 || proof.ood_pow_witness == Val::default();
    if next_matches && random_matches && chunks_match && trace_matches && commitments_match && witness_matches {
        Ok(())
    } else {
        Err(VerifyError::ShapeMismatch)
    }
}

fn claims(proof: &DecodedProof, domains: &Domains, zeta: Challenge) -> Result<Vec<Claim>, VerifyError> {
    let opened = &proof.opened_values;
    let zeta_next = domains.base.next_point(zeta).ok_or(VerifyError::PointInDomain)?;
    let random_commitment = proof.commitments.random.clone().ok_or(VerifyError::ShapeMismatch)?;
    let random_values = opened.random.clone().ok_or(VerifyError::ShapeMismatch)?;
    let next_values = opened.trace_next.clone().ok_or(VerifyError::ShapeMismatch)?;
    let random = (random_commitment, vec![(domains.extended, vec![(zeta, random_values)])]);
    let trace_points = vec![(zeta, opened.trace_local.clone()), (zeta_next, next_values)];
    let trace = (proof.commitments.trace.clone(), vec![(domains.extended, trace_points)]);
    let quotient_matrices = domains
        .quotient_openings
        .iter()
        .zip(&opened.quotient_chunks)
        .map(|(domain, values)| (*domain, vec![(zeta, values.clone())]))
        .collect();
    let quotient = (proof.commitments.quotient_chunks.clone(), quotient_matrices);
    Ok(vec![random.into(), trace.into(), quotient.into()])
}

pub fn verify<A>(
    config: &VerifierConfig,
    air: &A,
    shape: &Shape,
    proof: &DecodedProof,
    public: &[Val],
) -> Result<(), VerifyError>
where
    A: for<'a> Air<VerifierConstraintFolder<'a, VerifierConfig>>,
{
    check_shape(proof, shape)?;
    if public.len() != air.num_public_values() {
        return Err(VerifyError::PublicValuesLength);
    }
    assert_eq!(air.width(), shape.trace_columns);
    assert_eq!(air.preprocessed_width(), 0);
    let pcs = config.pcs();
    let domains = Domains::new(pcs, shape);
    let mut challenger = config.initialise_challenger();
    let transcript_shape = StarkShape::new::<Val, A>(
        air,
        0,
        shape.degree_bits(),
        shape.log_trace_rows,
        shape.quotient_chunks,
        true,
        config.ood_proof_of_work_bits(),
    );
    let mut transcript = StarkVerifierTranscript::<Challenger, Val, Challenge>::new(&mut challenger, transcript_shape);
    let alpha = transcript
        .constraint_phase(proof.commitments.trace.clone(), None, public)
        .map_err(|_| VerifyError::TranscriptRejected)?;
    let zeta = transcript
        .ood_phase(
            proof.commitments.quotient_chunks.clone(),
            proof.commitments.random.clone(),
            proof.ood_pow_witness,
        )
        .map_err(|_| VerifyError::TranscriptRejected)?;
    let prepared = claims(proof, &domains, zeta);
    let opened = transcript.delegate(|challenger| {
        pcs.verify_with_preprocessing(prepared?, &proof.opening_proof, challenger, None)
            .map_err(|_| VerifyError::OpeningRejected)
    });
    transcript.finish();
    opened?;
    check_constraints(air, shape, &domains, proof, public, alpha, zeta)
}

fn check_constraints<A>(
    air: &A,
    shape: &Shape,
    domains: &Domains,
    proof: &DecodedProof,
    public: &[Val],
    alpha: Challenge,
    zeta: Challenge,
) -> Result<(), VerifyError>
where
    A: for<'a> Air<VerifierConstraintFolder<'a, VerifierConfig>>,
{
    if domains.base.vanishing_poly_at_point(zeta).is_zero() {
        return Err(VerifyError::PointInDomain);
    }
    let declared = air.periodic_columns();
    let periodic =
        PeriodicColumns::new(&declared, 1 << shape.log_trace_rows).map_err(|_| VerifyError::ShapeMismatch)?;
    let periodic_values = domains.base.evaluate_periodic_columns_at(periodic, zeta);
    let quotient = recompose_quotient_from_chunks::<VerifierConfig>(
        &domains.quotient_chunks,
        &proof.opened_values.quotient_chunks,
        zeta,
    )
    .map_err(|_| VerifyError::ShapeMismatch)?;
    let next = proof
        .opened_values
        .trace_next
        .as_ref()
        .ok_or(VerifyError::ShapeMismatch)?;
    verify_constraints::<VerifierConfig, A, ()>(
        air,
        0,
        &proof.opened_values.trace_local,
        next,
        None,
        None,
        &periodic_values,
        public,
        domains.base,
        zeta,
        alpha,
        quotient,
    )
    .map_err(|_| VerifyError::ConstraintsRejected)
}
