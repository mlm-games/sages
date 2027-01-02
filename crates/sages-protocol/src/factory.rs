use crate::backend::{BackendBounds, BackendRef};
use crate::error::ProtocolError;
use crate::types::ProtocolKind;
use async_trait::async_trait;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LoginOptions {
    pub password: bool,
    pub token: bool,
    pub sso: bool,
    pub qr: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Credentials {
    Password { user: String, password: String },
    Token { user: String, token: String },
    Sso { endpoint: String },
    Qr { payload: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub protocol: ProtocolKind,
    pub user_id: String,
    pub display_name: Option<String>,
}

#[cfg_attr(not(target_family = "wasm"), async_trait)]
#[cfg_attr(target_family = "wasm", async_trait(?Send))]
pub trait BackendFactory: BackendBounds + 'static {
    fn protocol(&self) -> ProtocolKind;
    async fn probe(&self, endpoint: &str) -> Result<LoginOptions, ProtocolError>;
    async fn login(
        &self,
        credentials: Credentials,
        store_dir: &Path,
    ) -> Result<BackendRef, ProtocolError>;
    async fn restore(&self, store_dir: &Path) -> Result<BackendRef, ProtocolError>;
    fn stored_session(&self, store_dir: &Path) -> Option<Session>;
}
