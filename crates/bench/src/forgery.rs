use fixture::Fixture;
use p3_air::BaseAir;
use p3_field::{PrimeCharacteristicRing, PrimeField32};
use p3_koala_bear::KoalaBear;
use p3_matrix::dense::RowMajorMatrix;
use spec::hash::{DIGEST_ELEMENTS, Digest};
use spec::note::{LIMB_BITS, TREE_DEPTH, VALUE_LIMBS};
use statement::air::{CARRIES, CARRY_BITS, CARRY_OFFSET, SpendAir};
use statement::layout::*;
use statement::schedule::*;
use statement::witness::{Input, Output, fill_hash};

use crate::harness::{Case, case};

const MIDDLE_LEVEL: usize = 5;
const MIDDLE_STEP: usize = 5;
const LIMB_TOP: usize = 1 << LIMB_BITS;

#[derive(Clone, Copy)]
pub enum Change {
    Add(i64),
    Set(i64),
}

#[derive(Clone, Copy)]
pub struct Edit {
    row: usize,
    column: usize,
    change: Change,
}

pub struct Forgery {
    pub name: String,
    pub violated: Vec<usize>,
    fixture: Fixture,
    seeded: Vec<Edit>,
    forced: Vec<Edit>,
    public: Vec<usize>,
}

fn add(row: usize, column: usize, amount: i64) -> Edit {
    let change = Change::Add(amount);
    Edit { row, column, change }
}

fn set(row: usize, column: usize, value: i64) -> Edit {
    let change = Change::Set(value);
    Edit { row, column, change }
}

impl Edit {
    fn apply(&self, cells: &mut [KoalaBear]) {
        let cell = &mut cells[self.column];
        *cell = match self.change {
            Change::Add(amount) => *cell + KoalaBear::from_i64(amount),
            Change::Set(value) => KoalaBear::from_i64(value),
        };
    }
}

fn digest(cells: &[KoalaBear], column: usize) -> Digest {
    core::array::from_fn(|index| cells[column + index])
}

fn put(cells: &mut [KoalaBear], column: usize, values: &[KoalaBear]) {
    cells[column..column + values.len()].copy_from_slice(values);
}

fn follow_links(selectors: &[KoalaBear], previous: &[KoalaBear], output: &Digest, cells: &mut [KoalaBear]) {
    let is_on = |column: usize| selectors[column] != KoalaBear::ZERO;
    let direction_column = if cells[COLUMN_DIRECTION] == KoalaBear::ONE {
        COLUMN_RIGHT
    } else {
        COLUMN_LEFT
    };
    let (right, register) = (digest(previous, COLUMN_RIGHT), digest(previous, COLUMN_REGISTER));
    let enters = is_on(PERIODIC_NULLIFIER[0]) || is_on(PERIODIC_NULLIFIER[1]);
    let loads = is_on(PERIODIC_KEY_COPY) || is_on(PERIODIC_OWNER_RECALL);
    for (is_active, column, value) in [
        (is_on(PERIODIC_CHAIN_LEFT), COLUMN_LEFT, output),
        (is_on(PERIODIC_CHAIN_RIGHT), COLUMN_RIGHT, output),
        (is_on(PERIODIC_KEY_COPY), COLUMN_RIGHT, &right),
        (is_on(PERIODIC_OWNER_RECALL), COLUMN_RIGHT, &register),
        (loads, COLUMN_REGISTER, output),
        (is_on(PERIODIC_REGISTER_HOLD), COLUMN_REGISTER, &register),
        (enters, direction_column, &right),
        (is_on(PERIODIC_TREE_NEXT), direction_column, output),
    ] {
        if is_active {
            put(cells, column, value);
        }
    }
    if is_on(PERIODIC_DUMMY_HOLD) {
        cells[COLUMN_DUMMY] = previous[COLUMN_DUMMY];
    }
    cells[COLUMN_ASSET] = previous[COLUMN_ASSET];
    for limb in 0..VALUE_LIMBS {
        let value = previous[COLUMN_LIMBS + limb];
        if is_on(PERIODIC_LIMB_SHIFT) {
            cells[COLUMN_LIMBS + limb] = value.double() + cells[COLUMN_BITS + limb];
        }
        if is_on(PERIODIC_LIMB_HOLD) {
            cells[COLUMN_LIMBS + limb] = value;
        }
        cells[COLUMN_BALANCE + limb] = previous[COLUMN_BALANCE + limb] + selectors[PERIODIC_SIGN] * value;
    }
}

