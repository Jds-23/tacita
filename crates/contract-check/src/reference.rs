use std::collections::BTreeMap;

use p3_field::PrimeCharacteristicRing;
use p3_koala_bear::{KoalaBear, default_koalabear_poseidon2_16};
use p3_symmetric::Permutation;

pub type Digest = [KoalaBear; 8];
type Level = BTreeMap<u64, Digest>;

const DEPTH: usize = 32;

pub struct ReferenceTree {
    levels: Vec<Level>,
    empty: Vec<Digest>,
}

fn compress(left: &Digest, right: &Digest) -> Digest {
    let mut state = [KoalaBear::ZERO; 16];
    state[..8].copy_from_slice(left);
    state[8..].copy_from_slice(right);
    let output = default_koalabear_poseidon2_16().permute(state);
    core::array::from_fn(|index| output[index] + left[index])
}

impl ReferenceTree {
    pub fn new() -> Self {
        let mut empty = vec![[KoalaBear::ZERO; 8]];
        for level in 0..DEPTH {
            let below = empty[level];
            empty.push(compress(&below, &below));
        }
        Self {
            levels: vec![Level::new(); DEPTH + 1],
            empty,
        }
    }

    pub fn plant(&mut self, level: usize, index: u64, digest: Digest) {
        self.levels[level].insert(index, digest);
    }

    pub fn root(&self) -> Digest {
        let mut current = self.levels[0].clone();
        for level in 0..DEPTH {
            let mut above = self.levels[level + 1].clone();
            for index in current.keys().map(|index| index / 2) {
                if above.contains_key(&index) {
                    continue;
                }
                let child = |position: u64| *current.get(&position).unwrap_or(&self.empty[level]);
                above.insert(index, compress(&child(2 * index), &child(2 * index + 1)));
            }
            current = above;
        }
        *current.get(&0).unwrap_or(&self.empty[DEPTH])
    }
}
