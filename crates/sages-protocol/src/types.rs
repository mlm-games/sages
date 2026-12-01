use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProtocolKind {
    Matrix,
    Chatmail,
    Xmpp,
    Nostr,
    Irc,
    Other(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub threads: bool,
    pub reactions: bool,
    pub edits: bool,
    pub redaction: bool,
    pub typing: bool,
    pub receipts: bool,
    pub presence: bool,
    pub encryption: bool,
    pub spaces: bool,
    pub search: bool,
    pub media_upload: bool,
    pub polls: bool,
    pub moderation: bool,
    pub calls: bool,
    pub location: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub user_id: String,
    pub display_name: Option<String>,
    pub avatar: Option<MediaRef>,
    pub endpoint: String,
    pub protocol: ProtocolKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub user_id: String,
    pub display_name: Option<String>,
    pub avatar: Option<MediaRef>,
    pub status: Option<Status>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub emoji: Option<String>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: Option<String>,
    pub trusted: TrustState,
    pub current: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Presence {
    Online,
    Away,
    Busy,
    Offline,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChatKind {
    Direct,
    Group,
    Channel,
    Space,
    Community,
    Other(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnreadCounts {
    pub messages: u64,
    pub mentions: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessagePreview {
    pub sender: String,
    pub body: String,
    pub timestamp_ms: u64,
    pub encrypted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chat {
    pub id: String,
    pub name: String,
    pub kind: ChatKind,
    pub avatar: Option<MediaRef>,
    pub topic: Option<String>,
    pub unread: UnreadCounts,
    pub favourite: bool,
    pub muted: bool,
    pub last_activity_ms: Option<u64>,
    pub preview: Option<MessagePreview>,
    pub trusted: bool,
    pub member_count: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageState {
    Sending,
    #[default]
    Sent,
    Failed(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrustState {
    Verified,
    Unverified,
    #[default]
    Unknown,
    Unsupported,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mentions {
    pub users: Vec<String>,
    pub room: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageKind {
    Text,
    Emote,
    Notice,
    System,
    StateChange,
    Poll,
    Call,
    Location,
    Other(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reaction {
    pub key: String,
    pub senders: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub chat_id: String,
    pub sender: String,
    pub sender_name: Option<String>,
    pub body: String,
    pub formatted_body: Option<String>,
    pub timestamp_ms: u64,
    pub kind: MessageKind,
    pub state: MessageState,
    pub trust: TrustState,
    pub reply_to: Option<String>,
    pub thread_root: Option<String>,
    pub edit_of: Option<String>,
    pub redacted: bool,
    pub attachments: Vec<Attachment>,
    pub reactions: Vec<Reaction>,
    pub mentions: Mentions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AttachmentKind {
    Image,
    Video,
    Audio,
    File,
    Location,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaRef {
    Url(String),
    Local(String),
    Encrypted {
        url: String,
        metadata: serde_json::Value,
    },
}

impl MediaRef {
    pub fn uri(&self) -> &str {
        match self {
            Self::Url(uri) | Self::Local(uri) | Self::Encrypted { url: uri, .. } => uri,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub media: MediaRef,
    pub kind: AttachmentKind,
    pub mime: Option<String>,
    pub name: Option<String>,
    pub size: Option<u64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
    pub thumbnail: Option<MediaRef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendMessage {
    pub chat_id: String,
    pub body: String,
    pub formatted_body: Option<String>,
    pub reply_to: Option<String>,
    pub thread_root: Option<String>,
    pub attachments: Vec<Attachment>,
    pub txn_id: String,
}

impl SendMessage {
    pub fn text(
        chat_id: impl Into<String>,
        body: impl Into<String>,
        txn_id: impl Into<String>,
    ) -> Self {
        Self {
            chat_id: chat_id.into(),
            body: body.into(),
            formatted_body: None,
            reply_to: None,
            thread_root: None,
            attachments: Vec::new(),
            txn_id: txn_id.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimelineDiff {
    Reset(Vec<Message>),
    Append(Vec<Message>),
    Prepend(Vec<Message>),
    Update(Message),
    Remove(String),
    Clear,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackendEvent {
    Connected(Account),
    Disconnected { reason: Option<String> },
    ChatsChanged(Vec<Chat>),
    ChatChanged(Chat),
    Timeline { chat_id: String, diff: TimelineDiff },
    Typing { chat_id: String, users: Vec<String> },
    Receipt { chat_id: String, message_id: String },
    Presence { user_id: String, presence: Presence },
    Sent { txn_id: String, message: Message },
    Failed { txn_id: String, error: String },
    Error(String),
}
