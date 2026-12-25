use p3_field::PrimeCharacteristicRing;
use p3_uni_stark::verify as upstream_verify;
use proof_system::config::{Challenge, DecodedProof, Val, verifier_config};
use proof_system::spend::SPEND_SHAPE;
use proof_system::verifier::verify;
use proof_system::wire::decode;
use prover::SpendProof;
use statement::air::SpendAir;

type Mutation = fn(&mut DecodedProof);

const MUTATIONS: [(&str, Mutation); 23] = [
    ("larger degree", |proof| proof.degree_bits += 1),
    ("smaller degree", |proof| proof.degree_bits -= 1),
    ("no next row", |proof| proof.opened_values.trace_next = None),
    ("no random opening", |proof| proof.opened_values.random = None),
    ("no random commitment", |proof| proof.commitments.random = None),
    ("missing quotient chunk", |proof| {
        proof.opened_values.quotient_chunks.pop();
    }),
    ("extra quotient chunk", |proof| {
        let chunk = proof.opened_values.quotient_chunks[0].clone();
        proof.opened_values.quotient_chunks.push(chunk);
    }),
    ("swapped quotient chunks", |proof| {
        proof.opened_values.quotient_chunks.swap(0, 1);
    }),
    ("swapped rows", |proof| {
        let opened = &mut proof.opened_values;
        if let Some(next) = &mut opened.trace_next {
            core::mem::swap(&mut opened.trace_local, next);
        }
    }),
    ("nonzero point witness", |proof| proof.ood_pow_witness = Val::ONE),
    ("swapped commitments", |proof| {
        core::mem::swap(&mut proof.commitments.trace, &mut proof.commitments.quotient_chunks);
    }),
    ("final polynomial", |proof| {
        proof.opening_proof.1.final_poly[0] += Challenge::ONE;
    }),
    ("query grinding witness", |proof| {
        proof.opening_proof.1.query_pow_witness += Val::ONE;
    }),
    ("batch grinding witness", |proof| {
        proof.opening_proof.1.batch_pow_witness += Val::ONE;
    }),
    ("commit grinding witness", |proof| {
        proof.opening_proof.1.commit_pow_witnesses[0] += Val::ONE;
    }),
    ("random codeword opening", |proof| {
        proof.opening_proof.0[1][0][1][0] += Challenge::ONE;
    }),
    ("opened trace value", |proof| {
        proof.opened_values.trace_local[0] += Challenge::ONE;
    }),
    ("opened random value", |proof| {
        if let Some(random) = &mut proof.opened_values.random {
            random[0] += Challenge::ONE;
        }
    }),
    ("missing folding round", |proof| {
        proof.opening_proof.1.commit_phase_commits.pop();
    }),
    ("missing query", |proof| {
        proof.opening_proof.1.input_openings[1].opened_values.pop();
    }),
    ("opened row value", |proof| {
        proof.opening_proof.1.input_openings[1].opened_values[0][0][0] += Val::ONE;
    }),
    ("salt", |proof| {
        proof.opening_proof.1.input_openings[1].opening_proof.0[0][0][0] += Val::ONE;
    }),
    ("missing sibling hash", |proof| {
        proof.opening_proof.1.input_openings[1]
            .opening_proof
            .1
            .sibling_hashes
            .pop();
    }),
];

pub fn check(spend: &SpendProof) {
    let config = verifier_config();
    let air = SpendAir::new();
    let public = spend.statement.to_elements();
    for (name, mutate) in MUTATIONS {
        let mut proof = decode(&spend.bytes, &SPEND_SHAPE).expect("proof decodes");
        mutate(&mut proof);
        assert!(
            upstream_verify(&config, &air, &proof, &public).is_err(),
            "upstream accepts {name}"
        );
        assert!(
            verify(&config, &air, &SPEND_SHAPE, &proof, &public).is_err(),
            "driver accepts {name}"
        );
    }
    println!(
        "driver and upstream both reject structural mutations: {}",
        MUTATIONS.len()
    );
}
