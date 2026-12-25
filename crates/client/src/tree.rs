use core::fmt;

use spec::hash::Digest;
use spec::note::{EMPTY_LEAF, TREE_DEPTH, node};

pub type Path = [Digest; TREE_DEPTH];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeError {
    Full,
    OutOfRange,
}

impl fmt::Display for TreeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Full => "tree is full",
            Self::OutOfRange => "leaf is not in the tree",
        })
    }
}

impl std::error::Error for TreeError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tree {
    levels: Vec<Vec<Digest>>,
    empty: [Digest; TREE_DEPTH + 1],
}

impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}

impl Tree {
    pub fn new() -> Self {
        let mut empty = [EMPTY_LEAF; TREE_DEPTH + 1];
        for level in 0..TREE_DEPTH {
            empty[level + 1] = node(&empty[level], &empty[level]);
        }
        Self {
            levels: vec![Vec::new(); TREE_DEPTH + 1],
            empty,
        }
    }

    pub fn len(&self) -> usize {
        self.levels[0].len()
    }

    pub fn is_empty(&self) -> bool {
        self.levels[0].is_empty()
    }

    pub fn leaf(&self, index: usize) -> Option<&Digest> {
        self.levels[0].get(index)
    }

    pub fn append(&mut self, leaves: &[Digest]) -> Result<(), TreeError> {
        let start = self.len();
        let end = start.checked_add(leaves.len()).ok_or(TreeError::Full)?;
        if u32::try_from(end).is_err() {
            return Err(TreeError::Full);
        }
        self.levels[0].extend_from_slice(leaves);
        self.rebuild(start);
        Ok(())
    }

    pub fn truncate(&mut self, length: usize) {
        assert!(length <= self.len());
        let mut remaining = length;
        for nodes in &mut self.levels {
            nodes.truncate(remaining);
            remaining = remaining.div_ceil(2);
        }
        self.rebuild(length.saturating_sub(1));
    }

    fn rebuild(&mut self, first_dirty: usize) {
        let mut first_parent = first_dirty;
        for level in 0..TREE_DEPTH {
            let (below, above) = self.levels.split_at_mut(level + 1);
            let (children, parents) = (&below[level], &mut above[0]);
            first_parent /= 2;
            parents.truncate(first_parent);
            for parent in first_parent..children.len().div_ceil(2) {
                let right = children.get(2 * parent + 1).unwrap_or(&self.empty[level]);
                parents.push(node(&children[2 * parent], right));
            }
        }
    }

    pub fn root(&self) -> Digest {
        self.levels[TREE_DEPTH]
            .first()
            .copied()
            .unwrap_or(self.empty[TREE_DEPTH])
    }

    pub fn path(&self, index: usize) -> Result<Path, TreeError> {
        if index >= self.len() {
            return Err(TreeError::OutOfRange);
        }
        Ok(core::array::from_fn(|level| {
            self.levels[level]
                .get((index >> level) ^ 1)
                .copied()
                .unwrap_or(self.empty[level])
        }))
    }
}

pub fn root_from_path(leaf: &Digest, index: usize, path: &Path) -> Digest {
    let mut digest = *leaf;
    for (level, sibling) in path.iter().enumerate() {
        digest = if (index >> level) & 1 == 1 {
            node(sibling, &digest)
        } else {
            node(&digest, sibling)
        };
    }
    digest
}
