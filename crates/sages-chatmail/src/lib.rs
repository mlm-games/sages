use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_stream::stream;
use async_trait::async_trait;
use deltachat::accounts::Accounts;
use deltachat::chat::{self, Chat, ChatId, ChatItem, ChatVisibility, get_chat_contacts};
use deltachat::chatlist::Chatlist;
use deltachat::config::Config;
use deltachat::constants::Chattype;
use deltachat::contact::{Contact, ContactId, Origin};
use deltachat::context::Context;
use deltachat::message::{self, Message as CoreMessage, MessageState, MsgId, Viewtype};
use deltachat::reaction;
use deltachat::{EventEmitter, EventType};
use sages_protocol::{
    Account, Attachment, AttachmentKind, BackendEvent, BackendFactory, BackendRef, Capabilities,
    Chat as NeutralChat, ChatBackend, ChatKind, Credentials, EventStream, LoginOptions, MediaRef,
    MediaTransfer, Message as NeutralMessage, MessageKind, MessageState as NeutralMessageState,
    Profile, ProtocolError, ProtocolKind, Reaction as NeutralReaction, Recipients, SendMessage,
    Session, Status, TimelineDiff, TrustState, impl_backend_any,
};
use tokio::sync::RwLock;

fn map_error(error: anyhow::Error) -> ProtocolError {
    ProtocolError::Transport(format!("{error:#}"))
}

async fn lookup_contact(context: &Context, addr: &str) -> Result<ContactId, ProtocolError> {
    Contact::lookup_id_by_addr(context, addr, Origin::Unknown)
        .await
        .map_err(map_error)?
        .ok_or_else(|| ProtocolError::NotFound(format!("contact {addr}")))
}

fn parse_id(id: &str) -> Result<u32, ProtocolError> {
    id.parse::<u32>()
        .map_err(|_| ProtocolError::Invalid(format!("invalid chatmail id: {id}")))
}

