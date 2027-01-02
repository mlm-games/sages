use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use async_stream::stream;
use async_trait::async_trait;
use sages_protocol::{
    Account, BackendEvent, BackendFactory, BackendRef, Capabilities, Chat as NeutralChat,
    ChatBackend, ChatKind, Credentials, EventStream, LoginOptions, Message as NeutralMessage,
    MessageKind, MessageState as NeutralMessageState, Moderation, Presence, PresenceApi, Profile,
    ProtocolError, ProtocolKind, Reaction as NeutralReaction, Reactions, Recipients, SearchChats,
    SendMessage, Session, Status, TimelineDiff, TrustState, impl_backend_any,
};
use tokio::sync::{broadcast, mpsc};
use xmpp_client::{
    Client, Event as XmppEvent, PresenceKind as XmppPresenceKind, RosterItem, XmppConfig, xml,
};

const NS_MUC: &str = "http://jabber.org/protocol/muc";
const NS_MUC_ADMIN: &str = "http://jabber.org/protocol/muc#admin";
const NS_CHATSTATES: &str = "http://jabber.org/protocol/chatstates";
const NS_RECEIPTS: &str = "urn:xmpp:receipts";
const NS_CHAT_MARKERS: &str = "urn:xmpp:chat-markers:0";
const NS_REACTIONS: &str = "urn:xmpp:reactions:0";

#[derive(Clone, Debug, Default)]
struct XmppState {
    chats: HashMap<String, NeutralChat>,
    messages: HashMap<String, VecDeque<NeutralMessage>>,
    profiles: HashMap<String, Profile>,
    full_jid: String,
    resource: String,
    last_room: String,
    roster: Vec<String>,
    rooms: Vec<String>,
    typing: HashMap<String, Vec<String>>,
    connected: bool,
}

#[derive(Clone)]
pub struct XmppBackend {
    config: XmppConfig,
    account: Account,
    advertised: Capabilities,
    state: Arc<RwLock<XmppState>>,
    events: broadcast::Sender<BackendEvent>,
    outgoing: Arc<std::sync::Mutex<Option<mpsc::UnboundedSender<String>>>>,
    connected: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    sequence: Arc<AtomicU64>,
    store_dir: Option<PathBuf>,
}

impl XmppBackend {
    pub fn new(config: XmppConfig) -> Result<Self, ProtocolError> {
        Self::with_store(config, None)
    }

    pub fn with_store(config: XmppConfig, store_dir: Option<&Path>) -> Result<Self, ProtocolError> {
        if config.jid.trim().is_empty() || !config.jid.contains('@') {
            return Err(ProtocolError::Invalid(
                "XMPP login needs a JID in the form user@domain".to_owned(),
            ));
        }
        let mut state = store_dir
            .and_then(|dir| load_state(&state_path(dir)).ok())
            .map(|snapshot| XmppState {
                chats: snapshot
                    .chats
                    .into_iter()
                    .map(|chat| (chat.id.clone(), chat))
                    .collect(),
                messages: snapshot.messages,
                profiles: snapshot
                    .profiles
                    .into_iter()
                    .map(|profile| (profile.user_id.clone(), profile))
                    .collect(),
                full_jid: snapshot.full_jid,
                roster: snapshot.roster,
                rooms: snapshot.rooms,
                ..XmppState::default()
            })
            .unwrap_or_default();
        state.resource = config.resource.clone();
        if state.full_jid.is_empty() {
            state.full_jid = format!("{}/{}", config.bare_jid(), config.resource);
        }
        let account = Account {
            id: format!("xmpp:{}", config.bare_jid()),
            user_id: config.bare_jid(),
            display_name: Some(config.localpart()),
            avatar: None,
            endpoint: config.domain(),
            protocol: ProtocolKind::Xmpp,
        };
        let advertised = Capabilities {
            reactions: true,
            typing: true,
            receipts: true,
            presence: true,
            moderation: true,
            search: true,
            ..Capabilities::default()
        };
        let (events, _) = broadcast::channel(512);
        Ok(Self {
            config,
            account,
            advertised,
            state: Arc::new(RwLock::new(state)),
            events,
            outgoing: Arc::new(std::sync::Mutex::new(None)),
            connected: Arc::new(AtomicBool::new(false)),
            stopped: Arc::new(AtomicBool::new(false)),
            sequence: Arc::new(AtomicU64::new(0)),
            store_dir: store_dir.map(Path::to_path_buf),
        })
    }

    pub fn config(&self) -> &XmppConfig {
        &self.config
    }

    fn emit(&self, event: BackendEvent) {
        let _ = self.events.send(event);
    }

    fn next_id(&self, prefix: &str) -> String {
        format!("{prefix}-{}", self.sequence.fetch_add(1, Ordering::Relaxed))
    }

