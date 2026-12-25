use alloc::vec::Vec;

use p3_field::integers::QuotientMap;
use p3_field::{BasedVectorSpace, PrimeField32};
use p3_fri::{BatchMultiOpening, CommitPhaseMultiStep, FriProof, fold_schedule};
use p3_merkle_tree::PrunedMerklePaths;
use p3_symmetric::MerkleCap;
use p3_uni_stark::{Commitments, OpenedValues};

use crate::config::*;
use crate::randomness::{Generator, NoRandomness};

pub const ELEMENT_BYTES: usize = 4;
pub const COUNT_BYTES: usize = 2;
pub const INPUT_ROUNDS: usize = 3;

type Digest = [u8; HASH_BYTES];
type Salts = Vec<Vec<Vec<Val>>>;
type MultiProof = (Salts, PrunedMerklePaths<u8, HASH_BYTES>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireError {
    Truncated,
    TrailingBytes,
    NonCanonicalElement,
    TooManySiblings,
    ShapeMismatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shape {
    pub parameters: Parameters,
    pub trace_columns: usize,
    pub quotient_chunks: usize,
    pub log_trace_rows: usize,
}

impl Shape {
    pub fn degree_bits(&self) -> usize {
        self.log_trace_rows + 1
    }

    fn log_domain(&self) -> usize {
        self.degree_bits() + self.parameters.log_blowup
    }

    fn arities(&self) -> Vec<usize> {
        let log_final = self.parameters.log_blowup + self.parameters.log_final_polynomial;
        fold_schedule(&[self.log_domain()], log_final, self.parameters.log_arity)
    }

    fn round_widths(&self) -> [(usize, usize); INPUT_ROUNDS] {
        [
            (1, EXTENSION_DEGREE),
            (1, self.trace_columns),
            (self.quotient_chunks, EXTENSION_DEGREE),
        ]
    }

    fn round_points(&self) -> [usize; INPUT_ROUNDS] {
        [1, 2, 1]
    }

    fn siblings_limit(&self) -> usize {
        self.parameters.queries * self.log_domain()
    }
}

pub struct Reader<'a> {
    bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], WireError> {
        let (head, tail) = self.bytes.split_first_chunk::<N>().ok_or(WireError::Truncated)?;
        self.bytes = tail;
        Ok(*head)
    }

    fn element(&mut self) -> Result<Val, WireError> {
        let raw = u32::from_le_bytes(self.take::<ELEMENT_BYTES>()?);
        Val::from_canonical_checked(raw).ok_or(WireError::NonCanonicalElement)
    }

    pub fn elements(&mut self, count: usize) -> Result<Vec<Val>, WireError> {
        let mut values = Vec::with_capacity(count);
        for _ in 0..count {
            values.push(self.element()?);
        }
        Ok(values)
    }

    fn challenge(&mut self) -> Result<Challenge, WireError> {
        let mut coefficients = [Val::default(); EXTENSION_DEGREE];
        for coefficient in &mut coefficients {
            *coefficient = self.element()?;
        }
        Challenge::from_basis_coefficients_slice(&coefficients).ok_or(WireError::ShapeMismatch)
    }

    fn challenges(&mut self, count: usize) -> Result<Vec<Challenge>, WireError> {
        let mut values = Vec::with_capacity(count);
        for _ in 0..count {
            values.push(self.challenge()?);
        }
        Ok(values)
    }

    fn cap(&mut self) -> Result<MerkleCap<Val, Digest>, WireError> {
        Ok(MerkleCap::from(alloc::vec![self.take::<HASH_BYTES>()?]))
    }

    fn multi_proof(&mut self, shape: &Shape, matrices: usize) -> Result<MultiProof, WireError> {
        let mut salts = Vec::with_capacity(shape.parameters.queries);
        for _ in 0..shape.parameters.queries {
            let mut query = Vec::with_capacity(matrices);
            for _ in 0..matrices {
                query.push(self.elements(SALT_ELEMENTS)?);
            }
            salts.push(query);
        }
        let count = usize::from(u16::from_le_bytes(self.take::<COUNT_BYTES>()?));
        if count > shape.siblings_limit() {
            return Err(WireError::TooManySiblings);
        }
        let mut sibling_hashes = Vec::with_capacity(count);
        for _ in 0..count {
            sibling_hashes.push(self.take::<HASH_BYTES>()?);
        }
        Ok((salts, PrunedMerklePaths { sibling_hashes }))
    }

    pub fn finish(self) -> Result<(), WireError> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err(WireError::TrailingBytes)
        }
    }
}

