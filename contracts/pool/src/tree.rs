use soroban_sdk::{Bytes, BytesN, Env, contracttype};
use spec::hash::Digest;
use spec::note::{DIGEST_BYTES, EMPTY_LEAF, TREE_DEPTH, decode_digest, encode_digest, node};

use crate::error::PoolError;
use crate::storage::{Key, read, record_commitment, write};

pub const ROOT_HISTORY: usize = 256;
pub const CHUNK_LEAVES: usize = 64;
pub const MAXIMUM_BATCH: usize = 3;

const FRONTIER_BYTES: usize = TREE_DEPTH * DIGEST_BYTES;
const ROOTS_BYTES: usize = ROOT_HISTORY * DIGEST_BYTES;
const CHUNK_BYTES: usize = CHUNK_LEAVES * DIGEST_BYTES;
const EMPTY_SUBTREES: [[u8; DIGEST_BYTES]; TREE_DEPTH + 1] = include!(concat!(env!("OUT_DIR"), "/empty_subtrees.rs"));

const _: () = assert!(TREE_DEPTH == u32::BITS as usize);
const _: () = assert!(MAXIMUM_BATCH < CHUNK_LEAVES);

#[contracttype]
pub struct Tree {
    pub next_index: u32,
    pub root_ledger: u32,
    pub root_slot: u32,
    pub frontier: BytesN<FRONTIER_BYTES>,
    pub roots: BytesN<ROOTS_BYTES>,
}

fn stored_digest(bytes: &[u8; DIGEST_BYTES]) -> Digest {
    decode_digest(bytes).expect("stored digests are canonical")
}

fn digest_at(bytes: &[u8], position: usize) -> &[u8; DIGEST_BYTES] {
    bytes[position * DIGEST_BYTES..]
        .first_chunk()
        .expect("position is within the table")
}

fn write_digest(bytes: &mut [u8], position: usize, digest: &[u8; DIGEST_BYTES]) {
    let start = position * DIGEST_BYTES;
    bytes[start..start + DIGEST_BYTES].copy_from_slice(digest);
}

pub fn initialize(env: &Env) {
    let mut roots = [0u8; ROOTS_BYTES];
    for slot in 0..ROOT_HISTORY {
        write_digest(&mut roots, slot, &EMPTY_SUBTREES[TREE_DEPTH]);
    }
    let tree = Tree {
        next_index: 0,
        root_ledger: env.ledger().sequence(),
        root_slot: 0,
        frontier: BytesN::from_array(env, &[0; FRONTIER_BYTES]),
        roots: BytesN::from_array(env, &roots),
    };
    write(env, &Key::Tree, &tree);
}

pub fn load(env: &Env) -> Tree {
    read(env, &Key::Tree).expect("constructor stores the tree")
}

impl Tree {
    pub fn root(&self, env: &Env) -> BytesN<DIGEST_BYTES> {
        let roots = self.roots.to_array();
        BytesN::from_array(env, digest_at(&roots, self.root_slot as usize))
    }

    pub fn is_known_root(&self, root: &BytesN<DIGEST_BYTES>) -> bool {
        let root = root.to_array();
        self.roots
            .to_array()
            .chunks_exact(DIGEST_BYTES)
            .any(|known| known == root)
    }

    fn store_root(&mut self, env: &Env, root: &Digest) {
        let ledger = env.ledger().sequence();
        if self.root_ledger != ledger {
            self.root_ledger = ledger;
            self.root_slot = (self.root_slot + 1) % ROOT_HISTORY as u32;
        }
        let mut roots = self.roots.to_array();
        write_digest(&mut roots, self.root_slot as usize, &encode_digest(root));
        self.roots = BytesN::from_array(env, &roots);
    }
}

