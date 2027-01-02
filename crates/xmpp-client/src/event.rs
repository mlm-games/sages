#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Connected { full_jid: String },
    Disconnected { reason: Option<String> },
    Error(String),
    Message(Message),
    Presence(Presence),
    Roster(Vec<RosterItem>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub from: String,
    pub id: Option<String>,
    pub kind: MessageKind,
    pub body: Option<String>,
    pub thread: Option<String>,
    pub timestamp_ms: Option<u64>,
    pub reactions: Option<Reactions>,
    pub chat_state: Option<ChatState>,
    pub receipt: Option<String>,
    pub displayed: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageKind {
    Chat,
    Groupchat,
    Normal,
    Headline,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reactions {
    pub id: String,
    pub keys: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatState {
    Composing,
    Paused,
    Active,
    Gone,
    Inactive,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Presence {
    pub from: String,
    pub kind: PresenceKind,
    pub show: Option<String>,
    pub status: Option<String>,
    pub muc: bool,
    pub self_muc: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresenceKind {
    Available,
    Unavailable,
    Subscribe,
    Subscribed,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RosterItem {
    pub jid: String,
    pub name: Option<String>,
    pub subscription: Option<String>,
}