    fn persist(&self) {
        let Some(dir) = &self.store_dir else {
            return;
        };
        let snapshot = {
            let state = self.state.read().expect("state");
            XmppSnapshot {
                chats: state.chats.values().cloned().collect(),
                messages: state.messages.clone(),
                profiles: state.profiles.values().cloned().collect(),
                roster: state.roster.clone(),
                rooms: state.rooms.clone(),
                full_jid: state.full_jid.clone(),
            }
        };
        save_state(&state_path(dir), &snapshot);
    }

    fn emit_chats(&self) {
        let chats = self
            .state
            .read()
            .expect("state")
            .chats
            .values()
            .cloned()
            .collect();
        self.emit(BackendEvent::ChatsChanged(chats));
    }

    fn ensure_chat(&self, id: &str, kind: ChatKind, name: Option<String>) {
        {
            let mut state = self.state.write().expect("state");
            state
                .chats
                .entry(id.to_owned())
                .or_insert_with(|| NeutralChat {
                    id: id.to_owned(),
                    name: name.unwrap_or_else(|| id.to_owned()),
                    kind,
                    avatar: None,
                    topic: None,
                    unread: Default::default(),
                    favourite: false,
                    muted: false,
                    last_activity_ms: None,
                    preview: None,
                    trusted: true,
                    member_count: 0,
                });
            state.messages.entry(id.to_owned()).or_default();
        }
        self.emit_chats();
    }

    fn push_message(&self, message: NeutralMessage, historical: bool) {
        push_state_message(&self.state, &self.events, message, historical);
        self.persist();
    }

    fn send_wire(&self, xml: String) -> Result<(), ProtocolError> {
        let sender = self
            .outgoing
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
            .ok_or_else(|| ProtocolError::Transport("XMPP connection is closed".to_owned()))?;
        sender
            .send(xml)
            .map_err(|_| ProtocolError::Transport("XMPP connection is closed".to_owned()))
    }

    async fn connect_once(&self) -> Result<(), ProtocolError> {
        let mut client = Client::connect(self.config.clone())
            .await
            .map_err(map_error)?;
        *self
            .outgoing
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(client.sender());
        self.state.write().expect("state").connected = true;
        self.connected.store(true, Ordering::SeqCst);
        let _ = self
            .events
            .send(BackendEvent::Connected(self.account.clone()));
        let state = self.state.clone();
        let events = self.events.clone();
        let outgoing_slot = self.outgoing.clone();
        let connected = self.connected.clone();
        let task = async move {
            while let Some(event) = client.next_event().await {
                handle_client_event(event, &state, &events, &client);
            }
            *outgoing_slot
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = None;
            connected.store(false, Ordering::SeqCst);
            state.write().expect("state").connected = false;
            let _ = events.send(BackendEvent::Disconnected {
                reason: Some("XMPP stream closed".to_owned()),
            });
        };
        #[cfg(not(target_family = "wasm"))]
        tokio::spawn(task);
        #[cfg(target_family = "wasm")]
        wasm_bindgen_futures::spawn_local(task);
        Ok(())
    }
}