fn follow_row(selectors: &[KoalaBear], cells: &mut [KoalaBear]) {
    let is_on = |column: usize| selectors[column] != KoalaBear::ZERO;
    if is_on(PERIODIC_LIMB_START) {
        let bits: [KoalaBear; VALUE_LIMBS] = core::array::from_fn(|limb| cells[COLUMN_BITS + limb]);
        put(cells, COLUMN_LIMBS, &bits);
    }
    if is_on(PERIODIC_NULLIFIER[0]) || is_on(PERIODIC_NULLIFIER[1]) {
        let register = digest(cells, COLUMN_REGISTER);
        put(cells, COLUMN_LEFT, &register);
    }
    if is_on(PERIODIC_VALUE) {
        let mut block = [KoalaBear::ZERO; DIGEST_ELEMENTS];
        block[..VALUE_LIMBS].copy_from_slice(&cells[COLUMN_LIMBS..COLUMN_BALANCE]);
        block[VALUE_LIMBS] = cells[COLUMN_ASSET];
        put(cells, COLUMN_RIGHT, &block);
    }
}

fn centered(value: KoalaBear) -> i64 {
    let raw = i64::from(value.as_canonical_u32());
    let order = i64::from(KoalaBear::ORDER_U32);
    if raw > order / 2 { raw - order } else { raw }
}

pub fn settle_carries(cells: &mut [KoalaBear], public: &[KoalaBear]) {
    let mut carry = 0i64;
    for limb in 0..CARRIES {
        let total = centered(cells[COLUMN_BALANCE + limb]) + centered(public[PUBLIC_DEPOSIT + limb])
            - centered(public[PUBLIC_WITHDRAWAL + limb])
            + carry;
        carry = total >> LIMB_BITS;
        let encoded = carry + i64::from(CARRY_OFFSET);
        assert!((0..1 << CARRY_BITS).contains(&encoded));
        for bit in 0..CARRY_BITS {
            cells[COLUMN_REGISTER + limb * CARRY_BITS + bit] = KoalaBear::from_i64((encoded >> bit) & 1);
        }
    }
}

fn settle(honest: &Case, seeded: &[Edit], forced: &[Edit]) -> Case {
    let air = SpendAir::new();
    let mut values = honest.trace.values.clone();
    let mut public = honest.public.clone();
    for edit in seeded {
        edit.apply(&mut values[edit.row * TRACE_COLUMNS..(edit.row + 1) * TRACE_COLUMNS]);
    }
    let mut output = [KoalaBear::ZERO; DIGEST_ELEMENTS];
    for row in 0..TRACE_ROWS {
        let (before, rest) = values.split_at_mut(row * TRACE_COLUMNS);
        let cells = &mut rest[..TRACE_COLUMNS];
        if row > 0 {
            let previous = &before[(row - 1) * TRACE_COLUMNS..];
            follow_links(&air.periodic_values(row - 1), previous, &output, cells);
        }
        let selectors = air.periodic_values(row);
        follow_row(&selectors, cells);
        if row == TRACE_ROWS - 1 {
            settle_carries(cells, &public);
        }
        for edit in forced.iter().filter(|edit| edit.row == row) {
            edit.apply(cells);
        }
        let (left, right) = (digest(cells, COLUMN_LEFT), digest(cells, COLUMN_RIGHT));
        output = fill_hash(cells, &left, &right);
        let is_real_root = selectors[PERIODIC_ROOT] == KoalaBear::ONE && cells[COLUMN_DUMMY] == KoalaBear::ZERO;
        for (is_active, target) in [
            (selectors[PERIODIC_NULLIFIER[0]] == KoalaBear::ONE, PUBLIC_NULLIFIERS),
            (
                selectors[PERIODIC_NULLIFIER[1]] == KoalaBear::ONE,
                PUBLIC_NULLIFIERS + DIGEST_ELEMENTS,
            ),
            (selectors[PERIODIC_COMMITMENT[0]] == KoalaBear::ONE, PUBLIC_COMMITMENTS),
            (
                selectors[PERIODIC_COMMITMENT[1]] == KoalaBear::ONE,
                PUBLIC_COMMITMENTS + DIGEST_ELEMENTS,
            ),
            (is_real_root, PUBLIC_ROOT),
        ] {
            if is_active {
                put(&mut public, target, &output);
            }
        }
    }
    Case {
        trace: RowMajorMatrix::new(values, TRACE_COLUMNS),
        public,
    }
}

