use std::{collections::VecDeque, sync::Arc};

use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
};

use crate::{Error, FramedTransport, frame};

trait AsyncStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncStream for T {}

type BoxStream = Box<dyn AsyncStream>;

pub struct TcpTransport {
    stream: BoxStream,
    buffer: String,
    raw: Vec<u8>,
    pending: VecDeque<String>,
}

impl TcpTransport {
    pub async fn connect(host: &str, port: u16) -> Result<Self, Error> {
        let tcp = TcpStream::connect((host, port))
            .await
            .map_err(|error| Error::Transport(error.to_string()))?;
        Ok(Self {
            stream: Box::new(tcp),
            buffer: String::new(),
            raw: Vec::new(),
            pending: VecDeque::new(),
        })
    }

    pub async fn upgrade_tls(mut self, server_name: &str) -> Result<Self, Error> {
        let connector = tls_connector()?;
        let name = rustls_pki_types::ServerName::try_from(server_name.to_owned())
            .map_err(|error| Error::Transport(format!("invalid TLS host: {error}")))?
            .to_owned();
        let tls = connector
            .connect(name, self.stream)
            .await
            .map_err(|error| Error::Transport(format!("TLS handshake failed: {error}")))?;
        self.stream = Box::new(tls);
        Ok(self)
    }

    pub fn clear_buffers(&mut self) {
        self.buffer.clear();
        self.raw.clear();
        self.pending.clear();
    }

    pub async fn send_frame(&mut self, frame: &str) -> Result<(), Error> {
        self.stream
            .write_all(frame.as_bytes())
            .await
            .map_err(|error| Error::Transport(error.to_string()))?;
        self.stream
            .flush()
            .await
            .map_err(|error| Error::Transport(error.to_string()))
    }

    pub async fn recv_frame(&mut self) -> Result<String, Error> {
        self.next(frame::take_line).await
    }

    pub async fn recv_element(&mut self) -> Result<String, Error> {
        self.next(frame::take_element).await
    }

    async fn next(
        &mut self,
        extract: impl Fn(&mut String) -> Option<String>,
    ) -> Result<String, Error> {
        loop {
            if let Some(frame) = extract(&mut self.buffer) {
                return Ok(frame);
            }
            let mut chunk = [0u8; 4096];
            let count = self
                .stream
                .read(&mut chunk)
                .await
                .map_err(|error| Error::Transport(error.to_string()))?;
            if count == 0 {
                return Err(Error::Transport("connection closed".to_owned()));
            }
            self.raw.extend_from_slice(&chunk[..count]);
            let valid = match std::str::from_utf8(&self.raw) {
                Ok(_) => self.raw.len(),
                Err(error) => error.valid_up_to(),
            };
            if valid > 0 {
                let text = String::from_utf8_lossy(&self.raw[..valid]).into_owned();
                self.buffer.push_str(&text);
                self.raw.drain(..valid);
                if let Some(frame) = extract(&mut self.buffer) {
                    return Ok(frame);
                }
            }
        }
    }
}

#[cfg_attr(not(target_family = "wasm"), async_trait::async_trait)]
impl FramedTransport for TcpTransport {
    async fn send_frame(&mut self, frame: &str) -> Result<(), Error> {
        TcpTransport::send_frame(self, frame).await
    }

    async fn recv_frame(&mut self) -> Result<String, Error> {
        TcpTransport::recv_frame(self).await
    }
}

fn tls_connector() -> Result<tokio_rustls::TlsConnector, Error> {
    let certs = rustls_native_certs::load_native_certs();
    let mut roots = rustls::RootCertStore::empty();
    for cert in certs.certs {
        let _ = roots.add(cert);
    }
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|error| Error::Transport(format!("TLS config failed: {error}")))?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(tokio_rustls::TlsConnector::from(Arc::new(config)))
}
