use p3_field::PrimeCharacteristicRing;
use p3_koala_bear::KoalaBear;
use sha3::{Digest as _, Keccak256};
use spec::binding::{Context, Hash, Operation, swap_body, transfer_body};
use spec::note::*;

fn keccak(bytes: &[u8]) -> Hash {
    Keccak256::digest(bytes).into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn main() {
    let secret = |seed: u8| {
        reduce_digest(&core::array::from_fn(|index| {
            seed.wrapping_add(index as u8).wrapping_mul(151)
        }))
    };
    let (spend_key, nullifier_key, blinding) = (secret(1), secret(2), secret(3));
    let authority = authority(&spend_key);
    let owner = owner(&authority, &nullifier_key);
    let inner = inner(&owner, &blinding);
    let (value, asset) = (0x0123_4567_89ab_cdefu64, 2u32);
    let commitment = commitment(&inner, value, KoalaBear::from_u32(asset));
    let nullifier = nullifier(&nullifier_key, &commitment);
    let mut root = commitment;
    let mut empty = EMPTY_LEAF;
    for _ in 0..TREE_DEPTH {
        root = node(&root, &empty);
        empty = node(&empty, &empty);
    }
    let (pool, verifier, relayer, adapter) = ([b'C'; 56], [b'D'; 56], [b'G'; 56], [b'E'; 56]);
    let bodies = [
        (
            Operation::Transfer,
            keccak(&transfer_body(&[keccak(b"envelope0"), keccak(b"envelope1")])),
        ),
        (Operation::Withdraw, keccak(&relayer)),
        (
            Operation::Swap,
            keccak(&swap_body(
                &adapter,
                asset,
                77,
                &encode_digest(&inner),
                &keccak(b"route"),
            )),
        ),
    ];
    let digests = [
        ("spend_key", spend_key),
        ("nullifier_key", nullifier_key),
        ("blinding", blinding),
        ("authority", authority),
        ("owner", owner),
        ("inner", inner),
        ("commitment", commitment),
        ("nullifier", nullifier),
        ("single_leaf_root", root),
        ("empty_root", empty),
    ];
    println!("{{");
    println!("  \"value\": \"{value}\",\n  \"asset\": {asset},");
    for (name, digest) in digests {
        println!("  \"{name}\": \"{}\",", hex(&encode_digest(&digest)));
    }
    for (index, (operation, body)) in bodies.iter().enumerate() {
        let context = Context {
            network: &keccak(b"network"),
            pool: &pool,
            verifier: &verifier,
            operation: *operation,
            expiry_ledger: 123_456,
            relayer: &relayer,
            fee: 1_000,
            body,
        };
        let comma = if index + 1 == bodies.len() { "" } else { "," };
        println!(
            "  \"context_{operation:?}\": \"{}\"{comma}",
            hex(&keccak(&context.encode()))
        );
    }
    println!("}}");
}
