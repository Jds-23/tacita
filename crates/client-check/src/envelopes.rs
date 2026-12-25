use std::time::Instant;

use api::encoding::{Hex32, HexBytes, decode_hex_array, encode_hex};
use api::pool::{EventBody, PoolEvent};
use client::address::{Address, AddressError};
use client::context::{PoolContext, StellarAddress};
use client::envelope::{ENVELOPE_BYTES, EnvelopeError, NotePlaintext, seal};
use client::keys::{Keys, Seed};
use client::note::commit;
use client::secret::SecretDigest;
use client::tree::Tree;
use client::wallet::{Batch, Wallet};
use p3_field::PrimeField32;
use p3_koala_bear::KoalaBear;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde_json::Value;
use spec::note::{self, decode_digest, encode_digest};

use crate::pool::{VERIFIER, context};
use crate::trees::random_digest;

const ROUNDS: usize = 32;
const TIMED_ENVELOPES: u32 = 500;

fn wallet(seed: u8, pool: u8) -> Wallet {
    let context = context(pool);
    Wallet::new(context, Keys::derive(&Seed::new([seed; 32]), &context).viewing)
}

fn plaintext(asset: u32, value: u64, random: &mut StdRng) -> NotePlaintext {
    NotePlaintext {
        asset,
        value,
        blinding: SecretDigest::new(&random_digest(random)),
        memo: [0; 36],
    }
}

fn commitment(recipient: &Address, plaintext: &NotePlaintext) -> [u8; 32] {
    let inner = note::inner(recipient.owner(), &plaintext.blinding.expose());
    encode_digest(&commit(&inner, plaintext.value, plaintext.asset).expect("valid asset"))
}

fn deliver(wallet: &mut Wallet, commitment: [u8; 32], envelope: Vec<u8>) {
    let filler = encode_digest(&[<KoalaBear as p3_field::PrimeCharacteristicRing>::ONE; 8]);
    let mut tree = Tree::new();
    let leaves = [commitment, filler].map(|bytes| decode_digest(&bytes).expect("canonical"));
    tree.append(&leaves).expect("tree has room");
    let event = PoolEvent {
        first_leaf: 0,
        ledger: 1,
        transaction: Hex32([0; 32]),
        body: EventBody::Transfer {
            nullifiers: [Hex32([1; 32]), Hex32([2; 32])],
            commitments: [Hex32(commitment), Hex32(filler)],
            envelopes: [HexBytes(envelope), HexBytes(Vec::new())],
        },
    };
    let batch = Batch {
        events: vec![event],
        next_index: 2,
        root: Hex32(encode_digest(&tree.root())),
        ledger: 1,
    };
    wallet.apply(&batch).expect("batch is consistent");
}

fn rejected(commitment: [u8; 32], envelope: Vec<u8>) {
    let mut receiver = wallet(2, 1);
    deliver(&mut receiver, commitment, envelope);
    assert!(receiver.balances().is_empty() && receiver.notes().is_empty() && receiver.history().is_empty());
}

pub fn address_vector(vector: &Value) -> String {
    let field = |name: &str| vector[name].as_str().expect(name);
    let context = PoolContext {
        network: decode_hex_array(field("network_id")).expect("network"),
        pool: StellarAddress::parse_contract(field("pool")).expect("pool"),
        verifier: StellarAddress::parse_contract(VERIFIER).expect("verifier"),
    };
    let seed = Seed::from_text(field("seed")).expect("seed");
    let address = Address::derive(&Keys::derive(&seed, &context).viewing, &context);
    assert_eq!(address.to_text(), field("address"));
    assert_eq!(encode_hex(address.id()), field("address_id"));
    assert_eq!(Address::from_text(field("address"), &context), Ok(address));
    "one address of version 2".to_owned()
}

fn addresses(address: &Address, context: &PoolContext) {
    let text = address.to_text();
    assert_eq!(Address::from_text(&text, context).as_ref(), Ok(address));
    let bytes = address.to_bytes();
    assert_eq!(Address::from_bytes(&bytes[1..], context), Err(AddressError::Length));
    for position in 0..text.len() {
        let mut changed = text.as_bytes().to_vec();
        changed[position] = if changed[position] == b'A' { b'B' } else { b'A' };
        assert!(Address::from_text(std::str::from_utf8(&changed).expect("ascii"), context).is_err());
    }
    let mut invalid = bytes;
    invalid[..4].copy_from_slice(&KoalaBear::ORDER_U32.to_le_bytes());
    assert_eq!(Address::from_bytes(&invalid, context), Err(AddressError::Owner));
    let mut invalid = bytes;
    invalid[32..35].fill(0xff);
    assert_eq!(Address::from_bytes(&invalid, context), Err(AddressError::EncryptionKey));
}

