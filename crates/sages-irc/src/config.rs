//! Persistent IRC network configuration, one file per network.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sages_protocol::ProtocolError;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SaslMechanism {
    Plain,
    External,
    ScramSha256,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaslConfig {
    pub mechanism: SaslMechanism,
    pub username: String,
    pub password: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebPushSubscription {
    pub endpoint: String,
    pub auth: String,
    pub p256dh: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IrcNetwork {
    pub id: String,
    pub server: String,
    pub port: u16,
    pub tls: bool,
    pub nickname: String,
    pub username: Option<String>,
    pub realname: Option<String>,
    pub password: Option<String>,
    pub sasl: Option<SaslConfig>,
    pub channels: Vec<String>,
    pub channel_keys: HashMap<String, String>,
    /// ZNC-style bouncer account (`user/network`), used as the username.
    pub bouncer: Option<String>,
    pub auto_reconnect: bool,
    pub reconnect_delay_ms: u64,
    #[serde(default)]
    pub monitor: Vec<String>,
}

impl IrcNetwork {
    pub fn new(
        id: impl Into<String>,
        server: impl Into<String>,
        nickname: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            server: server.into(),
            port: 6697,
            tls: true,
            nickname: nickname.into(),
            username: None,
            realname: None,
            password: None,
            sasl: None,
            channels: Vec::new(),
            channel_keys: HashMap::new(),
            bouncer: None,
            auto_reconnect: true,
            reconnect_delay_ms: 2_000,
            monitor: Vec::new(),
        }
    }

    pub fn address(&self) -> String {
        format!("{}:{}", self.server, self.port)
    }

    /// The ident sent to the server. A bouncer account prefixes the nick.
    pub fn ident(&self) -> String {
        self.bouncer
            .clone()
            .or_else(|| self.username.clone())
            .unwrap_or_else(|| self.nickname.clone())
    }

    pub fn save(&self, dir: &Path) -> Result<(), ProtocolError> {
        std::fs::create_dir_all(dir).map_err(|e| ProtocolError::Transport(e.to_string()))?;
        let path = network_path(dir, &self.id);
        let bytes =
            serde_json::to_vec_pretty(self).map_err(|e| ProtocolError::Invalid(e.to_string()))?;
        write_private(&path, &bytes).map_err(|e| ProtocolError::Transport(e.to_string()))
    }

    /// Load the first stored network, so a session saved under any id can be
    /// restored without knowing that id.
    pub fn load_any(dir: &Path) -> Result<Self, ProtocolError> {
        let entries = std::fs::read_dir(dir)
            .map_err(|e| ProtocolError::Auth(format!("no stored IRC networks: {e}")))?;
        let mut paths: Vec<std::path::PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("irc-") && name.ends_with(".json"))
            })
            .collect();
        paths.sort();
        let path = paths
            .first()
            .ok_or_else(|| ProtocolError::Auth("no stored IRC network".to_owned()))?;
        let bytes = std::fs::read(path)
            .map_err(|e| ProtocolError::Auth(format!("no stored IRC network: {e}")))?;
        serde_json::from_slice(&bytes).map_err(|e| ProtocolError::Invalid(e.to_string()))
    }

    /// The stable user id this network's session is keyed by.
    pub fn user_id(&self) -> String {
        if self.id == self.server {
            format!("irc:{}", self.server)
        } else {
            format!("irc:{}:{}", self.server, self.id)
        }
    }

    pub fn load(dir: &Path, id: &str) -> Result<Self, ProtocolError> {
        let bytes = std::fs::read(network_path(dir, id))
            .map_err(|e| ProtocolError::Auth(format!("no stored IRC network: {e}")))?;
        serde_json::from_slice(&bytes).map_err(|e| ProtocolError::Invalid(e.to_string()))
    }
}

pub(crate) fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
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

pub fn network_path(dir: &Path, id: &str) -> PathBuf {
    let safe: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    dir.join(format!("irc-{safe}.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_network_uses_tls_port() {
        let network = IrcNetwork::new("libera", "irc.libera.chat", "sages");
        assert_eq!(network.port, 6697);
        assert!(network.tls);
        assert!(network.auto_reconnect);
        assert_eq!(network.ident(), "sages");
    }

    #[test]
    fn network_survives_a_round_trip() {
        let dir = std::env::temp_dir().join(format!("sages-irc-test-{}", std::process::id()));
        let mut network = IrcNetwork::new("test", "irc.example.org", "nick");
        network.channels.push("#mages".to_owned());
        network.bouncer = Some("user/network".to_owned());
        network.save(&dir).unwrap();
        let loaded = IrcNetwork::load(&dir, "test").unwrap();
        assert_eq!(loaded, network);
        assert_eq!(loaded.ident(), "user/network");
        let _ = std::fs::remove_dir_all(dir);
    }
}
