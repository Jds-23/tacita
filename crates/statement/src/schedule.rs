use alloc::vec;
use alloc::vec::Vec;

use p3_field::PrimeCharacteristicRing;
use p3_koala_bear::KoalaBear;

use spec::hash::{TAG_AUTHORITY, TAG_COMMITMENT, TAG_NULLIFIER, TAG_OWNER};
use spec::note::{LIMB_BITS, TREE_DEPTH};

pub const LOG_TRACE_ROWS: usize = 7;
pub const TRACE_ROWS: usize = 1 << LOG_TRACE_ROWS;
pub const INPUT_NOTES: usize = 2;
pub const OUTPUT_NOTES: usize = 2;
pub const NOTES: usize = INPUT_NOTES + OUTPUT_NOTES;

pub const AUTHORITY_OFFSET: usize = 0;
pub const BOUND_OFFSET: usize = 1;
pub const OWNER_OFFSET: usize = 2;
pub const NULLIFIER_KEY_OFFSET: usize = 3;
pub const OWNED_OFFSET: usize = 4;
pub const INNER_OFFSET: usize = 5;
pub const VALUE_OFFSET: usize = 6;
pub const NULLIFIER_OFFSET: usize = 7;
pub const TREE_OFFSET: usize = 8;
pub const INPUT_ROWS: usize = TREE_OFFSET + TREE_DEPTH;
pub const OUTPUT_OWNED_OFFSET: usize = 0;
pub const OUTPUT_INNER_OFFSET: usize = 1;
pub const OUTPUT_VALUE_OFFSET: usize = 2;
pub const OUTPUT_ROWS: usize = 3;

pub const INPUT_START: [usize; INPUT_NOTES] = [LIMB_BITS - 1 - VALUE_OFFSET, LIMB_BITS - 1 - VALUE_OFFSET + INPUT_ROWS];
pub const OUTPUT_START: [usize; OUTPUT_NOTES] = [INPUT_START[1] + INPUT_ROWS, INPUT_START[1] + INPUT_ROWS + LIMB_BITS];
pub const VALUE_ROW: [usize; NOTES] = [
    INPUT_START[0] + VALUE_OFFSET,
    INPUT_START[1] + VALUE_OFFSET,
    OUTPUT_START[0] + OUTPUT_VALUE_OFFSET,
    OUTPUT_START[1] + OUTPUT_VALUE_OFFSET,
];
pub const LIMB_START: [usize; NOTES] = [0, VALUE_ROW[1] + 1 - LIMB_BITS, VALUE_ROW[1] + 1, VALUE_ROW[2] + 1];

const _: () = assert!(LIMB_START[0] + LIMB_BITS - 1 == VALUE_ROW[0]);
const _: () = assert!(LIMB_START[1] > VALUE_ROW[0]);
const _: () = assert!(LIMB_START[2] + LIMB_BITS - 1 <= VALUE_ROW[2]);
const _: () = assert!(LIMB_START[3] + LIMB_BITS - 1 == VALUE_ROW[3]);
const _: () = assert!(OUTPUT_START[1] >= OUTPUT_START[0] + OUTPUT_ROWS);
const _: () = assert!(OUTPUT_START[1] + OUTPUT_ROWS < TRACE_ROWS);

pub const PERIODIC_TAG: usize = 0;
pub const PERIODIC_INITIAL: usize = 1;
pub const PERIODIC_CHAIN_LEFT: usize = 2;
pub const PERIODIC_CHAIN_RIGHT: usize = 3;
pub const PERIODIC_KEY_COPY: usize = 4;
pub const PERIODIC_OWNER_RECALL: usize = 5;
pub const PERIODIC_REGISTER_HOLD: usize = 6;
pub const PERIODIC_NULLIFIER: [usize; INPUT_NOTES] = [7, 8];
pub const PERIODIC_COMMITMENT: [usize; OUTPUT_NOTES] = [9, 10];
pub const PERIODIC_TREE_NEXT: usize = 11;
pub const PERIODIC_ROOT: usize = 12;
pub const PERIODIC_VALUE: usize = 13;
pub const PERIODIC_SIGN: usize = 14;
pub const PERIODIC_DUMMY_HOLD: usize = 15;
pub const PERIODIC_LIMB_START: usize = 16;
pub const PERIODIC_LIMB_SHIFT: usize = 17;
pub const PERIODIC_LIMB_HOLD: usize = 18;
pub const PERIODIC_COLUMNS: usize = 19;

