#![recursion_limit = "256"]

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_stream::stream;
use async_trait::async_trait;
use sages_core::{
    AttachmentInfo, CoreClient, DirectoryUser, EventType as CoreEventType, FfiError,
    FfiRoomNotificationMode, MessageEvent, OpenAccount, PasswordLoginKind, SendAttachmentRequest,
    SendState, StoredSession,
};
use sages_protocol::{
    Account, Attachment, AttachmentKind, BackendEvent, BackendFactory, BackendRef, Capabilities,
    Chat as NeutralChat, ChatBackend, ChatKind, Credentials, EventStream, LoginOptions, MediaRef,
    Mentions, Message as NeutralMessage, MessageKind, MessageState as NeutralMessageState,
    Presence, Profile, ProtocolError, ProtocolKind, Reaction as NeutralReaction, SendMessage,
    Session, Status, TimelineDiff, TrustState, impl_backend_any,
};
use tokio::sync::Mutex;

fn map_error(error: FfiError) -> ProtocolError {
    ProtocolError::Transport(error.to_string())
}

fn attachment_kind(kind: sages_core::AttachmentKind) -> AttachmentKind {
    match kind {
        sages_core::AttachmentKind::Image => AttachmentKind::Image,
        sages_core::AttachmentKind::Video => AttachmentKind::Video,
        sages_core::AttachmentKind::Audio => AttachmentKind::Audio,
        sages_core::AttachmentKind::File => AttachmentKind::File,
    }
}

fn message_state(event: &MessageEvent) -> NeutralMessageState {
    if event.is_redacted {
        return NeutralMessageState::Sent;
    }
    match event.send_state {
        Some(SendState::Enqueued) | Some(SendState::Sending) | Some(SendState::Retrying) => {
            NeutralMessageState::Sending
        }
        Some(SendState::Failed) => NeutralMessageState::Failed(
            event
                .send_failure
                .as_ref()
                .map(|failure| format!("{failure:?}"))
                .unwrap_or_default(),
        ),
        _ => NeutralMessageState::Sent,
    }
}

fn message_kind(event: &MessageEvent) -> MessageKind {
    if event.is_redacted {
        return MessageKind::Notice;
    }
    match event.event_type {
        CoreEventType::Message => MessageKind::Text,
        CoreEventType::Emote => MessageKind::Emote,
        CoreEventType::Poll => MessageKind::Poll,
        CoreEventType::CallInvite | CoreEventType::CallNotification => MessageKind::Call,
        CoreEventType::Location | CoreEventType::LiveLocation => MessageKind::Location,
        CoreEventType::Sticker => MessageKind::Other("sticker".to_owned()),
        CoreEventType::MembershipChange
        | CoreEventType::ProfileChange
        | CoreEventType::RoomName
        | CoreEventType::RoomTopic
        | CoreEventType::RoomAvatar
        | CoreEventType::RoomEncryption
        | CoreEventType::RoomPinnedEvents
        | CoreEventType::RoomPowerLevels
        | CoreEventType::RoomCanonicalAlias
        | CoreEventType::OtherState => MessageKind::StateChange,
        _ => MessageKind::System,
    }
}

fn neutral_attachment(info: &AttachmentInfo) -> Attachment {
    let media = match info.encrypted {
        Some(ref encrypted) => MediaRef::Encrypted {
            url: info.mxc_uri.clone(),
            metadata: serde_json::Value::String(encrypted.json.clone()),
        },
        None => MediaRef::Url(info.mxc_uri.clone()),
    };
    Attachment {
        media,
        kind: attachment_kind(info.kind),
        mime: info.mime.clone(),
        name: info.file_name.clone(),
        size: info.size_bytes,
        width: info.width,
        height: info.height,
        duration_ms: info.duration_ms,
        thumbnail: info
            .thumbnail_mxc_uri
            .as_ref()
            .map(|uri| MediaRef::Url(uri.clone())),
    }
}

