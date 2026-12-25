use soroban_sdk::contracterror;
use spec::note::EncodingError;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum PoolError {
    NonCanonicalDigest = 1,
    UnsupportedAddress = 2,
    UnknownAsset = 3,
    AssetAlreadyListed = 4,
    AssetLimit = 5,
    DepositsPaused = 6,
    SwapsPaused = 7,
    ZeroAmount = 8,
    Expired = 9,
    UnknownRoot = 10,
    EqualNullifiers = 11,
    NullifierSpent = 12,
    DuplicateCommitment = 13,
    TreeFull = 14,
    ProofRejected = 15,
    TransferNotPrivate = 16,
    EnvelopeLength = 17,
    FeeNotBelowWithdrawal = 18,
    RecipientIsPool = 19,
    HeldExceeded = 20,
    TokenFailed = 21,
    InexactTransfer = 22,
    AdapterNotAllowed = 23,
    AdapterFailed = 24,
    SameAsset = 25,
    ZeroMinimum = 26,
    OutputBelowMinimum = 27,
    OutputTooLarge = 28,
    BalanceOverflow = 29,
    InvalidToken = 30,
}

impl From<EncodingError> for PoolError {
    fn from(error: EncodingError) -> Self {
        match error {
            EncodingError::NonCanonicalElement => Self::NonCanonicalDigest,
        }
    }
}
