use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sages_protocol::{Chat as NeutralChat, Message as NeutralMessage, Profile, ProtocolError};
use serde::{Deserialize, Serialize};

use crate::IrcState;
use crate::config::WebPushSubscription;

const MAX_PERSISTED_MESSAGES: usize = 2000;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct IrcStateSnapshot {
    pub chats: Vec<NeutralChat>,
    pub messages: HashMap<String, VecDeque<NeutralMessage>>,
    pub profiles: Vec<Profile>,
    pub accounts: HashMap<String, String>,
    pub nick: String,
    pub last_channel: String,
    #[serde(default)]
    pub webpush: Option<WebPushSubscription>,
    #[serde(default)]
    pub monitor: Vec<String>,
}

impl IrcStateSnapshot {
    pub fn from_state(state: &IrcState) -> Self {
        let messages = state
            .messages
            .iter()
            .map(|(chat, history)| {
                let start = history.len().saturating_sub(MAX_PERSISTED_MESSAGES);
                (chat.clone(), history.iter().skip(start).cloned().collect())
            })
            .collect();
        Self {
            chats: state.chats.values().cloned().collect(),
            messages,
            profiles: state.profiles.values().cloned().collect(),
            accounts: state.accounts.clone(),
            nick: state.nick.clone(),
            last_channel: state.last_channel.clone(),
            webpush: state.webpush.clone(),
            monitor: state.monitor.clone(),
        }
    }

    pub fn into_state(self) -> IrcState {
        let mut state = IrcState::default();
        state.chats = self
            .chats
            .into_iter()
            .map(|chat| (chat.id.clone(), chat))
            .collect();
        state.messages = self.messages;
        state.profiles = self
            .profiles
            .into_iter()
            .map(|profile| (profile.user_id.clone(), profile))
            .collect();
        state.accounts = self.accounts;
        state.nick = self.nick;
        state.last_channel = self.last_channel;
        state.webpush = self.webpush;
        state.monitor = self.monitor;
        state
    }
}

pub struct IrcStore {
    path: PathBuf,
    changed: tokio::sync::Notify,
}

impl IrcStore {
    pub fn new(dir: &Path, id: &str) -> Self {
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
        Self {
            path: dir.join(format!("irc-state-{safe}.json")),
            changed: tokio::sync::Notify::new(),
        }
    }

    pub fn load(&self) -> Option<IrcStateSnapshot> {
        let bytes = std::fs::read(&self.path).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub fn save(&self, state: &IrcState) -> Result<(), ProtocolError> {
        let bytes = serde_json::to_vec(&IrcStateSnapshot::from_state(state))
            .map_err(|error| ProtocolError::Invalid(error.to_string()))?;
        let parent = self.path.parent().ok_or_else(|| {
            ProtocolError::Invalid("IRC state path has no parent directory".to_owned())
        })?;
        std::fs::create_dir_all(parent)
            .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        let temp = self.path.with_extension("json.tmp");
        write_private(&temp, &bytes)
            .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        #[cfg(not(unix))]
        {
            let _ = std::fs::remove_file(&self.path);
        }
        std::fs::rename(&temp, &self.path)
            .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        Ok(())
    }

    pub fn mark_dirty(&self) {
        self.changed.notify_one();
    }

    pub fn flush(&self, state: &IrcState) {
        let _ = self.save(state);
    }

    pub fn spawn_writer(self: &Arc<Self>, state: Arc<std::sync::RwLock<IrcState>>) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let store = self.clone();
        tokio::spawn(async move {
            loop {
                store.changed.notified().await;
                tokio::time::sleep(Duration::from_millis(500)).await;
                let locked = state.read().unwrap_or_else(|error| error.into_inner());
                let _ = store.save(&locked);
            }
        });
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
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

#[cfg(test)]
mod tests {
    use super::*;
    use sages_protocol::{ChatKind, MessageKind, MessageState as NeutralMessageState, TrustState};

    #[test]
    fn state_survives_a_private_round_trip() {
        let dir = std::env::temp_dir().join(format!("sages-irc-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = IrcStore::new(&dir, "libera");
        let mut state = IrcState::default();
        state.nick = "sages".to_owned();
        state.last_channel = "#mages".to_owned();
        state.chats.insert(
            "#mages".to_owned(),
            NeutralChat {
                id: "#mages".to_owned(),
                name: "#mages".to_owned(),
                kind: ChatKind::Channel,
                avatar: None,
                topic: Some("chat".to_owned()),
                unread: Default::default(),
                favourite: false,
                muted: false,
                last_activity_ms: None,
                preview: None,
                trusted: true,
                member_count: 3,
            },
        );
        state.messages.insert(
            "#mages".to_owned(),
            VecDeque::from([NeutralMessage {
                id: "irc:abc".to_owned(),
                chat_id: "#mages".to_owned(),
                sender: "alice".to_owned(),
                sender_name: Some("alice".to_owned()),
                body: "hello".to_owned(),
                formatted_body: None,
                timestamp_ms: 1_700_000_000_000,
                kind: MessageKind::Text,
                state: NeutralMessageState::Sent,
                trust: TrustState::Unsupported,
                reply_to: None,
                thread_root: None,
                edit_of: None,
                redacted: false,
                attachments: Vec::new(),
                reactions: Vec::new(),
                mentions: Default::default(),
            }]),
        );
        state.accounts.insert("alice".to_owned(), "acct".to_owned());

        store.save(&state).unwrap();
        let loaded = store.load().unwrap().into_state();
        assert_eq!(loaded.nick, "sages");
        assert_eq!(loaded.last_channel, "#mages");
        assert_eq!(loaded.chats["#mages"].topic.as_deref(), Some("chat"));
        assert_eq!(loaded.messages["#mages"][0].body, "hello");
        assert_eq!(loaded.accounts["alice"], "acct");
        assert!(IrcStore::new(&dir, "missing").load().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
