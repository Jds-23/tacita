use fixture::Fixture;
use p3_commit::{CommitmentWithOpeningPoints, Pcs, PolynomialSpace, UnivariateStarkPcs};
use p3_field::coset::TwoAdicMultiplicativeCoset;
use p3_field::{BasedVectorSpace, Field, PrimeCharacteristicRing, PrimeField32, TwoAdicField};
use p3_matrix::dense::RowMajorMatrix;
use p3_uni_stark::{StarkGenericConfig, StarkShape, StarkVerifierTranscript};
use proof_system::config::*;
use proof_system::randomness::NoRandomness;
use proof_system::spend::SPEND_SHAPE;
use proof_system::wire::decode;
use prover::prove;
use rand::SeedableRng;
use rand::rngs::StdRng;
use spec::hash::{DIGEST_ELEMENTS, Digest};
use spec::note::{LIMB_BITS, VALUE_LIMBS};
use statement::air::SpendAir;
use statement::layout::*;
use statement::schedule::*;

use crate::harness::case;
use crate::laboratory::{SEED_BYTES, Seed, prove_seeded};

const LOG_EXTENDED_ROWS: usize = LOG_TRACE_ROWS + 1;
const EXTENDED_ROWS: usize = 1 << LOG_EXTENDED_ROWS;
const EQUATIONS_PER_PROOF: usize = 2 * EXTENSION_DEGREE;
const REUSED_PROOFS: usize = EXTENDED_ROWS / EQUATIONS_PER_PROOF + 1;
const ZERO_SEED: Seed = [0; SEED_BYTES];
const REUSED_SEED: Seed = [97; SEED_BYTES];

type AttackerPcs = HidingPcs<NoRandomness>;
type Domain = TwoAdicMultiplicativeCoset<Val>;
type Claim = CommitmentWithOpeningPoints<Challenge, <AttackerPcs as Pcs<Challenge, Challenger>>::Commitment, Domain>;

struct Openings {
    at_zeta: Vec<Challenge>,
    at_next: Vec<Challenge>,
    local: Vec<Challenge>,
    next: Vec<Challenge>,
}

struct Equations {
    rows: Vec<Vec<Val>>,
    targets: Vec<Val>,
}

#[derive(PartialEq, Eq)]
struct Disclosure {
    asset: Option<Val>,
    dummies: Option<Vec<Val>>,
    values: Option<[u64; NOTES]>,
}

#[derive(PartialEq, Eq)]
struct Keys {
    spend_key: Digest,
    nullifier_key: Digest,
    blinding: Digest,
}

fn domain(pcs: &AttackerPcs, size: usize) -> Domain {
    <AttackerPcs as Pcs<Challenge, Challenger>>::natural_domain_for_degree(pcs, size)
}

fn lagrange_at(point: Challenge) -> Vec<Challenge> {
    let generator = Val::two_adic_generator(LOG_EXTENDED_ROWS);
    let vanishing = point.exp_power_of_2(LOG_EXTENDED_ROWS) - Challenge::ONE;
    let size_inverse = Val::from_usize(EXTENDED_ROWS).inverse();
    let mut element = Val::ONE;
    let mut coefficients = Vec::with_capacity(EXTENDED_ROWS);
    for _ in 0..EXTENDED_ROWS {
        let denominator = point - Challenge::from(element);
        coefficients.push(vanishing * Challenge::from(element * size_inverse) * denominator.inverse());
        element *= generator;
    }
    coefficients
}