fn set_input(columns: &mut [Vec<KoalaBear>], note: usize) {
    let one = KoalaBear::ONE;
    let start = INPUT_START[note];
    for (offset, tag) in [
        (AUTHORITY_OFFSET, TAG_AUTHORITY),
        (BOUND_OFFSET, TAG_OWNER),
        (NULLIFIER_KEY_OFFSET, TAG_NULLIFIER),
        (OWNED_OFFSET, TAG_COMMITMENT),
    ] {
        columns[PERIODIC_TAG][start + offset] = KoalaBear::from_u32(tag);
        columns[PERIODIC_INITIAL][start + offset] = one;
    }
    for (selector, offset) in [
        (PERIODIC_CHAIN_RIGHT, AUTHORITY_OFFSET),
        (PERIODIC_CHAIN_LEFT, BOUND_OFFSET),
        (PERIODIC_KEY_COPY, OWNER_OFFSET),
        (PERIODIC_OWNER_RECALL, NULLIFIER_KEY_OFFSET),
        (PERIODIC_CHAIN_LEFT, OWNED_OFFSET),
        (PERIODIC_CHAIN_LEFT, INNER_OFFSET),
        (PERIODIC_CHAIN_RIGHT, VALUE_OFFSET),
        (PERIODIC_SIGN, VALUE_OFFSET),
        (PERIODIC_NULLIFIER[note], NULLIFIER_OFFSET),
        (PERIODIC_ROOT, INPUT_ROWS - 1),
    ] {
        columns[selector][start + offset] = one;
    }
    columns[PERIODIC_REGISTER_HOLD][start + OWNED_OFFSET..start + NULLIFIER_OFFSET].fill(one);
    columns[PERIODIC_TREE_NEXT][start + TREE_OFFSET..start + INPUT_ROWS - 1].fill(one);
    columns[PERIODIC_DUMMY_HOLD][start + VALUE_OFFSET..start + INPUT_ROWS - 1].fill(one);
}

fn set_output(columns: &mut [Vec<KoalaBear>], note: usize) {
    let one = KoalaBear::ONE;
    let start = OUTPUT_START[note];
    columns[PERIODIC_TAG][start + OUTPUT_OWNED_OFFSET] = KoalaBear::from_u32(TAG_COMMITMENT);
    columns[PERIODIC_INITIAL][start + OUTPUT_OWNED_OFFSET] = one;
    columns[PERIODIC_CHAIN_LEFT][start + OUTPUT_OWNED_OFFSET] = one;
    columns[PERIODIC_CHAIN_LEFT][start + OUTPUT_INNER_OFFSET] = one;
    columns[PERIODIC_COMMITMENT[note]][start + OUTPUT_VALUE_OFFSET] = one;
    columns[PERIODIC_SIGN][start + OUTPUT_VALUE_OFFSET] = -one;
}

pub fn periodic_columns() -> Vec<Vec<KoalaBear>> {
    let one = KoalaBear::ONE;
    let mut columns = vec![vec![KoalaBear::ZERO; TRACE_ROWS]; PERIODIC_COLUMNS];
    for note in 0..INPUT_NOTES {
        set_input(&mut columns, note);
    }
    for note in 0..OUTPUT_NOTES {
        set_output(&mut columns, note);
    }
    for note in 0..NOTES {
        let start = LIMB_START[note];
        columns[PERIODIC_VALUE][VALUE_ROW[note]] = one;
        columns[PERIODIC_LIMB_START][start] = one;
        columns[PERIODIC_LIMB_SHIFT][start..start + LIMB_BITS - 1].fill(one);
        columns[PERIODIC_LIMB_HOLD][start + LIMB_BITS - 1..VALUE_ROW[note]].fill(one);
    }
    columns
}
