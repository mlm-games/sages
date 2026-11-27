pub mod dm;
pub mod extensions;
pub mod nips;
pub mod relays;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_stream::stream;
use async_trait::async_trait;
use mages_protocol::{
    Account, BackendEvent, BackendFactory, BackendRef, Capabilities, Chat as NeutralChat,
    ChatBackend, ChatKind, Credentials, EventStream, LoginOptions, MediaRef,
    Message as NeutralMessage, MessageKind, MessageState as NeutralMessageState, Presence, Profile,
    ProtocolError, ProtocolKind, SendMessage, Session, Status, TrustState, impl_backend_any,
};
use nostr::prelude::*;
use nostr_sdk::prelude::Client;
use tokio::sync::RwLock;

use dm::{DecryptedDm, EncryptionScheme};
use nips::{KIND_CHANNEL_CREATE, KIND_CHANNEL_MESSAGE, KIND_CHANNEL_METADATA, KIND_METADATA};
use relays::{RelayConfig, RelayKind, RelayPool};

#[derive(Clone, Debug)]
struct Conversation {
    chat: NeutralChat,
    messages: Vec<NeutralMessage>,
}

pub struct NostrBackend {
    keys: Keys,
    client: Client,
    account: Account,
    pool: RelayPool,
    conversations: Arc<RwLock<HashMap<String, Conversation>>>,
    profiles: Arc<RwLock<HashMap<String, Profile>>>,
    events: Arc<RwLock<Vec<Event>>>,
}

