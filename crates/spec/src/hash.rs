use p3_field::PrimeCharacteristicRing;
use p3_koala_bear::{
    GenericPoseidon2LinearLayersKoalaBear, KOALABEAR_POSEIDON2_HALF_FULL_ROUNDS, KOALABEAR_POSEIDON2_PARTIAL_ROUNDS_16,
    KOALABEAR_POSEIDON2_RC_16_EXTERNAL_FINAL, KOALABEAR_POSEIDON2_RC_16_EXTERNAL_INITIAL,
    KOALABEAR_POSEIDON2_RC_16_INTERNAL, KoalaBear,
};
use p3_poseidon2::GenericPoseidon2LinearLayers;

pub const DIGEST_ELEMENTS: usize = 8;
pub const PERMUTATION_WIDTH: usize = 16;
pub const HALF_FULL_ROUNDS: usize = KOALABEAR_POSEIDON2_HALF_FULL_ROUNDS;
pub const PARTIAL_ROUNDS: usize = KOALABEAR_POSEIDON2_PARTIAL_ROUNDS_16;
pub const PERMUTATION_WITNESS_COLUMNS: usize = 2 * HALF_FULL_ROUNDS * PERMUTATION_WIDTH + PARTIAL_ROUNDS;

pub const TAG_NULLIFIER: u32 = 1;
pub const TAG_OWNER: u32 = 2;
pub const TAG_COMMITMENT: u32 = 3;
pub const TAG_AUTHORITY: u32 = 4;

pub type Digest = [KoalaBear; DIGEST_ELEMENTS];
pub type State = [KoalaBear; PERMUTATION_WIDTH];

const _: () = assert!(PERMUTATION_WIDTH == 2 * DIGEST_ELEMENTS);

pub fn external_layer<R: PrimeCharacteristicRing>(state: &mut [R; PERMUTATION_WIDTH]) {
    <GenericPoseidon2LinearLayersKoalaBear as GenericPoseidon2LinearLayers<PERMUTATION_WIDTH>>::external_linear_layer(
        state,
    );
}

pub fn internal_layer<R: PrimeCharacteristicRing>(state: &mut [R; PERMUTATION_WIDTH]) {
    <GenericPoseidon2LinearLayersKoalaBear as GenericPoseidon2LinearLayers<PERMUTATION_WIDTH>>::internal_linear_layer(
        state,
    );
}

pub fn permute_recorded(state: &mut State, mut record: impl FnMut(KoalaBear)) {
    external_layer(state);
    for constants in &KOALABEAR_POSEIDON2_RC_16_EXTERNAL_INITIAL {
        full_round(state, constants, &mut record);
    }
    for constant in &KOALABEAR_POSEIDON2_RC_16_INTERNAL {
        state[0] = (state[0] + *constant).cube();
        record(state[0]);
        internal_layer(state);
    }
    for constants in &KOALABEAR_POSEIDON2_RC_16_EXTERNAL_FINAL {
        full_round(state, constants, &mut record);
    }
}

fn full_round(state: &mut State, constants: &State, record: &mut impl FnMut(KoalaBear)) {
    for (element, constant) in state.iter_mut().zip(constants) {
        *element = (*element + *constant).cube();
    }
    external_layer(state);
    for element in state.iter() {
        record(*element);
    }
}

pub fn join(left: &Digest, right: &Digest) -> State {
    let mut state = [KoalaBear::ZERO; PERMUTATION_WIDTH];
    state[..DIGEST_ELEMENTS].copy_from_slice(left);
    state[DIGEST_ELEMENTS..].copy_from_slice(right);
    state
}

pub fn compress(left: &Digest, right: &Digest) -> Digest {
    let mut state = join(left, right);
    permute_recorded(&mut state, |_| {});
    core::array::from_fn(|index| state[index] + left[index])
}

pub fn initial_value(tag: u32) -> Digest {
    assert!(tag != 0);
    let mut digest = [KoalaBear::ZERO; DIGEST_ELEMENTS];
    digest[0] = KoalaBear::from_u32(tag);
    digest
}
