use p3_field::PrimeField32;
use serde_json::Value;
use spec::hash::Digest;
use spec::note::{DIGEST_BYTES, EMPTY_LEAF, TREE_DEPTH, authority, decode_digest, node, owner};
use statement::witness::{Input, Membership, Output, Secrets, Witness};

const HEX_RADIX: u32 = 16;

fn digest(vectors: &Value, name: &str) -> Digest {
    let text = vectors[name].as_str().expect("vector is a string");
    let mut bytes = [0u8; DIGEST_BYTES];
    assert_eq!(text.len(), 2 * DIGEST_BYTES);
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * index..2 * index + 2], HEX_RADIX).expect("vector is hexadecimal");
    }
    decode_digest(&bytes).expect("vector is canonical")
}

pub fn check(path: &str) {
    let text = std::fs::read_to_string(path).expect("spec vectors are readable");
    let vectors: Value = serde_json::from_str(&text).expect("spec vectors are JSON");
    let value: u64 = vectors["value"]
        .as_str()
        .and_then(|text| text.parse().ok())
        .expect("value vector is a 64-bit integer");
    let asset = vectors["asset"]
        .as_u64()
        .and_then(|asset| u32::try_from(asset).ok())
        .expect("asset vector is a 32-bit integer");
    let mut siblings = [EMPTY_LEAF; TREE_DEPTH];
    for level in 1..TREE_DEPTH {
        siblings[level] = node(&siblings[level - 1], &siblings[level - 1]);
    }
    let secrets = Secrets {
        spend_key: digest(&vectors, "spend_key"),
        nullifier_key: digest(&vectors, "nullifier_key"),
        blinding: digest(&vectors, "blinding"),
    };
    let expected_owner = digest(&vectors, "owner");
    assert_eq!(authority(&secrets.spend_key), digest(&vectors, "authority"));
    assert_eq!(
        owner(&authority(&secrets.spend_key), &secrets.nullifier_key),
        expected_owner
    );
    let witness = Witness {
        outputs: [
            Output {
                owner: expected_owner,
                value,
                blinding: secrets.blinding,
            },
            Output {
                owner: expected_owner,
                value: 0,
                blinding: secrets.blinding,
            },
        ],
        inputs: [
            Input::Note {
                secrets: secrets.clone(),
                value,
                membership: Membership {
                    leaf_index: 0,
                    siblings,
                },
            },
            Input::Dummy { secrets },
        ],
        root: digest(&vectors, "single_leaf_root"),
        withdrawal: 0,
        asset,
        binding: [0; 32],
    };
    let statement = prover::prove(&witness).expect("vector note is spendable").statement;
    assert_eq!(statement.nullifiers[0], digest(&vectors, "nullifier"));
    assert_eq!(statement.commitments[0], digest(&vectors, "commitment"));
    assert_eq!(statement.asset.as_canonical_u32(), 0);
    println!("circuit reproduces the spec vectors: owner, commitment, nullifier, root");
}
