use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Transport(String),
    Auth(String),
    Invalid(String),
    Closed,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(message) => write!(f, "transport error: {message}"),
            Self::Auth(message) => write!(f, "authentication error: {message}"),
            Self::Invalid(message) => write!(f, "invalid data: {message}"),
            Self::Closed => write!(f, "connection is closed"),
        }
    }
}

impl std::error::Error for Error {}