fn session_path(store_dir: &Path) -> PathBuf {
    store_dir.join("chatmail-session.json")
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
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

fn save_session(
    store_dir: &Path,
    user_id: &str,
    display_name: Option<&str>,
) -> Result<(), ProtocolError> {
    let value = serde_json::json!({
        "user_id": user_id,
        "display_name": display_name,
    });
    let bytes = serde_json::to_vec_pretty(&value)
        .map_err(|error| ProtocolError::Invalid(error.to_string()))?;
    write_private(&session_path(store_dir), &bytes)
        .map_err(|error| ProtocolError::Transport(error.to_string()))
}

fn read_session(store_dir: &Path) -> Option<Session> {
    let bytes = std::fs::read(session_path(store_dir)).ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    Some(Session {
        protocol: ProtocolKind::Chatmail,
        user_id: value.get("user_id")?.as_str()?.to_owned(),
        display_name: value
            .get("display_name")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
    })
}

fn chat_kind(kind: Chattype) -> ChatKind {
    match kind {
        Chattype::Single => ChatKind::Direct,
        Chattype::Group => ChatKind::Group,
        Chattype::OutBroadcast | Chattype::InBroadcast => ChatKind::Channel,
    }
}

fn message_kind(view: Viewtype, info: bool) -> MessageKind {
    if view == Viewtype::Call {
        return MessageKind::Call;
    }
    if info {
        return MessageKind::System;
    }
    match view {
        Viewtype::Text => MessageKind::Text,
        Viewtype::Image
        | Viewtype::Gif
        | Viewtype::Sticker
        | Viewtype::Audio
        | Viewtype::Voice
        | Viewtype::Video
        | Viewtype::File => MessageKind::Other(format!("{view:?}")),
        Viewtype::Call => MessageKind::Call,
        Viewtype::Vcard => MessageKind::Other("vcard".to_owned()),
        Viewtype::Webxdc => MessageKind::Other("webxdc".to_owned()),
        _ => MessageKind::Other("unknown".to_owned()),
    }
}

fn set_attachment(
    context: &Context,
    core: &mut CoreMessage,
    attachment: Attachment,
) -> Result<(), ProtocolError> {
    let MediaRef::Local(path) = attachment.media else {
        return Err(ProtocolError::unsupported("remote media upload"));
    };
    core.set_file_and_deduplicate(context, Path::new(&path), attachment.name.as_deref())
        .map_err(map_error)
}

fn message_state(state: MessageState, error: Option<String>) -> NeutralMessageState {
    match state {
        MessageState::OutDraft | MessageState::OutPending => NeutralMessageState::Sending,
        MessageState::OutFailed => NeutralMessageState::Failed(error.unwrap_or_default()),
        _ => NeutralMessageState::Sent,
    }
}

fn attachment_kind(view: Viewtype) -> AttachmentKind {
    match view {
        Viewtype::Image | Viewtype::Gif | Viewtype::Sticker => AttachmentKind::Image,
        Viewtype::Voice | Viewtype::Audio => AttachmentKind::Audio,
        Viewtype::Video => AttachmentKind::Video,
        _ => AttachmentKind::File,
    }
}

pub struct ChatmailBackend {
    accounts: Arc<RwLock<Accounts>>,
    account_id: u32,
    emitter: Arc<Mutex<Option<EventEmitter>>>,
    account: Account,
    store_dir: PathBuf,
}

impl ChatmailBackend {
    pub async fn open(store_dir: &Path) -> Result<Self, ProtocolError> {
        let accounts = Accounts::new(store_dir.to_path_buf(), true)
            .await
            .map_err(map_error)?;
        Self::from_accounts(accounts, store_dir, true).await
    }

    pub async fn restore(store_dir: &Path) -> Result<Self, ProtocolError> {
        let accounts = Accounts::new(store_dir.to_path_buf(), true)
            .await
            .map_err(map_error)?;
        let backend = Self::from_accounts(accounts, store_dir, false).await?;
        let context = backend.context().await?;
        if !context.is_configured().await.map_err(map_error)? {
            return Err(ProtocolError::Auth(
                "no configured chatmail account in store".to_owned(),
            ));
        }
        if read_session(store_dir).is_none() {
            save_session(
                store_dir,
                &backend.account.user_id,
                backend.account.display_name.as_deref(),
            )?;
        }
        Ok(backend)
    }

    async fn from_accounts(
        mut accounts: Accounts,
        store_dir: &Path,
        create_if_missing: bool,
    ) -> Result<Self, ProtocolError> {
        let account_id = match accounts.get_selected_account_id() {
            Some(id) => id,
            None if create_if_missing => accounts.add_account().await.map_err(map_error)?,
            None => {
                return Err(ProtocolError::NotFound(
                    "no chatmail account in store".to_owned(),
                ));
            }
        };
        let emitter = Arc::new(Mutex::new(Some(accounts.get_event_emitter())));
        let context = accounts
            .get_account(account_id)
            .ok_or_else(|| ProtocolError::NotFound(format!("account {account_id}")))?;
        let user_id = context
            .get_config(Config::Addr)
            .await
            .map_err(map_error)?
            .unwrap_or_else(|| format!("chatmail:{account_id}"));
        let display_name = context
            .get_config(Config::Displayname)
            .await
            .map_err(map_error)?;
        let account = Account {
            id: format!("chatmail:{account_id}"),
            user_id: user_id.clone(),
            display_name,
            avatar: None,
            endpoint: user_id,
            protocol: ProtocolKind::Chatmail,
        };
        Ok(Self {
            accounts: Arc::new(RwLock::new(accounts)),
            account_id,
            emitter,
            account,
            store_dir: store_dir.to_path_buf(),
        })
    }

    async fn context(&self) -> Result<Context, ProtocolError> {
        self.accounts
            .read()
            .await
            .get_account(self.account_id)
            .ok_or_else(|| ProtocolError::NotFound(format!("account {}", self.account_id)))
    }

    pub fn account_id(&self) -> u32 {
        self.account_id
    }

    pub async fn configure(&self, addr: &str, password: &str) -> Result<(), ProtocolError> {
        let context = self.context().await?;
        context
            .set_config(Config::Addr, Some(addr))
            .await
            .map_err(map_error)?;
        context
            .set_config(Config::MailPw, Some(password))
            .await
            .map_err(map_error)?;
        context.configure().await.map_err(map_error)?;
        save_session(&self.store_dir, addr, self.account.display_name.as_deref())?;
        Ok(())
    }

    pub async fn configure_qr(&self, payload: &str) -> Result<(), ProtocolError> {
        let context = self.context().await?;
        context
            .add_transport_from_qr(payload)
            .await
            .map_err(map_error)?;
        let user_id = context
            .list_transports()
            .await
            .ok()
            .and_then(|transports| transports.first().map(|transport| transport.addr.clone()))
            .unwrap_or_else(|| self.account.user_id.clone());
        save_session(
            &self.store_dir,
            &user_id,
            self.account.display_name.as_deref(),
        )?;
        Ok(())
    }

    async fn neutral_chat(&self, chat: &Chat) -> Result<NeutralChat, ProtocolError> {
        let context = self.context().await?;
        let id = chat.id.to_u32().to_string();
        let unread = chat
            .id
            .get_fresh_msg_cnt(&context)
            .await
            .map_err(map_error)?;
        let members = get_chat_contacts(&context, chat.id)
            .await
            .map_err(map_error)?
            .len() as u32;
        let avatar = chat
            .get_profile_image(&context)
            .await
            .map_err(map_error)?
            .map(|path| MediaRef::Local(path.to_string_lossy().into_owned()));
        let trusted = true;
        let last = chatlist::last_message(&context, chat.id)
            .await
            .ok()
            .flatten();
        let preview = match last {
            Some(message) => {
                let sender = match Contact::get_by_id(&context, message.get_from_id()).await {
                    Ok(contact) => contact.get_addr().to_owned(),
                    Err(_) => message.get_from_id().to_u32().to_string(),
                };
                Some(sages_protocol::MessagePreview {
                    sender,
                    body: message.get_text(),
                    timestamp_ms: message.get_timestamp() as u64 * 1000,
                    encrypted: message.get_showpadlock(),
                })
            }
            None => None,
        };
        let last_activity_ms = preview.as_ref().map(|preview| preview.timestamp_ms);
        Ok(NeutralChat {
            id,
            name: chat.get_name().to_owned(),
            kind: chat_kind(chat.typ),
            avatar,
            topic: None,
            unread: sages_protocol::UnreadCounts {
                messages: unread as u64,
                mentions: 0,
            },
            favourite: chat.get_visibility() == ChatVisibility::Pinned,
            muted: chat.is_muted(),
            last_activity_ms,
            preview,
            trusted,
            member_count: members,
        })
    }

    async fn neutral_message(
        &self,
        message: &CoreMessage,
    ) -> Result<NeutralMessage, ProtocolError> {
        let context = self.context().await?;
        let sender_id = message.get_from_id();
        let contact = Contact::get_by_id(&context, sender_id)
            .await
            .map_err(map_error)?;
        let sender = contact.get_addr().to_owned();
        let sender_name = Some(contact.get_display_name().to_owned());
        let file = message
            .get_file(&context)
            .map(|path| MediaRef::Local(path.to_string_lossy().into_owned()));
        let attachments = match file {
            Some(media) => vec![Attachment {
                media,
                kind: attachment_kind(message.get_viewtype()),
                mime: message.get_filemime(),
                name: message.get_filename(),
                size: message.get_filebytes(&context).await.ok().flatten(),
                width: u32::try_from(message.get_width()).ok(),
                height: u32::try_from(message.get_height()).ok(),
                duration_ms: u32::try_from(message.get_duration()).ok().map(u64::from),
                thumbnail: None,
            }],
            None => Vec::new(),
        };
        let reaction_data = reaction::get_msg_reactions(&context, message.get_id())
            .await
            .map_err(map_error)?;
        let mut reactions: Vec<NeutralReaction> = Vec::new();
        for entry in reaction_data.frequencies.iter() {
            let mut senders = Vec::new();
            for (contact_id, reaction) in reaction_data.by_contact.iter() {
                if reaction.as_str() != entry.reaction.as_str() {
                    continue;
                }
                let sender = match Contact::get_by_id(&context, *contact_id).await {
                    Ok(contact) => contact.get_addr().to_owned(),
                    Err(_) => contact_id.to_u32().to_string(),
                };
                senders.push(sender);
            }
            reactions.push(NeutralReaction {
                key: entry.reaction.as_str().to_owned(),
                senders,
            });
        }
        let reply_to = match message.quoted_message(&context).await {
            Ok(Some(quoted)) => Some(quoted.get_id().to_u32().to_string()),
            _ => None,
        };
        Ok(NeutralMessage {
            id: message.get_id().to_u32().to_string(),
            chat_id: message.get_chat_id().to_u32().to_string(),
            sender,
            sender_name,
            body: message.get_text(),
            formatted_body: if message.has_html() {
                message.get_id().get_html(&context).await.ok().flatten()
            } else {
                None
            },
            timestamp_ms: message.get_timestamp() as u64 * 1000,
            kind: message_kind(message.get_viewtype(), message.is_info()),
            state: message_state(message.get_state(), message.error()),
            trust: if message.get_showpadlock() {
                TrustState::Unverified
            } else {
                TrustState::Unknown
            },
            reply_to,
            thread_root: None,
            edit_of: None,
            redacted: false,
            attachments,
            reactions,
            mentions: Default::default(),
        })
    }

    async fn message_by_id(&self, id: u32) -> Result<Option<NeutralMessage>, ProtocolError> {
        if id <= MsgId::LAST_SPECIAL.to_u32() {
            return Ok(None);
        }
        let context = self.context().await?;
        let message = message::Message::load_from_db_optional(&context, MsgId::new(id))
            .await
            .map_err(map_error)?;
        match message {
            Some(message) => Ok(Some(self.neutral_message(&message).await?)),
            None => Ok(None),
        }
    }
}

#[async_trait]
impl ChatBackend for ChatmailBackend {
    impl_backend_any!(ChatmailBackend);

    fn protocol(&self) -> ProtocolKind {
        ProtocolKind::Chatmail
    }

    fn account(&self) -> &Account {
        &self.account
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            threads: false,
            reactions: true,
            edits: true,
            redaction: true,
            typing: false,
            receipts: true,
            presence: false,
            encryption: true,
            spaces: false,
            search: true,
            media_upload: true,
            polls: false,
            moderation: false,
            calls: false,
            location: false,
        }
    }

    async fn connect(&self) -> Result<(), ProtocolError> {
        self.accounts.write().await.start_io().await;
        Ok(())
    }

    async fn disconnect(&self) -> Result<(), ProtocolError> {
        self.accounts.read().await.stop_io().await;
        Ok(())
    }

    fn subscribe(&self) -> EventStream {
        // A fresh emitter per subscription: taking the stored one made every
        // later subscription fail forever.
        let emitter = match self.accounts.try_read() {
            Ok(accounts) => accounts.get_event_emitter(),
            Err(_) => {
                return Box::pin(stream! {
                    yield BackendEvent::Error(
                        "chatmail accounts are busy; retry the subscription".to_owned(),
                    );
                });
            }
        };
        let backend = Self {
            accounts: self.accounts.clone(),
            account_id: self.account_id,
            emitter: Arc::new(Mutex::new(None)),
            account: self.account.clone(),
            store_dir: self.store_dir.clone(),
        };
        Box::pin(stream! {
            loop {
                let Some(event) = emitter.recv().await else { break };
                if event.id != 0 && event.id != backend.account_id {
                    continue;
                }
                let is_read = matches!(event.typ, EventType::MsgRead { .. });
                match event.typ {
                    EventType::MsgsChanged { chat_id, msg_id } => {
                        if !msg_id.is_unset() && msg_id <= MsgId::LAST_SPECIAL {
                            continue;
                        }
                        if !msg_id.is_unset() {
                            match backend.message_by_id(msg_id.to_u32()).await {
                                Ok(Some(message)) => yield BackendEvent::Timeline {
                                    chat_id: chat_id.to_u32().to_string(),
                                    diff: TimelineDiff::Update(message),
                                },
                                Ok(None) => {}
                                Err(error) => yield BackendEvent::Error(error.to_string()),
                            }
                        } else if !chat_id.is_unset() && !chat_id.is_special() {
                            match backend.context().await {
                                Ok(context) => match Chat::load_from_db(&context, chat_id).await {
                                    Ok(chat) => match backend.neutral_chat(&chat).await {
                                        Ok(chat) => yield BackendEvent::ChatChanged(chat),
                                        Err(error) => yield BackendEvent::Error(error.to_string()),
                                    },
                                    Err(error) => yield BackendEvent::Error(format!("{error:#}")),
                                },
                                Err(error) => yield BackendEvent::Error(error.to_string()),
                            }
                        } else {
                            match backend.chats().await {
                                Ok(chats) => yield BackendEvent::ChatsChanged(chats),
                                Err(error) => yield BackendEvent::Error(error.to_string()),
                            }
                        }
                    }
                    EventType::IncomingMsg { chat_id, msg_id } => {
                        match backend.message_by_id(msg_id.to_u32()).await {
                            Ok(Some(message)) => yield BackendEvent::Timeline {
                                chat_id: chat_id.to_u32().to_string(),
                                diff: TimelineDiff::Append(vec![message]),
                            },
                            Ok(None) => {}
                            Err(error) => yield BackendEvent::Error(error.to_string()),
                        }
                    }
                    EventType::MsgDelivered { chat_id, msg_id }
                    | EventType::MsgFailed { chat_id, msg_id }
                    | EventType::MsgRead { chat_id, msg_id } => {
                        match backend.message_by_id(msg_id.to_u32()).await {
                            Ok(Some(message)) => yield BackendEvent::Timeline {
                                chat_id: chat_id.to_u32().to_string(),
                                diff: TimelineDiff::Update(message),
                            },
                            Ok(None) => {}
                            Err(error) => yield BackendEvent::Error(error.to_string()),
                        }
                        if is_read {
                            yield BackendEvent::Receipt {
                                chat_id: chat_id.to_u32().to_string(),
                                message_id: msg_id.to_u32().to_string(),
                            };
                        }
                    }
                    EventType::MsgDeleted { chat_id, msg_id } => {
                        yield BackendEvent::Timeline {
                            chat_id: chat_id.to_u32().to_string(),
                            diff: TimelineDiff::Remove(msg_id.to_u32().to_string()),
                        };
                    }
                    EventType::ChatModified(chat_id)
                    | EventType::ChatEphemeralTimerModified { chat_id, .. }
                    | EventType::PinnedMessagesChanged { chat_id } => {
                        match backend.context().await {
                            Ok(context) => match Chat::load_from_db(&context, chat_id).await {
                                Ok(chat) => match backend.neutral_chat(&chat).await {
                                    Ok(chat) => yield BackendEvent::ChatChanged(chat),
                                    Err(error) => yield BackendEvent::Error(error.to_string()),
                                },
                                Err(error) => yield BackendEvent::Error(format!("{error:#}")),
                            },
                            Err(error) => yield BackendEvent::Error(error.to_string()),
                        }
                    }
                    EventType::ChatDeleted { .. } | EventType::ChatlistChanged => {
                        match backend.chats().await {
                            Ok(chats) => yield BackendEvent::ChatsChanged(chats),
                            Err(error) => yield BackendEvent::Error(error.to_string()),
                        }
                    }
                    EventType::MsgReadCountChanged { chat_id, msg_id }
                    | EventType::ReactionsChanged { chat_id, msg_id, .. } => {
                        match backend.message_by_id(msg_id.to_u32()).await {
                            Ok(Some(message)) => yield BackendEvent::Timeline {
                                chat_id: chat_id.to_u32().to_string(),
                                diff: TimelineDiff::Update(message),
                            },
                            Ok(None) => {}
                            Err(error) => yield BackendEvent::Error(error.to_string()),
                        }
                    }
                    EventType::Error(msg) | EventType::Warning(msg) => {
                        yield BackendEvent::Error(msg);
                    }
                    _ => {}
                }
            }
        })
    }

    async fn chats(&self) -> Result<Vec<NeutralChat>, ProtocolError> {
        let context = self.context().await?;
        let list = Chatlist::try_load(&context, 0, None, None)
            .await
            .map_err(map_error)?;
        let mut chats = Vec::with_capacity(list.len());
        for index in 0..list.len() {
            let chat_id = list.get_chat_id(index).map_err(map_error)?;
            if chat_id.is_special() {
                continue;
            }
            let chat = Chat::load_from_db(&context, chat_id)
                .await
                .map_err(map_error)?;
            chats.push(self.neutral_chat(&chat).await?);
        }
        Ok(chats)
    }

    async fn chat(&self, chat_id: &str) -> Result<NeutralChat, ProtocolError> {
        let context = self.context().await?;
        let chat = Chat::load_from_db(&context, ChatId::new(parse_id(chat_id)?))
            .await
            .map_err(map_error)?;
        self.neutral_chat(&chat).await
    }

    async fn messages(
        &self,
        chat_id: &str,
        before: Option<&str>,
        limit: u32,
    ) -> Result<Vec<NeutralMessage>, ProtocolError> {
        let context = self.context().await?;
        let id = ChatId::new(parse_id(chat_id)?);
        let items = chat::get_chat_msgs(&context, id).await.map_err(map_error)?;
        let mut ids: Vec<u32> = items
            .into_iter()
            .filter_map(|item| match item {
                ChatItem::Message { msg_id } if !msg_id.is_special() => Some(msg_id.to_u32()),
                _ => None,
            })
            .collect();
        if let Some(before) = before {
            let cursor = parse_id(before)?;
            match ids.iter().position(|id| *id == cursor) {
                Some(position) => ids.truncate(position),
                None => return Ok(Vec::new()),
            }
        }
        let start = ids.len().saturating_sub(limit as usize);
        let mut messages = Vec::new();
        for id in ids.into_iter().skip(start) {
            if let Some(message) = self.message_by_id(id).await? {
                messages.push(message);
            }
        }
        Ok(messages)
    }

    async fn send(&self, message: SendMessage) -> Result<(), ProtocolError> {
        let context = self.context().await?;
        let chat_id = ChatId::new(parse_id(&message.chat_id)?);
        let quoted = match message.reply_to.as_deref() {
            Some(reply) => {
                message::Message::load_from_db_optional(&context, MsgId::new(parse_id(reply)?))
                    .await
                    .map_err(map_error)?
            }
            None => None,
        };
        let mut attachments = message.attachments.into_iter();
        let mut core = CoreMessage::new_text(message.body);
        if let Some(formatted) = message.formatted_body {
            // The plain body stays the text; the HTML rides alongside it.
            core.set_html(Some(formatted));
        }
        core.set_quote(&context, quoted.as_ref())
            .await
            .map_err(map_error)?;
        if let Some(attachment) = attachments.next() {
            set_attachment(&context, &mut core, attachment)?;
            chat::send_msg(&context, chat_id, &mut core)
                .await
                .map_err(map_error)?;
            // One file per Delta Chat message: the rest go out on their own.
            for attachment in attachments {
                let viewtype = match attachment.kind {
                    AttachmentKind::Image => Viewtype::Image,
                    AttachmentKind::Audio => Viewtype::Audio,
                    AttachmentKind::Video => Viewtype::Video,
                    _ => Viewtype::File,
                };
                let mut core = CoreMessage::new(viewtype);
                set_attachment(&context, &mut core, attachment)?;
                chat::send_msg(&context, chat_id, &mut core)
                    .await
                    .map_err(map_error)?;
            }
        } else {
            chat::send_msg(&context, chat_id, &mut core)
                .await
                .map_err(map_error)?;
        }
        Ok(())
    }

    async fn edit(&self, chat_id: &str, message_id: &str, body: &str) -> Result<(), ProtocolError> {
        let context = self.context().await?;
        let id = MsgId::new(parse_id(message_id)?);
        let message = message::Message::load_from_db(&context, id)
            .await
            .map_err(map_error)?;
        if message.get_chat_id().to_u32().to_string() != chat_id {
            return Err(ProtocolError::NotFound(format!(
                "message {message_id} is not in chat {chat_id}"
            )));
        }
        chat::send_edit_request(&context, id, body.to_owned())
            .await
            .map_err(map_error)
    }

    async fn redact(&self, chat_id: &str, message_id: &str) -> Result<(), ProtocolError> {
        let context = self.context().await?;
        let id = MsgId::new(parse_id(message_id)?);
        let message = message::Message::load_from_db(&context, id)
            .await
            .map_err(map_error)?;
        if message.get_chat_id().to_u32().to_string() != chat_id {
            return Err(ProtocolError::NotFound(format!(
                "message {message_id} is not in chat {chat_id}"
            )));
        }
        let delete_for_all = message.get_from_id() == ContactId::SELF && message.get_showpadlock();
        message::delete_msgs_ext(&context, &[id], delete_for_all)
            .await
            .map_err(map_error)
    }

    async fn mark_read(&self, chat_id: &str, message_id: &str) -> Result<(), ProtocolError> {
        let context = self.context().await?;
        let message = message::Message::load_from_db(&context, MsgId::new(parse_id(message_id)?))
            .await
            .map_err(map_error)?;
        if message.get_chat_id().to_u32().to_string() == chat_id {
            message::markseen_msgs(&context, vec![message.get_id()])
                .await
                .map_err(map_error)?;
            return Ok(());
        }
        Err(ProtocolError::NotFound(format!(
            "message {message_id} is not in chat {chat_id}"
        )))
    }

    async fn set_typing(&self, _chat_id: &str, _typing: bool) -> Result<(), ProtocolError> {
        Err(ProtocolError::unsupported("typing"))
    }

    async fn profile(&self, user_id: &str) -> Result<Profile, ProtocolError> {
        let context = self.context().await?;
        let contact_id = if let Ok(id) = user_id.parse::<u32>() {
            ContactId::new(id)
        } else {
            Contact::lookup_id_by_addr(&context, user_id, Origin::Unknown)
                .await
                .map_err(map_error)?
                .ok_or_else(|| ProtocolError::NotFound(format!("contact {user_id}")))?
        };
        let contact = Contact::get_by_id(&context, contact_id)
            .await
            .map_err(map_error)?;
        let avatar = contact
            .get_profile_image(&context)
            .await
            .map_err(map_error)?
            .map(|path| MediaRef::Local(path.to_string_lossy().into_owned()));
        Ok(Profile {
            user_id: contact.get_addr().to_owned(),
            display_name: Some(contact.get_display_name().to_owned()),
            avatar,
            status: Some(Status {
                emoji: None,
                text: String::new(),
            }),
        })
    }

    fn as_reactions(&self) -> Option<&dyn sages_protocol::Reactions> {
        Some(self)
    }

    fn as_media_transfer(&self) -> Option<&dyn MediaTransfer> {
        Some(self)
    }

    fn as_search_chats(&self) -> Option<&dyn sages_protocol::SearchChats> {
        Some(self)
    }

    fn as_recipients(&self) -> Option<&dyn Recipients> {
        Some(self)
    }
}

