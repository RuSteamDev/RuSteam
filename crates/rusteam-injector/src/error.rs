use std::io;
use std::net::SocketAddr;

use thiserror::Error;

/// Errors that can occur during the CDP connection and injection.
#[derive(Debug, Error)]
pub enum CdpError {
    #[error("could not connect to {addr}: {source}")]
    Connect {
        addr: SocketAddr,
        #[source]
        source: io::Error,
    },

    #[error("I/O error: {0}")]
    Io(#[from] io::Error),

    #[error("invalid HTTP response: {0}")]
    Http(&'static str),

    #[error("could not parse JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("invalid WebSocket address: {0}")]
    InvalidWsUrl(String),

    #[error("WebSocket error: {0}")]
    WebSocket(Box<tokio_tungstenite::tungstenite::Error>),

    #[error("timed out: {0}")]
    Timeout(&'static str),

    #[error("connection closed")]
    Closed,

    #[error("CDP error {code}: {message}")]
    Protocol { code: i64, message: String },

    #[error("script in the page threw an error: {0}")]
    Script(String),

    #[error("invalid image: {0}")]
    InvalidImage(&'static str),

    #[error("target '{0}' not found in the Steam UI (Steam may not have finished starting)")]
    NoTarget(&'static str),

    #[error("CSS is too large ({size} bytes, maximum {max})")]
    CssTooLarge { size: usize, max: usize },
}

impl From<tokio_tungstenite::tungstenite::Error> for CdpError {
    fn from(e: tokio_tungstenite::tungstenite::Error) -> Self {
        Self::WebSocket(Box::new(e))
    }
}
