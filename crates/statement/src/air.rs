use alloc::borrow::Cow;
use alloc::vec::Vec;

use p3_air::{Air, AirBuilder, BaseAir, WindowAccess};
use p3_field::PrimeCharacteristicRing;
use p3_koala_bear::{
    KOALABEAR_POSEIDON2_RC_16_EXTERNAL_FINAL, KOALABEAR_POSEIDON2_RC_16_EXTERNAL_INITIAL,
    KOALABEAR_POSEIDON2_RC_16_INTERNAL, KoalaBear,
};
use spec::hash::{DIGEST_ELEMENTS, PERMUTATION_WIDTH, State, external_layer, internal_layer};
use spec::note::{LIMB_BITS, VALUE_LIMBS};

use crate::layout::*;
use crate::schedule::*;

pub const CONSTRAINT_DEGREE: usize = 3;
pub const QUOTIENT_CHUNKS: usize = 8;
pub const CARRY_BITS: usize = 3;
pub const CARRY_OFFSET: u32 = 1 << (CARRY_BITS - 1);
pub const CARRIES: usize = VALUE_LIMBS - 1;
pub const CARRY_CELLS: usize = CARRIES * CARRY_BITS;

const _: () = assert!(COLUMN_REGISTER + CARRY_CELLS == COLUMN_DUMMY);

pub struct SpendAir {
    periodic: Vec<Vec<KoalaBear>>,
}

impl SpendAir {
    pub fn new() -> Self {
        Self {
            periodic: periodic_columns(),
        }
    }
}

impl Default for SpendAir {
    fn default() -> Self {
        Self::new()
    }
}

impl BaseAir<KoalaBear> for SpendAir {
    fn width(&self) -> usize {
        TRACE_COLUMNS
    }

    fn num_public_values(&self) -> usize {
        PUBLIC_VALUES
    }

    fn num_periodic_columns(&self) -> usize {
        PERIODIC_COLUMNS
    }

    fn periodic_columns(&self) -> Cow<'_, [Vec<KoalaBear>]> {
        Cow::Borrowed(&self.periodic)
    }

    fn max_constraint_degree(&self) -> Option<usize> {
        Some(CONSTRAINT_DEGREE)
    }
}

struct Row<'a, AB: AirBuilder> {
    current: &'a [AB::Var],
    next: &'a [AB::Var],
    periodic: &'a [AB::PeriodicVar],
    public: &'a [AB::PublicVar],
    output: [AB::Expr; DIGEST_ELEMENTS],
}

impl<AB: AirBuilder<F = KoalaBear>> Row<'_, AB> {
    #[inline(never)]
    fn periodic(&self, column: usize) -> AB::Expr {
        self.periodic[column].into()
    }

    #[inline(never)]
    fn public(&self, index: usize) -> AB::Expr {
        self.public[index].into()
    }

    #[inline(never)]
    fn output(&self, index: usize) -> AB::Expr {
        self.output[index].clone()
    }

    #[inline(never)]
    fn current(&self, column: usize) -> AB::Expr {
        self.current[column].into()
    }

    #[inline(never)]
    fn next(&self, column: usize) -> AB::Expr {
        self.next[column].into()
    }

    fn enters_tree(&self) -> AB::Expr {
        self.periodic(PERIODIC_NULLIFIER[0]) + self.periodic(PERIODIC_NULLIFIER[1])
    }
}

#[inline(never)]
fn gate_equal<AB: AirBuilder<F = KoalaBear>>(builder: &mut AB, selector: &AB::Expr, left: &AB::Expr, right: &AB::Expr) {
    builder.assert_zero(selector.clone() * (left.clone() - right.clone()));
}

#[inline(never)]
fn gate_boolean<AB: AirBuilder<F = KoalaBear>>(builder: &mut AB, selector: &AB::Expr, bit: &AB::Expr) {
    builder.assert_zero(selector.clone() * bit.clone() * (bit.clone() - AB::Expr::ONE));
}

impl<AB: AirBuilder<F = KoalaBear>> Air<AB> for SpendAir {
    fn eval(&self, builder: &mut AB) {
        let main = builder.main();
        let current = main.current_slice();
        let periodic = builder.periodic_values().to_vec();
        let public = builder.public_values().to_vec();
        assert_eq!(periodic.len(), PERIODIC_COLUMNS);
        assert_eq!(public.len(), PUBLIC_VALUES);
        let output = eval_permutation(builder, current);
        let row = Row::<AB> {
            current,
            next: main.next_slice(),
            periodic: &periodic,
            public: &public,
            output,
        };
        eval_chaining(builder, &row);
        eval_nullifiers(builder, &row);
        eval_tree(builder, &row);
        eval_values(builder, &row);
        eval_balance(builder, &row);
    }
}

