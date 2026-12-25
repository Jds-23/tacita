use core::convert::Infallible;

use api::encoding::decode_hex;
use hpke::aead::ChaCha20Poly1305;
use hpke::kdf::HkdfSha256;
use hpke::kem::XWing;
use hpke::rand_core::{TryCryptoRng, TryRng};
use hpke::{Deserializable, Kem, OpModeR, OpModeS, Serializable, setup_receiver, setup_sender_with_rng};
#[allow(deprecated)]
use ml_kem::ExpandedKeyEncoding;
use ml_kem::kem::{Decapsulate, Decapsulator, KeyExport, KeyInit, TryKeyInit};
use ml_kem::ml_kem_768::{DecapsulationKey, EncapsulationKey};
use serde_json::Value;

const ENCAPSULATION_KEY_BYTES: usize = 1184;

struct Replay(Vec<u8>);

impl TryRng for Replay {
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
        assert!(output.len() <= self.0.len(), "replayed randomness is exhausted");
        output.copy_from_slice(&self.0[..output.len()]);
        self.0.drain(..output.len());
        Ok(())
    }
}

impl TryCryptoRng for Replay {}

fn bytes(value: &Value, name: &str) -> Vec<u8> {
    let text = value[name].as_str().unwrap_or_else(|| panic!("{name} is missing"));
    decode_hex(&text.to_ascii_lowercase()).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn list<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    value[name].as_array().unwrap_or_else(|| panic!("{name} is missing"))
}

fn accepted_key(encoded: &[u8]) -> Option<EncapsulationKey> {
    EncapsulationKey::new_from_slice(encoded).ok()
}

#[allow(deprecated)]
fn expanded_key(encoded: &[u8]) -> Option<DecapsulationKey> {
    let encoded = encoded.try_into().ok()?;
    DecapsulationKey::from_expanded_bytes(&encoded).ok()
}

#[allow(deprecated)]
pub fn ml_kem(vectors: &Value) -> String {
    let mut counts = [0usize; 5];
    for test in list(vectors, "key_gen").iter().flat_map(|group| list(group, "tests")) {
        let seed = [bytes(test, "d"), bytes(test, "z")].concat();
        let key = DecapsulationKey::new_from_slice(&seed).expect("seed length");
        assert_eq!(key.to_expanded_bytes().as_slice(), bytes(test, "dk"));
        assert_eq!(key.encapsulation_key().to_bytes().as_slice(), bytes(test, "ek"));
        counts[0] += 1;
    }
    for group in list(vectors, "encap_decap") {
        for test in list(group, "tests") {
            match group["function"].as_str().expect("function") {
                "encapsulation" => {
                    let key = accepted_key(&bytes(test, "ek")).expect("valid key");
                    let message = bytes(test, "m").as_slice().try_into().expect("message length");
                    let (ciphertext, shared) = key.encapsulate_deterministic(&message);
                    assert_eq!(ciphertext.as_slice(), bytes(test, "c"));
                    assert_eq!(shared.as_slice(), bytes(test, "k"));
                    counts[1] += 1;
                }
                "decapsulation" => {
                    let key = expanded_key(&bytes(test, "dk")).expect("valid key");
                    let ciphertext = bytes(test, "c").as_slice().try_into().expect("ciphertext length");
                    assert_eq!(key.decapsulate(&ciphertext).as_slice(), bytes(test, "k"));
                    counts[2] += 1;
                }
                "encapsulationKeyCheck" => {
                    let encoded = bytes(test, "ek");
                    let accepted = encoded.len() == ENCAPSULATION_KEY_BYTES && accepted_key(&encoded).is_some();
                    assert_eq!(Some(accepted), test["testPassed"].as_bool());
                    counts[3] += 1;
                }
                "decapsulationKeyCheck" => {
                    let accepted = expanded_key(&bytes(test, "dk")).is_some();
                    assert_eq!(Some(accepted), test["testPassed"].as_bool());
                    counts[4] += 1;
                }
                other => panic!("unknown function {other}"),
            }
        }
    }
    assert_eq!(counts, [25, 25, 10, 10, 10]);
    format!("{} official cases", counts.iter().sum::<usize>())
}

pub fn x_wing(vectors: &Value) -> String {
    let tests = vectors.as_array().expect("array");
    assert_eq!(tests.len(), 3);
    for test in tests {
        let key = x_wing::DecapsulationKey::new_from_slice(&bytes(test, "sk")).expect("seed length");
        assert_eq!(bytes(test, "seed"), bytes(test, "sk"));
        assert_eq!(key.encapsulation_key().to_bytes().as_slice(), bytes(test, "pk"));
        let randomness = bytes(test, "eseed").as_slice().try_into().expect("randomness length");
        let (ciphertext, shared) = key.encapsulation_key().encapsulate_deterministic(&randomness);
        assert_eq!(ciphertext.as_slice(), bytes(test, "ct"));
        assert_eq!(shared.as_slice(), bytes(test, "ss"));
        assert_eq!(key.decapsulate(&ciphertext).as_slice(), bytes(test, "ss"));
    }
    format!("{} official cases", tests.len())
}

pub fn hpke(vectors: &Value) -> String {
    let tests = vectors.as_array().expect("array");
    assert_eq!(tests.len(), 1);
    let mut messages = 0;
    for test in tests {
        let private = <XWing as Kem>::PrivateKey::from_bytes(&bytes(test, "skRm")).expect("private key");
        let public = <XWing as Kem>::PublicKey::from_bytes(&bytes(test, "pkRm")).expect("public key");
        assert!(XWing::sk_to_pk(&private) == public);
        let info = bytes(test, "info");
        let mut random = Replay(bytes(test, "ikmE"));
        let (encapsulated, mut sender) =
            setup_sender_with_rng::<ChaCha20Poly1305, HkdfSha256, XWing>(&OpModeS::Base, &public, &info, &mut random)
                .expect("sender setup");
        assert!(random.0.is_empty());
        assert_eq!(encapsulated.to_bytes().as_slice(), bytes(test, "enc"));
        let mut receiver =
            setup_receiver::<ChaCha20Poly1305, HkdfSha256, XWing>(&OpModeR::Base, &private, &encapsulated, &info)
                .expect("receiver setup");
        for message in list(test, "encryptions") {
            let (plaintext, aad) = (bytes(message, "pt"), bytes(message, "aad"));
            let sealed = sender.seal(&plaintext, &aad).expect("seal");
            assert_eq!(sealed, bytes(message, "ct"));
            assert_eq!(receiver.open(&sealed, &aad).expect("open"), plaintext);
            messages += 1;
        }
    }
    assert!(messages > 0);
    format!("{messages} official messages")
}