impl Forgery {
    fn new(name: &str, fixture: Fixture, violated: &[usize]) -> Self {
        Self {
            name: name.to_owned(),
            violated: violated.to_vec(),
            fixture,
            seeded: Vec::new(),
            forced: Vec::new(),
            public: Vec::new(),
        }
    }

    fn transfer(name: &str, violated: usize) -> Self {
        Self::new(name, fixture::transfer(), &[violated])
    }

    fn force(mut self, edits: &[Edit]) -> Self {
        self.forced.extend_from_slice(edits);
        self
    }

    fn seed(mut self, edits: &[Edit]) -> Self {
        self.seeded.extend_from_slice(edits);
        self
    }

    fn publish(mut self, index: usize) -> Self {
        self.public.push(index);
        self
    }

    pub fn case(&self) -> Case {
        let mut forged = settle(&case(&self.fixture), &self.seeded, &self.forced);
        for index in &self.public {
            forged.public[*index] += KoalaBear::ONE;
        }
        forged
    }
}

pub fn assert_settling_keeps_honest_trace(fixture: &Fixture) {
    let honest = case(fixture);
    let settled = settle(&honest, &[], &[]);
    assert!(settled.trace.values == honest.trace.values);
    assert!(settled.public == honest.public);
}

fn paying_more(extra: u64) -> Fixture {
    let mut fixture = fixture::transfer();
    let Output { value, .. } = &mut fixture.witness.outputs[1];
    *value += extra;
    fixture
}

fn depositing(amount: u64) -> Fixture {
    let mut fixture = fixture::deposit();
    fixture.deposit = amount;
    fixture.witness.outputs[0].value = amount;
    assert_eq!(fixture.witness.outputs[1].value, 0);
    fixture
}

fn key_forgeries() -> Vec<Forgery> {
    let mut forgeries = Vec::new();
    for (note, kind) in ["real", "dummy"].into_iter().enumerate() {
        let start = INPUT_START[note];
        for (rule, offset, column) in [
            ("authority not derived from the spend key", BOUND_OFFSET, COLUMN_RIGHT),
            ("owner without the authority", OWNER_OFFSET, COLUMN_LEFT),
            (
                "nullifier key differs from the owner's",
                NULLIFIER_KEY_OFFSET,
                COLUMN_RIGHT,
            ),
            ("another owner recalled", NULLIFIER_KEY_OFFSET, COLUMN_REGISTER),
            ("commitment to another owner", OWNED_OFFSET, COLUMN_RIGHT),
            ("nullifier key state replaced", OWNED_OFFSET, COLUMN_REGISTER),
            ("blinding hashed onto another owner", INNER_OFFSET, COLUMN_LEFT),
            ("nullifier key state changed while held", INNER_OFFSET, COLUMN_REGISTER),
            ("value hashed onto another inner digest", VALUE_OFFSET, COLUMN_LEFT),
            ("nullifier of another commitment", NULLIFIER_OFFSET, COLUMN_RIGHT),
        ] {
            let name = format!("{kind} input: {rule}");
            forgeries.push(Forgery::transfer(&name, start + offset - 1).force(&[add(start + offset, column, 1)]));
        }
        let nullifier_row = start + NULLIFIER_OFFSET;
        forgeries.push(
            Forgery::transfer(
                &format!("{kind} input: nullifier under another key state"),
                nullifier_row,
            )
            .force(&[add(nullifier_row, COLUMN_LEFT, 1)]),
        );
        for (tag, offset) in [
            ("authority", AUTHORITY_OFFSET),
            ("owner", BOUND_OFFSET),
            ("nullifier", NULLIFIER_KEY_OFFSET),
            ("commitment", OWNED_OFFSET),
        ] {
            let row = start + offset;
            for (part, element) in [("tag", 0), ("tag padding", DIGEST_ELEMENTS - 1)] {
                let name = format!("{kind} input: wrong {tag} {part}");
                forgeries.push(Forgery::transfer(&name, row).force(&[add(row, COLUMN_LEFT + element, 1)]));
            }
        }
    }
    forgeries
}