fn map_error(error: xmpp_client::Error) -> ProtocolError {
    match error {
        xmpp_client::Error::Auth(message) => ProtocolError::Auth(message),
        xmpp_client::Error::Invalid(message) => ProtocolError::Invalid(message),
        xmpp_client::Error::Transport(message) => ProtocolError::Transport(message),
        xmpp_client::Error::Closed => ProtocolError::Transport("XMPP connection closed".to_owned()),
    }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
struct XmppSnapshot {
    #[serde(default)]
    chats: Vec<NeutralChat>,
    #[serde(default)]
    messages: HashMap<String, VecDeque<NeutralMessage>>,
    #[serde(default)]
    profiles: Vec<Profile>,
    #[serde(default)]
    roster: Vec<String>,
    #[serde(default)]
    rooms: Vec<String>,
    #[serde(default)]
    full_jid: String,
}

fn state_path(dir: &Path) -> PathBuf {
    dir.join("xmpp-state.json")
}

fn load_state(path: &Path) -> Result<XmppSnapshot, ProtocolError> {
    let bytes = std::fs::read(path).map_err(|e| ProtocolError::Invalid(e.to_string()))?;
    serde_json::from_slice(&bytes).map_err(|e| ProtocolError::Invalid(e.to_string()))
}

fn save_state(path: &Path, snapshot: &XmppSnapshot) {
    let Ok(bytes) = serde_json::to_vec_pretty(snapshot) else {
        return;
    };
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
        {
            let _ = file.write_all(&bytes);
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
    }
    #[cfg(not(unix))]
    {
        let _ = std::fs::write(path, &bytes);
    }
}

fn is_room(state: &XmppState, jid: &str) -> bool {
    state.rooms.iter().any(|room| room == jid) || jid.starts_with('#')
}

fn bare_jid(value: &str) -> String {
    value
        .split_once('/')
        .map(|(bare, _)| bare)
        .unwrap_or(value)
        .to_owned()
}

fn resource_of(value: &str) -> String {
    value
        .split_once('/')
        .map(|(_, resource)| resource)
        .unwrap_or("")
        .to_owned()
}

fn now_ms() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn push_state_message(
    state: &Arc<RwLock<XmppState>>,
    events: &broadcast::Sender<BackendEvent>,
    message: NeutralMessage,
    historical: bool,
) {
    let chat_id = message.chat_id.clone();
    {
        let mut locked = state.write().expect("state");
        let room = is_room(&locked, &chat_id);
        locked
            .chats
            .entry(chat_id.clone())
            .or_insert_with(|| NeutralChat {
                id: chat_id.clone(),
                name: chat_id.clone(),
                kind: if room {
                    ChatKind::Channel
                } else {
                    ChatKind::Direct
                },
                avatar: None,
                topic: None,
                unread: Default::default(),
                favourite: false,
                muted: false,
                last_activity_ms: None,
                preview: None,
                trusted: true,
                member_count: 0,
            });
        let history = locked.messages.entry(chat_id.clone()).or_default();
        if history.iter().any(|existing| existing.id == message.id) {
            return;
        }
        history.push_back(message.clone());
        if history.len() > 5000 {
            history.pop_front();
        }
        if !historical && let Some(chat) = locked.chats.get_mut(&chat_id) {
            chat.last_activity_ms = Some(message.timestamp_ms);
            chat.preview = Some(sages_protocol::MessagePreview {
                sender: message
                    .sender_name
                    .clone()
                    .unwrap_or_else(|| message.sender.clone()),
                body: message.body.clone(),
                timestamp_ms: message.timestamp_ms,
                encrypted: false,
            });
            chat.unread.messages += 1;
        }
    }
    if !historical {
        let _ = events.send(BackendEvent::Timeline {
            chat_id,
            diff: TimelineDiff::Append(vec![message]),
        });
    }
}

fn handle_client_event(
    event: XmppEvent,
    state: &Arc<RwLock<XmppState>>,
    events: &broadcast::Sender<BackendEvent>,
    client: &Client,
) {
    match event {
        XmppEvent::Connected { full_jid } => {
            state.write().expect("state").full_jid = full_jid;
        }
        XmppEvent::Disconnected { reason } => {
            let _ = events.send(BackendEvent::Disconnected { reason });
        }
        XmppEvent::Error(message) => {
            let _ = events.send(BackendEvent::Error(message));
        }
        XmppEvent::Roster(items) => handle_roster(items, state, events),
        XmppEvent::Presence(presence) => handle_presence(presence, state, events, client),
        XmppEvent::Message(message) => handle_message(message, state, events),
    }
}

fn handle_roster(
    items: Vec<RosterItem>,
    state: &Arc<RwLock<XmppState>>,
    events: &broadcast::Sender<BackendEvent>,
) {
    let mut changed = false;
    {
        let mut locked = state.write().expect("state");
        let own = bare_jid(&locked.full_jid);
        for item in items {
            let jid = bare_jid(&item.jid);
            if jid.is_empty() || jid == own {
                continue;
            }
            changed = true;
            locked
                .chats
                .entry(jid.clone())
                .or_insert_with(|| NeutralChat {
                    id: jid.clone(),
                    name: item.name.clone().unwrap_or_else(|| jid.clone()),
                    kind: ChatKind::Direct,
                    avatar: None,
                    topic: None,
                    unread: Default::default(),
                    favourite: false,
                    muted: false,
                    last_activity_ms: None,
                    preview: None,
                    trusted: true,
                    member_count: 0,
                });
            locked.messages.entry(jid.clone()).or_default();
            if !locked.roster.contains(&jid) {
                locked.roster.push(jid.clone());
            }
            locked
                .profiles
                .entry(jid.clone())
                .or_insert_with(|| Profile {
                    user_id: jid,
                    display_name: item.name,
                    avatar: None,
                    status: None,
                });
        }
    }
    if changed {
        let _ = events.send(BackendEvent::ChatsChanged(
            state
                .read()
                .expect("state")
                .chats
                .values()
                .cloned()
                .collect(),
        ));
    }
}

fn handle_presence(
    presence: xmpp_client::Presence,
    state: &Arc<RwLock<XmppState>>,
    events: &broadcast::Sender<BackendEvent>,
    client: &Client,
) {
    if presence.muc {
        if presence.self_muc || presence.kind == XmppPresenceKind::Available {
            let chat_id = bare_jid(&presence.from);
            let room = chat_id.clone();
            {
                let mut locked = state.write().expect("state");
                locked
                    .chats
                    .entry(chat_id.clone())
                    .or_insert_with(|| NeutralChat {
                        id: chat_id.clone(),
                        name: room.clone(),
                        kind: ChatKind::Channel,
                        avatar: None,
                        topic: None,
                        unread: Default::default(),
                        favourite: false,
                        muted: false,
                        last_activity_ms: None,
                        preview: None,
                        trusted: true,
                        member_count: 0,
                    });
                locked.messages.entry(chat_id.clone()).or_default();
                if presence.self_muc {
                    locked.last_room = room.clone();
                }
            }
            let _ = events.send(BackendEvent::ChatsChanged(
                state
                    .read()
                    .expect("state")
                    .chats
                    .values()
                    .cloned()
                    .collect(),
            ));
        }
        return;
    }
    let user = bare_jid(&presence.from);
    if presence.kind == XmppPresenceKind::Subscribe {
        let _ = client.send(format!(
            "<presence to='{}' type='subscribed'/>",
            xml::escape(&presence.from)
        ));
        let _ = client.send(format!(
            "<presence to='{}' type='subscribe'/>",
            xml::escape(&presence.from)
        ));
        return;
    }
    let mapped = match presence.kind {
        XmppPresenceKind::Available if matches!(presence.show.as_deref(), Some("away" | "xa")) => {
            Presence::Away
        }
        XmppPresenceKind::Available if presence.show.as_deref() == Some("dnd") => Presence::Busy,
        XmppPresenceKind::Available => Presence::Online,
        _ => Presence::Offline,
    };
    {
        let mut locked = state.write().expect("state");
        let entry = locked
            .profiles
            .entry(user.clone())
            .or_insert_with(|| Profile {
                user_id: user.clone(),
                display_name: Some(user.clone()),
                avatar: None,
                status: None,
            });
        entry.status = presence.status.map(|text| Status { emoji: None, text });
    }
    let _ = events.send(BackendEvent::Presence {
        user_id: user,
        presence: mapped,
    });
}

fn handle_message(
    message: xmpp_client::Message,
    state: &Arc<RwLock<XmppState>>,
    events: &broadcast::Sender<BackendEvent>,
) {
    let chat_id = bare_jid(&message.from);
    let in_room = is_room(&state.read().expect("state"), &chat_id);
    let group = message.kind == xmpp_client::MessageKind::Groupchat || in_room;
    let sender = if group {
        resource_of(&message.from)
    } else {
        bare_jid(&message.from)
    };
    let sender = if sender.is_empty() {
        chat_id.clone()
    } else {
        sender
    };
    if let Some(reactions) = message.reactions {
        let target_id = format!("xmpp:{}", reactions.id);
        let mut locked = state.write().expect("state");
        if let Some(target) = locked
            .messages
            .get_mut(&chat_id)
            .and_then(|history| history.iter_mut().find(|m| m.id == target_id))
        {
            target.reactions.clear();
            for key in reactions.keys {
                if let Some(existing) = target.reactions.iter_mut().find(|r| r.key == key) {
                    if !existing.senders.contains(&sender) {
                        existing.senders.push(sender.clone());
                    }
                } else {
                    target.reactions.push(NeutralReaction {
                        key,
                        senders: vec![sender.clone()],
                    });
                }
            }
            let updated = target.clone();
            drop(locked);
            let _ = events.send(BackendEvent::Timeline {
                chat_id,
                diff: TimelineDiff::Update(updated),
            });
        }
        return;
    }
    if let Some(chat_state) = message.chat_state {
        let active = matches!(
            chat_state,
            xmpp_client::ChatState::Composing | xmpp_client::ChatState::Paused
        );
        let mut locked = state.write().expect("state");
        let users = locked.typing.entry(chat_id.clone()).or_default();
        if active {
            if !users.contains(&sender) {
                users.push(sender.clone());
            }
        } else {
            users.retain(|user| user != &sender);
        }
        let users = users.clone();
        drop(locked);
        let _ = events.send(BackendEvent::Typing { chat_id, users });
        return;
    }
    if let Some(receipt) = message.receipt.or(message.displayed) {
        let _ = events.send(BackendEvent::Receipt {
            chat_id,
            message_id: format!("xmpp:{receipt}"),
        });
        return;
    }
    let Some(body) = message.body else {
        return;
    };
    let timestamp_ms = message.timestamp_ms.unwrap_or_else(now_ms);
    let neutral = NeutralMessage {
        id: message
            .id
            .map(|id| format!("xmpp:{id}"))
            .unwrap_or_else(|| format!("xmpp:{timestamp_ms}:{sender}:{body}")),
        chat_id: chat_id.clone(),
        sender: sender.clone(),
        sender_name: Some(sender.clone()),
        body: body.clone(),
        formatted_body: None,
        timestamp_ms,
        kind: MessageKind::Text,
        state: NeutralMessageState::Sent,
        trust: TrustState::Unsupported,
        reply_to: None,
        thread_root: message.thread,
        edit_of: None,
        redacted: false,
        attachments: Vec::new(),
        reactions: Vec::new(),
        mentions: Default::default(),
    };
    {
        let mut locked = state.write().expect("state");
        locked
            .profiles
            .entry(sender.clone())
            .or_insert_with(|| Profile {
                user_id: sender,
                display_name: None,
                avatar: None,
                status: None,
            });
    }
    push_state_message(state, events, neutral, message.timestamp_ms.is_some());
}

fn root_tag(room: bool) -> &'static str {
    if room { "groupchat" } else { "chat" }
}