fn neutral_message(event: &MessageEvent) -> NeutralMessage {
    NeutralMessage {
        id: event.event_id.clone(),
        chat_id: event.room_id.clone(),
        sender: event.sender.clone(),
        sender_name: event.sender_display_name.clone(),
        body: event.body.clone(),
        formatted_body: event.formatted_body.clone(),
        timestamp_ms: event.timestamp_ms,
        kind: message_kind(event),
        state: message_state(event),
        trust: if event.shield.is_some() {
            TrustState::Unverified
        } else {
            TrustState::Unknown
        },
        reply_to: event.reply_to_event_id.clone(),
        thread_root: event.thread_root_event_id.clone(),
        edit_of: if event.is_edited {
            Some(event.event_id.clone())
        } else {
            None
        },
        redacted: event.is_redacted,
        attachments: event
            .attachment
            .as_ref()
            .map(neutral_attachment)
            .into_iter()
            .collect(),
        reactions: event
            .reactions
            .iter()
            .map(|reaction| NeutralReaction {
                key: reaction.key.clone(),
                senders: reaction.user_ids.clone(),
            })
            .collect(),
        mentions: Mentions {
            users: event.mentioned_user_ids.clone(),
            room: event.mentions_room,
        },
    }
}

pub struct MatrixBackend {
    core: Arc<CoreClient>,
    account: Account,
    store_dir: std::path::PathBuf,
}

impl MatrixBackend {
    pub fn new(opened: OpenAccount) -> Self {
        let core = opened.core;
        let account = Account {
            id: core.user_id_str(),
            user_id: core.user_id_str(),
            display_name: core.whoami(),
            avatar: None,
            endpoint: core.sdk.homeserver().to_string(),
            protocol: ProtocolKind::Matrix,
        };
        Self {
            core,
            account,
            store_dir: opened.store_dir,
        }
    }

    pub async fn open(
        homeserver: &str,
        store_dir: &Path,
        account_id: Option<&str>,
    ) -> Result<Self, ProtocolError> {
        let opened = sages_core::open_account(
            homeserver,
            &store_dir.to_string_lossy(),
            account_id,
            None,
            None,
        )
        .await
        .map_err(map_error)?;
        Ok(Self::new(opened))
    }

    pub fn core(&self) -> &Arc<CoreClient> {
        &self.core
    }

    pub fn store_dir(&self) -> &Path {
        &self.store_dir
    }

    async fn neutral_chat(&self, room_id: &str) -> Result<NeutralChat, ProtocolError> {
        let profile = self
            .core
            .room_profile(room_id.to_owned())
            .await
            .map_err(map_error)?
            .ok_or_else(|| ProtocolError::NotFound(format!("room {room_id}")))?;
        let unread = self
            .core
            .room_unread_stats(room_id.to_owned())
            .await
            .map_err(map_error)?
            .unwrap_or(sages_core::UnreadStats {
                messages: 0,
                notifications: 0,
                mentions: 0,
            });
        let tags = self
            .core
            .room_tags(room_id.to_owned())
            .await
            .map_err(map_error)?;
        let muted = matches!(
            self.core
                .room_notification_mode(room_id.to_owned())
                .await
                .map_err(map_error)?,
            Some(FfiRoomNotificationMode::Mute)
        );
        let latest = self.core.recent_events(room_id.to_owned(), 1).await;
        let preview = latest.first().map(|event| sages_protocol::MessagePreview {
            sender: event.sender.clone(),
            body: event.body.clone(),
            timestamp_ms: event.timestamp_ms,
            encrypted: profile.is_encrypted,
        });
        let is_space = self
            .core
            .is_space(room_id.to_owned())
            .await
            .map_err(map_error)?;
        let kind = if is_space {
            ChatKind::Space
        } else if profile.is_dm {
            ChatKind::Direct
        } else {
            ChatKind::Group
        };
        Ok(NeutralChat {
            id: room_id.to_owned(),
            name: profile.name,
            kind,
            avatar: profile.avatar_url.map(MediaRef::Url),
            topic: profile.topic,
            unread: sages_protocol::UnreadCounts {
                messages: unread.messages,
                mentions: unread.mentions,
            },
            favourite: tags.as_ref().is_some_and(|tags| tags.is_favourite),
            muted,
            last_activity_ms: preview.as_ref().map(|preview| preview.timestamp_ms),
            preview,
            trusted: profile.is_encrypted,
            member_count: profile.member_count as u32,
        })
    }
}

