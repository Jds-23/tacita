use core::convert::Infallible;
use core::fmt;

use rand_core::{TryCryptoRng, TryRng};
use spec::note::WIDE_DIGEST_BYTES;
use zeroize::Zeroizing;

use crate::keys::DEPOSIT_GAP_LIMIT;
use crate::secret::SecretDigest;

const ENCAPSULATION_BYTES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RandomnessUnavailable;

impl fmt::Display for RandomnessUnavailable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("operating system randomness is unavailable")
    }
}

impl std::error::Error for RandomnessUnavailable {}

pub(crate) fn random_bytes<const LENGTH: usize>() -> Result<Zeroizing<[u8; LENGTH]>, RandomnessUnavailable> {
    let mut bytes = Zeroizing::new([0u8; LENGTH]);
    getrandom::fill(bytes.as_mut_slice()).map_err(|_| RandomnessUnavailable)?;
    Ok(bytes)
}

pub(crate) fn random_blinding() -> Result<SecretDigest, RandomnessUnavailable> {
    random_bytes::<WIDE_DIGEST_BYTES>().map(|wide| SecretDigest::reduce(&wide))
}

pub(crate) fn random_position() -> Result<usize, RandomnessUnavailable> {
    random_bytes::<1>().map(|byte| usize::from(byte[0] & 1))
}

pub(crate) fn random_gap_offset() -> Result<u32, RandomnessUnavailable> {
    const _: () = assert!(DEPOSIT_GAP_LIMIT == u8::MAX as u32 + 1);
    random_bytes::<1>().map(|byte| u32::from(byte[0]))
}

pub(crate) struct Encapsulation {
    bytes: Zeroizing<[u8; ENCAPSULATION_BYTES]>,
    used: usize,
    is_exhausted: bool,
}

impl Encapsulation {
    pub fn fresh() -> Result<Self, RandomnessUnavailable> {
        Ok(Self {
            bytes: random_bytes()?,
            used: 0,
            is_exhausted: false,
        })
    }

    pub fn finish(self) -> Result<(), RandomnessUnavailable> {
        if self.is_exhausted || self.used != ENCAPSULATION_BYTES {
            Err(RandomnessUnavailable)
        } else {
            Ok(())
        }
    }
}

impl TryRng for Encapsulation {
    type Error = Infallible;

    fn try_next_u32(&mut self) -> Result<u32, Infallible> {
        let mut word = [0; 4];
        self.try_fill_bytes(&mut word)?;
        Ok(u32::from_le_bytes(word))
    }

    fn try_next_u64(&mut self) -> Result<u64, Infallible> {
        let mut word = [0; 8];
        self.try_fill_bytes(&mut word)?;
        Ok(u64::from_le_bytes(word))
    }

    fn try_fill_bytes(&mut self, output: &mut [u8]) -> Result<(), Infallible> {
        match self.bytes.get(self.used..self.used.saturating_add(output.len())) {
            Some(bytes) => {
                output.copy_from_slice(bytes);
                self.used += output.len();
            }
            None => self.is_exhausted = true,
        }
        Ok(())
    }
}

impl TryCryptoRng for Encapsulation {}