fn append(frontier: &mut [u8; FRONTIER_BYTES], start: u32, end: u32, leaves: &[Digest]) -> Digest {
    assert!(!leaves.is_empty() && leaves.len() <= MAXIMUM_BATCH);
    assert!((end - start) as usize == leaves.len());
    let mut nodes = [EMPTY_LEAF; MAXIMUM_BATCH];
    nodes[..leaves.len()].copy_from_slice(leaves);
    let mut first = start;
    let mut last = end - 1;
    for level in 0..TREE_DEPTH {
        let completed = end.checked_shr(level as u32).unwrap_or(0);
        let previous = (first % 2 == 1).then(|| stored_digest(digest_at(frontier, level)));
        if completed % 2 == 1 && completed > first {
            let position = (completed - 1 - first) as usize;
            write_digest(frontier, level, &encode_digest(&nodes[position]));
        }
        let parent_first = first / 2;
        let parent_last = last / 2;
        let mut parents = [EMPTY_LEAF; MAXIMUM_BATCH];
        for parent in parent_first..=parent_last {
            let left_index = parent * 2;
            let left = match previous {
                Some(digest) if left_index < first => digest,
                _ => nodes[(left_index - first) as usize],
            };
            let right = if left_index == last {
                stored_digest(&EMPTY_SUBTREES[level])
            } else {
                nodes[(left_index + 1 - first) as usize]
            };
            parents[(parent - parent_first) as usize] = node(&left, &right);
        }
        nodes = parents;
        first = parent_first;
        last = parent_last;
    }
    assert!(first == 0 && last == 0);
    nodes[0]
}

fn store_leaves(env: &Env, start: u32, leaves: &[Digest]) {
    let mut position = start as usize;
    let mut remaining = leaves;
    while !remaining.is_empty() {
        let offset = position % CHUNK_LEAVES;
        let key = Key::Leaves((position / CHUNK_LEAVES) as u32);
        let mut chunk = read::<BytesN<CHUNK_BYTES>>(env, &key).map_or([0; CHUNK_BYTES], |stored| stored.to_array());
        let count = remaining.len().min(CHUNK_LEAVES - offset);
        let (current, rest) = remaining.split_at(count);
        for (index, leaf) in current.iter().enumerate() {
            write_digest(&mut chunk, offset + index, &encode_digest(leaf));
        }
        write(env, &key, &BytesN::from_array(env, &chunk));
        position += count;
        remaining = rest;
    }
}

pub fn insert(env: &Env, recorded: &[Digest], unrecorded: Option<Digest>) -> Result<u32, PoolError> {
    let mut batch = [EMPTY_LEAF; MAXIMUM_BATCH];
    let count = recorded.len() + usize::from(unrecorded.is_some());
    assert!(count <= MAXIMUM_BATCH);
    batch[..recorded.len()].copy_from_slice(recorded);
    if let Some(leaf) = unrecorded {
        batch[recorded.len()] = leaf;
    }
    let leaves = &batch[..count];
    let mut tree = load(env);
    let start = tree.next_index;
    let end = start.checked_add(leaves.len() as u32).ok_or(PoolError::TreeFull)?;
    for (index, leaf) in (start..end).zip(recorded) {
        record_commitment(env, &BytesN::from_array(env, &encode_digest(leaf)), index)?;
    }
    let mut frontier = tree.frontier.to_array();
    let root = append(&mut frontier, start, end, leaves);
    tree.frontier = BytesN::from_array(env, &frontier);
    tree.next_index = end;
    tree.store_root(env, &root);
    write(env, &Key::Tree, &tree);
    store_leaves(env, start, leaves);
    Ok(start)
}

pub fn leaves(env: &Env, chunk: u32) -> Bytes {
    let filled = load(env).next_index as usize;
    let count = (chunk as usize)
        .checked_mul(CHUNK_LEAVES)
        .map_or(0, |start| filled.saturating_sub(start).min(CHUNK_LEAVES));
    read::<BytesN<CHUNK_BYTES>>(env, &Key::Leaves(chunk)).map_or(Bytes::new(env), |stored| {
        Bytes::from(stored).slice(..(count * DIGEST_BYTES) as u32)
    })
}
