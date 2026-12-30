use api::encoding::{Amount, Hex32, HexBytes, decode_hex_array, encode_hex};
use api::pool::{Order, Spend, SpendCall};
use client::context::{StellarAddress, keccak};
use client::keys::{AccountRoot, Keys, PublicAccount, Seed, ViewingKey};
use client::note::commit;
use client::tree::Tree;
use serde_json::Value;
use spec::binding::{Context, Operation, swap_body, transfer_body};
use spec::note::{self, decode_digest, encode_digest};

use crate::pool::{ADAPTER, RELAYER, context};

const PUBLIC_ACCOUNT_SECRET: &str =
    "e437587dee20c329c90e7bc3ae7b0d10ac080b5ecfacc4096b0e91db69e08299";
const ACCOUNT_SECRETS: [&str; 2] = [
    "8e294df0ed00c30292bfca2361022aeb3dca0a51b61a7461f5802abba94afc66",
    "54da65f139c36d95b11f4ab34928f950c2bcb8f5116c59395250182d5f677e78",
];

fn field(vectors: &Value, name: &str) -> [u8; 32] {
    decode_hex_array(vectors[name].as_str().expect(name)).expect(name)
}

pub fn run(vectors: &Value) -> String {
    let digest = |name: &str| decode_digest(&field(vectors, name)).expect(name);
    let value: u64 = vectors["value"].as_str().expect("value").parse().expect("value");
    let asset = u32::try_from(vectors["asset"].as_u64().expect("asset")).expect("asset");
    let authority = note::authority(&digest("spend_key"));
    let owner = note::owner(&authority, &digest("nullifier_key"));
    let inner = note::inner(&owner, &digest("blinding"));
    let commitment = commit(&inner, value, asset).expect("asset is valid");
    let nullifier = note::nullifier(&digest("nullifier_key"), &commitment);
    let mut tree = Tree::new();
    let empty_root = tree.root();
    tree.append(&[commitment]).expect("tree has room");
    let computed = [
        ("authority", authority),
        ("owner", owner),
        ("inner", inner),
        ("commitment", commitment),
        ("nullifier", nullifier),
        ("single_leaf_root", tree.root()),
        ("empty_root", empty_root),
    ];
    for (name, digest) in computed {
        assert_eq!(encode_digest(&digest), field(vectors, name), "{name}");
    }
    contexts(vectors, &encode_digest(&inner), asset);
    let bindings = client_binding();
    keys();
    format!("{} digests, 3 contexts, {bindings} client bindings", computed.len())
}

fn contexts(vectors: &Value, inner: &[u8; 32], asset: u32) {
    let (pool, verifier, relayer, adapter) = ([b'C'; 56], [b'D'; 56], [b'G'; 56], [b'E'; 56]);
    let bodies = [
        (
            Operation::Transfer,
            keccak(&transfer_body(&[keccak(b"envelope0"), keccak(b"envelope1")])),
        ),
        (Operation::Withdraw, keccak(&relayer)),
        (
            Operation::Swap,
            keccak(&swap_body(&adapter, asset, 77, inner, &keccak(b"route"))),
        ),
    ];
    for (operation, body) in bodies {
        let encoded = Context {
            network: &keccak(b"network"),
            pool: &pool,
            verifier: &verifier,
            operation,
            expiry_ledger: 123_456,
            relayer: &relayer,
            fee: 1_000,
            body: &body,
        }
        .encode();
        assert_eq!(keccak(&encoded), field(vectors, &format!("context_{operation:?}")));
    }
}

fn client_binding() -> usize {
    let context = context(1);
    let spend = Spend {
        proof: HexBytes(vec![]),
        root: Hex32([0; 32]),
        nullifiers: [Hex32([1; 32]), Hex32([2; 32])],
        commitments: [Hex32([3; 32]), Hex32([4; 32])],
        withdrawal: Amount(5_000),
        asset: 2,
        expiry_ledger: 123_456,
        relayer: RELAYER.to_owned(),
        fee: Amount(1_000),
    };
    let relayer = StellarAddress::parse(RELAYER).expect("relayer");
    let adapter = StellarAddress::parse_contract(ADAPTER).expect("adapter");
    let calls = [
        (
            Operation::Transfer,
            keccak(&transfer_body(&[keccak(b"first"), keccak(b"second")])),
            SpendCall::Transfer {
                spend: spend.clone(),
                envelopes: [HexBytes(b"first".to_vec()), HexBytes(b"second".to_vec())],
            },
        ),
        (
            Operation::Withdraw,
            keccak(relayer.text()),
            SpendCall::Withdraw {
                spend: spend.clone(),
                recipient: RELAYER.to_owned(),
            },
        ),
        (
            Operation::Swap,
            keccak(&swap_body(adapter.text(), 3, 77, &[9; 32], &keccak(b"route"))),
            SpendCall::Swap {
                spend,
                order: Order {
                    adapter: ADAPTER.to_owned(),
                    asset_out: 3,
                    minimum_out: Amount(77),
                    inner_out: Hex32([9; 32]),
                    route: HexBytes(b"route".to_vec()),
                },
            },
        ),
    ];
    let count = calls.len();
    for (operation, body, call) in calls {
        let expected = Context {
            network: &context.network,
            pool: context.pool.text(),
            verifier: context.verifier.text(),
            operation,
            expiry_ledger: 123_456,
            relayer: relayer.text(),
            fee: 1_000,
            body: &body,
        }
        .encode();
        assert_eq!(client::request::binding(&context, &call), Ok(keccak(&expected)));
    }
    count
}

fn accounts() {
    let (seed, network) = (Seed::new([7; 32]), [1; 32]);
    let root = AccountRoot::derive(&seed, &network);
    for (index, expected) in ACCOUNT_SECRETS.iter().enumerate() {
        let index = u32::try_from(index).expect("index");
        assert_eq!(encode_hex(root.secret(index).expose()), *expected);
    }
    assert_ne!(root.secret(0), AccountRoot::derive(&seed, &[2; 32]).secret(0));
    assert_ne!(
        root.secret(0),
        AccountRoot::derive(&Seed::new([8; 32]), &network).secret(0)
    );
    let public = PublicAccount::derive(&seed, &network);
    assert_eq!(encode_hex(public.secret().expose()), PUBLIC_ACCOUNT_SECRET);
    assert_ne!(public, PublicAccount::derive(&seed, &[2; 32]));
}

fn keys() {
    let (first, second) = (context(1), context(2));
    let seed = Seed::new([7; 32]);
    let keys = Keys::derive(&seed, &first);
    assert_eq!(keys, Keys::derive(&seed, &first));
    assert_ne!(keys, Keys::derive(&seed, &second));
    assert_eq!(Seed::from_text(&seed.to_text()).as_ref(), Ok(&seed));
    let viewing = keys.viewing.to_text(&first);
    assert_eq!(ViewingKey::from_text(&viewing, &first).as_ref(), Ok(&keys.viewing));
    assert!(ViewingKey::from_text(&viewing, &second).is_err());
    assert!(Seed::from_text(&viewing).is_err());
    let text = seed.to_text();
    for position in 0..text.len() {
        let mut changed = text.as_bytes().to_vec();
        changed[position] = if changed[position] == b'q' { b'p' } else { b'q' };
        assert!(Seed::from_text(std::str::from_utf8(&changed).expect("ascii")).is_err());
    }
    accounts();
    let debug = format!("{seed:?} {keys:?} {:?}", AccountRoot::derive(&seed, &first.network));
    assert!(debug.contains("redacted"));
    assert!(!debug.contains("7, 7"));
}