#[async_trait]
impl ChatBackend for MatrixBackend {
    impl_backend_any!(MatrixBackend);

    fn protocol(&self) -> ProtocolKind {
        ProtocolKind::Matrix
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
            typing: true,
            receipts: true,
            presence: true,
            encryption: true,
            spaces: true,
            search: true,
            media_upload: true,
            polls: true,
            moderation: true,
            calls: true,
            location: true,
        }
    }

    async fn connect(&self) -> Result<(), ProtocolError> {
        self.core.ensure_sync_active().await;
        Ok(())
    }

    async fn disconnect(&self) -> Result<(), ProtocolError> {
        *self
            .core
            .sync_service
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = None;
        Ok(())
    }

    fn subscribe(&self) -> EventStream {
        let core = self.core.clone();
        let account = self.account.clone();
        let backend = Self {
            core: core.clone(),
            account: account.clone(),
            store_dir: self.store_dir.clone(),
        };
        Box::pin(stream! {
            let mut rooms: HashSet<String> = HashSet::new();
            let mut events: HashMap<String, HashSet<String>> = HashMap::new();
            let mut signatures: HashMap<String, String> = HashMap::new();
            let mut connected = false;
            let mut first_tick = true;
            loop {
                if first_tick {
                    first_tick = false;
                } else {
                    sages_core::task_spawn::sleep_ms(300).await;
                }
                let now_connected = core.is_logged_in();
                if now_connected != connected {
                    connected = now_connected;
                    yield if connected {
                        BackendEvent::Connected(account.clone())
                    } else {
                        BackendEvent::Disconnected { reason: None }
                    };
                }
                if !connected {
                    continue;
                }
                let summaries = core.rooms().await;
                let current: HashSet<String> = summaries.iter().map(|room| room.id.clone()).collect();
                if current != rooms {
                    rooms = current;
                    events.retain(|room_id, _| rooms.contains(room_id));
                    signatures.retain(|event_id, _| {
                        events.values().any(|seen| seen.contains(event_id))
                    });
                    let mut chats = Vec::with_capacity(rooms.len());
                    for room_id in &rooms {
                        if let Ok(chat) = backend.neutral_chat(room_id).await {
                            chats.push(chat);
                        }
                    }
                    yield BackendEvent::ChatsChanged(chats);
                }
                for room_id in &rooms {
                    let latest = core.recent_events(room_id.clone(), 20).await;
                    let seen = events.entry(room_id.clone()).or_default();
                    let mut fresh = Vec::new();
                    for event in &latest {
                        let signature = format!(
                            "{}|{}|{}|{:?}|{:?}",
                            event.body,
                            event.is_edited,
                            event.is_redacted,
                            event.formatted_body,
                            event.send_state,
                        );
                        if !event.is_redacted && seen.insert(event.event_id.clone()) {
                            signatures.insert(event.event_id.clone(), signature);
                            fresh.push(neutral_message(event));
                        } else if seen.contains(&event.event_id)
                            && signatures.get(&event.event_id) != Some(&signature)
                        {
                            signatures.insert(event.event_id.clone(), signature);
                            yield BackendEvent::Timeline {
                                chat_id: room_id.clone(),
                                diff: TimelineDiff::Update(neutral_message(event)),
                            };
                        }
                    }
                    if !fresh.is_empty() {
                        fresh.sort_by_key(|message| message.timestamp_ms);
                        yield BackendEvent::Timeline {
                            chat_id: room_id.clone(),
                            diff: TimelineDiff::Append(fresh),
                        };
                    }
                }
            }
        })
    }

    async fn chats(&self) -> Result<Vec<NeutralChat>, ProtocolError> {
        let mut chats = Vec::new();
        for room in self.core.rooms().await {
            chats.push(self.neutral_chat(&room.id).await?);
        }
        Ok(chats)
    }

    async fn chat(&self, chat_id: &str) -> Result<NeutralChat, ProtocolError> {
        self.neutral_chat(chat_id).await
    }

    async fn messages(
        &self,
        chat_id: &str,
        before: Option<&str>,
        limit: u32,
    ) -> Result<Vec<NeutralMessage>, ProtocolError> {
        let before_timestamp = match before {
            Some(id) => self
                .core
                .event_details(chat_id.to_owned(), id.to_owned())
                .await
                .map_err(map_error)?
                .map(|event| event.timestamp_ms),
            None => None,
        };
        let mut events = self
            .core
            .recent_events(chat_id.to_owned(), limit.saturating_add(64))
            .await;
        if before.is_some() && before_timestamp.is_none() {
            return Ok(Vec::new());
        }
        if let Some(timestamp) = before_timestamp {
            events.retain(|event| event.timestamp_ms < timestamp);
        }
        events.sort_by_key(|event| event.timestamp_ms);
        let skip = events.len().saturating_sub(limit as usize);
        Ok(events
            .into_iter()
            .skip(skip)
            .map(|event| neutral_message(&event))
            .collect())
    }

    async fn send(&self, message: SendMessage) -> Result<(), ProtocolError> {
        if !message.attachments.is_empty() {
            let mut first = true;
            for attachment in message.attachments {
                let MediaRef::Local(path) = attachment.media else {
                    return Err(ProtocolError::unsupported("remote media attachment"));
                };
                let caption = first.then(|| message.body.clone());
                let formatted = first.then(|| message.formatted_body.clone()).flatten();
                first = false;
                self.core
                    .send_attachment_from_path(
                        SendAttachmentRequest {
                            room_id: message.chat_id.clone(),
                            path,
                            mime: attachment
                                .mime
                                .unwrap_or_else(|| "application/octet-stream".to_owned()),
                            filename: attachment.name,
                            caption,
                            formatted_caption: formatted,
                            reply_to_event_id: message.reply_to.clone(),
                            voice_duration_ms: attachment.duration_ms,
                            voice_waveform: None,
                            is_voice: None,
                            txn_id: Some(message.txn_id.clone()),
                        },
                        None,
                    )
                    .await
                    .map_err(map_error)?;
            }
            return Ok(());
        }
        if let Some(root) = message.thread_root {
            return self
                .core
                .send_thread_text(
                    message.chat_id,
                    root,
                    message.body,
                    message.reply_to,
                    None,
                    message.formatted_body,
                )
                .await
                .map_err(map_error);
        }
        match message.reply_to {
            Some(reply) => self
                .core
                .reply(message.chat_id, reply, message.body, message.formatted_body)
                .await
                .map_err(map_error),
            None => self
                .core
                .send_message(message.chat_id, message.body, message.formatted_body)
                .await
                .map_err(map_error),
        }
    }

    async fn edit(&self, chat_id: &str, message_id: &str, body: &str) -> Result<(), ProtocolError> {
        self.core
            .edit(
                chat_id.to_owned(),
                message_id.to_owned(),
                body.to_owned(),
                None,
                false,
            )
            .await
            .map_err(map_error)
    }

    async fn redact(&self, chat_id: &str, message_id: &str) -> Result<(), ProtocolError> {
        self.core
            .redact(chat_id.to_owned(), message_id.to_owned(), None)
            .await
            .map_err(map_error)
    }

    async fn mark_read(&self, chat_id: &str, message_id: &str) -> Result<(), ProtocolError> {
        self.core
            .mark_read_at(chat_id.to_owned(), message_id.to_owned(), true)
            .await
            .map_err(map_error)
    }

    async fn set_typing(&self, chat_id: &str, typing: bool) -> Result<(), ProtocolError> {
        self.core
            .set_typing(chat_id.to_owned(), typing)
            .await
            .map_err(map_error)
    }

    async fn profile(&self, user_id: &str) -> Result<Profile, ProtocolError> {
        let user: DirectoryUser = self
            .core
            .get_user_profile(user_id.to_owned())
            .await
            .map_err(map_error)?;
        Ok(Profile {
            user_id: user.user_id,
            display_name: user.display_name,
            avatar: user.avatar_url.map(MediaRef::Url),
            status: Some(Status {
                emoji: None,
                text: String::new(),
            }),
        })
    }

    fn as_reactions(&self) -> Option<&dyn sages_protocol::Reactions> {
        Some(self)
    }

    fn as_media_transfer(&self) -> Option<&dyn sages_protocol::MediaTransfer> {
        Some(self)
    }

    fn as_moderation(&self) -> Option<&dyn sages_protocol::Moderation> {
        Some(self)
    }

    fn as_search_chats(&self) -> Option<&dyn sages_protocol::SearchChats> {
        Some(self)
    }

    fn as_spaces(&self) -> Option<&dyn sages_protocol::Spaces> {
        Some(self)
    }

    fn as_encryption(&self) -> Option<&dyn sages_protocol::Encryption> {
        Some(self)
    }

    fn as_presence_api(&self) -> Option<&dyn sages_protocol::PresenceApi> {
        Some(self)
    }

    fn as_recipients(&self) -> Option<&dyn sages_protocol::Recipients> {
        Some(self)
    }

    fn as_threads(&self) -> Option<&dyn sages_protocol::Threads> {
        Some(self)
    }
}

