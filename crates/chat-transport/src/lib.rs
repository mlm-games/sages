pub mod error;
pub mod frame;
pub mod reconnect;
pub mod sasl;

#[cfg(not(target_family = "wasm"))]
pub mod native;
#[cfg(target_arch = "wasm32")]
pub mod wasm;

use std::path::Path;

use serde::{Serialize, de::DeserializeOwned};

pub use error::Error;
pub use reconnect::Reconnect;

#[cfg(not(target_family = "wasm"))]
pub trait TransportBounds: Send {}
#[cfg(not(target_family = "wasm"))]
impl<T: Send> TransportBounds for T {}

#[cfg(target_family = "wasm")]
pub trait TransportBounds {}
#[cfg(target_family = "wasm")]
impl<T> TransportBounds for T {}

#[cfg_attr(not(target_family = "wasm"), async_trait::async_trait)]
#[cfg_attr(target_family = "wasm", async_trait::async_trait(?Send))]
pub trait FramedTransport: TransportBounds {
    async fn send_frame(&mut self, frame: &str) -> Result<(), Error>;
    async fn recv_frame(&mut self) -> Result<String, Error>;
}

#[cfg(not(target_family = "wasm"))]
pub async fn connect_tcp(host: &str, port: u16) -> Result<native::TcpTransport, Error> {
    native::TcpTransport::connect(host, port).await
}

#[cfg(target_arch = "wasm32")]
pub async fn connect_ws(url: &str, protocol: &str) -> Result<wasm::WsTransport, Error> {
    wasm::WsTransport::connect(url, protocol).await
}

pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        file.write_all(bytes)?;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, bytes)
    }
}

pub fn save_json<T: Serialize>(path: &Path, value: &T) -> Result<(), Error> {
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|error| Error::Invalid(error.to_string()))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| Error::Transport(error.to_string()))?;
    }
    write_private(path, &bytes).map_err(|error| Error::Transport(error.to_string()))
}

pub fn load_json<T: DeserializeOwned>(path: &Path) -> Result<T, Error> {
    let bytes = std::fs::read(path).map_err(|error| Error::Transport(error.to_string()))?;
    serde_json::from_slice(&bytes).map_err(|error| Error::Invalid(error.to_string()))
}