type RandomOpenings = Vec<Vec<Vec<Vec<Challenge>>>>;

fn read_random_openings(reader: &mut Reader<'_>, shape: &Shape) -> Result<RandomOpenings, WireError> {
    let mut rounds = Vec::with_capacity(INPUT_ROUNDS);
    for ((matrices, _), points) in shape.round_widths().into_iter().zip(shape.round_points()) {
        let mut round = Vec::with_capacity(matrices);
        for _ in 0..matrices {
            let mut matrix = Vec::with_capacity(points);
            for _ in 0..points {
                matrix.push(reader.challenges(RANDOM_CODEWORDS)?);
            }
            round.push(matrix);
        }
        rounds.push(round);
    }
    Ok(rounds)
}

fn read_input_openings(
    reader: &mut Reader<'_>,
    shape: &Shape,
) -> Result<Vec<BatchMultiOpening<Val, ValMmcs<NoRandomness>>>, WireError> {
    let mut openings = Vec::with_capacity(INPUT_ROUNDS);
    for (matrices, width) in shape.round_widths() {
        let mut opened_values = Vec::with_capacity(shape.parameters.queries);
        for _ in 0..shape.parameters.queries {
            let mut query = Vec::with_capacity(matrices);
            for _ in 0..matrices {
                query.push(reader.elements(width + RANDOM_CODEWORDS)?);
            }
            opened_values.push(query);
        }
        let opening_proof = reader.multi_proof(shape, matrices)?;
        openings.push(BatchMultiOpening {
            opened_values,
            opening_proof,
        });
    }
    Ok(openings)
}

fn read_commit_openings(
    reader: &mut Reader<'_>,
    shape: &Shape,
    arities: &[usize],
) -> Result<Vec<CommitPhaseMultiStep<Challenge, ChallengeMmcs<NoRandomness>>>, WireError> {
    let mut steps = Vec::with_capacity(arities.len());
    for log_arity in arities {
        let mut sibling_values = Vec::with_capacity(shape.parameters.queries);
        for _ in 0..shape.parameters.queries {
            sibling_values.push(reader.challenges((1 << log_arity) - 1)?);
        }
        let opening_proof = reader.multi_proof(shape, 1)?;
        steps.push(CommitPhaseMultiStep {
            sibling_values,
            opening_proof,
        });
    }
    Ok(steps)
}