#[async_trait]
impl sages_protocol::Reactions for ChatmailBackend {
    async fn react(
        &self,
        _chat_id: &str,
        message_id: &str,
        key: &str,
    ) -> Result<(), ProtocolError> {
        let context = self.context().await?;
        reaction::send_reaction(&context, MsgId::new(parse_id(message_id)?), key)
            .await
            .map_err(map_error)?;
        Ok(())
    }

    async fn remove_reaction(
        &self,
        _chat_id: &str,
        message_id: &str,
        key: &str,
    ) -> Result<(), ProtocolError> {
        let context = self.context().await?;
        let id = MsgId::new(parse_id(message_id)?);
        let data = reaction::get_msg_reactions(&context, id)
            .await
            .map_err(map_error)?;
        if data
            .frequencies
            .iter()
            .all(|entry| entry.reaction.as_str() != key || !entry.is_from_self)
        {
            return Ok(());
        }
        reaction::send_reaction(&context, id, "")
            .await
            .map_err(map_error)?;
        Ok(())
    }
}

#[async_trait]
impl sages_protocol::SearchChats for ChatmailBackend {
    async fn search_users(&self, query: &str) -> Result<Vec<Profile>, ProtocolError> {
        let context = self.context().await?;
        let ids = Contact::get_all(&context, 0, Some(query))
            .await
            .map_err(map_error)?;
        let mut users = Vec::new();
        for id in ids {
            if id.is_special() {
                continue;
            }
            users.push(self.profile(&id.to_u32().to_string()).await?);
        }
        Ok(users)
    }

