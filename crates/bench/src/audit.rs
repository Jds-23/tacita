use p3_air::{Air, AirBuilder, BaseAir, RowWindow};
use p3_field::PrimeCharacteristicRing;
use p3_koala_bear::KoalaBear;
use p3_matrix::dense::RowMajorMatrix;
use spec::hash::DIGEST_ELEMENTS;
use spec::note::LIMB_BITS;
use statement::air::{CARRY_CELLS, SpendAir};
use statement::layout::*;
use statement::schedule::*;

struct RowChecker<'a> {
    current: &'a [KoalaBear],
    next: &'a [KoalaBear],
    preprocessed: RowWindow<'a, KoalaBear>,
    periodic: Vec<KoalaBear>,
    public: &'a [KoalaBear],
    row: usize,
    violations: usize,
}

impl<'a> AirBuilder for RowChecker<'a> {
    type F = KoalaBear;
    type Expr = KoalaBear;
    type Var = KoalaBear;
    type PreprocessedWindow = RowWindow<'a, KoalaBear>;
    type MainWindow = RowWindow<'a, KoalaBear>;
    type PublicVar = KoalaBear;
    type PeriodicVar = KoalaBear;

    fn main(&self) -> Self::MainWindow {
        RowWindow::from_two_rows(self.current, self.next)
    }

    fn preprocessed(&self) -> &Self::PreprocessedWindow {
        &self.preprocessed
    }

    fn is_first_row(&self) -> KoalaBear {
        KoalaBear::from_bool(self.row == 0)
    }

    fn is_last_row(&self) -> KoalaBear {
        KoalaBear::from_bool(self.row == TRACE_ROWS - 1)
    }

    fn is_transition(&self) -> KoalaBear {
        KoalaBear::from_bool(self.row != TRACE_ROWS - 1)
    }

    fn assert_zero<I: Into<KoalaBear>>(&mut self, value: I) {
        self.violations += usize::from(value.into() != KoalaBear::ZERO);
    }

    fn public_values(&self) -> &[KoalaBear] {
        self.public
    }

    fn periodic_values(&self) -> &[KoalaBear] {
        &self.periodic
    }
}

fn row_violations(air: &SpendAir, values: &[KoalaBear], public: &[KoalaBear], row: usize) -> usize {
    let next = (row + 1) % TRACE_ROWS;
    let mut checker = RowChecker {
        current: &values[row * TRACE_COLUMNS..(row + 1) * TRACE_COLUMNS],
        next: &values[next * TRACE_COLUMNS..(next + 1) * TRACE_COLUMNS],
        preprocessed: RowWindow::from_two_rows(&[], &[]),
        periodic: air.periodic_values(row),
        public,
        row,
        violations: 0,
    };
    air.eval(&mut checker);
    checker.violations
}

pub fn violated_rows(trace: &RowMajorMatrix<KoalaBear>, public: &[KoalaBear]) -> Vec<usize> {
    let air = SpendAir::new();
    (0..TRACE_ROWS)
        .filter(|row| row_violations(&air, &trace.values, public, *row) > 0)
        .collect()
}

fn is_expected_free(row: usize, column: usize) -> bool {
    let in_input = |first: usize, last: usize| {
        INPUT_START
            .iter()
            .any(|start| (start + first..=start + last).contains(&row))
    };
    let in_limbs = |last: fn(usize) -> usize| (0..NOTES).any(|note| (LIMB_START[note]..=last(note)).contains(&row));
    match column {
        COLUMN_REGISTER..COLUMN_DIRECTION => {
            !in_input(NULLIFIER_KEY_OFFSET, NULLIFIER_OFFSET)
                && !(row == TRACE_ROWS - 1 && column < COLUMN_REGISTER + CARRY_CELLS)
        }
        COLUMN_DIRECTION => !in_input(TREE_OFFSET, INPUT_ROWS - 1) && row != TRACE_ROWS - 1,
        COLUMN_DUMMY => !in_input(VALUE_OFFSET, INPUT_ROWS - 1),
        COLUMN_BITS..COLUMN_LIMBS => !in_limbs(|note| LIMB_START[note] + LIMB_BITS - 1),
        COLUMN_LIMBS..COLUMN_BALANCE => !in_limbs(|note| VALUE_ROW[note]),
        _ => false,
    }
}

fn mutate(value: KoalaBear, column: usize) -> KoalaBear {
    let is_boolean =
        column == COLUMN_DIRECTION || column == COLUMN_DUMMY || (COLUMN_BITS..COLUMN_LIMBS).contains(&column);
    if is_boolean {
        KoalaBear::ONE - value
    } else {
        value + KoalaBear::ONE
    }
}

pub fn mutate_every_cell(trace: &RowMajorMatrix<KoalaBear>, public: &[KoalaBear]) -> usize {
    assert!(violated_rows(trace, public).is_empty());
    assert_eq!(COLUMN_DIRECTION - COLUMN_REGISTER, DIGEST_ELEMENTS);
    let air = SpendAir::new();
    let mut values = trace.values.clone();
    let mut constrained = 0;
    for row in 0..TRACE_ROWS {
        let previous = (row + TRACE_ROWS - 1) % TRACE_ROWS;
        for column in 0..TRACE_COLUMNS {
            let cell = row * TRACE_COLUMNS + column;
            let original = values[cell];
            values[cell] = mutate(original, column);
            let found = row_violations(&air, &values, public, previous) + row_violations(&air, &values, public, row);
            values[cell] = original;
            assert_eq!(
                found == 0,
                is_expected_free(row, column),
                "row {row} column {column} violations {found}"
            );
            constrained += usize::from(found != 0);
        }
    }
    constrained
}

pub fn mutate_every_public_value(trace: &RowMajorMatrix<KoalaBear>, public: &[KoalaBear]) -> usize {
    let mut constrained = 0;
    for index in 0..PUBLIC_VALUES {
        let mut mutated = public.to_vec();
        mutated[index] += KoalaBear::ONE;
        let found = violated_rows(trace, &mutated);
        assert_eq!(found.is_empty(), index >= PUBLIC_BINDING, "public value {index}");
        constrained += usize::from(!found.is_empty());
    }
    constrained
}