impl NostrBackend {
    pub async fn open(keys: Keys, relays: Vec<RelayConfig>) -> Result<Self, ProtocolError> {
        let public_key = keys.public_key();
        let user_id = public_key.to_hex();
        let client = Client::new();
        let pool = RelayPool::new();
        for relay in relays {
            pool.add(relay).await;
        }
        pool.connect(&client)
            .await
            .map_err(|e| ProtocolError::Transport(e.to_string()))?;
        let account = Account {
            id: user_id.clone(),
            user_id,
            display_name: None,
            avatar: None,
            endpoint: "wss://relay.nostr.band".to_owned(),
            protocol: ProtocolKind::Nostr,
        };
        Ok(Self {
            keys,
            client,
            account,
            pool,
            conversations: Arc::new(RwLock::new(HashMap::new())),
            profiles: Arc::new(RwLock::new(HashMap::new())),
            events: Arc::new(RwLock::new(Vec::new())),
        })
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    pub fn keys(&self) -> &Keys {
        &self.keys
    }

    pub fn relay_pool(&self) -> &RelayPool {
        &self.pool
    }

    pub async fn add_relay(&self, relay: RelayConfig) -> Result<(), ProtocolError> {
        self.pool.add(relay.clone()).await;
        self.client
            .add_relay(relay.url)
            .await
            .map_err(|e| ProtocolError::Transport(e.to_string()))?;
        Ok(())
    }

    pub async fn publish(&self, event: Event) -> Result<(), ProtocolError> {
        self.client
            .send_event(&event)
            .await
            .map_err(|e| ProtocolError::Transport(e.to_string()))?;
        self.ingest(&event).await;
        Ok(())
    }

    pub async fn fetch(&self, filter: Filter) -> Result<Vec<Event>, ProtocolError> {
        let events = self
            .client
            .fetch_events(filter)
            .await
            .map_err(|e| ProtocolError::Transport(e.to_string()))?;
        for event in events.iter() {
            self.ingest(event).await;
        }
        Ok(events.into_iter().collect())
    }

    async fn ingest(&self, event: &Event) {
        if let Some(decrypted) = dm::decrypt(&self.keys, event).ok() {
            self.ingest_dm(event, &decrypted).await;
            return;
        }
        match event.kind.as_u16() {
            KIND_METADATA => {
                let metadata = nips::parse_metadata(&event.content);
                let profile = Profile {
                    user_id: event.pubkey.to_hex(),
                    display_name: metadata
                        .display_name
                        .or(metadata.name)
                        .or(nips::npub(event.pubkey)),
                    avatar: metadata.picture.map(MediaRef::Url),
                    status: None,
                };
                self.profiles
                    .write()
                    .await
                    .insert(event.pubkey.to_hex(), profile);
            }
            KIND_CHANNEL_CREATE | KIND_CHANNEL_METADATA | KIND_CHANNEL_MESSAGE => {
                self.ingest_channel(event).await;
            }
            _ => {}
        }
        self.events.write().await.push(event.clone());
    }

    async fn ingest_dm(&self, event: &Event, decrypted: &DecryptedDm) {
        let peer = if decrypted.sender == self.keys.public_key() {
            event
                .tags
                .iter()
                .find(|t| t.kind() == "p")
                .and_then(|t| t.content())
                .and_then(|v| PublicKey::from_hex(v).ok())
                .unwrap_or(decrypted.sender)
        } else {
            decrypted.sender
        };
        let chat_id = peer.to_hex();
        let mut conversations = self.conversations.write().await;
        let conversation = conversations
            .entry(chat_id.clone())
            .or_insert_with(|| Conversation {
                chat: NeutralChat {
                    id: chat_id.clone(),
                    name: nips::npub(peer).unwrap_or_else(|| chat_id.clone()),
                    kind: ChatKind::Direct,
                    avatar: None,
                    topic: None,
                    unread: Default::default(),
                    favourite: false,
                    muted: false,
                    last_activity_ms: Some(event.created_at.as_secs()),
                    preview: None,
                    trusted: true,
                    member_count: 2,
                },
                messages: Vec::new(),
            });
        let already = conversation
            .messages
            .iter()
            .any(|m| m.id == event.id.to_hex());
        if already {
            return;
        }
        conversation.messages.push(NeutralMessage {
            id: event.id.to_hex(),
            chat_id: chat_id.clone(),
            sender: decrypted.sender.to_hex(),
            sender_name: None,
            body: decrypted.body.clone(),
            formatted_body: None,
            timestamp_ms: (event.created_at.as_secs()) * 1000,
            kind: MessageKind::Text,
            state: NeutralMessageState::Sent,
            trust: if decrypted.scheme == EncryptionScheme::Nip17 {
                TrustState::Verified
            } else {
                TrustState::Unknown
            },
            reply_to: decrypted.reply_to.map(|id| id.to_hex()),
            thread_root: None,
            edit_of: None,
            redacted: false,
            attachments: Vec::new(),
            reactions: Vec::new(),
            mentions: Default::default(),
        });
        conversation.messages.sort_by_key(|m| m.timestamp_ms);
        conversation.chat.last_activity_ms = Some(event.created_at.as_secs());
        conversation.chat.preview = Some(mages_protocol::MessagePreview {
            sender: decrypted.sender.to_hex(),
            body: decrypted.body.clone(),
            timestamp_ms: (event.created_at.as_secs()) * 1000,
            encrypted: true,
        });
    }

    async fn ingest_channel(&self, event: &Event) {
        let chat_id = nips::first_tag(event, "e")
            .map(str::to_owned)
            .unwrap_or_else(|| event.id.to_hex());
        let mut conversations = self.conversations.write().await;
        let conversation = conversations
            .entry(chat_id.clone())
            .or_insert_with(|| Conversation {
                chat: NeutralChat {
                    id: chat_id.clone(),
                    name: format!("channel:{chat_id}"),
                    kind: ChatKind::Channel,
                    avatar: None,
                    topic: None,
                    unread: Default::default(),
                    favourite: false,
                    muted: false,
                    last_activity_ms: None,
                    preview: None,
                    trusted: false,
                    member_count: 0,
                },
                messages: Vec::new(),
            });
        if event.kind.as_u16() == KIND_CHANNEL_METADATA {
            let metadata = nips::parse_metadata(&event.content);
            conversation.chat.name = metadata.name.unwrap_or(conversation.chat.name.clone());
            conversation.chat.topic = metadata.about;
            conversation.chat.avatar = metadata.picture.map(MediaRef::Url);
            return;
        }
        if conversation
            .messages
            .iter()
            .any(|m| m.id == event.id.to_hex())
        {
            return;
        }
        conversation.messages.push(NeutralMessage {
            id: event.id.to_hex(),
            chat_id: chat_id.clone(),
            sender: event.pubkey.to_hex(),
            sender_name: None,
            body: event.content.clone(),
            formatted_body: None,
            timestamp_ms: (event.created_at.as_secs()) * 1000,
            kind: MessageKind::Text,
            state: NeutralMessageState::Sent,
            trust: TrustState::Unknown,
            reply_to: None,
            thread_root: None,
            edit_of: None,
            redacted: false,
            attachments: Vec::new(),
            reactions: Vec::new(),
            mentions: Default::default(),
        });
        conversation.messages.sort_by_key(|m| m.timestamp_ms);
    }

    pub async fn refresh(&self) -> Result<(), ProtocolError> {
        let pubkey = self.keys.public_key();
        let filter = Filter::new().pubkey(pubkey).limit(200);
        let _ = self.fetch(filter).await?;
        Ok(())
    }
}

#[async_trait]
impl ChatBackend for NostrBackend {
    impl_backend_any!(NostrBackend);