fn output_forgeries() -> Vec<Forgery> {
    let mut forgeries = Vec::new();
    for (note, start) in OUTPUT_START.into_iter().enumerate() {
        for (rule, row, column, violated) in [
            ("wrong commitment tag", start, COLUMN_LEFT, start),
            (
                "blinding hashed onto another owner",
                start + OUTPUT_INNER_OFFSET,
                COLUMN_LEFT,
                start,
            ),
            (
                "value hashed onto another inner digest",
                start + OUTPUT_VALUE_OFFSET,
                COLUMN_LEFT,
                start + OUTPUT_INNER_OFFSET,
            ),
        ] {
            let name = format!("output {note}: {rule}");
            forgeries.push(Forgery::transfer(&name, violated).force(&[add(row, column, 1)]));
        }
        forgeries.push(
            Forgery::transfer(
                &format!("output {note}: other public commitment"),
                VALUE_ROW[INPUT_NOTES + note],
            )
            .publish(PUBLIC_COMMITMENTS + note * DIGEST_ELEMENTS),
        );
        forgeries.push(
            Forgery::transfer(
                &format!("input {note}: other public nullifier"),
                INPUT_START[note] + NULLIFIER_OFFSET,
            )
            .publish(PUBLIC_NULLIFIERS + note * DIGEST_ELEMENTS),
        );
    }
    forgeries
}

fn tree_forgeries() -> Vec<Forgery> {
    let start = INPUT_START[0] + TREE_OFFSET;
    let root_row = start + TREE_DEPTH - 1;
    let transfer = fixture::transfer();
    let Input::Note { membership, .. } = &transfer.witness.inputs[0] else {
        unreachable!()
    };
    let path_column = |level: usize| {
        if (membership.leaf_index >> level) & 1 == 1 {
            COLUMN_RIGHT
        } else {
            COLUMN_LEFT
        }
    };
    assert_eq!(path_column(0), COLUMN_LEFT);
    let honest = case(&transfer);
    let first = &honest.trace.values[start * TRACE_COLUMNS..];
    let mut doubled = vec![set(start, COLUMN_DIRECTION, 2)];
    for index in 0..DIGEST_ELEMENTS {
        let (leaf, sibling) = (first[COLUMN_LEFT + index], first[COLUMN_RIGHT + index]);
        doubled.push(set(start, COLUMN_LEFT + index, centered(sibling.double() - leaf)));
    }
    assert_ne!(first[COLUMN_LEFT], first[COLUMN_RIGHT]);
    vec![
        Forgery::transfer("root of another tree", root_row).publish(PUBLIC_ROOT),
        Forgery::transfer("membership of another leaf", start - 1).force(&[add(start, path_column(0), 1)]),
        Forgery::transfer("broken authentication path", start + MIDDLE_LEVEL - 1).force(&[add(
            start + MIDDLE_LEVEL,
            path_column(MIDDLE_LEVEL),
            1,
        )]),
        Forgery::transfer("non-boolean direction", start).force(&doubled),
        Forgery::transfer("dummy with value", VALUE_ROW[0])
            .seed(&[set(VALUE_ROW[0], COLUMN_DUMMY, 1)])
            .publish(PUBLIC_ROOT),
        Forgery::transfer("note turned into a dummy after its value", start + MIDDLE_LEVEL - 1)
            .force(&[set(start + MIDDLE_LEVEL, COLUMN_DUMMY, 1)])
            .publish(PUBLIC_ROOT),
        Forgery::new(
            "non-boolean dummy flag",
            fixture::transfer(),
            &(VALUE_ROW[1]..INPUT_START[1] + INPUT_ROWS).collect::<Vec<_>>(),
        )
        .seed(&[set(VALUE_ROW[1], COLUMN_DUMMY, 2)]),
    ]
}

