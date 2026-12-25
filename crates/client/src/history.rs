use crate::address::ADDRESS_ID_BYTES;
use crate::envelope::{MEMO_BYTES, Memo};

pub const RECIPIENT_PREFIX_BYTES: usize = MEMO_BYTES - AMOUNT_BYTES;

const AMOUNT_BYTES: usize = 8;
const _: () = assert!(RECIPIENT_PREFIX_BYTES <= ADDRESS_ID_BYTES);

pub type RecipientPrefix = [u8; RECIPIENT_PREFIX_BYTES];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryKind {
    Deposited {
        asset: u32,
        amount: u64,
    },
    Received {
        asset: u32,
        amount: u64,
        memo: Memo,
    },
    Sent {
        asset: u32,
        amount: u64,
        recipient: RecipientPrefix,
    },
    Consolidated {
        asset: u32,
        amount: u64,
    },
    Withdrawn {
        asset: u32,
        withdrawal: u64,
        fee: u64,
        recipient: String,
    },
    Swapped {
        asset_in: u32,
        asset_out: u32,
        withdrawal: u64,
        fee: u64,
        got: u64,
    },
    Unresolved {
        asset: u32,
        spent: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub ledger: u32,
    pub transaction: [u8; 32],
    pub first_leaf: u32,
    pub kind: HistoryKind,
}

pub fn recipient_prefix(id: &[u8; ADDRESS_ID_BYTES]) -> RecipientPrefix {
    core::array::from_fn(|index| id[index])
}

pub fn encode_change_memo(recipient: &[u8; ADDRESS_ID_BYTES], amount: u64) -> Memo {
    let mut memo = [0; MEMO_BYTES];
    memo[..RECIPIENT_PREFIX_BYTES].copy_from_slice(&recipient_prefix(recipient));
    memo[RECIPIENT_PREFIX_BYTES..].copy_from_slice(&amount.to_be_bytes());
    memo
}

pub fn decode_change_memo(memo: &Memo) -> (RecipientPrefix, u64) {
    let recipient = core::array::from_fn(|index| memo[index]);
    let amount = u64::from_be_bytes(core::array::from_fn(|index| memo[RECIPIENT_PREFIX_BYTES + index]));
    (recipient, amount)
}

pub fn memo_from_text(text: &str) -> Option<Memo> {
    let mut memo = [0; MEMO_BYTES];
    memo.get_mut(..text.len())?.copy_from_slice(text.as_bytes());
    Some(memo)
}

pub fn memo_to_text(memo: &Memo) -> String {
    printable(String::from_utf8_lossy(memo).trim_end_matches('\0'))
}

pub fn printable(text: &str) -> String {
    text.chars()
        .map(|character| {
            if character.is_ascii_graphic() || character == ' ' || character.is_alphanumeric() {
                character
            } else {
                char::REPLACEMENT_CHARACTER
            }
        })
        .collect()
}