    async fn search_messages(
        &self,
        chat_id: &str,
        query: &str,
        limit: u32,
    ) -> Result<Vec<NeutralMessage>, ProtocolError> {
        let context = self.context().await?;
        let ids = context
            .search_msgs(Some(ChatId::new(parse_id(chat_id)?)), query)
            .await
            .map_err(map_error)?;
        let mut selected: Vec<_> = ids.into_iter().rev().take(limit as usize).collect();
        selected.reverse();
        let mut messages = Vec::new();
        for id in selected {
            if let Some(message) = self.message_by_id(id.to_u32()).await? {
                messages.push(message);
            }
        }
        Ok(messages)
    }
}

#[async_trait]
impl MediaTransfer for ChatmailBackend {
    async fn upload(&self, path: &str, _mime: Option<&str>) -> Result<MediaRef, ProtocolError> {
        let source = Path::new(path);
        std::fs::metadata(source)
            .map_err(|error| ProtocolError::Invalid(format!("cannot read {path}: {error}")))?;
        Ok(MediaRef::Local(path.to_owned()))
    }

    async fn download(&self, media: &MediaRef, path: &str) -> Result<(), ProtocolError> {
        let MediaRef::Local(source) = media else {
            return Err(ProtocolError::unsupported("remote media download"));
        };
        std::fs::copy(source, path).map_err(|error| ProtocolError::Transport(error.to_string()))?;
        Ok(())
    }
}

