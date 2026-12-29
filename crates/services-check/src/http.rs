use std::sync::Mutex;

use api::encoding::Hex32;
use api::pool::SpendCall;
use api::relayer::{QUOTE_PATH, QuoteResponse, SUBMIT_PATH, SubmitResponse};
use api::{ErrorBody, ErrorCode};
use reqwest::{Client, Method};
use serde::de::DeserializeOwned;

pub static ANSWERS: Mutex<String> = Mutex::new(String::new());

pub struct Reply {
    pub status: u16,
    pub text: String,
}

pub fn status_of(code: ErrorCode) -> u16 {
    match code {
        ErrorCode::MalformedRequest | ErrorCode::UnsupportedAsset | ErrorCode::OutOfRange => 400,
        ErrorCode::FeeTooLow
        | ErrorCode::Expired
        | ErrorCode::UnknownRoot
        | ErrorCode::NullifierSpent
        | ErrorCode::NullifierPending
        | ErrorCode::DuplicateCommitment
        | ErrorCode::SimulationFailed => 409,
        ErrorCode::RateLimited => 429,
        ErrorCode::Unavailable => 503,
    }
}

impl Reply {
    pub fn answer<T: DeserializeOwned>(&self) -> Result<T, ErrorCode> {
        if self.status == 200 {
            return Ok(serde_json::from_str(&self.text)
                .unwrap_or_else(|error| panic!("malformed answer, {error}: {}", self.text)));
        }
        let body: ErrorBody = serde_json::from_str(&self.text)
            .unwrap_or_else(|error| panic!("status {} without an error body, {error}: {}", self.status, self.text));
        assert_eq!(self.status, status_of(body.error), "{}", self.text);
        Err(body.error)
    }
}

pub async fn request(method: Method, url: &str, body: Option<String>) -> Reply {
    request_as(method, url, body, &[]).await
}

pub async fn request_as(method: Method, url: &str, body: Option<String>, named: &[&str]) -> Reply {
    let mut request = Client::new()
        .request(method, url)
        .header("origin", "https://wallet.example");
    for address in named {
        request = request.header("x-real-ip", *address);
    }
    if let Some(body) = body {
        request = request.header("content-type", "application/json").body(body);
    }
    let response = request.send().await.unwrap_or_else(|error| panic!("{url}: {error}"));
    let status = response.status().as_u16();
    let headers = response.headers();
    assert_eq!(headers["access-control-allow-origin"], "*", "{url}");
    let text = response.text().await.expect("answer is text");
    let mut answers = ANSWERS.lock().expect("answers");
    answers.push_str(&text);
    answers.push('\n');
    Reply { status, text }
}

pub async fn post_as(service: &str, path: &str, body: impl Into<String>, named: &[&str]) -> Reply {
    request_as(Method::POST, &format!("{service}{path}"), Some(body.into()), named).await
}

pub async fn get<T: DeserializeOwned>(service: &str, path: &str) -> Result<T, ErrorCode> {
    request(Method::GET, &format!("{service}{path}"), None).await.answer()
}

pub async fn post(service: &str, path: &str, body: impl Into<String>) -> Reply {
    request(Method::POST, &format!("{service}{path}"), Some(body.into())).await
}

pub async fn quote(service: &str, body: &str) -> Result<QuoteResponse, ErrorCode> {
    post(service, QUOTE_PATH, body).await.answer()
}

pub async fn submit(service: &str, call: &SpendCall) -> Result<Hex32, ErrorCode> {
    let body = serde_json::to_string(call).expect("call serializes");
    let answer: Result<SubmitResponse, _> = post(service, SUBMIT_PATH, body).await.answer();
    answer.map(|answer| answer.transaction)
}
