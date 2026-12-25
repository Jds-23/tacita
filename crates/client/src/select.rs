#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    pub index: usize,
    pub value: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    Single(usize),
    Pair([usize; 2]),
    Consolidate { merge: Vec<usize>, transfers: usize },
    Insufficient { available: u128 },
}

pub fn select(mut candidates: Vec<Candidate>, amount: u64) -> Selection {
    candidates.retain(|candidate| candidate.value > 0);
    candidates.sort_unstable_by_key(|candidate| (candidate.value, candidate.index));
    if let Some(single) = candidates.iter().find(|candidate| candidate.value >= amount) {
        return Selection::Single(single.index);
    }
    if let Some(pair) = smallest_pair(&candidates, amount) {
        return Selection::Pair(pair);
    }
    let mut available = 0u128;
    for (count, candidate) in candidates.iter().rev().enumerate() {
        available += u128::from(candidate.value);
        if available >= u128::from(amount) {
            return Selection::Consolidate {
                merge: candidates
                    .iter()
                    .rev()
                    .take(2)
                    .map(|candidate| candidate.index)
                    .collect(),
                transfers: count.saturating_sub(1),
            };
        }
    }
    Selection::Insufficient { available }
}

fn smallest_pair(ascending: &[Candidate], amount: u64) -> Option<[usize; 2]> {
    let mut best: Option<(u128, [usize; 2])> = None;
    let (mut low, mut high) = (0, ascending.len().checked_sub(1)?);
    while low < high {
        let sum = u128::from(ascending[low].value) + u128::from(ascending[high].value);
        if sum < u128::from(amount) {
            low += 1;
            continue;
        }
        if best.is_none_or(|(smallest, _)| sum < smallest) {
            best = Some((sum, [ascending[high].index, ascending[low].index]));
        }
        high -= 1;
    }
    best.map(|(_, pair)| pair)
}