pub fn decode(bytes: &[u8], shape: &Shape) -> Result<DecodedProof, WireError> {
    let mut reader = Reader::new(bytes);
    let arities = shape.arities();
    let commitments = Commitments {
        trace: reader.cap()?,
        quotient_chunks: reader.cap()?,
        random: Some(reader.cap()?),
    };
    let trace_local = reader.challenges(shape.trace_columns)?;
    let trace_next = Some(reader.challenges(shape.trace_columns)?);
    let mut quotient_chunks = Vec::with_capacity(shape.quotient_chunks);
    for _ in 0..shape.quotient_chunks {
        quotient_chunks.push(reader.challenges(EXTENSION_DEGREE)?);
    }
    let random = Some(reader.challenges(EXTENSION_DEGREE)?);
    let opened_values = OpenedValues {
        trace_local,
        trace_next,
        preprocessed: None,
        quotient_chunks,
        random,
    };
    let random_openings = read_random_openings(&mut reader, shape)?;
    let mut commit_phase_commits = Vec::with_capacity(arities.len());
    for _ in &arities {
        commit_phase_commits.push(reader.cap()?);
    }
    let batch_pow_witness = reader.element()?;
    let commit_pow_witnesses = reader.elements(arities.len())?;
    let query_pow_witness = reader.element()?;
    let ood_pow_witness = reader.element()?;
    let final_poly = reader.challenges(1 << shape.parameters.log_final_polynomial)?;
    let input_openings = read_input_openings(&mut reader, shape)?;
    let commit_phase_openings = read_commit_openings(&mut reader, shape, &arities)?;
    reader.finish()?;
    let fri = FriProof {
        batch_pow_witness,
        commit_phase_commits,
        commit_pow_witnesses,
        input_openings,
        commit_phase_openings,
        final_poly,
        query_pow_witness,
    };
    Ok(StarkProof {
        commitments,
        opened_values,
        opening_proof: (random_openings, fri),
        degree_bits: shape.degree_bits(),
        ood_pow_witness,
    })
}

pub fn write_elements(output: &mut Vec<u8>, values: &[Val]) {
    for value in values {
        output.extend_from_slice(&value.as_canonical_u32().to_le_bytes());
    }
}

fn write_challenges(output: &mut Vec<u8>, values: &[Challenge]) {
    for value in values {
        write_elements(output, value.as_basis_coefficients_slice());
    }
}

fn write_cap(output: &mut Vec<u8>, cap: &MerkleCap<Val, Digest>) {
    assert_eq!(cap.num_roots(), 1);
    output.extend_from_slice(&cap.roots()[0]);
}

fn write_multi_proof(output: &mut Vec<u8>, proof: &MultiProof) {
    for salt in proof.0.iter().flatten() {
        assert_eq!(salt.len(), SALT_ELEMENTS);
        write_elements(output, salt);
    }
    let count = u16::try_from(proof.1.sibling_hashes.len()).expect("sibling count fits the wire field");
    output.extend_from_slice(&count.to_le_bytes());
    output.extend_from_slice(proof.1.sibling_hashes.as_flattened());
}

pub fn encode<R: Generator>(proof: &StarkProof<R>) -> Vec<u8> {
    let mut output = Vec::new();
    write_cap(&mut output, &proof.commitments.trace);
    write_cap(&mut output, &proof.commitments.quotient_chunks);
    write_cap(
        &mut output,
        proof
            .commitments
            .random
            .as_ref()
            .expect("hiding proof has a random commitment"),
    );
    write_challenges(&mut output, &proof.opened_values.trace_local);
    write_challenges(
        &mut output,
        proof.opened_values.trace_next.as_ref().expect("next row is opened"),
    );
    for chunk in &proof.opened_values.quotient_chunks {
        write_challenges(&mut output, chunk);
    }
    write_challenges(
        &mut output,
        proof
            .opened_values
            .random
            .as_ref()
            .expect("hiding proof opens randomness"),
    );
    let (random_openings, fri) = &proof.opening_proof;
    for values in random_openings.iter().flatten().flatten() {
        write_challenges(&mut output, values);
    }
    for cap in &fri.commit_phase_commits {
        write_cap(&mut output, cap);
    }
    write_elements(&mut output, &[fri.batch_pow_witness]);
    write_elements(&mut output, &fri.commit_pow_witnesses);
    write_elements(&mut output, &[fri.query_pow_witness, proof.ood_pow_witness]);
    write_challenges(&mut output, &fri.final_poly);
    for opening in &fri.input_openings {
        for row in opening.opened_values.iter().flatten() {
            write_elements(&mut output, row);
        }
        write_multi_proof(&mut output, &opening.opening_proof);
    }
    for step in &fri.commit_phase_openings {
        for siblings in &step.sibling_values {
            write_challenges(&mut output, siblings);
        }
        write_multi_proof(&mut output, &step.opening_proof);
    }
    output
}