fn asset_forgeries() -> Vec<Forgery> {
    let mut forgeries: Vec<Forgery> = VALUE_ROW
        .into_iter()
        .enumerate()
        .map(|(note, row)| {
            Forgery::transfer(&format!("note {note}: another asset"), row).force(&[add(
                row,
                COLUMN_RIGHT + VALUE_LIMBS,
                1,
            )])
        })
        .collect();
    forgeries.push(Forgery::transfer("value block padding", VALUE_ROW[0]).force(&[add(
        VALUE_ROW[0],
        COLUMN_RIGHT + DIGEST_ELEMENTS - 1,
        1,
    )]));
    forgeries.push(
        Forgery::transfer("asset switched between inputs and outputs", OUTPUT_START[0] - 1).force(&[add(
            OUTPUT_START[0],
            COLUMN_ASSET,
            1,
        )]),
    );
    forgeries.push(Forgery::new("withdrawal of another asset", fixture::spend(), &[0]).publish(PUBLIC_ASSET));
    forgeries.push(Forgery::new("deposit of another asset", fixture::deposit(), &[0]).publish(PUBLIC_ASSET));
    forgeries
}

fn value_forgeries() -> Vec<Forgery> {
    let first_bit = LIMB_START[0];
    let last_bit = LIMB_START[0] + LIMB_BITS - 1;
    let last_row = TRACE_ROWS - 1;
    let shifted = 1u64 << (LIMB_BITS - 1 - MIDDLE_STEP);
    let held_row = VALUE_ROW[2];
    assert!(held_row > LIMB_START[2] + LIMB_BITS);
    vec![
        Forgery::transfer("committed value differs from the balanced one", VALUE_ROW[0]).force(&[add(
            VALUE_ROW[0],
            COLUMN_RIGHT,
            1,
        )]),
        Forgery::new("non-boolean value bit", paying_more(2), &[last_bit]).seed(&[add(last_bit, COLUMN_BITS, 2)]),
        Forgery::new("limb above 16 bits", paying_more(LIMB_TOP as u64), &[first_bit]).force(&[add(
            first_bit,
            COLUMN_LIMBS,
            2,
        )]),
        Forgery::new(
            "limb recomposition skipped",
            paying_more(shifted),
            &[first_bit + MIDDLE_STEP - 1],
        )
        .force(&[add(first_bit + MIDDLE_STEP, COLUMN_LIMBS, 1)]),
        Forgery::new("limb changed after its range check", paying_more(1), &[held_row - 1])
            .force(&[add(held_row, COLUMN_LIMBS, -1), add(held_row, COLUMN_RIGHT, -1)]),
        Forgery::new("balance not starting at zero", paying_more(1), &[0]).force(&[add(0, COLUMN_BALANCE, 1)]),
        Forgery::new("balance changed between notes", paying_more(1), &[OUTPUT_START[0] - 1]).force(&[add(
            OUTPUT_START[0],
            COLUMN_BALANCE,
            1,
        )]),
        Forgery::new("outputs above inputs", paying_more(1), &[last_row]),
        Forgery::new("value overflow past 64 bits", fixture::wrapped(), &[last_row]),
        Forgery::transfer("non-boolean carry", last_row).force(&[
            set(last_row, COLUMN_REGISTER, 0),
            set(last_row, COLUMN_REGISTER + 1, 2),
            set(last_row, COLUMN_REGISTER + 2, 0),
        ]),
        Forgery::new("larger public withdrawal", fixture::spend(), &[last_row]).publish(PUBLIC_WITHDRAWAL),
        Forgery::new(
            "larger public deposit",
            depositing(u64::MAX - LIMB_TOP as u64),
            &[last_row],
        )
        .publish(PUBLIC_DEPOSIT + 1),
    ]
}

pub fn all() -> Vec<Forgery> {
    let forgeries: Vec<Forgery> = [
        key_forgeries(),
        output_forgeries(),
        tree_forgeries(),
        asset_forgeries(),
        value_forgeries(),
    ]
    .into_iter()
    .flatten()
    .collect();
    assert!(!forgeries.is_empty());
    forgeries
}
