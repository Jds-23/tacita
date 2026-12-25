use alloc::vec::Vec;

use p3_air::{Air, AirBuilder, BaseAir, WindowAccess};
use p3_field::PrimeCharacteristicRing;
use p3_koala_bear::KoalaBear;
use p3_matrix::dense::RowMajorMatrix;

use crate::schedule::TRACE_ROWS;

pub const BASELINE_COLUMNS: usize = 2;
pub const BASELINE_PUBLIC_VALUES: usize = 3;

pub struct FibonacciAir;

impl BaseAir<KoalaBear> for FibonacciAir {
    fn width(&self) -> usize {
        BASELINE_COLUMNS
    }

    fn num_public_values(&self) -> usize {
        BASELINE_PUBLIC_VALUES
    }
}

impl<AB: AirBuilder<F = KoalaBear>> Air<AB> for FibonacciAir {
    fn eval(&self, builder: &mut AB) {
        let main = builder.main();
        let current = main.current_slice();
        let next = main.next_slice();
        let public = builder.public_values().to_vec();
        assert_eq!(public.len(), BASELINE_PUBLIC_VALUES);
        builder
            .when_first_row()
            .assert_zero(current[0].into() - public[0].into());
        builder
            .when_first_row()
            .assert_zero(current[1].into() - public[1].into());
        builder.when_transition().assert_eq(next[0], current[1]);
        builder.when_transition().assert_eq(next[1], current[0] + current[1]);
        builder
            .when_last_row()
            .assert_zero(current[1].into() - public[2].into());
    }
}

pub fn generate(first: KoalaBear, second: KoalaBear) -> (RowMajorMatrix<KoalaBear>, Vec<KoalaBear>) {
    let mut values = Vec::with_capacity(TRACE_ROWS * BASELINE_COLUMNS);
    let mut pair = (first, second);
    for _ in 0..TRACE_ROWS {
        values.push(pair.0);
        values.push(pair.1);
        pair = (pair.1, pair.0 + pair.1);
    }
    let last = values[values.len() - 1];
    assert_ne!(last, KoalaBear::ZERO);
    (
        RowMajorMatrix::new(values, BASELINE_COLUMNS),
        Vec::from([first, second, last]),
    )
}
