use std::path::{Path, PathBuf};

use chat_transport::Error;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct XmppConfig {
    pub jid: String,
    pub password: String,
    #[serde(default = "default_resource")]
    pub resource: String,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub websocket: Option<String>,
    #[serde(default)]
    pub rooms: Vec<String>,
}

fn default_resource() -> String {
    "xmpp-client".to_owned()
}

impl XmppConfig {
    pub fn new(jid: impl Into<String>, password: impl Into<String>) -> Self {
        Self {
            jid: jid.into(),
            password: password.into(),
            resource: default_resource(),
            host: None,
            port: None,
            websocket: None,
            rooms: Vec::new(),
        }
    }

    pub fn bare_jid(&self) -> String {
        self.jid
            .split_once('/')
            .map(|(bare, _)| bare)
            .unwrap_or(&self.jid)
            .to_owned()
    }

    pub fn localpart(&self) -> String {
        self.bare_jid()
            .split_once('@')
            .map(|(local, _)| local)
            .unwrap_or(&self.jid)
            .to_owned()
    }

    pub fn domain(&self) -> String {
        self.bare_jid()
            .split_once('@')
            .map(|(_, domain)| domain)
            .unwrap_or("localhost")
            .to_owned()
    }

    pub fn authcid(&self) -> String {
        self.localpart()
    }

    pub fn save(&self, dir: &Path) -> Result<(), Error> {
        chat_transport::save_json(&network_path(dir), self)
    }

    pub fn load(dir: &Path) -> Result<Self, Error> {
        chat_transport::load_json(&network_path(dir))
    }
}

fn network_path(dir: &Path) -> PathBuf {
    dir.join("xmpp-network.json")
}