#[cfg_attr(not(target_family = "wasm"), async_trait)]
#[cfg_attr(target_family = "wasm", async_trait(?Send))]
impl ChatBackend for XmppBackend {
    impl_backend_any!(XmppBackend);

    fn protocol(&self) -> ProtocolKind {
        ProtocolKind::Xmpp
    }

    fn account(&self) -> &Account {
        &self.account
    }

    fn capabilities(&self) -> Capabilities {
        self.advertised
    }

    async fn connect(&self) -> Result<(), ProtocolError> {
        self.stopped.store(false, Ordering::SeqCst);
        let delay = Duration::from_millis(2_000);
        let mut backoff = delay;
        loop {
            if self.stopped.load(Ordering::SeqCst) {
                return Ok(());
            }
            match self.connect_once().await {
                Ok(()) => return Ok(()),
                Err(error) => {
                    self.emit(BackendEvent::Disconnected {
                        reason: Some(error.to_string()),
                    });
                    #[cfg(not(target_family = "wasm"))]
                    {
                        tokio::time::sleep(backoff).await;
                        backoff = backoff.saturating_mul(2).min(Duration::from_secs(180));
                    }
                    #[cfg(target_family = "wasm")]
                    {
                        let _ = backoff;
                        return Err(error);
                    }
                }
            }
        }
    }