fn eval_permutation<AB: AirBuilder<F = KoalaBear>>(
    builder: &mut AB,
    current: &[AB::Var],
) -> [AB::Expr; DIGEST_ELEMENTS] {
    let mut state: [AB::Expr; PERMUTATION_WIDTH] = core::array::from_fn(|index| current[COLUMN_LEFT + index].into());
    let mut column = COLUMN_ROUNDS;
    external_layer(&mut state);
    for constants in &KOALABEAR_POSEIDON2_RC_16_EXTERNAL_INITIAL {
        eval_full_round(builder, &mut state, constants, current, &mut column);
    }
    for constant in &KOALABEAR_POSEIDON2_RC_16_INTERNAL {
        let committed: AB::Expr = current[column].into();
        gate_equal(
            builder,
            &AB::Expr::ONE,
            &(state[0].clone() + *constant).cube(),
            &committed,
        );
        state[0] = committed;
        internal_layer(&mut state);
        column += 1;
    }
    for constants in &KOALABEAR_POSEIDON2_RC_16_EXTERNAL_FINAL {
        eval_full_round(builder, &mut state, constants, current, &mut column);
    }
    assert_eq!(column, COLUMN_REGISTER);
    core::array::from_fn(|index| state[index].clone() + current[COLUMN_LEFT + index])
}

#[inline(never)]
fn eval_full_round<AB: AirBuilder<F = KoalaBear>>(
    builder: &mut AB,
    state: &mut [AB::Expr; PERMUTATION_WIDTH],
    constants: &State,
    current: &[AB::Var],
    column: &mut usize,
) {
    for (element, constant) in state.iter_mut().zip(constants) {
        *element = (element.clone() + *constant).cube();
    }
    external_layer(state);
    for element in state.iter_mut() {
        let committed: AB::Expr = current[*column].into();
        gate_equal(builder, &AB::Expr::ONE, element, &committed);
        *element = committed;
        *column += 1;
    }
}

fn eval_chaining<AB: AirBuilder<F = KoalaBear>>(builder: &mut AB, row: &Row<'_, AB>) {
    let initial = row.periodic(PERIODIC_INITIAL);
    let mut tag = row.periodic(PERIODIC_TAG);
    let register_load = row.periodic(PERIODIC_KEY_COPY) + row.periodic(PERIODIC_OWNER_RECALL);
    let output_links = [
        (row.periodic(PERIODIC_CHAIN_LEFT), COLUMN_LEFT),
        (row.periodic(PERIODIC_CHAIN_RIGHT), COLUMN_RIGHT),
        (register_load, COLUMN_REGISTER),
    ];
    let copy_links = [
        (PERIODIC_KEY_COPY, COLUMN_RIGHT, COLUMN_RIGHT),
        (PERIODIC_OWNER_RECALL, COLUMN_REGISTER, COLUMN_RIGHT),
        (PERIODIC_REGISTER_HOLD, COLUMN_REGISTER, COLUMN_REGISTER),
    ];
    for index in 0..DIGEST_ELEMENTS {
        builder.assert_zero(initial.clone() * row.current(COLUMN_LEFT + index) - tag);
        tag = AB::Expr::ZERO;
        for (selector, target) in &output_links {
            gate_equal(builder, selector, &row.next(target + index), &row.output(index));
        }
        for (selector, source, target) in copy_links {
            gate_equal(
                builder,
                &row.periodic(selector),
                &row.next(target + index),
                &row.current(source + index),
            );
        }
    }
}

fn eval_nullifiers<AB: AirBuilder<F = KoalaBear>>(builder: &mut AB, row: &Row<'_, AB>) {
    let digests = [
        (PERIODIC_NULLIFIER[0], PUBLIC_NULLIFIERS),
        (PERIODIC_NULLIFIER[1], PUBLIC_NULLIFIERS + DIGEST_ELEMENTS),
        (PERIODIC_COMMITMENT[0], PUBLIC_COMMITMENTS),
        (PERIODIC_COMMITMENT[1], PUBLIC_COMMITMENTS + DIGEST_ELEMENTS),
    ];
    let any_nullifier = row.enters_tree();
    for index in 0..DIGEST_ELEMENTS {
        let register = row.current(COLUMN_REGISTER + index);
        gate_equal(builder, &any_nullifier, &row.current(COLUMN_LEFT + index), &register);
        for (selector, public) in digests {
            gate_equal(
                builder,
                &row.periodic(selector),
                &row.output(index),
                &row.public(public + index),
            );
        }
    }
}

