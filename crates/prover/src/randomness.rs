use core::fmt;

use spec::hash::Digest;
use spec::note::{WIDE_DIGEST_BYTES, reduce_digest};
use statement::witness::Secrets;
use zeroize::Zeroizing;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RandomnessUnavailable;

impl fmt::Display for RandomnessUnavailable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("operating system randomness is unavailable")
    }
}

impl core::error::Error for RandomnessUnavailable {}

fn random_digest() -> Result<Digest, RandomnessUnavailable> {
    let mut bytes = Zeroizing::new([0u8; WIDE_DIGEST_BYTES]);
    getrandom::fill(bytes.as_mut_slice()).map_err(|_| RandomnessUnavailable)?;
    Ok(reduce_digest(&bytes))
}

pub fn random_secrets() -> Result<Secrets, RandomnessUnavailable> {
    Ok(Secrets {
        spend_key: random_digest()?,
        nullifier_key: random_digest()?,
        blinding: random_digest()?,
    })
}