#[async_trait]
impl Recipients for ChatmailBackend {
    async fn create_chat(
        &self,
        users: &[String],
        name: Option<&str>,
    ) -> Result<NeutralChat, ProtocolError> {
        let context = self.context().await?;
        let mut contacts = Vec::with_capacity(users.len());
        for user in users {
            contacts.push(lookup_contact(&context, user).await?);
        }
        let first = contacts
            .first()
            .ok_or_else(|| ProtocolError::Invalid("no recipients given".to_owned()))?;
        let id = if contacts.len() == 1 {
            ChatId::create_for_contact(&context, *first)
                .await
                .map_err(map_error)?
        } else {
            let id = chat::create_group(&context, name.unwrap_or("New group"))
                .await
                .map_err(map_error)?;
            for contact in contacts {
                chat::add_contact_to_chat(&context, id, contact)
                    .await
                    .map_err(map_error)?;
            }
            id
        };
        self.chat(&id.to_u32().to_string()).await
    }

    async fn invite(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        let context = self.context().await?;
        let contact = lookup_contact(&context, user_id).await?;
        chat::add_contact_to_chat(&context, ChatId::new(parse_id(chat_id)?), contact)
            .await
            .map_err(map_error)
    }

    async fn join(&self, _chat_id: &str) -> Result<NeutralChat, ProtocolError> {
        Err(ProtocolError::unsupported("joining chatmail chats"))
    }

