use core::fmt;

use statement::air::{QUOTIENT_CHUNKS, SpendAir};
use statement::layout::{PUBLIC_VALUES, TRACE_COLUMNS, limbs_in_range};
use statement::schedule::LOG_TRACE_ROWS;

use crate::config::{SPEND_PARAMETERS, Val, verifier_config};
use crate::verifier::{VerifyError, verify};
use crate::wire::{Shape, WireError, decode};

pub const SPEND_SHAPE: Shape = Shape {
    parameters: SPEND_PARAMETERS,
    trace_columns: TRACE_COLUMNS,
    quotient_chunks: QUOTIENT_CHUNKS,
    log_trace_rows: LOG_TRACE_ROWS,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpendError {
    Encoding(WireError),
    LimbOutOfRange,
    Rejected(VerifyError),
}

impl fmt::Display for SpendError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Encoding(error) => write!(formatter, "malformed proof: {error:?}"),
            Self::LimbOutOfRange => formatter.write_str("a public amount or binding limb is 2^16 or more"),
            Self::Rejected(error) => write!(formatter, "invalid proof: {error:?}"),
        }
    }
}

impl core::error::Error for SpendError {}

pub fn verify_spend(public: &[Val], proof: &[u8]) -> Result<(), SpendError> {
    let public: &[Val; PUBLIC_VALUES] = public
        .try_into()
        .map_err(|_| SpendError::Rejected(VerifyError::PublicValuesLength))?;
    if !limbs_in_range(public) {
        return Err(SpendError::LimbOutOfRange);
    }
    let decoded = decode(proof, &SPEND_SHAPE).map_err(SpendError::Encoding)?;
    verify(&verifier_config(), &SpendAir::new(), &SPEND_SHAPE, &decoded, public).map_err(SpendError::Rejected)
}