    async fn disconnect(&self) -> Result<(), ProtocolError> {
        self.stopped.store(true, Ordering::SeqCst);
        let _ = self.send_wire("<presence type='unavailable'/>".to_owned());
        self.connected.store(false, Ordering::SeqCst);
        self.persist();
        Ok(())
    }

    fn subscribe(&self) -> EventStream {
        let mut receiver = self.events.subscribe();
        let state = self.state.clone();
        Box::pin(stream! {
            loop {
                match receiver.recv().await {
                    Ok(event) => yield event,
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        let chats = state.read().expect("state").chats.values().cloned().collect();
                        yield BackendEvent::ChatsChanged(chats);
                    }
                    Err(_) => break,
                }
            }
        })
    }

    async fn chats(&self) -> Result<Vec<NeutralChat>, ProtocolError> {
        Ok(self
            .state
            .read()
            .expect("state")
            .chats
            .values()
            .cloned()
            .collect())
    }

    async fn chat(&self, chat_id: &str) -> Result<NeutralChat, ProtocolError> {
        self.state
            .read()
            .expect("state")
            .chats
            .get(chat_id)
            .cloned()
            .ok_or_else(|| ProtocolError::NotFound("no such XMPP chat".to_owned()))
    }

    async fn messages(
        &self,
        chat_id: &str,
        before: Option<&str>,
        limit: u32,
    ) -> Result<Vec<NeutralMessage>, ProtocolError> {
        let state = self.state.read().expect("state");
        let history = state
            .messages
            .get(chat_id)
            .ok_or_else(|| ProtocolError::NotFound("no such XMPP chat".to_owned()))?;
        let end = match before {
            Some(before) => match history.iter().position(|message| message.id == before) {
                Some(index) => index,
                None => return Ok(Vec::new()),
            },
            None => history.len(),
        };
        let start = end.saturating_sub(limit as usize);
        Ok(history
            .iter()
            .skip(start)
            .take(end - start)
            .cloned()
            .collect())
    }

    async fn send(&self, message: SendMessage) -> Result<(), ProtocolError> {
        if !self.connected.load(Ordering::SeqCst) {
            return Err(ProtocolError::Transport("XMPP is not connected".to_owned()));
        }
        let body = message.body.clone();
        if body.starts_with('/') {
            return self.run_command(&message.chat_id, &body).await;
        }
        let id = self.next_id("xmpp");
        let kind = root_tag(
            self.state
                .read()
                .expect("state")
                .rooms
                .contains(&message.chat_id),
        );
        let mut wire = format!(
            "<message to='{}' type='{kind}' id='{}'><body>{}</body>",
            xml::escape(&message.chat_id),
            xml::escape(&id),
            xml::escape(&body)
        );
        if let Some(thread) = &message.thread_root {
            wire.push_str(&format!("<thread>{}</thread>", xml::escape(thread)));
        }
        if let Some(reply) = &message.reply_to {
            wire.push_str(&format!(
                "<reply xmlns='urn:xmpp:reply:0' id='{}'/>",
                xml::escape(reply)
            ));
        }
        wire.push_str("<markable xmlns='urn:xmpp:chat-markers:0'/>");
        wire.push_str(&format!("<request xmlns='{NS_RECEIPTS}'/>"));
        wire.push_str("</message>");
        self.send_wire(wire)?;
        let neutral = NeutralMessage {
            id: format!("xmpp:{id}"),
            chat_id: message.chat_id.clone(),
            sender: self.account.user_id.clone(),
            sender_name: None,
            body,
            formatted_body: None,
            timestamp_ms: now_ms(),
            kind: MessageKind::Text,
            state: NeutralMessageState::Sent,
            trust: TrustState::Unsupported,
            reply_to: message.reply_to.clone(),
            thread_root: message.thread_root.clone(),
            edit_of: None,
            redacted: false,
            attachments: Vec::new(),
            reactions: Vec::new(),
            mentions: Default::default(),
        };
        self.push_message(neutral.clone(), false);
        self.emit(BackendEvent::Sent {
            txn_id: message.txn_id,
            message: neutral,
        });
        Ok(())
    }

    async fn mark_read(&self, chat_id: &str, message_id: &str) -> Result<(), ProtocolError> {
        let target = message_id.strip_prefix("xmpp:").unwrap_or(message_id);
        self.send_wire(format!(
            "<message to='{}' type='chat'><displayed xmlns='{NS_CHAT_MARKERS}' id='{}'/></message>",
            xml::escape(chat_id),
            xml::escape(target)
        ))?;
        let mut state = self.state.write().expect("state");
        if let Some(chat) = state.chats.get_mut(chat_id) {
            chat.unread = Default::default();
        }
        drop(state);
        self.persist();
        self.emit(BackendEvent::Receipt {
            chat_id: chat_id.to_owned(),
            message_id: message_id.to_owned(),
        });
        Ok(())
    }

    async fn set_typing(&self, chat_id: &str, typing: bool) -> Result<(), ProtocolError> {
        let kind = root_tag(
            self.state
                .read()
                .expect("state")
                .rooms
                .iter()
                .any(|room| room == chat_id),
        );
        let tag = if typing { "composing" } else { "paused" };
        self.send_wire(format!(
            "<message to='{}' type='{kind}'><{tag} xmlns='{NS_CHATSTATES}'/></message>",
            xml::escape(chat_id)
        ))
    }

    async fn profile(&self, user_id: &str) -> Result<Profile, ProtocolError> {
        Ok(self
            .state
            .read()
            .expect("state")
            .profiles
            .get(user_id)
            .cloned()
            .unwrap_or(Profile {
                user_id: user_id.to_owned(),
                display_name: Some(user_id.to_owned()),
                avatar: None,
                status: None,
            }))
    }

    fn as_reactions(&self) -> Option<&dyn Reactions> {
        Some(self)
    }

    fn as_moderation(&self) -> Option<&dyn Moderation> {
        Some(self)
    }

    fn as_presence_api(&self) -> Option<&dyn PresenceApi> {
        Some(self)
    }

    fn as_recipients(&self) -> Option<&dyn Recipients> {
        Some(self)
    }

    fn as_search_chats(&self) -> Option<&dyn SearchChats> {
        Some(self)
    }
}