#[async_trait]
impl sages_protocol::Reactions for MatrixBackend {
    async fn react(&self, chat_id: &str, message_id: &str, key: &str) -> Result<(), ProtocolError> {
        self.core
            .react(
                chat_id.to_owned(),
                message_id.to_owned(),
                key.to_owned(),
                None,
                None,
            )
            .await
            .map_err(map_error)
    }

    async fn remove_reaction(
        &self,
        chat_id: &str,
        message_id: &str,
        key: &str,
    ) -> Result<(), ProtocolError> {
        self.core
            .remove_reaction(chat_id.to_owned(), message_id.to_owned(), key.to_owned())
            .await
            .map_err(map_error)
    }
}

#[async_trait]
impl sages_protocol::Threads for MatrixBackend {
    async fn thread_messages(
        &self,
        chat_id: &str,
        root: &str,
        before: Option<&str>,
        limit: u32,
    ) -> Result<Vec<NeutralMessage>, ProtocolError> {
        let page = self
            .core
            .thread_replies(
                chat_id.to_owned(),
                root.to_owned(),
                before.map(str::to_owned),
                limit,
                false,
            )
            .await
            .map_err(map_error)?;
        Ok(page.messages.iter().map(neutral_message).collect())
    }

    async fn send_thread(&self, message: SendMessage) -> Result<(), ProtocolError> {
        let root = message
            .thread_root
            .ok_or_else(|| ProtocolError::Invalid("missing thread root".to_owned()))?;
        self.core
            .send_thread_text(
                message.chat_id,
                root,
                message.body,
                message.reply_to,
                None,
                message.formatted_body,
            )
            .await
            .map_err(map_error)
    }
}

