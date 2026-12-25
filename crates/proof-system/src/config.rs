use alloc::vec::Vec;

use p3_challenger::{HashChallenger, SerializingChallenger32};
use p3_commit::ExtensionMmcs;
use p3_dft::Radix2DitParallel;
use p3_field::extension::QuinticTrinomialExtensionField;
use p3_fri::{FriParameters, HidingFriPcs};
use p3_koala_bear::KoalaBear;
use p3_merkle_tree::MerkleTreeHidingMmcs;
use p3_symmetric::CompressionFunctionFromHasher;
use p3_uni_stark::{Proof, StarkConfig};

use crate::keccak::{Keccak, LeafKeccak};
use crate::randomness::{Generator, NoRandomness};

pub const HASH_BYTES: usize = 32;
pub const SALT_ELEMENTS: usize = 4;
pub const EXTENSION_DEGREE: usize = 5;
pub const RANDOM_CODEWORDS: usize = 5;
pub const TREE_ARITY: usize = 2;
pub const CAP_HEIGHT: usize = 0;
pub const TRANSCRIPT_DOMAIN: &[u8] = b"pqswap/spend/v1/koalabear5/keccak256";

const _: () = assert!(SPEND_PARAMETERS.queries > 0 && SPEND_PARAMETERS.log_blowup > 0);
const _: () = assert!(RANDOM_CODEWORDS >= EXTENSION_DEGREE);

pub type Val = KoalaBear;
pub type Challenge = QuinticTrinomialExtensionField<Val>;
pub type LeafHash = LeafKeccak;
pub type NodeHash = CompressionFunctionFromHasher<Keccak, TREE_ARITY, HASH_BYTES>;
pub type ValMmcs<R> = MerkleTreeHidingMmcs<Val, u8, LeafHash, NodeHash, R, TREE_ARITY, HASH_BYTES, SALT_ELEMENTS>;
pub type ChallengeMmcs<R> = ExtensionMmcs<Val, Challenge, ValMmcs<R>>;
pub type Dft = Radix2DitParallel<Val>;
pub type HidingPcs<R> = HidingFriPcs<Val, Dft, ValMmcs<R>, ChallengeMmcs<R>, R>;
pub type Challenger = SerializingChallenger32<Val, HashChallenger<u8, Keccak, HASH_BYTES>>;
pub type Config<R> = StarkConfig<HidingPcs<R>, Challenge, Challenger>;
pub type VerifierConfig = Config<NoRandomness>;
pub type StarkProof<R> = Proof<Config<R>>;
pub type DecodedProof = StarkProof<NoRandomness>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parameters {
    pub log_blowup: usize,
    pub queries: usize,
    pub log_final_polynomial: usize,
    pub log_arity: usize,
    pub batch_grinding_bits: usize,
    pub commit_grinding_bits: usize,
    pub query_grinding_bits: usize,
    pub point_grinding_bits: usize,
}

pub const SPEND_PARAMETERS: Parameters = Parameters {
    log_blowup: 8,
    queries: 24,
    log_final_polynomial: 2,
    log_arity: 3,
    batch_grinding_bits: 10,
    commit_grinding_bits: 4,
    query_grinding_bits: 18,
    point_grinding_bits: 0,
};

impl Parameters {
    pub fn fri<M>(&self, mmcs: M) -> FriParameters<M> {
        FriParameters {
            log_blowup: self.log_blowup,
            log_final_poly_len: self.log_final_polynomial,
            max_log_arity: self.log_arity,
            num_queries: self.queries,
            batch_proof_of_work_bits: self.batch_grinding_bits,
            commit_proof_of_work_bits: self.commit_grinding_bits,
            query_proof_of_work_bits: self.query_grinding_bits,
            mmcs,
        }
    }
}

pub(crate) fn build<R: Generator>(salt_randomness: R, mask_randomness: R) -> Config<R> {
    let parameters = &SPEND_PARAMETERS;
    let leaf_hash = LeafHash::new(Keccak {});
    let node_hash = NodeHash::new(Keccak {});
    let val_mmcs = ValMmcs::new(leaf_hash, node_hash, CAP_HEIGHT, salt_randomness);
    let challenge_mmcs = ChallengeMmcs::new(val_mmcs.clone());
    let fri = parameters.fri(challenge_mmcs);
    let pcs = HidingPcs::new(Dft::default(), val_mmcs, fri, RANDOM_CODEWORDS, mask_randomness);
    let challenger = Challenger::from_hasher(Vec::from(TRANSCRIPT_DOMAIN), Keccak {});
    Config::new(pcs, challenger).with_ood_proof_of_work_bits(parameters.point_grinding_bits)
}

pub fn verifier_config() -> VerifierConfig {
    build(NoRandomness, NoRandomness)
}