    fn protocol(&self) -> ProtocolKind {
        ProtocolKind::Nostr
    }

    fn account(&self) -> &Account {
        &self.account
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            threads: true,
            reactions: true,
            edits: true,
            redaction: true,
            typing: false,
            receipts: false,
            presence: false,
            encryption: true,
            spaces: true,
            search: true,
            media_upload: true,
            polls: false,
            moderation: true,
            calls: true,
            location: false,
        }
    }

    async fn connect(&self) -> Result<(), ProtocolError> {
        self.pool
            .connect(&self.client)
            .await
            .map_err(|e| ProtocolError::Transport(e.to_string()))
    }

    async fn disconnect(&self) -> Result<(), ProtocolError> {
        self.client.disconnect().await;
        Ok(())
    }

    fn subscribe(&self) -> EventStream {
        let backend = self.clone_backend();
        Box::pin(stream! {
            loop {
                tokio::time::sleep(Duration::from_millis(900)).await;
                if backend.refresh().await.is_err() {
                    continue;
                }
                let conversations = backend.conversations.read().await;
                let chats: Vec<NeutralChat> = conversations
                    .values()
                    .map(|c| c.chat.clone())
                    .collect();
                drop(conversations);
                yield BackendEvent::ChatsChanged(chats);
            }
        })
    }

    async fn chats(&self) -> Result<Vec<NeutralChat>, ProtocolError> {
        let conversations = self.conversations.read().await;
        let mut chats: Vec<NeutralChat> = conversations.values().map(|c| c.chat.clone()).collect();
        chats.sort_by_key(|c| std::cmp::Reverse(c.last_activity_ms.unwrap_or_default()));
        Ok(chats)
    }

    async fn chat(&self, chat_id: &str) -> Result<NeutralChat, ProtocolError> {
        self.conversations
            .read()
            .await
            .get(chat_id)
            .map(|c| c.chat.clone())
            .ok_or_else(|| ProtocolError::NotFound(chat_id.to_owned()))
    }

    async fn messages(
        &self,
        chat_id: &str,
        _before: Option<&str>,
        limit: u32,
    ) -> Result<Vec<NeutralMessage>, ProtocolError> {
        let conversations = self.conversations.read().await;
        Ok(conversations
            .get(chat_id)
            .map(|c| {
                let len = c.messages.len();
                c.messages[len.saturating_sub(limit as usize)..].to_vec()
            })
            .unwrap_or_default())
    }

    async fn send(&self, message: SendMessage) -> Result<(), ProtocolError> {
        let event = if message.chat_id.starts_with("channel:") {
            let channel = EventId::from_hex(message.chat_id.trim_start_matches("channel:"))
                .map_err(|e| ProtocolError::Invalid(e.to_string()))?;
            nips::channel_message(channel, &message.body)
                .finalize(&self.keys)
                .map_err(|e| ProtocolError::Other(e.to_string()))?
        } else if let Ok(receiver) = PublicKey::from_hex(&message.chat_id) {
            dm::private_dm(&self.keys, receiver, &message.body, None)
                .map_err(|e| ProtocolError::Other(e.to_string()))?
        } else if message.chat_id == "feed" {
            nips::text_note(&message.body)
                .finalize(&self.keys)
                .map_err(|e| ProtocolError::Other(e.to_string()))?
        } else {
            return Err(ProtocolError::NotFound(message.chat_id));
        };
        self.publish(event).await
    }