impl XmppBackend {
    async fn run_command(&self, chat_id: &str, line: &str) -> Result<(), ProtocolError> {
        let mut parts = line.trim().split_whitespace();
        let command = parts.next().unwrap_or("").to_ascii_uppercase();
        match command.as_str() {
            "/JOIN" => {
                let room = parts.next().unwrap_or(chat_id);
                self.join_room(room).await
            }
            "/PART" | "/LEAVE" => {
                let room = parts.next().unwrap_or(chat_id);
                self.leave_room(room).await
            }
            "/AWAY" => {
                let reason = line.trim().strip_prefix("/AWAY").unwrap_or("").trim();
                self.set_status(reason.is_empty().then(|| Status {
                    emoji: None,
                    text: reason.to_owned(),
                }))
                .await
            }
            "/MSG" => {
                let target = parts
                    .next()
                    .ok_or_else(|| ProtocolError::Invalid("/msg needs a JID".to_owned()))?;
                let body = parts.collect::<Vec<_>>().join(" ");
                if body.is_empty() {
                    return Err(ProtocolError::Invalid("/msg needs a message".to_owned()));
                }
                self.send(SendMessage::text(target, &body, self.next_id("tx")))
                    .await
            }
            _ => Err(ProtocolError::Invalid(format!(
                "unknown command /{command}"
            ))),
        }
    }