    async fn leave(&self, chat_id: &str) -> Result<(), ProtocolError> {
        let context = self.context().await?;
        let id = ChatId::new(parse_id(chat_id)?);
        let chat = Chat::load_from_db(&context, id).await.map_err(map_error)?;
        if chat.typ == Chattype::Single {
            return Err(ProtocolError::unsupported("leaving direct chats"));
        }
        chat::remove_contact_from_chat(&context, id, ContactId::SELF)
            .await
            .map_err(map_error)
    }
}

pub struct ChatmailFactory;

pub fn factory() -> Arc<dyn BackendFactory> {
    Arc::new(ChatmailFactory)
}

#[async_trait]
impl BackendFactory for ChatmailFactory {
    fn protocol(&self) -> ProtocolKind {
        ProtocolKind::Chatmail
    }

    async fn probe(&self, _endpoint: &str) -> Result<LoginOptions, ProtocolError> {
        Ok(LoginOptions {
            password: true,
            token: false,
            sso: false,
            qr: true,
        })
    }

    async fn login(
        &self,
        credentials: Credentials,
        store_dir: &Path,
    ) -> Result<BackendRef, ProtocolError> {
        let backend = ChatmailBackend::open(store_dir).await?;
        match credentials {
            Credentials::Password { user, password } => {
                backend.configure(&user, &password).await?;
            }
            Credentials::Token { user, token } => {
                backend.configure(&user, &token).await?;
            }
            Credentials::Qr { payload } => {
                backend.configure_qr(&payload).await?;
            }
            Credentials::Sso { .. } => {
                return Err(ProtocolError::unsupported("SSO login"));
            }
        }
        Ok(Arc::new(backend))
    }

