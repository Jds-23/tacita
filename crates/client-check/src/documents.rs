use api::ErrorBody;
use api::faucet::{FaucetRequest, FaucetResponse, FaucetStatus};
use api::indexer::{EventsResponse, LeavesResponse, StatusResponse};
use api::relayer::{QuoteRequest, QuoteResponse, SubmitRequest, SubmitResponse};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

const EXAMPLES: usize = 15;

fn round_trip<T: Serialize + DeserializeOwned>(text: &str) {
    let parsed: T = serde_json::from_str(text).unwrap_or_else(|error| panic!("{error}: {text}"));
    let expected: Value = serde_json::from_str(text).expect("example is JSON");
    assert_eq!(serde_json::to_value(&parsed).expect("serializes"), expected);
}

pub fn run(document: &str) -> String {
    let mut examples = 0;
    for block in document.split("```json ").skip(1) {
        let (kind, rest) = block.split_once('\n').expect("block has a type");
        let (text, _) = rest.split_once("```").expect("block ends");
        match kind {
            "ErrorBody" => round_trip::<ErrorBody>(text),
            "QuoteRequest" => round_trip::<QuoteRequest>(text),
            "QuoteResponse" => round_trip::<QuoteResponse>(text),
            "SubmitRequest" => round_trip::<SubmitRequest>(text),
            "SubmitResponse" => round_trip::<SubmitResponse>(text),
            "StatusResponse" => round_trip::<StatusResponse>(text),
            "LeavesResponse" => round_trip::<LeavesResponse>(text),
            "EventsResponse" => round_trip::<EventsResponse>(text),
            "FaucetStatus" => round_trip::<FaucetStatus>(text),
            "FaucetRequest" => round_trip::<FaucetRequest>(text),
            "FaucetResponse" => round_trip::<FaucetResponse>(text),
            other => panic!("unknown example type {other}"),
        }
        examples += 1;
    }
    assert_eq!(examples, EXAMPLES);
    format!("{examples} documented examples")
}