#[async_trait]
impl sages_protocol::MediaTransfer for MatrixBackend {
    async fn upload(&self, path: &str, mime: Option<&str>) -> Result<MediaRef, ProtocolError> {
        let bytes = tokio::fs::read(path)
            .await
            .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        let uri = self
            .core
            .upload_bytes(bytes, mime.unwrap_or("application/octet-stream").to_owned())
            .await
            .map_err(map_error)?;
        Ok(MediaRef::Url(uri))
    }

    async fn download(&self, media: &MediaRef, path: &str) -> Result<(), ProtocolError> {
        let bytes = self
            .core
            .media_bytes(media.uri())
            .await
            .map_err(map_error)?;
        tokio::fs::write(path, bytes)
            .await
            .map_err(|error| ProtocolError::Transport(error.to_string()))
    }
}

#[async_trait]
impl sages_protocol::Moderation for MatrixBackend {
    async fn kick(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        self.core
            .kick_user(chat_id.to_owned(), user_id.to_owned(), None)
            .await
            .map_err(map_error)
    }

    async fn ban(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        self.core
            .ban_user(chat_id.to_owned(), user_id.to_owned(), None)
            .await
            .map_err(map_error)
    }

    async fn unban(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        self.core
            .unban_user(chat_id.to_owned(), user_id.to_owned(), None)
            .await
            .map_err(map_error)
    }
}