    async fn restore(&self, store_dir: &Path) -> Result<BackendRef, ProtocolError> {
        Ok(Arc::new(ChatmailBackend::restore(store_dir).await?))
    }

    fn stored_session(&self, store_dir: &Path) -> Option<Session> {
        read_session(store_dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn offline_lifecycle_survives_restore() {
        use sages_protocol::{Reactions, SearchChats};

        let dir = tempfile::tempdir().unwrap();
        let backend = ChatmailBackend::open(dir.path()).await.unwrap();
        let context = backend.context().await.unwrap();
        context
            .set_config(Config::Addr, Some("alice@example.org"))
            .await
            .unwrap();
        deltachat::transport::add_pseudo_transport(&context, "alice@example.org")
            .await
            .unwrap();
        deltachat::key::ensure_secret_key_exists(&context)
            .await
            .unwrap();
        save_session(dir.path(), "alice@example.org", None).unwrap();

        assert_eq!(backend.protocol(), ProtocolKind::Chatmail);
        assert_eq!(backend.account().protocol, ProtocolKind::Chatmail);
        assert!(backend.capabilities().encryption);
        assert!(!backend.capabilities().threads);
        assert!(backend.capabilities().redaction);
        assert_eq!(
            ChatmailFactory.stored_session(dir.path()).unwrap().user_id,
            "alice@example.org"
        );
        let _stream = ChatBackend::subscribe(&backend);

        let chat_id = deltachat::chat::create_group(&context, "Test")
            .await
            .unwrap();
        let chat = backend.chat(&chat_id.to_u32().to_string()).await.unwrap();
        assert_eq!(chat.kind, ChatKind::Group);

        let file = dir.path().join("note.txt");
        std::fs::write(&file, "hello").unwrap();
        let media = backend
            .upload(file.to_str().unwrap(), Some("text/plain"))
            .await
            .unwrap();
        let destination = dir.path().join("download.txt");
        backend
            .download(&media, destination.to_str().unwrap())
            .await
            .unwrap();
        assert_eq!(std::fs::read_to_string(&destination).unwrap(), "hello");

        backend
            .send(SendMessage::text(&chat.id, "first", "txn-1"))
            .await
            .unwrap();
        let messages = backend.messages(&chat.id, None, 10).await.unwrap();
        let sent = messages
            .iter()
            .find(|message| message.body == "first")
            .expect("sent message");
        let message_id = sent.id.clone();

        backend.edit(&chat.id, &message_id, "edited").await.unwrap();
        backend.react(&chat.id, &message_id, "👍").await.unwrap();
        backend.mark_read(&chat.id, &message_id).await.unwrap();
        let updated = backend.messages(&chat.id, None, 10).await.unwrap();
        let edited = updated
            .iter()
            .find(|message| message.id == message_id)
            .expect("edited message");
        assert_eq!(edited.body, "edited");
        assert_eq!(edited.reactions.len(), 1);
        assert_eq!(
            backend
                .search_messages(&chat.id, "edited", 10)
                .await
                .unwrap()
                .len(),
            1
        );

        let mut html = SendMessage::text(&chat.id, "rich", "txn-2");
        html.formatted_body = Some("<p>rich</p>".to_owned());
        backend.send(html).await.unwrap();
        let messages = backend.messages(&chat.id, None, 10).await.unwrap();
        let rich = messages
            .iter()
            .find(|message| message.body == "rich")
            .expect("rich message");
        assert_eq!(rich.formatted_body.as_deref(), Some("<p>rich</p>"));

        backend.disconnect().await.unwrap();
        drop(_stream);
        drop(backend);
        let restored = ChatmailBackend::restore(dir.path()).await.unwrap();
        assert!(
            restored
                .chats()
                .await
                .unwrap()
                .iter()
                .any(|c| c.id == chat.id)
        );
        let restored_messages = restored.messages(&chat.id, None, 10).await.unwrap();
        assert!(
            restored_messages
                .iter()
                .any(|message| message.body == "edited")
        );
        assert_eq!(restored.account().user_id, "alice@example.org");

        restored.redact(&chat.id, &message_id).await.unwrap();
        let remaining = restored.messages(&chat.id, None, 10).await.unwrap();
        assert!(remaining.iter().all(|message| message.id != message_id));
        assert!(remaining.iter().any(|message| message.body == "rich"));
    }
}

mod chatlist {
    use deltachat::chat::ChatId;
    use deltachat::context::Context;
    use deltachat::message::{self, Message};

    pub(crate) async fn last_message(
        context: &Context,
        chat_id: ChatId,
    ) -> anyhow::Result<Option<Message>> {
        let list = deltachat::chatlist::Chatlist::try_load(context, 0, None, None).await?;
        let Some(index) = list.get_index_for_id(chat_id) else {
            return Ok(None);
        };
        let Some(id) = list.get_msg_id(index)? else {
            return Ok(None);
        };
        message::Message::load_from_db_optional(context, id).await
    }
}