    async fn join_room(&self, room: &str) -> Result<(), ProtocolError> {
        let resource = self.state.read().expect("state").resource.clone();
        let full = format!("{room}/{resource}");
        self.send_wire(format!(
            "<presence to='{}'><x xmlns='{NS_MUC}'/></presence>",
            xml::escape(&full)
        ))?;
        {
            let mut state = self.state.write().expect("state");
            if !state.rooms.contains(&room.to_owned()) {
                state.rooms.push(room.to_owned());
            }
            state.last_room = room.to_owned();
        }
        self.ensure_chat(room, ChatKind::Channel, Some(room.to_owned()));
        self.persist();
        Ok(())
    }

    async fn leave_room(&self, room: &str) -> Result<(), ProtocolError> {
        let resource = self.state.read().expect("state").resource.clone();
        let full = format!("{room}/{resource}");
        self.send_wire(format!(
            "<presence to='{}' type='unavailable'/>",
            xml::escape(&full)
        ))?;
        {
            let mut state = self.state.write().expect("state");
            state.rooms.retain(|r| r != room);
            state.chats.remove(room);
            state.messages.remove(room);
            if state.last_room == room {
                state.last_room.clear();
            }
        }
        self.persist();
        self.emit_chats();
        Ok(())
    }
}

#[cfg_attr(not(target_family = "wasm"), async_trait)]
#[cfg_attr(target_family = "wasm", async_trait(?Send))]
impl Reactions for XmppBackend {
    async fn react(&self, chat_id: &str, message_id: &str, key: &str) -> Result<(), ProtocolError> {
        let target = message_id.strip_prefix("xmpp:").unwrap_or(message_id);
        let mut keys = Vec::new();
        if let Some(existing) = self
            .state
            .read()
            .expect("state")
            .messages
            .get(chat_id)
            .and_then(|history| history.iter().find(|m| m.id == message_id))
        {
            keys.extend(
                existing
                    .reactions
                    .iter()
                    .map(|reaction| reaction.key.clone()),
            );
        }
        if !keys.contains(&key.to_owned()) {
            keys.push(key.to_owned());
        }
        send_reactions(self, chat_id, target, &keys)
    }

    async fn remove_reaction(
        &self,
        chat_id: &str,
        message_id: &str,
        key: &str,
    ) -> Result<(), ProtocolError> {
        let target = message_id.strip_prefix("xmpp:").unwrap_or(message_id);
        let keys: Vec<String> = self
            .state
            .read()
            .expect("state")
            .messages
            .get(chat_id)
            .and_then(|history| history.iter().find(|m| m.id == message_id))
            .map(|message| {
                message
                    .reactions
                    .iter()
                    .filter(|reaction| reaction.key != key)
                    .map(|reaction| reaction.key.clone())
                    .collect()
            })
            .unwrap_or_default();
        send_reactions(self, chat_id, target, &keys)
    }
}

fn send_reactions(
    backend: &XmppBackend,
    chat_id: &str,
    target: &str,
    keys: &[String],
) -> Result<(), ProtocolError> {
    let id = backend.next_id("react");
    let kind = root_tag(
        backend
            .state
            .read()
            .expect("state")
            .rooms
            .iter()
            .any(|room| room == chat_id),
    );
    let mut wire = format!(
        "<message to='{}' type='{kind}' id='{id}'><reactions xmlns='{NS_REACTIONS}' id='{}'>",
        xml::escape(chat_id),
        xml::escape(target)
    );
    for key in keys {
        wire.push_str(&format!("<reaction>{}</reaction>", xml::escape(key)));
    }
    wire.push_str("</reactions></message>");
    backend.send_wire(wire)
}

#[cfg_attr(not(target_family = "wasm"), async_trait)]
#[cfg_attr(target_family = "wasm", async_trait(?Send))]
impl Moderation for XmppBackend {
    async fn kick(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        let _ = chat_id;
        let nick = resource_of(user_id);
        self.send_wire(format!(
            "<iq type='set' id='{}'><query xmlns='{NS_MUC_ADMIN}'><item nick='{}' role='none'/></query></iq>",
            xml::escape(&self.next_id("kick")),
            xml::escape(if nick.is_empty() { user_id } else { &nick })
        ))
    }

    async fn ban(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        let _ = chat_id;
        self.send_wire(format!(
            "<iq type='set' id='{}'><query xmlns='{NS_MUC_ADMIN}'><item jid='{}' affiliation='outcast'/></query></iq>",
            xml::escape(&self.next_id("ban")),
            xml::escape(&bare_jid(user_id))
        ))
    }

    async fn unban(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        let _ = chat_id;
        self.send_wire(format!(
            "<iq type='set' id='{}'><query xmlns='{NS_MUC_ADMIN}'><item jid='{}' affiliation='member'/></query></iq>",
            xml::escape(&self.next_id("unban")),
            xml::escape(&bare_jid(user_id))
        ))
    }
}