fn replay(public: &[Val], bytes: &[u8]) -> Openings {
    let proof = decode(bytes, &SPEND_SHAPE).expect("proof decodes");
    let config = verifier_config();
    let pcs = config.pcs();
    let extended = domain(pcs, EXTENDED_ROWS);
    let chunks = extended
        .create_disjoint_domain(TRACE_ROWS * SPEND_SHAPE.quotient_chunks)
        .split_domains(SPEND_SHAPE.quotient_chunks);
    let mut challenger = config.initialise_challenger();
    let shape = StarkShape::new::<Val, SpendAir>(
        &SpendAir::new(),
        0,
        SPEND_SHAPE.degree_bits(),
        LOG_TRACE_ROWS,
        SPEND_SHAPE.quotient_chunks,
        true,
        config.ood_proof_of_work_bits(),
    );
    let commitments = &proof.commitments;
    let opened = &proof.opened_values;
    let next = opened.trace_next.clone().expect("next row is opened");
    let mut transcript = StarkVerifierTranscript::<Challenger, Val, Challenge>::new(&mut challenger, shape);
    let _alpha = transcript
        .constraint_phase(commitments.trace.clone(), None, public)
        .expect("transcript replays");
    let zeta = transcript
        .ood_phase(
            commitments.quotient_chunks.clone(),
            commitments.random.clone(),
            proof.ood_pow_witness,
        )
        .expect("transcript replays");
    let zeta_next = domain(pcs, TRACE_ROWS).next_point(zeta).expect("next point exists");
    let random_commitment = commitments
        .random
        .clone()
        .expect("hiding proof has a random commitment");
    let random_values = opened.random.clone().expect("hiding proof opens randomness");
    let random: Claim = (random_commitment, vec![(extended, vec![(zeta, random_values)])]).into();
    let trace_points = vec![(zeta, opened.trace_local.clone()), (zeta_next, next.clone())];
    let trace: Claim = (commitments.trace.clone(), vec![(extended, trace_points)]).into();
    let quotient_matrices = chunks
        .iter()
        .zip(&opened.quotient_chunks)
        .map(|(chunk, values)| (domain(pcs, chunk.size() << 1), vec![(zeta, values.clone())]))
        .collect();
    let quotient: Claim = (commitments.quotient_chunks.clone(), quotient_matrices).into();
    let is_valid = transcript.delegate(|challenger| {
        pcs.verify_with_preprocessing(vec![random, trace, quotient], &proof.opening_proof, challenger, None)
            .is_ok()
    });
    transcript.finish();
    assert!(is_valid, "the replayed challenges must match the proof");
    Openings {
        at_zeta: lagrange_at(zeta),
        at_next: lagrange_at(zeta_next),
        local: opened.trace_local.clone(),
        next,
    }
}

impl Openings {
    fn of_column(&self, column: usize) -> [(&[Challenge], Challenge); 2] {
        [(&self.at_zeta, self.local[column]), (&self.at_next, self.next[column])]
    }
}

impl Equations {
    fn new() -> Self {
        Self {
            rows: Vec::new(),
            targets: Vec::new(),
        }
    }

    fn push(&mut self, coefficients: &[Challenge], target: Challenge) {
        for basis in 0..EXTENSION_DEGREE {
            let part = |value: &Challenge| -> Val { value.as_basis_coefficients_slice()[basis] };
            self.rows.push(coefficients.iter().map(part).collect());
            self.targets.push(part(&target));
        }
    }

    fn solve(self) -> Option<Vec<Val>> {
        let unknowns = self.rows[0].len();
        assert!(self.rows.len() > unknowns);
        let mut matrix = self.rows;
        for (row, target) in matrix.iter_mut().zip(&self.targets) {
            row.push(*target);
        }
        for column in 0..unknowns {
            let found = (column..matrix.len()).find(|row| !matrix[*row][column].is_zero())?;
            matrix.swap(column, found);
            let inverse = matrix[column][column].inverse();
            for value in &mut matrix[column] {
                *value *= inverse;
            }
            let pivot = matrix[column].clone();
            for (index, row) in matrix.iter_mut().enumerate() {
                let factor = row[column];
                if index != column && !factor.is_zero() {
                    for (value, pivot_value) in row.iter_mut().zip(&pivot) {
                        *value -= factor * *pivot_value;
                    }
                }
            }
        }
        let is_consistent = matrix[unknowns..].iter().all(|row| row[unknowns].is_zero());
        is_consistent.then(|| matrix[..unknowns].iter().map(|row| row[unknowns]).collect())
    }
}

fn masks_from(seed: Seed) -> RowMajorMatrix<Val> {
    let mut generator = StdRng::from_seed(seed);
    let mut forked = StdRng::from_rng(&mut generator);
    let zero = RowMajorMatrix::new(vec![Val::ZERO; TRACE_ROWS * TRACE_COLUMNS], TRACE_COLUMNS);
    let mut masks = zero.with_random_cols(TRACE_COLUMNS + 2 * RANDOM_CODEWORDS, &mut forked);
    masks.width = TRACE_COLUMNS + RANDOM_CODEWORDS;
    masks
}

fn solve_column(
    openings: &Openings,
    masks: &RowMajorMatrix<Val>,
    column: usize,
    shapes: &[&dyn Fn(usize) -> Val],
) -> Option<Vec<Val>> {
    let mut equations = Equations::new();
    for (lagrange, opened) in openings.of_column(column) {
        let masked: Challenge = (0..EXTENDED_ROWS)
            .map(|row| lagrange[row] * masks.values[row * masks.width + column])
            .sum();
        let coefficients: Vec<Challenge> = shapes
            .iter()
            .map(|shape| (0..TRACE_ROWS).map(|row| lagrange[2 * row] * shape(row)).sum())
            .collect();
        equations.push(&coefficients, opened - masked);
    }
    equations.solve()
}