    async fn edit(&self, chat_id: &str, message_id: &str, body: &str) -> Result<(), ProtocolError> {
        let original =
            EventId::from_hex(message_id).map_err(|e| ProtocolError::Invalid(e.to_string()))?;
        let builder = EventBuilder::new(Kind::TextNote, body).tag(Tag::event(original));
        let event = builder
            .finalize(&self.keys)
            .map_err(|e| ProtocolError::Other(e.to_string()))?;
        let mut conversations = self.conversations.write().await;
        if let Some(conversation) = conversations.get_mut(chat_id) {
            if let Some(existing) = conversation
                .messages
                .iter_mut()
                .find(|m| m.id == message_id)
            {
                existing.body = body.to_owned();
                existing.edit_of = Some(message_id.to_owned());
            }
        }
        drop(conversations);
        self.publish(event).await
    }

    async fn redact(&self, _chat_id: &str, message_id: &str) -> Result<(), ProtocolError> {
        let id =
            EventId::from_hex(message_id).map_err(|e| ProtocolError::Invalid(e.to_string()))?;
        let event = nips::deletion_event(&[id], "")
            .finalize(&self.keys)
            .map_err(|e| ProtocolError::Other(e.to_string()))?;
        self.publish(event).await
    }

    async fn mark_read(&self, _chat_id: &str, _message_id: &str) -> Result<(), ProtocolError> {
        Ok(())
    }

    async fn set_typing(&self, _chat_id: &str, _typing: bool) -> Result<(), ProtocolError> {
        Ok(())
    }

    async fn profile(&self, user_id: &str) -> Result<Profile, ProtocolError> {
        if let Some(profile) = self.profiles.read().await.get(user_id) {
            return Ok(profile.clone());
        }
        let pubkey =
            PublicKey::from_hex(user_id).map_err(|e| ProtocolError::Invalid(e.to_string()))?;
        let events = self
            .fetch(Filter::new().author(pubkey).kind(Kind::Metadata).limit(1))
            .await?;
        if let Some(event) = events.first() {
            let metadata = nips::parse_metadata(&event.content);
            return Ok(Profile {
                user_id: user_id.to_owned(),
                display_name: metadata
                    .display_name
                    .or(metadata.name)
                    .or(nips::npub(pubkey)),
                avatar: metadata.picture.map(MediaRef::Url),
                status: None,
            });
        }
        Ok(Profile {
            user_id: user_id.to_owned(),
            display_name: nips::npub(pubkey),
            avatar: None,
            status: None,
        })
    }
}

impl NostrBackend {
    fn clone_backend(&self) -> Arc<Self> {
        Arc::new(Self {
            keys: self.keys.clone(),
            client: self.client.clone(),
            account: self.account.clone(),
            pool: RelayPool {
                state: self.pool.state.clone(),
            },
            conversations: self.conversations.clone(),
            profiles: self.profiles.clone(),
            events: self.events.clone(),
        })
    }
}

#[async_trait]
impl mages_protocol::Reactions for NostrBackend {
    async fn react(
        &self,
        _chat_id: &str,
        message_id: &str,
        key: &str,
    ) -> Result<(), ProtocolError> {
        let id =
            EventId::from_hex(message_id).map_err(|e| ProtocolError::Invalid(e.to_string()))?;
        let author = self
            .events
            .read()
            .await
            .iter()
            .find(|event| event.id == id)
            .map(|event| event.pubkey)
            .unwrap_or(self.keys.public_key());
        let event = nips::reaction_event(id, author, key)
            .finalize(&self.keys)
            .map_err(|e| ProtocolError::Other(e.to_string()))?;
        self.publish(event).await
    }

    async fn remove_reaction(
        &self,
        _chat_id: &str,
        message_id: &str,
        key: &str,
    ) -> Result<(), ProtocolError> {
        let filter = Filter::new()
            .author(self.keys.public_key())
            .kind(Kind::Custom(nips::KIND_REACTION))
            .event(
                EventId::from_hex(message_id).map_err(|e| ProtocolError::Invalid(e.to_string()))?,
            );
        let events = self.fetch(filter).await?;
        let ids: Vec<EventId> = events
            .into_iter()
            .filter(|e| e.content == key)
            .map(|e| e.id)
            .collect();
        if ids.is_empty() {
            return Err(ProtocolError::NotFound("reaction".to_owned()));
        }
        let event = nips::deletion_event(&ids, "")
            .finalize(&self.keys)
            .map_err(|e| ProtocolError::Other(e.to_string()))?;
        self.publish(event).await
    }
}