#[async_trait]
impl sages_protocol::SearchChats for MatrixBackend {
    async fn search_users(&self, query: &str) -> Result<Vec<Profile>, ProtocolError> {
        let users = self
            .core
            .search_users(query.to_owned(), 50)
            .await
            .map_err(map_error)?;
        Ok(users
            .into_iter()
            .map(|user| Profile {
                user_id: user.user_id,
                display_name: user.display_name,
                avatar: user.avatar_url.map(MediaRef::Url),
                status: Some(Status {
                    emoji: None,
                    text: String::new(),
                }),
            })
            .collect())
    }

    async fn search_messages(
        &self,
        chat_id: &str,
        query: &str,
        limit: u32,
    ) -> Result<Vec<NeutralMessage>, ProtocolError> {
        let page = self
            .core
            .search_room(chat_id.to_owned(), query.to_owned(), limit, None)
            .await
            .map_err(map_error)?;
        let mut messages = Vec::with_capacity(page.hits.len());
        for hit in page.hits {
            if let Some(event) = self
                .core
                .event_details(chat_id.to_owned(), hit.event_id.clone())
                .await
                .map_err(map_error)?
            {
                messages.push(neutral_message(&event));
            }
        }
        Ok(messages)
    }
}

#[async_trait]
impl sages_protocol::Spaces for MatrixBackend {
    async fn spaces(&self) -> Result<Vec<NeutralChat>, ProtocolError> {
        let mut spaces = Vec::new();
        for space in self.core.my_spaces().await {
            spaces.push(self.neutral_chat(&space.room_id).await?);
        }
        Ok(spaces)
    }

    async fn add_to_space(&self, space_id: &str, chat_id: &str) -> Result<(), ProtocolError> {
        self.core
            .space_add_child(space_id.to_owned(), chat_id.to_owned(), None, None)
            .await
            .map_err(map_error)
    }

    async fn remove_from_space(&self, space_id: &str, chat_id: &str) -> Result<(), ProtocolError> {
        self.core
            .space_remove_child(space_id.to_owned(), chat_id.to_owned())
            .await
            .map_err(map_error)
    }
}

#[async_trait]
impl sages_protocol::Encryption for MatrixBackend {
    async fn trust(&self, user_id: &str) -> Result<TrustState, ProtocolError> {
        Ok(if self.core.is_user_verified(user_id.to_owned()).await {
            TrustState::Verified
        } else {
            TrustState::Unverified
        })
    }

    async fn devices(&self) -> Result<Vec<sages_protocol::Device>, ProtocolError> {
        let devices = self.core.devices().await.map_err(map_error)?;
        Ok(devices
            .into_iter()
            .map(|device| sages_protocol::Device {
                id: device.device_id,
                name: Some(device.display_name),
                trusted: if device.verified {
                    TrustState::Verified
                } else {
                    TrustState::Unverified
                },
                current: device.is_own,
            })
            .collect())
    }
}

#[async_trait]
impl sages_protocol::PresenceApi for MatrixBackend {
    async fn set_presence(&self, presence: Presence) -> Result<(), ProtocolError> {
        let state = match presence {
            Presence::Online => sages_core::Presence::Online,
            Presence::Offline => sages_core::Presence::Offline,
            _ => sages_core::Presence::Unavailable,
        };
        self.core.set_presence(state, None).await.map_err(map_error)
    }

    async fn set_status(&self, status: Option<Status>) -> Result<(), ProtocolError> {
        match status {
            Some(status) => self
                .core
                .set_user_status(status.emoji.unwrap_or_default(), status.text)
                .await
                .map_err(map_error),
            None => self.core.clear_user_status().await.map_err(map_error),
        }
    }
}

#[async_trait]
impl sages_protocol::Recipients for MatrixBackend {
    async fn create_chat(
        &self,
        users: &[String],
        name: Option<&str>,
    ) -> Result<NeutralChat, ProtocolError> {
        let room_id = if users.len() == 1 {
            self.core
                .ensure_dm(users[0].clone())
                .await
                .map_err(map_error)?
        } else {
            self.core
                .create_room(name.map(str::to_owned), None, users.to_vec(), false, None)
                .await
                .map_err(map_error)?
        };
        self.chat(&room_id).await
    }

    async fn invite(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        self.core
            .invite_user(chat_id.to_owned(), user_id.to_owned())
            .await
            .map_err(map_error)
    }

