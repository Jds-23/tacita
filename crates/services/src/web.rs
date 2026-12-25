use core::future::Future;

use api::{ErrorBody, ErrorCode};
use axum::Json;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::{IntoResponse, Response};
use tokio::signal::unix::{SignalKind, signal};
use tower_http::cors::{Any, CorsLayer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refusal(pub ErrorCode);

impl Refusal {
    fn status(self) -> StatusCode {
        match self.0 {
            ErrorCode::MalformedRequest | ErrorCode::UnsupportedAsset | ErrorCode::OutOfRange => {
                StatusCode::BAD_REQUEST
            }
            ErrorCode::FeeTooLow
            | ErrorCode::Expired
            | ErrorCode::UnknownRoot
            | ErrorCode::NullifierSpent
            | ErrorCode::NullifierPending
            | ErrorCode::DuplicateCommitment
            | ErrorCode::SimulationFailed => StatusCode::CONFLICT,
            ErrorCode::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            ErrorCode::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        }
    }
}

impl From<ErrorCode> for Refusal {
    fn from(code: ErrorCode) -> Self {
        Self(code)
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        (self.status(), Json(ErrorBody { error: self.0 })).into_response()
    }
}

pub fn cors() -> CorsLayer {
    CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([axum::http::Method::GET, axum::http::Method::POST])
        .allow_headers([CONTENT_TYPE])
}

fn malformed(status: StatusCode) -> Response {
    let error = ErrorCode::MalformedRequest;
    (status, Json(ErrorBody { error })).into_response()
}

pub async fn unknown_path() -> Response {
    malformed(StatusCode::NOT_FOUND)
}

pub async fn unknown_method() -> Response {
    malformed(StatusCode::METHOD_NOT_ALLOWED)
}

pub fn shutdown_signal() -> std::io::Result<impl Future<Output = ()>> {
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    })
}