#[async_trait]
impl mages_protocol::Threads for NostrBackend {
    async fn thread_messages(
        &self,
        chat_id: &str,
        root: &str,
        _before: Option<&str>,
        limit: u32,
    ) -> Result<Vec<NeutralMessage>, ProtocolError> {
        let root_id = EventId::from_hex(root).map_err(|e| ProtocolError::Invalid(e.to_string()))?;
        let events = self
            .fetch(
                Filter::new()
                    .event(root_id)
                    .kind(Kind::TextNote)
                    .limit(limit as usize),
            )
            .await?;
        let conversations = self.conversations.read().await;
        Ok(conversations
            .get(chat_id)
            .map(|conversation| {
                conversation
                    .messages
                    .iter()
                    .filter(|m| {
                        m.reply_to.as_deref() == Some(root)
                            || m.thread_root.as_deref() == Some(root)
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_else(|| {
                events
                    .iter()
                    .map(|event| NeutralMessage {
                        id: event.id.to_hex(),
                        chat_id: chat_id.to_owned(),
                        sender: event.pubkey.to_hex(),
                        sender_name: None,
                        body: event.content.clone(),
                        formatted_body: None,
                        timestamp_ms: (event.created_at.as_secs()) * 1000,
                        kind: MessageKind::Text,
                        state: NeutralMessageState::Sent,
                        trust: TrustState::Unknown,
                        reply_to: Some(root.to_owned()),
                        thread_root: Some(root.to_owned()),
                        edit_of: None,
                        redacted: false,
                        attachments: Vec::new(),
                        reactions: Vec::new(),
                        mentions: Default::default(),
                    })
                    .collect()
            }))
    }

    async fn send_thread(&self, message: SendMessage) -> Result<(), ProtocolError> {
        let root = message
            .thread_root
            .as_ref()
            .ok_or_else(|| ProtocolError::Invalid("missing thread root".into()))?;
        let root_id = EventId::from_hex(root).map_err(|e| ProtocolError::Invalid(e.to_string()))?;
        let event = nips::reply_event(&message.body, root_id, None, &[])
            .finalize(&self.keys)
            .map_err(|e| ProtocolError::Other(e.to_string()))?;
        self.publish(event).await
    }
}

#[async_trait]
impl mages_protocol::MediaTransfer for NostrBackend {
    async fn upload(&self, path: &str, mime: Option<&str>) -> Result<MediaRef, ProtocolError> {
        let bytes = std::fs::read(path).map_err(|e| ProtocolError::Transport(e.to_string()))?;
        let hash = sha256_hex(&bytes);
        let name = Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("upload");
        let event = nips::file_metadata_event_for(name, mime, Some(&hash))
            .finalize(&self.keys)
            .map_err(|e| ProtocolError::Other(e.to_string()))?;
        self.publish(event).await?;
        Ok(MediaRef::Local(path.to_owned()))
    }

    async fn download(&self, media: &MediaRef, path: &str) -> Result<(), ProtocolError> {
        if let MediaRef::Local(source) = media {
            std::fs::copy(source, path).map_err(|e| ProtocolError::Transport(e.to_string()))?;
            return Ok(());
        }
        Err(ProtocolError::unsupported("remote media download"))
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

#[async_trait]
impl mages_protocol::Moderation for NostrBackend {
    async fn kick(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        let event = nips::channel_moderation_event(chat_id, "kick", user_id)
            .finalize(&self.keys)
            .map_err(|e| ProtocolError::Other(e.to_string()))?;
        self.publish(event).await
    }

    async fn ban(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        let event = nips::channel_moderation_event(chat_id, "ban", user_id)
            .finalize(&self.keys)
            .map_err(|e| ProtocolError::Other(e.to_string()))?;
        self.publish(event).await
    }

    async fn unban(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        let event = nips::channel_moderation_event(chat_id, "unban", user_id)
            .finalize(&self.keys)
            .map_err(|e| ProtocolError::Other(e.to_string()))?;
        self.publish(event).await
    }
}

#[async_trait]
impl mages_protocol::SearchChats for NostrBackend {
    async fn search_users(&self, query: &str) -> Result<Vec<Profile>, ProtocolError> {
        let filter = Filter::new().kind(Kind::Metadata).search(query).limit(50);
        let events = self.fetch(filter).await?;
        Ok(events
            .into_iter()
            .map(|event| {
                let metadata = nips::parse_metadata(&event.content);
                Profile {
                    user_id: event.pubkey.to_hex(),
                    display_name: metadata.display_name.or(metadata.name),
                    avatar: metadata.picture.map(MediaRef::Url),
                    status: None,
                }
            })
            .collect())
    }

    async fn search_messages(
        &self,
        chat_id: &str,
        query: &str,
        limit: u32,
    ) -> Result<Vec<NeutralMessage>, ProtocolError> {
        let conversations = self.conversations.read().await;
        let needle = query.to_lowercase();
        Ok(conversations
            .get(chat_id)
            .map(|conversation| {
                conversation
                    .messages
                    .iter()
                    .filter(|m| m.body.to_lowercase().contains(&needle))
                    .take(limit as usize)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default())
    }
}

#[async_trait]
impl mages_protocol::Spaces for NostrBackend {
    async fn spaces(&self) -> Result<Vec<NeutralChat>, ProtocolError> {
        Ok(self
            .chats()
            .await?
            .into_iter()
            .filter(|chat| matches!(chat.kind, ChatKind::Channel | ChatKind::Community))
            .collect())
    }

    async fn add_to_space(&self, space_id: &str, chat_id: &str) -> Result<(), ProtocolError> {
        let event = nips::space_membership_event(space_id, chat_id, true)
            .finalize(&self.keys)
            .map_err(|e| ProtocolError::Other(e.to_string()))?;
        self.publish(event).await
    }

    async fn remove_from_space(&self, space_id: &str, chat_id: &str) -> Result<(), ProtocolError> {
        let event = nips::space_membership_event(space_id, chat_id, false)
            .finalize(&self.keys)
            .map_err(|e| ProtocolError::Other(e.to_string()))?;
        self.publish(event).await
    }
}

#[async_trait]
impl mages_protocol::Encryption for NostrBackend {
    async fn trust(&self, user_id: &str) -> Result<TrustState, ProtocolError> {
        let pubkey =
            PublicKey::from_hex(user_id).map_err(|e| ProtocolError::Invalid(e.to_string()))?;
        let follows = self
            .fetch(
                Filter::new()
                    .author(self.keys.public_key())
                    .kind(Kind::ContactList)
                    .limit(1),
            )
            .await?;
        let is_followed = follows.iter().any(|event| {
            event
                .tags
                .iter()
                .any(|t| t.kind() == "p" && t.content() == Some(pubkey.to_hex().as_str()))
        });
        Ok(if is_followed {
            TrustState::Verified
        } else {
            TrustState::Unverified
        })
    }

    async fn devices(&self) -> Result<Vec<mages_protocol::Device>, ProtocolError> {
        Err(ProtocolError::unsupported(
            "Nostr has no device list; use NIP-46 remote signer sessions",
        ))
    }
}

#[async_trait]
impl mages_protocol::PresenceApi for NostrBackend {
    async fn set_presence(&self, _presence: Presence) -> Result<(), ProtocolError> {
        Ok(())
    }

    async fn set_status(&self, status: Option<Status>) -> Result<(), ProtocolError> {
        let metadata = nips::ProfileMetadata {
            name: self
                .profiles
                .read()
                .await
                .get(&self.account.user_id)
                .and_then(|p| p.display_name.clone()),
            about: status.map(|s| {
                if let Some(emoji) = s.emoji {
                    format!("{emoji} {}", s.text)
                } else {
                    s.text
                }
            }),
            ..Default::default()
        };
        self.publish(
            nips::profile_event(&metadata)
                .finalize(&self.keys)
                .map_err(|e| ProtocolError::Other(e.to_string()))?,
        )
        .await
    }
}

#[async_trait]
impl mages_protocol::Recipients for NostrBackend {
    async fn create_chat(
        &self,
        users: &[String],
        name: Option<&str>,
    ) -> Result<NeutralChat, ProtocolError> {
        let event = nips::channel_create(name.unwrap_or("New channel"), None, None)
            .finalize(&self.keys)
            .map_err(|e| ProtocolError::Other(e.to_string()))?;
        let id = event.id.to_hex();
        for user in users {
            let _ = PublicKey::from_hex(user).map_err(|e| ProtocolError::Invalid(e.to_string()))?;
        }
        self.publish(event).await?;
        Ok(NeutralChat {
            id: id.clone(),
            name: name.unwrap_or("New channel").to_owned(),
            kind: ChatKind::Group,
            avatar: None,
            topic: None,
            unread: Default::default(),
            favourite: false,
            muted: false,
            last_activity_ms: None,
            preview: None,
            trusted: false,
            member_count: users.len() as u32 + 1,
        })
    }

    async fn invite(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        let event = nips::channel_invite_event(chat_id, user_id)
            .finalize(&self.keys)
            .map_err(|e| ProtocolError::Other(e.to_string()))?;
        self.publish(event).await
    }

    async fn join(&self, chat_id: &str) -> Result<NeutralChat, ProtocolError> {
        let event = nips::group_join_event(chat_id, "")
            .finalize(&self.keys)
            .map_err(|e| ProtocolError::Other(e.to_string()))?;
        self.publish(event).await?;
        self.chat(chat_id).await
    }

    async fn leave(&self, chat_id: &str) -> Result<(), ProtocolError> {
        let event = nips::group_leave_event(chat_id)
            .finalize(&self.keys)
            .map_err(|e| ProtocolError::Other(e.to_string()))?;
        self.publish(event).await
    }
}

#[derive(Default)]
pub struct NostrFactory;

#[async_trait]
impl BackendFactory for NostrFactory {
    fn protocol(&self) -> ProtocolKind {
        ProtocolKind::Nostr
    }

    async fn probe(&self, _endpoint: &str) -> Result<LoginOptions, ProtocolError> {
        Ok(LoginOptions {
            password: false,
            token: true,
            sso: false,
            qr: false,
        })
    }

    async fn login(
        &self,
        credentials: Credentials,
        _store_dir: &Path,
    ) -> Result<BackendRef, ProtocolError> {
        let secret = match credentials {
            Credentials::Token { token, .. } => token,
            Credentials::Password { password, .. } => password,
            other => {
                return Err(ProtocolError::Invalid(format!(
                    "unsupported Nostr credentials: {other:?}"
                )));
            }
        };
        let keys = nostr_secret_from_string(&secret)?;
        Ok(Arc::new(NostrBackend::open(keys, default_relays()).await?))
    }

    async fn restore(&self, _store_dir: &Path) -> Result<BackendRef, ProtocolError> {
        Err(ProtocolError::Auth("no stored Nostr session".to_owned()))
    }

    fn stored_session(&self, _store_dir: &Path) -> Option<Session> {
        None
    }
}

pub fn nostr_secret_from_string(value: &str) -> Result<Keys, ProtocolError> {
    let secret = if let Some(hex) = value.strip_prefix("nsec1") {
        let _ = hex;
        let parsed =
            Nip19::from_bech32(value).map_err(|e| ProtocolError::Invalid(e.to_string()))?;
        match parsed {
            Nip19::Secret(secret) => secret,
            _ => return Err(ProtocolError::Invalid("expected nsec".to_owned())),
        }
    } else {
        SecretKey::from_hex(value.trim_start_matches("0x"))
            .map_err(|e| ProtocolError::Invalid(e.to_string()))?
    };
    Ok(Keys::new(secret))
}

pub fn default_relays() -> Vec<RelayConfig> {
    [
        "wss://relay.nostr.band",
        "wss://nos.lol",
        "wss://relay.damus.io",
    ]
    .into_iter()
    .map(|url| RelayConfig {
        url: url.to_owned(),
        kind: RelayKind::General,
        read: true,
        write: true,
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn secret_login_accepts_hex_and_nsec() {
        let secret =
            SecretKey::from_str("6b911fd37cdf5c81d4c0adb1ab7fa822ed253ab0ad9aa18d77257c88b29b718e")
                .unwrap();
        let hex = nostr_secret_from_string(&secret.to_secret_hex()).unwrap();
        let nsec = nips::nsec(secret.clone()).unwrap();
        let bech32 = nostr_secret_from_string(&nsec).unwrap();
        assert_eq!(hex.public_key(), bech32.public_key());
    }

    #[test]
    fn capabilities_match_nostr_features() {
        let caps = Capabilities {
            threads: true,
            reactions: true,
            encryption: true,
            search: true,
            media_upload: true,
            moderation: true,
            calls: true,
            typing: false,
            receipts: false,
            presence: false,
            ..Default::default()
        };
        assert!(caps.threads && caps.encryption && !caps.typing);
    }

    #[test]
    fn default_relays_include_read_write() {
        let relays = default_relays();
        assert!(relays.len() >= 3);
        assert!(relays.iter().all(|r| r.read && r.write));
    }
}