    async fn join(&self, chat_id: &str) -> Result<NeutralChat, ProtocolError> {
        self.core
            .join_by_id_or_alias(chat_id.to_owned(), Vec::new())
            .await
            .map_err(map_error)?;
        self.chat(chat_id).await
    }

    async fn leave(&self, chat_id: &str) -> Result<(), ProtocolError> {
        let room_id = CoreClient::parse_rid(chat_id).map_err(map_error)?;
        self.core
            .sdk
            .get_room(&room_id)
            .ok_or_else(|| ProtocolError::NotFound(format!("room {chat_id}")))?
            .leave()
            .await
            .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        Ok(())
    }
}

pub struct MatrixFactory {
    endpoint: Mutex<String>,
}

impl Default for MatrixFactory {
    fn default() -> Self {
        Self {
            endpoint: Mutex::new(String::new()),
        }
    }
}

#[async_trait]
impl BackendFactory for MatrixFactory {
    fn protocol(&self) -> ProtocolKind {
        ProtocolKind::Matrix
    }

    async fn probe(&self, endpoint: &str) -> Result<LoginOptions, ProtocolError> {
        let dir = std::env::temp_dir().join("sages-matrix-probe");
        let details = sages_core::probe_homeserver(endpoint, &dir.to_string_lossy(), None).await;
        let details = match details {
            Ok(details) => details,
            Err(error) => {
                *self.endpoint.lock().await = String::new();
                return Err(map_error(error));
            }
        };
        *self.endpoint.lock().await = endpoint.to_owned();
        Ok(LoginOptions {
            password: details.supports_password,
            token: false,
            sso: false,
            qr: false,
        })
    }

    async fn login(
        &self,
        credentials: Credentials,
        store_dir: &Path,
    ) -> Result<BackendRef, ProtocolError> {
        let endpoint = self.endpoint.lock().await.clone();
        let homeserver = if endpoint.is_empty() {
            match &credentials {
                Credentials::Password { user, .. } | Credentials::Token { user, .. } => user
                    .rsplit_once(':')
                    .map(|(_, server)| format!("https://{server}"))
                    .ok_or_else(|| ProtocolError::Invalid("missing homeserver".to_owned()))?,
                Credentials::Sso { endpoint } => endpoint.clone(),
                Credentials::Qr { .. } => {
                    return Err(ProtocolError::unsupported("QR login"));
                }
            }
        } else {
            endpoint
        };
        let backend = MatrixBackend::open(&homeserver, store_dir, None).await?;
        match credentials {
            Credentials::Password { user, password } => {
                sages_core::password_login(
                    &backend.core,
                    PasswordLoginKind::Username,
                    &user,
                    None,
                    &password,
                    None,
                )
                .await
                .map_err(map_error)?;
            }
            Credentials::Token { .. } => {
                return Err(ProtocolError::unsupported("token login"));
            }
            Credentials::Sso { .. } | Credentials::Qr { .. } => {
                return Err(ProtocolError::unsupported("browser login"));
            }
        }
        sages_core::post_login_setup(&backend.core, &backend.store_dir).await;
        Ok(Arc::new(backend))
    }

    async fn restore(&self, store_dir: &Path) -> Result<BackendRef, ProtocolError> {
        let stored: StoredSession = sages_core::read_stored_session(store_dir)
            .ok_or_else(|| ProtocolError::NotFound("no stored Matrix session".to_owned()))?;
        let backend =
            MatrixBackend::open(&stored.homeserver, store_dir, Some(&stored.user_id)).await?;
        let outcome = sages_core::restore_session(&backend.core, &backend.store_dir).await;
        if let sages_core::RestoreOutcome::Invalidated { message } = outcome {
            return Err(ProtocolError::Auth(message));
        }
        Ok(Arc::new(backend))
    }

    fn stored_session(&self, store_dir: &Path) -> Option<Session> {
        let StoredSession {
            homeserver,
            user_id,
        } = sages_core::read_stored_session(store_dir)?;
        let _ = homeserver;
        Some(Session {
            protocol: ProtocolKind::Matrix,
            user_id,
            display_name: None,
        })
    }
}