#[cfg_attr(not(target_family = "wasm"), async_trait)]
#[cfg_attr(target_family = "wasm", async_trait(?Send))]
impl PresenceApi for XmppBackend {
    async fn set_presence(&self, presence: Presence) -> Result<(), ProtocolError> {
        match presence {
            Presence::Offline => self.send_wire("<presence type='unavailable'/>".to_owned()),
            Presence::Away => self.send_wire("<presence><show>away</show></presence>".to_owned()),
            Presence::Busy => self.send_wire("<presence><show>dnd</show></presence>".to_owned()),
            Presence::Online | Presence::Unknown => self.send_wire("<presence/>".to_owned()),
        }
    }

    async fn set_status(&self, status: Option<Status>) -> Result<(), ProtocolError> {
        match status {
            Some(status) => self.send_wire(format!(
                "<presence><status>{}</status></presence>",
                xml::escape(&status.text)
            )),
            None => self.send_wire("<presence><status/></presence>".to_owned()),
        }
    }
}

#[cfg_attr(not(target_family = "wasm"), async_trait)]
#[cfg_attr(target_family = "wasm", async_trait(?Send))]
impl Recipients for XmppBackend {
    async fn create_chat(
        &self,
        users: &[String],
        _name: Option<&str>,
    ) -> Result<NeutralChat, ProtocolError> {
        let jid = users
            .first()
            .ok_or_else(|| ProtocolError::Invalid("no XMPP JID given".to_owned()))?;
        let bare = bare_jid(jid);
        self.ensure_chat(&bare, ChatKind::Direct, Some(bare.clone()));
        self.chat(&bare).await
    }

    async fn invite(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        self.send_wire(format!(
            "<message to='{}'><x xmlns='jabber:x:conference' jid='{}'/></message>",
            xml::escape(user_id),
            xml::escape(chat_id)
        ))
    }

    async fn join(&self, chat_id: &str) -> Result<NeutralChat, ProtocolError> {
        self.join_room(chat_id).await?;
        self.chat(chat_id).await
    }

    async fn leave(&self, chat_id: &str) -> Result<(), ProtocolError> {
        self.leave_room(chat_id).await
    }
}

#[cfg_attr(not(target_family = "wasm"), async_trait)]
#[cfg_attr(target_family = "wasm", async_trait(?Send))]
impl SearchChats for XmppBackend {
    async fn search_users(&self, query: &str) -> Result<Vec<Profile>, ProtocolError> {
        let needle = query.to_ascii_lowercase();
        Ok(self
            .state
            .read()
            .expect("state")
            .profiles
            .values()
            .filter(|profile| {
                profile.user_id.to_ascii_lowercase().contains(&needle)
                    || profile
                        .display_name
                        .as_deref()
                        .is_some_and(|name| name.to_ascii_lowercase().contains(&needle))
            })
            .cloned()
            .collect())
    }

    async fn search_messages(
        &self,
        chat_id: &str,
        query: &str,
        limit: u32,
    ) -> Result<Vec<NeutralMessage>, ProtocolError> {
        let needle = query.to_ascii_lowercase();
        Ok(self
            .state
            .read()
            .expect("state")
            .messages
            .get(chat_id)
            .map(|history| {
                history
                    .iter()
                    .rev()
                    .filter(|message| message.body.to_ascii_lowercase().contains(&needle))
                    .take(limit as usize)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default())
    }
}

pub struct XmppFactory;

#[cfg_attr(not(target_family = "wasm"), async_trait)]
#[cfg_attr(target_family = "wasm", async_trait(?Send))]
impl BackendFactory for XmppFactory {
    fn protocol(&self) -> ProtocolKind {
        ProtocolKind::Xmpp
    }

    async fn probe(&self, _endpoint: &str) -> Result<LoginOptions, ProtocolError> {
        Ok(LoginOptions {
            password: true,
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
        let (user, password) = match credentials {
            Credentials::Password { user, password } => (user, password),
            Credentials::Token { user, token } => (user, token),
            other => {
                return Err(ProtocolError::Invalid(format!(
                    "unsupported XMPP credentials: {other:?}"
                )));
            }
        };
        let config = XmppConfig::new(user.trim(), password);
        config
            .save(store_dir)
            .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        Ok(sages_protocol::backend_ref(XmppBackend::with_store(
            config,
            Some(store_dir),
        )?))
    }

    async fn restore(&self, store_dir: &Path) -> Result<BackendRef, ProtocolError> {
        let config =
            XmppConfig::load(store_dir).map_err(|error| ProtocolError::Auth(error.to_string()))?;
        Ok(sages_protocol::backend_ref(XmppBackend::with_store(
            config,
            Some(store_dir),
        )?))
    }

    fn stored_session(&self, store_dir: &Path) -> Option<Session> {
        let config = XmppConfig::load(store_dir).ok()?;
        Some(Session {
            protocol: ProtocolKind::Xmpp,
            user_id: config.bare_jid(),
            display_name: Some(config.localpart()),
        })
    }
}
