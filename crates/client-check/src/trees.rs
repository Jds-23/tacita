use client::tree::{Tree, TreeError, root_from_path};
use p3_field::PrimeCharacteristicRing;
use p3_koala_bear::KoalaBear;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use spec::hash::Digest;
use spec::note::{EMPTY_LEAF, TREE_DEPTH, node, reduce_digest};

const LEAVES: usize = 300;

pub fn random_digest(random: &mut StdRng) -> Digest {
    let mut wide = [0; 64];
    random.fill_bytes(&mut wide);
    reduce_digest(&wide)
}

fn reference_root(leaves: &[Digest]) -> Digest {
    let mut level = leaves.to_vec();
    let mut empty = EMPTY_LEAF;
    for _ in 0..TREE_DEPTH {
        level = level
            .chunks(2)
            .map(|pair| node(&pair[0], pair.get(1).unwrap_or(&empty)))
            .collect();
        empty = node(&empty, &empty);
    }
    level.first().copied().unwrap_or(empty)
}

pub fn run() -> String {
    let mut random = StdRng::seed_from_u64(1);
    let leaves: Vec<Digest> = (0..LEAVES).map(|_| random_digest(&mut random)).collect();
    let mut single = Tree::new();
    let mut roots = vec![single.root()];
    assert_eq!(single.root(), reference_root(&[]));
    assert_eq!(single.path(0), Err(TreeError::OutOfRange));
    for (index, leaf) in leaves.iter().enumerate() {
        single.append(&[*leaf]).expect("tree has room");
        assert_eq!(single.root(), reference_root(&leaves[..=index]));
        roots.push(single.root());
    }
    for (index, leaf) in leaves.iter().enumerate() {
        let path = single.path(index).expect("leaf exists");
        assert_eq!(root_from_path(leaf, index, &path), single.root());
        assert_ne!(root_from_path(&[KoalaBear::ONE; 8], index, &path), single.root());
    }
    let mut batched = Tree::new();
    let mut position = 0;
    while position < LEAVES {
        let size = (random.next_u32() as usize % 17).min(LEAVES - position);
        batched
            .append(&leaves[position..position + size])
            .expect("tree has room");
        position += size;
        assert_eq!(batched.root(), roots[position]);
    }
    assert_eq!(batched, single);
    for length in (0..=LEAVES).rev() {
        batched.truncate(length);
        assert_eq!(batched.root(), roots[length]);
    }
    assert_eq!(batched, Tree::new());
    format!("{LEAVES} leaves, every root, path and rollback")
}
