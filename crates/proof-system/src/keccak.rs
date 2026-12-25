#[cfg(feature = "host-hash")]
mod host {
    use alloc::vec::Vec;

    use p3_field::RawDataSerializable;
    use p3_symmetric::CryptographicHasher;
    use soroban_sdk::{Bytes, Env};

    use crate::config::{HASH_BYTES, Val};
    use crate::wire::ELEMENT_BYTES;

    #[derive(Clone, Copy, Debug)]
    pub struct Keccak;

    impl CryptographicHasher<u8, [u8; HASH_BYTES]> for Keccak {
        fn hash_iter<I: IntoIterator<Item = u8>>(&self, input: I) -> [u8; HASH_BYTES] {
            let buffer: Vec<u8> = input.into_iter().collect();
            self.hash_slice(&buffer)
        }

        fn hash_slice(&self, input: &[u8]) -> [u8; HASH_BYTES] {
            let environment = Env::default();
            environment
                .crypto()
                .keccak256(&Bytes::from_slice(&environment, input))
                .to_array()
        }
    }

    #[derive(Clone, Copy, Debug)]
    pub struct LeafKeccak;

    impl LeafKeccak {
        pub const fn new(_inner: Keccak) -> Self {
            Self
        }
    }

    impl CryptographicHasher<Val, [u8; HASH_BYTES]> for LeafKeccak {
        fn hash_iter<I: IntoIterator<Item = Val>>(&self, input: I) -> [u8; HASH_BYTES] {
            let input = input.into_iter();
            let mut buffer: Vec<u8> = Vec::with_capacity(input.size_hint().0 * ELEMENT_BYTES);
            for value in input {
                buffer.extend_from_slice(&value.into_bytes());
            }
            Keccak.hash_slice(&buffer)
        }

        fn hash_iter_slices<'a, I: IntoIterator<Item = &'a [Val]>>(&self, input: I) -> [u8; HASH_BYTES] {
            let mut buffer: Vec<u8> = Vec::new();
            for slice in input {
                buffer.reserve(slice.len() * ELEMENT_BYTES);
                for value in slice {
                    buffer.extend_from_slice(&value.into_bytes());
                }
            }
            Keccak.hash_slice(&buffer)
        }
    }
}

#[cfg(feature = "host-hash")]
pub use host::{Keccak, LeafKeccak};

#[cfg(all(feature = "native-hash", not(feature = "host-hash")))]
pub use p3_keccak::Keccak256Hash as Keccak;

#[cfg(all(feature = "native-hash", not(feature = "host-hash")))]
pub type LeafKeccak = p3_symmetric::SerializingHasher<Keccak>;
