use crate::note::DIGEST_BYTES;

pub const HASH_BYTES: usize = 32;
pub const ADDRESS_BYTES: usize = 56;
pub const DOMAIN: &[u8; 16] = b"pqswap/ctx/v1\0\0\0";
pub const TRANSFER_BODY_BYTES: usize = 2 * HASH_BYTES;
pub const WITHDRAW_BODY_BYTES: usize = ADDRESS_BYTES;
pub const SWAP_BODY_BYTES: usize = ADDRESS_BYTES + 4 + 8 + DIGEST_BYTES + HASH_BYTES;
pub const CONTEXT_BYTES: usize = 16 + HASH_BYTES + 3 * ADDRESS_BYTES + 1 + 4 + 8 + HASH_BYTES;

pub type Hash = [u8; HASH_BYTES];
pub type AddressText = [u8; ADDRESS_BYTES];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Operation {
    Transfer = 1,
    Withdraw = 2,
    Swap = 3,
}

pub struct Context<'a> {
    pub network: &'a Hash,
    pub pool: &'a AddressText,
    pub verifier: &'a AddressText,
    pub operation: Operation,
    pub expiry_ledger: u32,
    pub relayer: &'a AddressText,
    pub fee: u64,
    pub body: &'a Hash,
}

struct Writer<const LENGTH: usize> {
    bytes: [u8; LENGTH],
    position: usize,
}

impl<const LENGTH: usize> Writer<LENGTH> {
    fn new() -> Self {
        Self {
            bytes: [0; LENGTH],
            position: 0,
        }
    }

    fn put(mut self, part: &[u8]) -> Self {
        let end = self.position + part.len();
        assert!(end <= LENGTH);
        self.bytes[self.position..end].copy_from_slice(part);
        self.position = end;
        self
    }

    fn finish(self) -> [u8; LENGTH] {
        assert!(self.position == LENGTH);
        self.bytes
    }
}

pub fn transfer_body(envelope_hashes: &[Hash; 2]) -> [u8; TRANSFER_BODY_BYTES] {
    Writer::new().put(&envelope_hashes[0]).put(&envelope_hashes[1]).finish()
}

pub fn swap_body(
    adapter: &AddressText,
    asset_out: u32,
    minimum_out: u64,
    inner_out: &[u8; DIGEST_BYTES],
    route_hash: &Hash,
) -> [u8; SWAP_BODY_BYTES] {
    Writer::new()
        .put(adapter)
        .put(&asset_out.to_be_bytes())
        .put(&minimum_out.to_be_bytes())
        .put(inner_out)
        .put(route_hash)
        .finish()
}

impl Context<'_> {
    pub fn encode(&self) -> [u8; CONTEXT_BYTES] {
        Writer::new()
            .put(DOMAIN)
            .put(self.network)
            .put(self.pool)
            .put(self.verifier)
            .put(&[self.operation as u8])
            .put(&self.expiry_ledger.to_be_bytes())
            .put(self.relayer)
            .put(&self.fee.to_be_bytes())
            .put(self.body)
            .finish()
    }
}
