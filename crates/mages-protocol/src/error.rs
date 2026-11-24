#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("authentication failed: {0}")]
    Auth(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("permission denied: {0}")]
    Permission(String),
    #[error("rate limited: {0}")]
    RateLimited(String),
    #[error("transport: {0}")]
    Transport(String),
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("{0}")]
    Other(String),
}

impl ProtocolError {
    pub fn unsupported(feature: &str) -> Self {
        Self::Unsupported(format!("{feature} is not supported by this backend"))
    }
}