fn disclose(public: &[Val], bytes: &[u8], guessed_seed: Seed) -> Disclosure {
    let openings = replay(public, bytes);
    let masks = masks_from(guessed_seed);
    let is_flagged = |note: usize, row: usize| {
        Val::from_bool((INPUT_START[note] + VALUE_OFFSET..INPUT_START[note] + INPUT_ROWS).contains(&row))
    };
    let is_after = |note: usize, row: usize| Val::from_bool(row > VALUE_ROW[note]);
    let asset = solve_column(&openings, &masks, COLUMN_ASSET, &[&|_| Val::ONE]).map(|solution| solution[0]);
    let dummies = solve_column(
        &openings,
        &masks,
        COLUMN_DUMMY,
        &[&|row| is_flagged(0, row), &|row| is_flagged(1, row)],
    );
    let mut values = Some([0u64; NOTES]);
    for limb in 0..VALUE_LIMBS {
        let parts = solve_column(
            &openings,
            &masks,
            COLUMN_BALANCE + limb,
            &[
                &|row| is_after(0, row),
                &|row| is_after(1, row),
                &|row| -is_after(2, row),
                &|row| -is_after(3, row),
            ],
        );
        values = values.zip(parts).map(|(mut values, parts)| {
            for (value, part) in values.iter_mut().zip(parts) {
                *value |= u64::from(part.as_canonical_u32()) << (limb * LIMB_BITS);
            }
            values
        });
    }
    Disclosure { asset, dummies, values }
}

fn recover_keys(proofs: &[(Vec<Val>, Vec<u8>)]) -> Option<Keys> {
    let openings: Vec<Openings> = proofs.iter().map(|(public, bytes)| replay(public, bytes)).collect();
    let mut keys = Keys {
        spend_key: [Val::ZERO; DIGEST_ELEMENTS],
        nullifier_key: [Val::ZERO; DIGEST_ELEMENTS],
        blinding: [Val::ZERO; DIGEST_ELEMENTS],
    };
    for index in 0..DIGEST_ELEMENTS {
        let mut equations = Equations::new();
        for opened in &openings {
            for (lagrange, value) in opened.of_column(COLUMN_RIGHT + index) {
                equations.push(lagrange, value);
            }
        }
        let extended = equations.solve()?;
        let cell = |offset: usize| extended[2 * (INPUT_START[0] + offset)];
        keys.spend_key[index] = cell(AUTHORITY_OFFSET);
        keys.nullifier_key[index] = cell(OWNER_OFFSET);
        keys.blinding[index] = cell(INNER_OFFSET);
    }
    Some(keys)
}

fn check_seed_guess() {
    let fixture = fixture::transfer();
    let case = case(&fixture);
    assert_eq!(case.public[PUBLIC_ASSET], Val::ZERO);
    let witness = &fixture.witness;
    let secret = Disclosure {
        asset: Some(Val::from_u32(witness.asset)),
        dummies: Some(vec![Val::ZERO, Val::ONE]),
        values: Some([
            witness.inputs[0].value(),
            witness.inputs[1].value(),
            witness.outputs[0].value,
            witness.outputs[1].value,
        ]),
    };
    let weak = prove_seeded(&case, ZERO_SEED, ZERO_SEED);
    assert!(disclose(&case.public, &weak.bytes, ZERO_SEED) == secret);
    let proof = prove(witness).expect("fixture is a valid spend");
    let found = disclose(&proof.statement.to_elements(), &proof.bytes, ZERO_SEED);
    assert!(found.asset.is_none() && found.dummies.is_none() && found.values.is_none());
    println!(
        "known-seed leak: laboratory proof discloses asset, dummies and values; prover API proof discloses nothing"
    );
}

fn retries(prove_retry: impl Fn(&Fixture) -> (Vec<Val>, Vec<u8>)) -> Vec<(Vec<Val>, Vec<u8>)> {
    let mut fixture = fixture::spend();
    (0..REUSED_PROOFS)
        .map(|retry| {
            fixture.witness.binding[0] = u8::try_from(retry).expect("few retries");
            prove_retry(&fixture)
        })
        .collect()
}

fn check_reuse() {
    let fixture = fixture::spend();
    let secrets = fixture.witness.inputs[0].secrets();
    let secret = Keys {
        spend_key: secrets.spend_key,
        nullifier_key: secrets.nullifier_key,
        blinding: secrets.blinding,
    };
    let reused = retries(|fixture| {
        let case = case(fixture);
        let proof = prove_seeded(&case, REUSED_SEED, REUSED_SEED);
        (case.public, proof.bytes)
    });
    assert!(recover_keys(&reused) == Some(secret));
    let fresh = retries(|fixture| {
        let proof = prove(&fixture.witness).expect("fixture is a valid spend");
        (proof.statement.to_elements(), proof.bytes)
    });
    assert!(recover_keys(&fresh).is_none());
    println!(
        "reused-seed leak: {REUSED_PROOFS} laboratory proofs disclose the keys; {REUSED_PROOFS} prover API proofs disclose nothing"
    );
}

pub fn check() {
    check_seed_guess();
    check_reuse();
}
