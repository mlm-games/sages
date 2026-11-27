use std::collections::HashMap;
use std::sync::Arc;

use nostr::nips::nip11::RelayInformationDocument;
use nostr::prelude::*;
use nostr_sdk::prelude::{Client, Error as SdkError};
use tokio::sync::RwLock;

use crate::nips::{RelaySpec, parse_relay_list, relay_list_event};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RelayKind {
    General,
    Inbox,
    Outbox,
    DirectMessage,
    Search,
    RelayGroup,
    SecretChat,
    RemoteSigner,
    Wallet,
    FileServer,
    Temporary,
}

impl RelayKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Inbox => "inbox",
            Self::Outbox => "outbox",
            Self::DirectMessage => "dm",
            Self::Search => "search",
            Self::RelayGroup => "group",
            Self::SecretChat => "secret",
            Self::RemoteSigner => "signer",
            Self::Wallet => "wallet",
            Self::FileServer => "files",
            Self::Temporary => "temp",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelayConfig {
    pub url: String,
    pub kind: RelayKind,
    pub read: bool,
    pub write: bool,
}

#[derive(Clone, Debug, Default)]
pub struct RelayState {
    relays: Vec<RelayConfig>,
    information: HashMap<String, RelayInformationDocument>,
}

impl RelayState {
    pub fn add(&mut self, relay: RelayConfig) {
        if let Some(existing) = self
            .relays
            .iter_mut()
            .find(|r| r.url == relay.url && r.kind == relay.kind)
        {
            existing.read |= relay.read;
            existing.write |= relay.write;
        } else {
            self.relays.push(relay);
        }
    }

    pub fn remove(&mut self, url: &str, kind: RelayKind) {
        self.relays.retain(|r| r.url != url || r.kind != kind);
    }

    pub fn for_kind(&self, kind: RelayKind) -> Vec<&RelayConfig> {
        self.relays.iter().filter(|r| r.kind == kind).collect()
    }

    pub fn urls_for(&self, kind: RelayKind, write: bool) -> Vec<String> {
        self.relays
            .iter()
            .filter(|r| r.kind == kind && (if write { r.write } else { r.read }))
            .map(|r| r.url.clone())
            .collect()
    }

    pub fn all(&self) -> &[RelayConfig] {
        &self.relays
    }

    pub fn note_information(&mut self, url: String, info: RelayInformationDocument) {
        self.information.insert(url, info);
    }

    pub fn information(&self, url: &str) -> Option<&RelayInformationDocument> {
        self.information.get(url)
    }

    pub fn supported_nips(&self, url: &str) -> Vec<u16> {
        self.information(url)
            .and_then(|doc| doc.supported_nips.as_ref())
            .map(|nips| nips.iter().copied().collect())
            .unwrap_or_default()
    }
}

pub async fn fetch_relay_information(
    client: &Client,
    url: &str,
) -> Result<RelayInformationDocument, SdkError> {
    let _ = client;
    let http_url = url
        .replacen("wss://", "https://", 1)
        .replacen("ws://", "http://", 1);
    let response = reqwest::Client::new()
        .get(http_url)
        .header("Accept", "application/nostr+json")
        .send()
        .await
        .map_err(|e| SdkError::from(nostr::error::Error::other(e)))?
        .text()
        .await
        .map_err(|e| SdkError::from(nostr::error::Error::other(e)))?;
    RelayInformationDocument::from_json(&response)
        .map_err(|e| SdkError::from(nostr::error::Error::other(e)))
}

pub fn relay_list(keys: &Keys, state: &RelayState) -> Result<Event, nostr::error::Error> {
    let specs: Vec<RelaySpec> = state
        .for_kind(RelayKind::General)
        .into_iter()
        .map(|r| RelaySpec {
            url: r.url.clone(),
            read: r.read,
            write: r.write,
        })
        .collect();
    relay_list_event(&specs).finalize(keys)
}

pub fn dm_relay_list(keys: &Keys, urls: &[String]) -> Result<Event, nostr::error::Error> {
    let mut builder = EventBuilder::new(Kind::Custom(10050), "");
    for url in urls {
        builder = builder.tag(Tag::custom("r", [url.as_str()]));
    }
    builder.finalize(keys)
}

pub fn apply_relay_list(state: &mut RelayState, event: &Event) {
    for spec in parse_relay_list(event) {
        state.add(RelayConfig {
            url: spec.url,
            kind: RelayKind::General,
            read: spec.read,
            write: spec.write,
        });
    }
}

pub struct RelayPool {
    pub state: Arc<RwLock<RelayState>>,
}

impl RelayPool {
    pub fn new() -> Self {
        Self {
            state: Arc::new(RwLock::new(RelayState::default())),
        }
    }

    pub async fn add(&self, config: RelayConfig) {
        self.state.write().await.add(config);
    }

    pub async fn connect(&self, client: &Client) -> Result<(), SdkError> {
        let urls: Vec<String> = {
            let state = self.state.read().await;
            state
                .all()
                .iter()
                .filter(|r| r.read || r.write)
                .map(|r| r.url.clone())
                .collect()
        };
        for url in urls {
            client.add_relay(url).await?;
        }
        client.connect().await;
        Ok(())
    }

    pub async fn discover(&self, client: &Client) {
        let urls: Vec<String> = {
            let state = self.state.read().await;
            state.all().iter().map(|r| r.url.clone()).collect()
        };
        for url in urls {
            if let Ok(info) = fetch_relay_information(client, &url).await {
                self.state.write().await.note_information(url, info);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relay(url: &str, kind: RelayKind, read: bool, write: bool) -> RelayConfig {
        RelayConfig {
            url: url.into(),
            kind,
            read,
            write,
        }
    }

    #[test]
    fn relay_categories_and_dedup() {
        let mut state = RelayState::default();
        state.add(relay("wss://relay.one", RelayKind::General, true, false));
        state.add(relay("wss://relay.one", RelayKind::General, false, true));
        state.add(relay("wss://dm.one", RelayKind::DirectMessage, true, true));
        assert_eq!(state.for_kind(RelayKind::General).len(), 1);
        assert!(state.for_kind(RelayKind::General)[0].read);
        assert!(state.for_kind(RelayKind::General)[0].write);
        assert_eq!(
            state.urls_for(RelayKind::DirectMessage, true),
            vec!["wss://dm.one"]
        );
        state.remove("wss://relay.one", RelayKind::General);
        assert!(state.all().len() == 1);
    }

    #[test]
    fn relay_list_round_trip() {
        use std::str::FromStr;
        let keys = Keys::new(
            SecretKey::from_str("6b911fd37cdf5c81d4c0adb1ab7fa822ed253ab0ad9aa18d77257c88b29b718e")
                .unwrap(),
        );
        let mut state = RelayState::default();
        state.add(relay("wss://read.only", RelayKind::General, true, false));
        state.add(relay("wss://write.only", RelayKind::General, false, true));
        let event = relay_list(&keys, &state).unwrap();
        let mut restored = RelayState::default();
        apply_relay_list(&mut restored, &event);
        assert_eq!(restored.all().len(), 2);
    }
}