fn eval_tree<AB: AirBuilder<F = KoalaBear>>(builder: &mut AB, row: &Row<'_, AB>) {
    let dummy = row.current(COLUMN_DUMMY);
    gate_boolean(builder, &AB::Expr::ONE, &dummy);
    gate_boolean(builder, &AB::Expr::ONE, &row.current(COLUMN_DIRECTION));
    gate_equal(
        builder,
        &row.periodic(PERIODIC_DUMMY_HOLD),
        &row.next(COLUMN_DUMMY),
        &dummy,
    );
    let enters = row.enters_tree();
    let climbs = row.periodic(PERIODIC_TREE_NEXT);
    let is_real_root = row.periodic(PERIODIC_ROOT) * (AB::Expr::ONE - dummy);
    let next_direction = row.next(COLUMN_DIRECTION);
    for index in 0..DIGEST_ELEMENTS {
        let next_left = row.next(COLUMN_LEFT + index);
        let next_right = row.next(COLUMN_RIGHT + index);
        let selected = next_left.clone() + next_direction.clone() * (next_right - next_left);
        gate_equal(builder, &enters, &selected, &row.current(COLUMN_RIGHT + index));
        gate_equal(builder, &climbs, &selected, &row.output(index));
        gate_equal(
            builder,
            &is_real_root,
            &row.output(index),
            &row.public(PUBLIC_ROOT + index),
        );
    }
}

fn eval_values<AB: AirBuilder<F = KoalaBear>>(builder: &mut AB, row: &Row<'_, AB>) {
    let asset = row.current(COLUMN_ASSET);
    gate_equal(builder, &builder.is_transition(), &row.next(COLUMN_ASSET), &asset);
    let is_value = row.periodic(PERIODIC_VALUE);
    let is_dummy_input = (is_value.clone() + row.periodic(PERIODIC_SIGN)) * row.current(COLUMN_DUMMY);
    for limb in 0..VALUE_LIMBS {
        let bit = row.current(COLUMN_BITS + limb);
        let value = row.current(COLUMN_LIMBS + limb);
        let next_value = row.next(COLUMN_LIMBS + limb);
        let shifted = value.double() + row.next(COLUMN_BITS + limb);
        gate_boolean(builder, &AB::Expr::ONE, &bit);
        gate_equal(builder, &row.periodic(PERIODIC_LIMB_START), &value, &bit);
        gate_equal(builder, &row.periodic(PERIODIC_LIMB_SHIFT), &next_value, &shifted);
        gate_equal(builder, &row.periodic(PERIODIC_LIMB_HOLD), &next_value, &value);
        gate_equal(builder, &is_dummy_input, &value, &AB::Expr::ZERO);
        gate_equal(builder, &is_value, &value, &row.current(COLUMN_RIGHT + limb));
    }
    let mut expected = asset;
    for index in VALUE_LIMBS..DIGEST_ELEMENTS {
        gate_equal(builder, &is_value, &row.current(COLUMN_RIGHT + index), &expected);
        expected = AB::Expr::ZERO;
    }
}

#[inline(never)]
fn carry<AB: AirBuilder<F = KoalaBear>>(row: &Row<'_, AB>, boundary: usize) -> AB::Expr {
    if boundary == 0 || boundary == VALUE_LIMBS {
        return AB::Expr::ZERO;
    }
    let first = COLUMN_REGISTER + (boundary - 1) * CARRY_BITS;
    let mut value = AB::Expr::ZERO;
    for bit in (0..CARRY_BITS).rev() {
        value = value.double() + row.current(first + bit);
    }
    value - KoalaBear::from_u32(CARRY_OFFSET)
}

fn eval_balance<AB: AirBuilder<F = KoalaBear>>(builder: &mut AB, row: &Row<'_, AB>) {
    let asset_difference = row.current(COLUMN_ASSET) - row.public(PUBLIC_ASSET);
    let limb_base = KoalaBear::from_u32(1 << LIMB_BITS);
    let first = builder.is_first_row();
    let last = builder.is_last_row();
    let transition = builder.is_transition();
    let is_asset_checked = first.clone() * asset_difference;
    for cell in 0..CARRY_CELLS {
        gate_boolean(builder, &last, &row.current(COLUMN_REGISTER + cell));
    }
    for limb in 0..VALUE_LIMBS {
        let balance = row.current(COLUMN_BALANCE + limb);
        let deposit = row.public(PUBLIC_DEPOSIT + limb);
        let withdrawal = row.public(PUBLIC_WITHDRAWAL + limb);
        let updated = balance.clone() + row.periodic(PERIODIC_SIGN) * row.current(COLUMN_LIMBS + limb);
        gate_equal(builder, &first, &balance, &AB::Expr::ZERO);
        gate_equal(builder, &is_asset_checked, &deposit, &AB::Expr::ZERO);
        gate_equal(builder, &is_asset_checked, &withdrawal, &AB::Expr::ZERO);
        gate_equal(builder, &transition, &row.next(COLUMN_BALANCE + limb), &updated);
        let received = balance + deposit + carry(row, limb);
        let sent = withdrawal + carry(row, limb + 1) * limb_base;
        gate_equal(builder, &last, &received, &sent);
    }
}
