use api::ErrorCode;
use stellar_xdr::{SorobanAuthorizationEntry, SorobanTransactionData};

use crate::rpc::{RpcError, Simulation, decode_xdr};

const CONTRACT_ERROR: &str = "Error(Contract, #";
const POOL_UNKNOWN_ASSET: u32 = 3;
const POOL_EXPIRED: u32 = 9;
const POOL_UNKNOWN_ROOT: u32 = 10;
const POOL_NULLIFIER_SPENT: u32 = 12;
const POOL_DUPLICATE_COMMITMENT: u32 = 13;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimulationError {
    Refused(ErrorCode),
    Rpc,
    UnexpectedAuthorization,
}

impl From<RpcError> for SimulationError {
    fn from(_: RpcError) -> Self {
        Self::Rpc
    }
}

fn contract_error(message: &str) -> ErrorCode {
    let number = message
        .split_once(CONTRACT_ERROR)
        .and_then(|(_, rest)| rest.split_once(')'))
        .and_then(|(number, _)| number.parse::<u32>().ok());
    match number {
        Some(POOL_UNKNOWN_ASSET) => ErrorCode::UnsupportedAsset,
        Some(POOL_EXPIRED) => ErrorCode::Expired,
        Some(POOL_UNKNOWN_ROOT) => ErrorCode::UnknownRoot,
        Some(POOL_NULLIFIER_SPENT) => ErrorCode::NullifierSpent,
        Some(POOL_DUPLICATE_COMMITMENT) => ErrorCode::DuplicateCommitment,
        _ => ErrorCode::SimulationFailed,
    }
}

pub fn accepted_simulation(
    simulation: &Simulation,
    authorization: &SorobanAuthorizationEntry,
) -> Result<SorobanTransactionData, SimulationError> {
    if let Some(message) = &simulation.error {
        return Err(SimulationError::Refused(contract_error(message)));
    }
    if simulation.restore_preamble.is_some() {
        return Err(SimulationError::Refused(ErrorCode::SimulationFailed));
    }
    let (Some(data), Some(minimum), Some([result])) = (
        &simulation.transaction_data,
        &simulation.min_resource_fee,
        simulation.results.as_deref(),
    ) else {
        return Err(SimulationError::Rpc);
    };
    let authorizations = result
        .auth
        .iter()
        .map(|entry| decode_xdr::<SorobanAuthorizationEntry>(entry))
        .collect::<Result<Vec<_>, _>>()?;
    if authorizations.as_slice() != core::slice::from_ref(authorization) {
        return Err(SimulationError::UnexpectedAuthorization);
    }
    let mut data: SorobanTransactionData = decode_xdr(data)?;
    let minimum: i64 = minimum.parse().map_err(|_| SimulationError::Rpc)?;
    data.resource_fee = data.resource_fee.max(minimum);
    Ok(data)
}