pub fn run() -> String {
    let mut random = StdRng::seed_from_u64(2);
    let receiver = wallet(2, 1);
    let recipient = receiver.address().clone();
    let pool = *receiver.context();
    addresses(&recipient, &pool);
    for _ in 0..ROUNDS {
        let plaintext = plaintext(3, random.next_u64() | 1, &mut random);
        let commitment = commitment(&recipient, &plaintext);
        let envelope = seal(&pool, &recipient, &commitment, &plaintext).expect("seal");
        let mut target = wallet(2, 1);
        deliver(&mut target, commitment, envelope.clone());
        assert_eq!(target.balances().len(), 1);
        assert_eq!(target.balances()[0].available, u128::from(plaintext.value));
        let mut stranger = wallet(3, 1);
        deliver(&mut stranger, commitment, envelope);
        assert!(stranger.notes().is_empty() && stranger.history().is_empty());
    }
    let good = plaintext(3, 1_000, &mut random);
    let commitment = commitment(&recipient, &good);
    let envelope = seal(&pool, &recipient, &commitment, &good).expect("seal");
    let resealed = seal(&pool, &recipient, &commitment, &good).expect("seal");
    assert_ne!(resealed[..32], envelope[..32]);
    assert_ne!(resealed[1088..], envelope[1088..]);
    for position in 0..ENVELOPE_BYTES {
        let mut tampered = envelope.clone();
        tampered[position] ^= 1 << (position % 8);
        rejected(commitment, tampered);
    }
    for length in (0..ENVELOPE_BYTES).chain(ENVELOPE_BYTES + 1..=2 * ENVELOPE_BYTES + 1) {
        let mut resized = envelope.clone();
        resized.resize(length, 0);
        rejected(commitment, resized);
    }
    for fill in [0, 1, 0x7f, 0xff] {
        rejected(commitment, vec![fill; ENVELOPE_BYTES]);
    }
    for _ in 0..ROUNDS {
        let mut noise = vec![0; ENVELOPE_BYTES];
        random.fill_bytes(&mut noise);
        rejected(commitment, noise);
    }
    let lies = [
        NotePlaintext {
            asset: 4,
            ..good.clone()
        },
        NotePlaintext {
            asset: 0,
            ..good.clone()
        },
        NotePlaintext {
            asset: 3 + KoalaBear::ORDER_U32,
            ..good.clone()
        },
        NotePlaintext {
            value: 1_001,
            ..good.clone()
        },
        NotePlaintext {
            blinding: SecretDigest::new(&random_digest(&mut random)),
            ..good.clone()
        },
    ];
    let lie_count = lies.len();
    for lie in lies {
        let sealed = seal(&pool, &recipient, &commitment, &lie).expect("seal");
        rejected(commitment, sealed);
    }
    let foreign = seal(&context(2), &recipient, &commitment, &good).expect("seal");
    rejected(commitment, foreign);
    let other = plaintext(3, 9, &mut random);
    let unbound = seal(&pool, &recipient, &self::commitment(&recipient, &other), &good).expect("seal");
    rejected(commitment, unbound);
    plaintexts(&good);
    let microseconds = scan_time(&commitment, &envelope);
    format!(
        "{ROUNDS} round trips and wrong recipients, {ENVELOPE_BYTES} bit flips, {} wrong lengths, {} lying notes, {microseconds} us per scanned envelope",
        2 * ENVELOPE_BYTES + 1,
        lie_count + 2,
    )
}

fn plaintexts(good: &NotePlaintext) {
    let encoded = good.encode();
    assert_eq!(NotePlaintext::decode(encoded.as_slice()).as_ref(), Ok(good));
    let mut version = *encoded;
    version[0] = 2;
    assert_eq!(NotePlaintext::decode(&version), Err(EnvelopeError::Version));
    let mut blinding = *encoded;
    blinding[13..17].copy_from_slice(&KoalaBear::ORDER_U32.to_le_bytes());
    assert_eq!(NotePlaintext::decode(&blinding), Err(EnvelopeError::Blinding));
    for length in 0..encoded.len() {
        assert_eq!(NotePlaintext::decode(&encoded[..length]), Err(EnvelopeError::Length));
    }
}

fn scan_time(commitment: &[u8; 32], envelope: &[u8]) -> u128 {
    let receiver = wallet(3, 1);
    let start = Instant::now();
    for _ in 0..TIMED_ENVELOPES {
        assert!(receiver.opens(commitment, envelope).is_none());
    }
    start.elapsed().as_micros() / u128::from(TIMED_ENVELOPES)
}
