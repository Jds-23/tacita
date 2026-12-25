#[cfg(feature = "host-hash")]
mod verifier_only {
    use core::convert::Infallible;

    use rand::{SeedableRng, TryCryptoRng, TryRng};

    #[derive(Clone, Copy, Debug)]
    pub struct NoRandomness;

    impl TryRng for NoRandomness {
        type Error = Infallible;

        fn try_next_u32(&mut self) -> Result<u32, Infallible> {
            unreachable!()
        }

        fn try_next_u64(&mut self) -> Result<u64, Infallible> {
            unreachable!()
        }

        fn try_fill_bytes(&mut self, _destination: &mut [u8]) -> Result<(), Infallible> {
            unreachable!()
        }
    }

    impl TryCryptoRng for NoRandomness {}

    impl SeedableRng for NoRandomness {
        type Seed = [u8; 0];

        fn from_seed(_seed: Self::Seed) -> Self {
            Self
        }

        fn from_rng<R: rand::Rng + ?Sized>(_source: &mut R) -> Self {
            Self
        }
    }
}

#[cfg(feature = "host-hash")]
pub use verifier_only::NoRandomness;

#[cfg(feature = "host-hash")]
pub type Randomness = NoRandomness;

#[cfg(not(feature = "host-hash"))]
pub type Randomness = rand::rngs::StdRng;
