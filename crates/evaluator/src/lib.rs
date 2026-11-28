pub mod mapping;
pub mod rest;
pub mod ws;

pub use mapping::*;
pub use rest::*;
pub use ws::*;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum EvaluatorError {
    #[error("Azure rejected the key ({status})")]
    AuthRejected { status: u16 },
    #[error("no speech detected ({status})")]
    NoSpeechDetected { status: String },
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("websocket error: {0}")]
    Ws(#[from] tokio_tungstenite::tungstenite::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("azure returned status {status}: {body}")]
    ServerError { status: u16, body: String },
    #[error("invalid response: {0}")]
    InvalidResponse(String),
}
