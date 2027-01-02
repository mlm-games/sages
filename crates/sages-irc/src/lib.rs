//! HexDroid-style IRCv3 backend for Sages.
//!
//! The crate is transport-first: `sages_protocol::ChatBackend` is implemented
//! over a real IRC connection, with the IRCv3 capability set, SASL, message
//! tags, replies, reactions, typing, read markers and a reconnecting pump.
//! Everything is `Send + Sync`; no UI types cross the event stream.

pub mod batch;
pub mod caps;
pub mod commands;
pub mod config;
pub mod filehost;
pub mod history;
pub mod isupport;
pub mod metadata;
pub mod sasl;
pub(crate) mod store;
pub mod sts;
pub mod whox;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use async_stream::stream;
use async_trait::async_trait;
use base64::Engine as Base64Engine;
use caps::NegotiatedCaps;
use config::{IrcNetwork, SaslConfig, SaslMechanism, WebPushSubscription};
use futures_util::StreamExt;
use irc::client::prelude::{Client, Command, Config as IrcConfig, Message as IrcMessage};
use irc::proto::{BatchSubCommand, CapSubCommand};
use isupport::Isupport;
use metadata::MetadataStore;
use sages_protocol::{
    Account, BackendEvent, BackendFactory, BackendRef, Capabilities, Chat as NeutralChat,
    ChatBackend, ChatKind, Credentials, Device, EventStream, LoginOptions, MediaRef, MediaTransfer,
    Message as NeutralMessage, MessageKind, MessageState as NeutralMessageState, Presence, Profile,
    ProtocolError, ProtocolKind, Reaction as NeutralReaction, Recipients, SearchChats, SendMessage,
    Session, Status, TimelineDiff, TrustState, impl_backend_any,
};
use sasl::ScramClient;
use tokio::sync::broadcast;

#[derive(Clone, Debug, Default)]
struct IrcState {
    chats: HashMap<String, NeutralChat>,
    messages: HashMap<String, std::collections::VecDeque<NeutralMessage>>,
    profiles: HashMap<String, Profile>,
    typing: HashMap<String, Vec<String>>,
    typing_generations: HashMap<(String, String), u64>,
    connected: bool,
    nick: String,
    last_channel: String,
    labels: HashMap<String, String>,
    accounts: HashMap<String, String>,
    batch: Option<BatchState>,
    history_batches: HashMap<String, HistoryBatch>,
    webpush: Option<WebPushSubscription>,
    monitor: Vec<String>,
}

#[derive(Clone, Debug)]
struct HistoryBatch {
    target: String,
    messages: Vec<NeutralMessage>,
}

#[derive(Clone, Debug)]
struct BatchState {
    id: String,
    target: String,
    lines: Vec<(String, bool)>,
    prefix: Option<irc::proto::Prefix>,
    tags: Option<Vec<irc::proto::message::Tag>>,
}

#[derive(Clone)]
pub struct IrcBackend {
    account: Account,
    config: IrcNetwork,
    advertised: Capabilities,
    caps: NegotiatedCaps,
    isupport: Isupport,
    metadata: MetadataStore,
    client: Arc<RwLock<Option<Arc<Client>>>>,
    state: Arc<RwLock<IrcState>>,
    events: broadcast::Sender<BackendEvent>,
    sequence: Arc<AtomicU64>,
    stopped: Arc<AtomicBool>,
    store: Option<Arc<store::IrcStore>>,
    sts_store: Option<Arc<sts::StsStore>>,
    sts_force: Arc<RwLock<Option<u16>>>,
}

impl IrcBackend {
    pub fn new(config: IrcNetwork) -> Result<Self, ProtocolError> {
        Self::with_store(config, None)
    }

    pub fn with_store(config: IrcNetwork, store_dir: Option<&Path>) -> Result<Self, ProtocolError> {
        let store = store_dir.map(|dir| Arc::new(store::IrcStore::new(dir, &config.id)));
        let mut state = store
            .as_ref()
            .and_then(|store| store.load())
            .map(|snapshot| snapshot.into_state())
            .unwrap_or_else(|| {
                let mut state = IrcState::default();
                state.nick = config.nickname.clone();
                state
            });
        let nick = config.nickname.clone();
        let user_id = config.user_id();
        let account = Account {
            id: user_id.clone(),
            user_id,
            display_name: Some(nick.clone()),
            avatar: None,
            endpoint: config.address(),
            protocol: ProtocolKind::Irc,
        };
        let advertised = Capabilities {
            reactions: true,
            typing: true,
            receipts: true,
            media_upload: true,
            presence: true,
            moderation: true,
            search: true,
            ..Capabilities::default()
        };
        let (events, _) = broadcast::channel(512);
        if state.monitor.is_empty() {
            state.monitor = config.monitor.clone();
        }
        let state = Arc::new(RwLock::new(state));
        if let Some(store) = &store {
            store.spawn_writer(state.clone());
        }
        Ok(Self {
            account,
            config,
            advertised,
            caps: NegotiatedCaps::default(),
            isupport: Isupport::default(),
            metadata: MetadataStore::default(),
            client: Arc::new(RwLock::new(None)),
            state,
            events,
            sequence: Arc::new(AtomicU64::new(0)),
            stopped: Arc::new(AtomicBool::new(false)),
            sts_store: store_dir.map(|dir| Arc::new(sts::StsStore::new(dir))),
            sts_force: Arc::new(RwLock::new(None)),
            store,
        })
    }

    pub fn config(&self) -> &IrcNetwork {
        &self.config
    }

    pub fn negotiated_caps(&self) -> &NegotiatedCaps {
        &self.caps
    }

    pub fn isupport(&self) -> &Isupport {
        &self.isupport
    }

    pub fn metadata(&self) -> &MetadataStore {
        &self.metadata
    }

    fn emit(&self, event: BackendEvent) {
        let _ = self.events.send(event);
    }

    fn mark_dirty(&self) {
        if let Some(store) = &self.store {
            store.mark_dirty();
        }
    }

    fn next_id(&self, prefix: &str) -> String {
        format!(
            "{}-{}",
            prefix,
            self.sequence.fetch_add(1, Ordering::Relaxed)
        )
    }

    fn effective_connection(&self) -> (bool, u16) {
        let now = now_ms();
        let policy = self
            .sts_store
            .as_ref()
            .and_then(|store| store.get(&self.config.server, now));
        let force = *self.sts_force.read().expect("sts");
        let port = force
            .or(policy.and_then(|policy| policy.port))
            .unwrap_or(self.config.port);
        let tls = self.config.tls || force.is_some() || policy.is_some();
        (tls, port)
    }

    fn irc_config(&self) -> IrcConfig {
        let (tls, port) = self.effective_connection();
        IrcConfig {
            nickname: Some(self.config.nickname.clone()),
            username: Some(self.config.ident()),
            realname: Some(
                self.config
                    .realname
                    .clone()
                    .unwrap_or_else(|| self.config.nickname.clone()),
            ),
            server: Some(self.config.server.clone()),
            port: Some(port),
            use_tls: Some(tls),
            password: self.config.password.clone(),
            channels: self.config.channels.clone(),
            channel_keys: self.config.channel_keys.clone(),
            ping_time: Some(60),
            ping_timeout: Some(180),
            version: Some("sages-irc:1.0:hexdroid-compatible".to_owned()),
            source: Some("https://hexdroid.org".to_owned()),
            ..IrcConfig::default()
        }
    }

    async fn connect_once(&self) -> Result<tokio::task::JoinHandle<()>, ProtocolError> {
        let mut client = Client::from_config(self.irc_config())
            .await
            .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        let stream = client
            .stream()
            .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        let client = Arc::new(client);
        *self.client.write().expect("client") = Some(client.clone());
        {
            let mut locked = self.state.write().expect("state");
            // A new connection registers under the configured nick, even after
            // a NICK change on the previous one.
            locked.nick = self.config.nickname.clone();
            locked.connected = false;
        }

        self.caps.clear();
        self.isupport.clear();
        caps::begin(&client).map_err(ProtocolError::Transport)?;
        {
            // A lost CAP ACK must not leave registration hanging forever.
            let watchdog_client = client.clone();
            let watchdog_state = self.state.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(30)).await;
                if !watchdog_state.read().expect("state").connected {
                    tracing::warn!("IRC registration stalled; ending CAP negotiation");
                    let _ =
                        watchdog_client.send(Command::CAP(None, CapSubCommand::END, None, None));
                }
            });
        }
        if let Some(password) = self.config.password.as_deref() {
            if !password.is_empty() {
                client
                    .send(Command::PASS(password.to_owned()))
                    .map_err(|error| ProtocolError::Transport(error.to_string()))?;
            }
        }
        client
            .send(Command::NICK(self.config.nickname.clone()))
            .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        client
            .send(Command::USER(
                self.config.ident(),
                "0".to_owned(),
                self.config
                    .realname
                    .clone()
                    .unwrap_or_else(|| self.config.nickname.clone()),
            ))
            .map_err(|error| ProtocolError::Transport(error.to_string()))?;

        let state = self.state.clone();
        let caps = self.caps.clone();
        let events = self.events.clone();
        let config = self.config.clone();
        let sasl = config.sasl.clone();
        let isupport = self.isupport.clone();
        let metadata = self.metadata.clone();
        let client_slot = self.client.clone();
        let store = self.store.clone();
        let sts_store = self.sts_store.clone();
        let sts_force = self.sts_force.clone();
        let pump_client = client.clone();
        let pump_task = tokio::spawn(async move {
            pump(
                stream, client, state, caps, isupport, metadata, events, config, sasl, store,
                sts_store, sts_force,
            )
            .await;
            // The socket is gone: stop handing out the dead client so sends
            // fail instead of being recorded as sent.
            let mut slot = client_slot.write().expect("client");
            if slot
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &pump_client))
            {
                *slot = None;
            }
        });
        Ok(pump_task)
    }

    /// Reconnect after a connection that ended while the app was running.
    async fn supervise(self: Arc<Self>) {
        let delay = self.config.reconnect_delay_ms.max(100);
        let mut backoff = delay;
        let mut pump = None;
        loop {
            if self.stopped.load(Ordering::SeqCst) || !self.config.auto_reconnect {
                return;
            }
            let pump = match pump.take() {
                Some(pump) => pump,
                None => {
                    if self.wait_backoff(backoff).await {
                        return;
                    }
                    match self.connect_once().await {
                        Ok(pump) => pump,
                        Err(error) => {
                            self.emit(BackendEvent::Disconnected {
                                reason: Some(error.to_string()),
                            });
                            backoff = (backoff.saturating_mul(2)).min(180_000);
                            continue;
                        }
                    }
                }
            };
            let _ = pump.await;
            backoff = delay;
        }
    }

    /// Sleep before a retry, waking early when the connection is stopped.
    /// Returns true when it was stopped.
    async fn wait_backoff(&self, millis: u64) -> bool {
        let mut random = [0u8; 8];
        let _ = getrandom::fill(&mut random);
        let jitter = u64::from_le_bytes(random) % (millis / 4 + 1);
        let mut remaining = millis.saturating_add(jitter);
        while remaining > 0 {
            if self.stopped.load(Ordering::SeqCst) {
                return true;
            }
            let step = remaining.min(100);
            tokio::time::sleep(Duration::from_millis(step)).await;
            remaining -= step;
        }
        self.stopped.load(Ordering::SeqCst)
    }

    fn disconnect_client(&self) {
        self.disconnect_client_with(None);
    }

    fn disconnect_client_with(&self, reason: Option<String>) {
        let reason = reason
            .filter(|reason| !reason.trim().is_empty())
            .unwrap_or_else(|| "Sages IRC signing off".to_owned());
        if let Some(client) = self.client.read().expect("client").clone() {
            let _ = client.send_quit(reason);
        }
        *self.client.write().expect("client") = None;
        self.state.write().expect("state").connected = false;
    }

    fn require_client(&self) -> Result<Arc<Client>, ProtocolError> {
        self.client
            .read()
            .expect("client")
            .clone()
            .ok_or_else(|| ProtocolError::Transport("IRC is not connected".to_owned()))
    }

    fn ensure_chat(&self, id: &str, kind: ChatKind, name: Option<String>) {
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
        drop(state);
        self.mark_dirty();
    }

    async fn push_message(&self, message: NeutralMessage) {
        let chat = message.chat_id.clone();
        let mut state = self.state.write().expect("state");
        let history = state.messages.entry(chat.clone()).or_default();
        history.push_back(message.clone());
        if history.len() > 5000 {
            history.pop_front();
        }
        if let Some(entry) = state.chats.get_mut(&chat) {
            entry.last_activity_ms = Some(message.timestamp_ms);
            entry.preview = Some(sages_protocol::MessagePreview {
                sender: message
                    .sender_name
                    .clone()
                    .unwrap_or_else(|| message.sender.clone()),
                body: message.body.clone(),
                timestamp_ms: message.timestamp_ms,
                encrypted: false,
            });
        }
        drop(state);
        self.mark_dirty();
        self.emit(BackendEvent::Timeline {
            chat_id: chat,
            diff: TimelineDiff::Append(vec![message]),
        });
    }

    fn channel(&self, target: &str) -> String {
        chat_id_for(target)
    }

    fn wire_target(&self, chat_id: &str) -> String {
        chat_id
            .strip_prefix("irc-dm:")
            .unwrap_or(chat_id)
            .to_owned()
    }

    pub async fn fetch_history(
        &self,
        chat_id: &str,
        before: Option<&str>,
        limit: u32,
    ) -> Result<Vec<NeutralMessage>, ProtocolError> {
        if !self.caps.supports_chathistory() {
            return self.messages(chat_id, before, limit).await;
        }
        let client = match self.require_client() {
            Ok(client) => client,
            Err(_) => return self.messages(chat_id, before, limit).await,
        };
        let count = (limit as usize)
            .max(1)
            .min(self.isupport.chat_history_limit().max(1));
        let newest = {
            let state = self.state.read().expect("state");
            state
                .messages
                .get(chat_id)
                .and_then(|history| history.iter().rev().find_map(history::server_msgid))
                .map(str::to_owned)
        };
        let command = match (before.and_then(history::msgid), newest) {
            (Some(cursor), _) => history::before_command(&self.wire_target(chat_id), cursor, count),
            (None, Some(cursor)) => {
                history::after_command(&self.wire_target(chat_id), &cursor, count)
            }
            (None, None) => history::latest_command(&self.wire_target(chat_id), count),
        };
        let mut events = self.events.subscribe();
        client
            .send(Command::Raw(command, Vec::new()))
            .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        let _ = tokio::time::timeout(Duration::from_secs(5), async {
            while let Ok(event) = events.recv().await {
                match event {
                    BackendEvent::Timeline {
                        chat_id: id,
                        diff: TimelineDiff::Prepend(_),
                    } if id == chat_id => break,
                    BackendEvent::Error(error) if error.contains("CHATHISTORY") => break,
                    _ => {}
                }
            }
        })
        .await;
        self.messages(chat_id, before, limit).await
    }

    pub fn vapid_key(&self) -> Option<String> {
        self.isupport.vapid()
    }

    pub fn webpush_subscription(&self) -> Option<WebPushSubscription> {
        self.state.read().expect("state").webpush.clone()
    }

    pub async fn webpush_register(
        &self,
        endpoint: &str,
        auth: &str,
        p256dh: &str,
    ) -> Result<(), ProtocolError> {
        if endpoint.is_empty() || auth.is_empty() || p256dh.is_empty() {
            return Err(ProtocolError::Invalid(
                "webpush subscription needs endpoint, auth and p256dh".to_owned(),
            ));
        }
        if !self.caps.has("draft/webpush") && !self.caps.has("soju.im/webpush") {
            return Err(ProtocolError::unsupported("webpush"));
        }
        let client = self.require_client()?;
        client
            .send(Command::Raw(
                format!("WEBPUSH REGISTER {endpoint} auth={auth};p256dh={p256dh}"),
                Vec::new(),
            ))
            .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        self.state.write().expect("state").webpush = Some(WebPushSubscription {
            endpoint: endpoint.to_owned(),
            auth: auth.to_owned(),
            p256dh: p256dh.to_owned(),
        });
        self.mark_dirty();
        Ok(())
    }

    pub async fn webpush_unregister(&self, endpoint: &str) -> Result<(), ProtocolError> {
        let client = self.require_client()?;
        client
            .send(Command::Raw(
                format!("WEBPUSH UNREGISTER {endpoint}"),
                Vec::new(),
            ))
            .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        let mut locked = self.state.write().expect("state");
        if locked
            .webpush
            .as_ref()
            .is_some_and(|sub| sub.endpoint == endpoint)
        {
            locked.webpush = None;
        }
        drop(locked);
        self.mark_dirty();
        Ok(())
    }

    pub async fn register_account(
        &self,
        account: &str,
        email: &str,
        password: &str,
    ) -> Result<(), ProtocolError> {
        let client = self.require_client()?;
        client
            .send(Command::Raw(
                format!("REGISTER {account} {email} :{password}"),
                Vec::new(),
            ))
            .map_err(|error| ProtocolError::Transport(error.to_string()))
    }

    pub async fn verify_account(&self, account: &str, code: &str) -> Result<(), ProtocolError> {
        let client = self.require_client()?;
        client
            .send(Command::Raw(
                format!("VERIFY {account} :{code}"),
                Vec::new(),
            ))
            .map_err(|error| ProtocolError::Transport(error.to_string()))
    }

    pub fn monitor_list(&self) -> Vec<String> {
        self.state.read().expect("state").monitor.clone()
    }

    pub async fn set_monitor_watchlist(&self, nicks: &[String]) -> Result<(), ProtocolError> {
        let wanted = clean_watchlist(nicks);
        let current = self.state.read().expect("state").monitor.clone();
        let add: Vec<String> = wanted
            .iter()
            .filter(|nick| {
                !current
                    .iter()
                    .any(|existing| existing.eq_ignore_ascii_case(nick))
            })
            .cloned()
            .collect();
        let remove: Vec<String> = current
            .iter()
            .filter(|existing| {
                !wanted
                    .iter()
                    .any(|nick| nick.eq_ignore_ascii_case(existing))
            })
            .cloned()
            .collect();
        if let Ok(client) = self.require_client() {
            for line in monitor_commands('+', &add) {
                client
                    .send(Command::Raw(line, Vec::new()))
                    .map_err(|error| ProtocolError::Transport(error.to_string()))?;
            }
            for line in monitor_commands('-', &remove) {
                client
                    .send(Command::Raw(line, Vec::new()))
                    .map_err(|error| ProtocolError::Transport(error.to_string()))?;
            }
        }
        self.state.write().expect("state").monitor = wanted;
        self.mark_dirty();
        Ok(())
    }

    pub fn ingest_push_line(&self, line: &str) -> Result<(), ProtocolError> {
        let message: IrcMessage = line
            .trim_end_matches(['\r', '\n'])
            .parse()
            .map_err(|error| ProtocolError::Invalid(format!("invalid IRC push line: {error}")))?;
        let state = self.state.clone();
        let caps = self.caps.clone();
        let events = self.events.clone();
        match &message.command {
            Command::PRIVMSG(target, body) => ingest_message(
                &message,
                target,
                body,
                MessageKind::Text,
                &state,
                &caps,
                &events,
            ),
            Command::NOTICE(target, body) => ingest_message(
                &message,
                target,
                body,
                MessageKind::Notice,
                &state,
                &caps,
                &events,
            ),
            Command::INVITE(target, channel)
                if target.eq_ignore_ascii_case(&self.state.read().expect("state").nick) =>
            {
                handle_invite(
                    message.source_nickname().unwrap_or("server"),
                    channel,
                    &state,
                    &events,
                )
            }
            _ => {}
        }
        Ok(())
    }

    pub fn clear_sts_policies(&self) {
        if let Some(store) = &self.sts_store {
            let _ = store.clear(&self.config.server);
        }
        *self.sts_force.write().expect("sts") = None;
    }
}

#[async_trait]
impl ChatBackend for IrcBackend {
    impl_backend_any!(IrcBackend);

    fn protocol(&self) -> ProtocolKind {
        ProtocolKind::Irc
    }

    fn account(&self) -> &Account {
        &self.account
    }

    fn capabilities(&self) -> Capabilities {
        self.advertised
    }

    async fn connect(&self) -> Result<(), ProtocolError> {
        self.stopped.store(false, Ordering::SeqCst);
        let mut events = self.events.subscribe();
        let pump = match self.connect_once().await {
            Ok(pump) => pump,
            Err(error) => {
                self.emit(BackendEvent::Disconnected {
                    reason: Some(error.to_string()),
                });
                return Err(error);
            }
        };
        let mut last_error: Option<String> = None;
        let registration = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                match events.recv().await {
                    Ok(BackendEvent::Connected(_)) => return Ok(()),
                    Ok(BackendEvent::Disconnected { reason }) => {
                        let message = last_error
                            .take()
                            .or(reason)
                            .unwrap_or_else(|| "IRC registration failed".to_owned());
                        return Err(ProtocolError::Auth(message));
                    }
                    Ok(BackendEvent::Error(message)) => {
                        last_error = Some(message);
                    }
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        if self.state.read().expect("state").connected {
                            return Ok(());
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                        return Err(ProtocolError::Transport(
                            "IRC event stream closed".to_owned(),
                        ));
                    }
                }
            }
        })
        .await;
        match registration {
            Ok(Ok(())) => {
                if self.config.auto_reconnect {
                    let backend = Arc::new(self.clone());
                    tokio::spawn(async move {
                        let _ = pump.await;
                        backend.supervise().await;
                    });
                }
                Ok(())
            }
            Ok(Err(error)) => {
                self.disconnect_client();
                let _ = tokio::time::timeout(Duration::from_secs(2), pump).await;
                Err(error)
            }
            Err(_) => {
                self.disconnect_client();
                let _ = tokio::time::timeout(Duration::from_secs(2), pump).await;
                Err(ProtocolError::Transport(
                    last_error.unwrap_or_else(|| "IRC registration timed out".to_owned()),
                ))
            }
        }
    }

    async fn disconnect(&self) -> Result<(), ProtocolError> {
        self.stopped.store(true, Ordering::SeqCst);
        self.disconnect_client();
        let locked = self.state.read().expect("state");
        if let Some(store) = &self.store {
            store.flush(&locked);
        }
        Ok(())
    }

    fn subscribe(&self) -> EventStream {
        let mut receiver = self.events.subscribe();
        let state = self.state.clone();
        Box::pin(stream! {
            loop {
                match receiver.recv().await {
                    Ok(event) => yield event,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                        // Events were dropped: tell the consumer to re-read
                        // instead of silently continuing from a gap.
                        let chats = state
                            .read()
                            .expect("state")
                            .chats
                            .values()
                            .cloned()
                            .collect();
                        yield BackendEvent::ChatsChanged(chats);
                        yield BackendEvent::Error(format!(
                            "IRC events were dropped ({skipped} skipped); state reloaded"
                        ));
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
            .ok_or_else(|| ProtocolError::NotFound("no such IRC buffer".to_owned()))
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
            .ok_or_else(|| ProtocolError::NotFound("no such IRC buffer".to_owned()))?;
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
        let body = message.body.clone();
        if body.starts_with('/') {
            return self.run_command(&message.chat_id, &body).await;
        }
        let target = self.wire_target(&message.chat_id);
        let client = self.require_client()?;
        let timestamp = now_ms();
        let id = self.next_id("irc");
        let mut neutral = NeutralMessage {
            id: id.clone(),
            chat_id: message.chat_id.clone(),
            sender: self.state.read().expect("state").nick.clone(),
            sender_name: None,
            body: body.clone(),
            formatted_body: None,
            timestamp_ms: timestamp,
            kind: MessageKind::Text,
            state: NeutralMessageState::Sending,
            trust: TrustState::Unsupported,
            reply_to: message.reply_to.clone(),
            thread_root: None,
            edit_of: None,
            redacted: false,
            attachments: Vec::new(),
            reactions: Vec::new(),
            mentions: Default::default(),
        };
        let mut tags: Vec<irc::proto::message::Tag> = Vec::new();
        if !message.txn_id.is_empty() {
            tags.push(irc::proto::message::Tag(
                "label".to_owned(),
                Some(message.txn_id.clone()),
            ));
            self.state
                .write()
                .expect("state")
                .labels
                .insert(message.txn_id.clone(), id.clone());
        }
        if self.caps.supports_replies() {
            if let Some(reply) = message.reply_to.as_deref() {
                let msgid = reply.strip_prefix("irc:").unwrap_or(reply).to_owned();
                tags.push(irc::proto::message::Tag(
                    "+reply".to_owned(),
                    Some(msgid.clone()),
                ));
                tags.push(irc::proto::message::Tag(
                    "+draft/reply".to_owned(),
                    Some(msgid),
                ));
            }
        }
        let last_channel = self.state.read().expect("state").last_channel.clone();
        if !target.starts_with('#')
            && !last_channel.is_empty()
            && self.caps.tag_allowed("+draft/channel-context")
        {
            tags.push(irc::proto::message::Tag(
                "+draft/channel-context".to_owned(),
                Some(last_channel),
            ));
        }
        let tags = (!tags.is_empty()).then_some(tags.clone());
        let multiline =
            body.contains('\n') && (self.caps.has("draft/multiline") || self.caps.has("multiline"));
        if multiline {
            let batch_id = self.next_id("batch");
            let label = tags
                .as_ref()
                .and_then(|tags| tags.iter().find(|tag| tag.0 == "label").cloned());
            let base_tags: Vec<irc::proto::message::Tag> = tags
                .clone()
                .unwrap_or_default()
                .into_iter()
                .filter(|tag| tag.0 != "label")
                .collect();
            client
                .send(IrcMessage {
                    tags: label.map(|label| vec![label]),
                    prefix: None,
                    command: batch::start_command(&batch_id, &target),
                })
                .map_err(|error| ProtocolError::Transport(error.to_string()))?;
            for line in body.split('\n') {
                let mut line_tags = base_tags.clone();
                line_tags.push(irc::proto::message::Tag(
                    "batch".to_owned(),
                    Some(batch_id.clone()),
                ));
                let mut wire = IrcMessage::with_tags(
                    Some(line_tags.clone()),
                    None,
                    "PRIVMSG",
                    vec![target.as_str(), line],
                )
                .map_err(|error| ProtocolError::Invalid(error.to_string()))?;
                wire.tags = Some(line_tags);
                client
                    .send(wire)
                    .map_err(|error| ProtocolError::Transport(error.to_string()))?;
            }
            client
                .send(batch::end_command(&batch_id))
                .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        } else {
            let mut wire = IrcMessage::with_tags(
                tags.clone(),
                None,
                "PRIVMSG",
                vec![target.as_str(), body.as_str()],
            )
            .map_err(|error| ProtocolError::Invalid(error.to_string()))?;
            wire.tags = tags;
            client
                .send(wire)
                .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        }
        neutral.state = NeutralMessageState::Sent;
        self.push_message(neutral.clone()).await;
        self.emit(BackendEvent::Sent {
            txn_id: message.txn_id,
            message: neutral,
        });
        Ok(())
    }

    async fn mark_read(&self, chat_id: &str, message_id: &str) -> Result<(), ProtocolError> {
        let target = self.wire_target(chat_id);
        let client = self.require_client()?;
        let timestamp = self
            .state
            .read()
            .expect("state")
            .messages
            .get(chat_id)
            .and_then(|history| history.iter().find(|m| m.id == message_id))
            .map(|m| m.timestamp_ms)
            .ok_or_else(|| ProtocolError::NotFound("no such message".to_owned()))?;
        if self.caps.supports_read_marker() {
            let iso = iso8601(timestamp);
            let command = if self.caps.has("soju.im/read") {
                format!("READ {target} timestamp={iso}")
            } else {
                format!("MARKREAD {target} timestamp={iso}")
            };
            client
                .send(Command::Raw(command, Vec::new()))
                .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        }
        {
            let mut state = self.state.write().expect("state");
            if let Some(chat) = state.chats.get_mut(chat_id) {
                chat.unread = Default::default();
            }
        }
        self.mark_dirty();
        self.emit(BackendEvent::Receipt {
            chat_id: chat_id.to_owned(),
            message_id: message_id.to_owned(),
        });
        Ok(())
    }

    async fn redact(&self, chat_id: &str, message_id: &str) -> Result<(), ProtocolError> {
        let client = self.require_client()?;
        let msgid = message_id
            .strip_prefix("irc:")
            .unwrap_or(message_id)
            .to_owned();
        client
            .send(Command::Raw(
                "REDACT".to_owned(),
                vec![self.wire_target(chat_id), msgid],
            ))
            .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        let updated = {
            let mut state = self.state.write().expect("state");
            let message = state
                .messages
                .get_mut(chat_id)
                .and_then(|history| history.iter_mut().find(|m| m.id == message_id))
                .ok_or_else(|| ProtocolError::NotFound("no such message".to_owned()))?;
            message.redacted = true;
            message.body = "message deleted".to_owned();
            message.clone()
        };
        self.mark_dirty();
        self.emit(BackendEvent::Timeline {
            chat_id: chat_id.to_owned(),
            diff: TimelineDiff::Update(updated),
        });
        Ok(())
    }

    async fn set_typing(&self, chat_id: &str, typing: bool) -> Result<(), ProtocolError> {
        if !self.caps.supports_typing() {
            return Ok(());
        }
        let client = self.require_client()?;
        let target = self.wire_target(chat_id);
        let value = if typing { "active" } else { "done" };
        let mut wire = IrcMessage::with_tags(
            Some(vec![irc::proto::message::Tag(
                "+typing".to_owned(),
                Some(value.to_owned()),
            )]),
            None,
            "TAGMSG",
            vec![target.as_str()],
        )
        .map_err(|error| ProtocolError::Invalid(error.to_string()))?;
        wire.tags = Some(vec![irc::proto::message::Tag(
            "+typing".to_owned(),
            Some(value.to_owned()),
        )]);
        client
            .send(wire)
            .map_err(|error| ProtocolError::Transport(error.to_string()))
    }

    async fn profile(&self, user_id: &str) -> Result<Profile, ProtocolError> {
        let mut profile = self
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
            });
        if let Some(name) = self.metadata.get(user_id, "display-name") {
            profile.display_name = Some(name);
        }
        if let Some(status) = self.metadata.get(user_id, "status") {
            profile.status = Some(Status {
                emoji: None,
                text: status,
            });
        }
        if let Some(avatar) = self.metadata.get(user_id, "avatar") {
            profile.avatar = Some(MediaRef::Url(avatar));
        }
        if let Some(account) = self.state.read().expect("state").accounts.get(user_id)
            && profile.display_name.as_deref() == Some(user_id)
        {
            profile.display_name = Some(account.clone());
        }
        if profile.display_name.is_some() && profile.status.is_some() && profile.avatar.is_some() {
            return Ok(profile);
        }
        let Ok(client) = self.require_client() else {
            // Offline: answer from what is cached instead of failing.
            return Ok(profile);
        };
        client
            .send(Command::Raw("WHOIS".to_owned(), vec![user_id.to_owned()]))
            .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        Ok(profile)
    }

    fn as_reactions(&self) -> Option<&dyn sages_protocol::Reactions> {
        Some(self)
    }

    fn as_media_transfer(&self) -> Option<&dyn MediaTransfer> {
        Some(self)
    }

    fn as_moderation(&self) -> Option<&dyn sages_protocol::Moderation> {
        Some(self)
    }

    fn as_presence_api(&self) -> Option<&dyn sages_protocol::PresenceApi> {
        Some(self)
    }

    fn as_recipients(&self) -> Option<&dyn Recipients> {
        Some(self)
    }

    fn as_search_chats(&self) -> Option<&dyn SearchChats> {
        Some(self)
    }

    fn as_encryption(&self) -> Option<&dyn sages_protocol::Encryption> {
        Some(self)
    }

    fn as_threads(&self) -> Option<&dyn sages_protocol::Threads> {
        Some(self)
    }
}

impl IrcBackend {
    async fn run_command(&self, chat_id: &str, line: &str) -> Result<(), ProtocolError> {
        let command = commands::parse(line, &self.wire_target(chat_id))
            .map_err(|error| ProtocolError::Invalid(error.message))?;
        let client = self.require_client()?;
        match command {
            commands::IrcCommand::Privmsg { target, body } => client
                .send_privmsg(&target, &body)
                .map_err(|error| ProtocolError::Transport(error.to_string())),
            commands::IrcCommand::Action { target, body } => client
                .send_action(&target, &body)
                .map_err(|error| ProtocolError::Transport(error.to_string())),
            commands::IrcCommand::Notice { target, body } => client
                .send_notice(&target, &body)
                .map_err(|error| ProtocolError::Transport(error.to_string())),
            commands::IrcCommand::Join { channel, key } => {
                if let Some(key) = key {
                    client
                        .send_join_with_keys(&channel, &key)
                        .map_err(|error| ProtocolError::Transport(error.to_string()))?;
                } else {
                    client
                        .send_join(&channel)
                        .map_err(|error| ProtocolError::Transport(error.to_string()))?;
                }
                self.ensure_chat(&channel, ChatKind::Channel, Some(channel.clone()));
                Ok(())
            }
            commands::IrcCommand::Part { channel, reason } => {
                let reason = reason.unwrap_or_else(|| "Leaving".to_owned());
                client
                    .send(Command::PART(channel.clone(), Some(reason)))
                    .map_err(|error| ProtocolError::Transport(error.to_string()))
            }
            commands::IrcCommand::Quit(reason) => {
                self.disconnect_client_with(reason);
                Ok(())
            }
            commands::IrcCommand::Nick(nick) => client
                .send(Command::NICK(nick))
                .map_err(|error| ProtocolError::Transport(error.to_string())),
            commands::IrcCommand::Topic { channel, topic } => client
                .send(Command::TOPIC(channel, topic))
                .map_err(|error| ProtocolError::Transport(error.to_string())),
            commands::IrcCommand::Invite { channel, nick } => client
                .send_invite(&nick, &channel)
                .map_err(|error| ProtocolError::Transport(error.to_string())),
            commands::IrcCommand::Kick {
                channel,
                nick,
                reason,
            } => client
                .send_kick(&channel, &nick, reason.as_deref().unwrap_or(""))
                .map_err(|error| ProtocolError::Transport(error.to_string())),
            commands::IrcCommand::Mode { target, mode } => client
                .send(Command::Raw("MODE".to_owned(), vec![target, mode]))
                .map_err(|error| ProtocolError::Transport(error.to_string())),
            commands::IrcCommand::Whois(nick) => client
                .send(Command::Raw("WHOIS".to_owned(), vec![nick]))
                .map_err(|error| ProtocolError::Transport(error.to_string())),
            commands::IrcCommand::Away(message) => client
                .send(Command::AWAY(message))
                .map_err(|error| ProtocolError::Transport(error.to_string())),
            commands::IrcCommand::Raw(raw) => client
                .send(Command::Raw(raw, Vec::new()))
                .map_err(|error| ProtocolError::Transport(error.to_string())),
        }
    }

    async fn react_inner(
        &self,
        chat_id: &str,
        message_id: &str,
        key: &str,
        remove: bool,
    ) -> Result<(), ProtocolError> {
        if !self.caps.supports_reactions() {
            return Ok(());
        }
        let client = self.require_client()?;
        {
            let tag = if remove {
                "+draft/unreact"
            } else {
                "+draft/react"
            };
            let mut tags = vec![
                irc::proto::message::Tag(tag.to_owned(), Some(key.to_owned())),
                irc::proto::message::Tag(
                    "+reply".to_owned(),
                    Some(
                        message_id
                            .strip_prefix("irc:")
                            .unwrap_or(message_id)
                            .to_owned(),
                    ),
                ),
            ];
            if remove {
                tags.push(irc::proto::message::Tag(
                    "+draft/react-removed".to_owned(),
                    Some(key.to_owned()),
                ));
            }
            let mut wire = IrcMessage::with_tags(
                None,
                None,
                "TAGMSG",
                vec![self.wire_target(chat_id).as_str()],
            )
            .map_err(|error| ProtocolError::Invalid(error.to_string()))?;
            wire.tags = Some(tags);
            client
                .send(wire)
                .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        }
        let nick = self.state.read().expect("state").nick.clone();
        let mut state = self.state.write().expect("state");
        if let Some(history) = state.messages.get_mut(chat_id) {
            if let Some(message) = history.iter_mut().find(|m| m.id == message_id) {
                if let Some(reaction) = message.reactions.iter_mut().find(|r| r.key == key) {
                    if remove {
                        reaction.senders.retain(|sender| sender != &nick);
                    } else if !reaction.senders.contains(&nick) {
                        reaction.senders.push(nick.clone());
                    }
                } else if !remove {
                    message.reactions.push(NeutralReaction {
                        key: key.to_owned(),
                        senders: vec![nick.clone()],
                    });
                }
                let updated = message.clone();
                drop(state);
                self.mark_dirty();
                self.emit(BackendEvent::Timeline {
                    chat_id: chat_id.to_owned(),
                    diff: TimelineDiff::Update(updated),
                });
            }
        }
        Ok(())
    }
}

#[async_trait]
impl sages_protocol::Reactions for IrcBackend {
    async fn react(&self, chat_id: &str, message_id: &str, key: &str) -> Result<(), ProtocolError> {
        self.react_inner(chat_id, message_id, key, false).await
    }

    async fn remove_reaction(
        &self,
        chat_id: &str,
        message_id: &str,
        key: &str,
    ) -> Result<(), ProtocolError> {
        self.react_inner(chat_id, message_id, key, true).await
    }
}

#[async_trait]
impl sages_protocol::Moderation for IrcBackend {
    async fn kick(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        let client = self.require_client()?;
        client
            .send_kick(&self.wire_target(chat_id), user_id, "")
            .map_err(|error| ProtocolError::Transport(error.to_string()))
    }

    async fn ban(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        let client = self.require_client()?;
        client
            .send(Command::Raw(
                "MODE".to_owned(),
                vec![
                    self.wire_target(chat_id),
                    "+b".to_owned(),
                    format!("*!*@{user_id}"),
                ],
            ))
            .map_err(|error| ProtocolError::Transport(error.to_string()))
    }

    async fn unban(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        let client = self.require_client()?;
        client
            .send(Command::Raw(
                "MODE".to_owned(),
                vec![
                    self.wire_target(chat_id),
                    "-b".to_owned(),
                    format!("*!*@{user_id}"),
                ],
            ))
            .map_err(|error| ProtocolError::Transport(error.to_string()))
    }
}

#[async_trait]
impl sages_protocol::PresenceApi for IrcBackend {
    async fn set_presence(&self, presence: Presence) -> Result<(), ProtocolError> {
        let client = self.require_client()?;
        let away = matches!(
            presence,
            Presence::Away | Presence::Offline | Presence::Busy
        );
        client
            .send(Command::AWAY(away.then(|| "Away".to_owned())))
            .map_err(|error| ProtocolError::Transport(error.to_string()))
    }

    async fn set_status(&self, status: Option<Status>) -> Result<(), ProtocolError> {
        let client = self.require_client()?;
        let text = status.map(|status| status.text);
        if self.caps.has("setname") {
            if let Some(text) = text {
                return client
                    .send(Command::Raw("SETNAME".to_owned(), vec![text]))
                    .map_err(|error| ProtocolError::Transport(error.to_string()));
            }
        }
        client
            .send(Command::AWAY(text))
            .map_err(|error| ProtocolError::Transport(error.to_string()))
    }
}

#[async_trait]
impl Recipients for IrcBackend {
    async fn create_chat(
        &self,
        users: &[String],
        _name: Option<&str>,
    ) -> Result<NeutralChat, ProtocolError> {
        let nick = users
            .first()
            .ok_or_else(|| ProtocolError::Invalid("no IRC nickname given".to_owned()))?;
        let id = self.channel(nick);
        self.ensure_chat(&id, ChatKind::Direct, Some(nick.clone()));
        self.chat(&id).await
    }

    async fn invite(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        let client = self.require_client()?;
        client
            .send_invite(user_id, &self.wire_target(chat_id))
            .map_err(|error| ProtocolError::Transport(error.to_string()))
    }

    async fn join(&self, chat_id: &str) -> Result<NeutralChat, ProtocolError> {
        let channel = self.wire_target(chat_id);
        let client = self.require_client()?;
        client
            .send_join(&channel)
            .map_err(|error| ProtocolError::Transport(error.to_string()))?;
        self.ensure_chat(&channel, ChatKind::Channel, Some(channel.clone()));
        self.chat(&channel).await
    }

    async fn leave(&self, chat_id: &str) -> Result<(), ProtocolError> {
        let client = self.require_client()?;
        client
            .send_part(&self.wire_target(chat_id))
            .map_err(|error| ProtocolError::Transport(error.to_string()))
    }
}

#[async_trait]
impl SearchChats for IrcBackend {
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
        let state = self.state.read().expect("state");
        Ok(state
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

#[async_trait]
impl sages_protocol::Encryption for IrcBackend {
    async fn trust(&self, _user_id: &str) -> Result<TrustState, ProtocolError> {
        Ok(TrustState::Unsupported)
    }

    async fn devices(&self) -> Result<Vec<Device>, ProtocolError> {
        Ok(Vec::new())
    }
}

#[async_trait]
impl sages_protocol::Threads for IrcBackend {
    async fn thread_messages(
        &self,
        chat_id: &str,
        root: &str,
        before: Option<&str>,
        limit: u32,
    ) -> Result<Vec<NeutralMessage>, ProtocolError> {
        let state = self.state.read().expect("state");
        let empty = std::collections::VecDeque::new();
        let history = state.messages.get(chat_id).unwrap_or(&empty);
        let mut items: Vec<NeutralMessage> = history
            .iter()
            .filter(|message| {
                message.reply_to.as_deref() == Some(root)
                    || message.thread_root.as_deref() == Some(root)
            })
            .cloned()
            .collect();
        if let Some(before) = before {
            match items.iter().position(|message| message.id == before) {
                Some(index) => items.truncate(index),
                None => return Ok(Vec::new()),
            }
        }
        let skip = items.len().saturating_sub(limit as usize);
        Ok(items.into_iter().skip(skip).collect())
    }

    async fn send_thread(&self, message: SendMessage) -> Result<(), ProtocolError> {
        self.send(message).await
    }
}

#[async_trait]
impl MediaTransfer for IrcBackend {
    async fn upload(&self, path: &str, mime: Option<&str>) -> Result<MediaRef, ProtocolError> {
        let url = self.isupport.file_host().ok_or_else(|| {
            ProtocolError::Invalid("server does not advertise a filehost".to_owned())
        })?;
        let bytes = std::fs::read(path)
            .map_err(|error| ProtocolError::Invalid(format!("cannot read {path}: {error}")))?;
        let name = Path::new(path).file_name().and_then(|name| name.to_str());
        let (username, password) = match &self.config.sasl {
            Some(sasl) => (
                Some(sasl.username.clone()),
                sasl.password
                    .clone()
                    .or_else(|| self.config.password.clone()),
            ),
            None => (Some(self.config.ident()), self.config.password.clone()),
        };
        let url = filehost::upload(
            &url,
            username.as_deref(),
            password.as_deref(),
            name,
            mime,
            bytes,
            self.effective_connection().0,
        )
        .await?;
        Ok(MediaRef::Url(url))
    }

    async fn download(&self, media: &MediaRef, path: &str) -> Result<(), ProtocolError> {
        let MediaRef::Url(url) = media else {
            return Err(ProtocolError::unsupported("downloading non-URL media"));
        };
        filehost::download(url, path).await
    }
}

pub struct IrcFactory;

#[async_trait]
impl BackendFactory for IrcFactory {
    fn protocol(&self) -> ProtocolKind {
        ProtocolKind::Irc
    }

    async fn probe(&self, _endpoint: &str) -> Result<LoginOptions, ProtocolError> {
        Ok(LoginOptions {
            password: true,
            token: true,
            sso: false,
            qr: false,
        })
    }

    async fn login(
        &self,
        credentials: Credentials,
        store_dir: &Path,
    ) -> Result<BackendRef, ProtocolError> {
        let (endpoint, nick, password) = match credentials {
            Credentials::Password { user, password } => {
                let (nick, endpoint) = split_user(&user);
                (endpoint, nick, Some(password))
            }
            Credentials::Token { user, token } => {
                let (nick, endpoint) = split_user(&user);
                (endpoint, nick, Some(token))
            }
            other => {
                return Err(ProtocolError::Invalid(format!(
                    "unsupported IRC credentials: {other:?}"
                )));
            }
        };
        let host = endpoint
            .split_once(':')
            .map(|(host, _)| host.to_owned())
            .unwrap_or_else(|| endpoint.clone());
        let port = endpoint
            .split_once(':')
            .and_then(|(_, port)| port.parse::<u16>().ok())
            .unwrap_or(6697);
        // The id is the endpoint, so logging into a second network does not
        // overwrite the first one's stored session.
        let mut network = IrcNetwork::new(host.clone(), host, nick.clone());
        network.port = port;
        if let Some(password) = password {
            // The login secret authenticates the account (SASL); it is not a
            // server password and must not be sent as PASS.
            network.sasl = Some(SaslConfig {
                mechanism: SaslMechanism::Plain,
                username: nick,
                password: Some(password),
            });
        }
        network.save(store_dir)?;
        Ok(Arc::new(IrcBackend::with_store(network, Some(store_dir))?))
    }

    async fn restore(&self, store_dir: &Path) -> Result<BackendRef, ProtocolError> {
        let network = IrcNetwork::load_any(store_dir)?;
        Ok(Arc::new(IrcBackend::with_store(network, Some(store_dir))?))
    }

    fn stored_session(&self, store_dir: &Path) -> Option<Session> {
        let network = IrcNetwork::load_any(store_dir).ok()?;
        Some(Session {
            protocol: ProtocolKind::Irc,
            user_id: network.user_id(),
            display_name: Some(network.nickname),
        })
    }
}

/// Accept either `nick` (using the default network) or `nick@server[:port]`.
fn split_user(user: &str) -> (String, String) {
    if let Some((nick, server)) = user.split_once('@') {
        (nick.to_owned(), server.to_owned())
    } else {
        (user.to_owned(), "irc.libera.chat:6697".to_owned())
    }
}

/// The neutral chat id for an IRC target: channels keep their name, everything
/// else is a direct-message buffer keyed by nick.
fn chat_id_for(target: &str) -> String {
    if target.starts_with(['#', '&', '+', '!', '~']) {
        target.to_owned()
    } else {
        format!("irc-dm:{target}")
    }
}

fn now_ms() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn iso8601(timestamp_ms: u64) -> String {
    let seconds = timestamp_ms / 1000;
    let days = seconds / 86_400;
    let remaining = seconds % 86_400;
    let (year, month, day) = civil_from_days(days as i64);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        remaining / 3600,
        (remaining % 3600) / 60,
        remaining % 60,
        timestamp_ms % 1000
    )
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += if month <= 2 { 1 } else { 0 };
    (year, month, day)
}

/// The IRC read pump: drives CAP negotiation, SASL, registration and every
/// inbound line into neutral events.
/// The comparable name of a capability, without a value or a `-` prefix.
fn cap_key(cap: &str) -> String {
    cap.trim_start_matches('-')
        .split('=')
        .next()
        .unwrap_or(cap)
        .to_ascii_lowercase()
}

/// Decide what follows the capability exchange: start SASL, or end CAP and
/// register. Called from every ACK/NAK so the two paths cannot diverge.
fn finish_cap_negotiation(
    client: &irc::client::Client,
    caps: &caps::NegotiatedCaps,
    sasl: &Option<SaslConfig>,
    sasl_step: &mut u8,
    events: &broadcast::Sender<BackendEvent>,
) {
    if sasl.is_some() {
        if caps.supports_sasl() {
            if *sasl_step == 0 {
                // SASL must finish before CAP END.
                *sasl_step = 1;
                let mechanism = match sasl.as_ref().map(|config| config.mechanism.clone()) {
                    Some(SaslMechanism::Plain) => "PLAIN",
                    Some(SaslMechanism::External) => "EXTERNAL",
                    Some(SaslMechanism::ScramSha256) => "SCRAM-SHA-256",
                    None => return,
                };
                let _ = send_sasl_payload(client, mechanism);
            }
            // In progress: the SASL result ends the CAP exchange.
            return;
        }
        let _ = events.send(BackendEvent::Error(
            "SASL is configured but the server does not offer it".to_owned(),
        ));
    }
    let _ = client.send(Command::CAP(None, CapSubCommand::END, None, None));
}

/// Send a SASL payload in 400-byte AUTHENTICATE chunks, terminating with an
/// empty response when the payload length is an exact multiple of 400.
fn send_sasl_payload(client: &irc::client::Client, payload: &str) -> irc::error::Result<()> {
    if payload == "+" || payload.is_empty() {
        return client.send_sasl("+");
    }
    for chunk in payload.as_bytes().chunks(400) {
        let chunk = std::str::from_utf8(chunk).unwrap_or(payload);
        client.send_sasl(chunk)?;
    }
    if payload.len() % 400 == 0 {
        client.send_sasl("+")?;
    }
    Ok(())
}

async fn pump(
    mut stream: irc::client::ClientStream,
    client: Arc<Client>,
    state: Arc<RwLock<IrcState>>,
    caps: NegotiatedCaps,
    isupport: Isupport,
    metadata: MetadataStore,
    events: broadcast::Sender<BackendEvent>,
    config: IrcNetwork,
    sasl: Option<SaslConfig>,
    store: Option<Arc<store::IrcStore>>,
    sts_store: Option<Arc<sts::StsStore>>,
    sts_force: Arc<RwLock<Option<u16>>>,
) {
    {
        let mut locked = state.write().expect("state");
        locked.batch = None;
        locked.history_batches.clear();
        locked.typing.clear();
        locked.labels.clear();
    }
    let mut offered: Vec<String> = Vec::new();
    let mut sasl_step = 0u8;
    let mut scram: Option<ScramClient> = None;
    let mut scram_signature: Option<String> = None;
    let mut requested_caps: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut isupport_requested = false;
    let mut monitor_pages: Vec<String> = Vec::new();
    while let Some(item) = stream.next().await {
        let message = match item {
            Ok(message) => message,
            Err(error) => {
                let _ = events.send(BackendEvent::Error(error.to_string()));
                break;
            }
        };
        match &message.command {
            Command::CAP(_, CapSubCommand::LS, list, suffix) => {
                let raw = suffix
                    .as_deref()
                    .or(list.as_deref())
                    .unwrap_or("")
                    .trim_start_matches('*')
                    .trim();
                offered.extend(raw.split_whitespace().map(str::to_owned));
                if let Some(value) = sts_cap_value(&offered)
                    && observe_sts(value, &config, sts_store.as_deref(), &sts_force)
                {
                    let _ = events.send(BackendEvent::Disconnected {
                        reason: Some("STS: reconnecting over TLS".to_owned()),
                    });
                    break;
                }
                let last = list
                    .as_deref()
                    .map(|value| !value.starts_with('*'))
                    .unwrap_or(true);
                if last {
                    let wanted = caps::wanted(&offered);
                    match caps::request(&client, &offered).await {
                        Ok(_) => {
                            requested_caps.extend(wanted.iter().map(|cap| cap_key(cap)));
                            if requested_caps.is_empty() {
                                finish_cap_negotiation(
                                    &client,
                                    &caps,
                                    &sasl,
                                    &mut sasl_step,
                                    &events,
                                );
                            }
                        }
                        Err(error) => {
                            let _ = events.send(BackendEvent::Error(error));
                        }
                    }
                }
            }
            Command::CAP(_, CapSubCommand::NEW, list, suffix) => {
                let list = list.as_deref().or(suffix.as_deref()).unwrap_or("");
                caps.set(list.split_whitespace().map(str::to_owned));
                let available: Vec<String> = list.split_whitespace().map(str::to_owned).collect();
                if let Some(value) = sts_cap_value(&available)
                    && observe_sts(value, &config, sts_store.as_deref(), &sts_force)
                {
                    let _ = events.send(BackendEvent::Disconnected {
                        reason: Some("STS: reconnecting over TLS".to_owned()),
                    });
                    break;
                }
                let wanted = caps::wanted(&available);
                match caps::request(&client, &available).await {
                    Ok(_) => {
                        requested_caps.extend(wanted.iter().map(|cap| cap_key(cap)));
                    }
                    Err(error) => {
                        let _ = events.send(BackendEvent::Error(error));
                    }
                }
            }
            Command::CAP(_, CapSubCommand::DEL, list, suffix) => {
                let list = list.as_deref().or(suffix.as_deref()).unwrap_or("");
                caps.remove(list.split_whitespace().map(str::to_owned));
                for cap in list.split_whitespace() {
                    requested_caps.remove(&cap_key(cap));
                }
            }
            Command::CAP(_, CapSubCommand::ACK, list, suffix) => {
                let list = suffix.as_deref().or(list.as_deref()).unwrap_or("");
                for cap in list.split_whitespace() {
                    match cap.strip_prefix('-') {
                        Some(name) => caps.remove([name.to_owned()]),
                        None => caps.set([cap.to_owned()]),
                    }
                    requested_caps.remove(&cap_key(cap));
                }
                if caps.has("draft/extended-isupport") && !isupport_requested {
                    isupport_requested = true;
                    let _ = client.send(Command::Raw("ISUPPORT".to_owned(), Vec::new()));
                }
                if requested_caps.is_empty() {
                    finish_cap_negotiation(&client, &caps, &sasl, &mut sasl_step, &events);
                }
            }
            Command::CAP(_, CapSubCommand::NAK, list, suffix) => {
                let list = suffix.as_deref().or(list.as_deref()).unwrap_or("");
                caps.remove(
                    list.split_whitespace()
                        .map(|cap| cap.trim_start_matches('-').to_owned()),
                );
                for cap in list.split_whitespace() {
                    requested_caps.remove(&cap_key(cap));
                }
                if requested_caps.is_empty() {
                    finish_cap_negotiation(&client, &caps, &sasl, &mut sasl_step, &events);
                }
            }
            Command::AUTHENTICATE(value) => {
                if sasl_step == 1 && value == "+" {
                    if let Some(config) = sasl.as_ref() {
                        match config.mechanism {
                            SaslMechanism::Plain => {
                                let _ = send_sasl_payload(
                                    &client,
                                    &sasl::plain(
                                        &config.username,
                                        config.password.as_deref().unwrap_or(""),
                                    ),
                                );
                                sasl_step = 2;
                            }
                            SaslMechanism::External => {
                                let _ = send_sasl_payload(&client, "+");
                                sasl_step = 2;
                            }
                            SaslMechanism::ScramSha256 => {
                                let mut random = [0u8; 18];
                                let nonce = match getrandom::fill(&mut random) {
                                    Ok(()) => base64::engine::general_purpose::STANDARD_NO_PAD
                                        .encode(random),
                                    Err(_) => format!("mages{}", now_ms()),
                                };
                                let client_state = ScramClient::new(
                                    config.username.clone(),
                                    config.password.as_deref().unwrap_or(""),
                                    nonce,
                                );
                                let first = client_state.client_first();
                                scram = Some(client_state);
                                let _ = send_sasl_payload(&client, &first);
                                sasl_step = 2;
                            }
                        }
                    }
                } else if sasl_step == 2 && value != "+" {
                    let decoded = base64::engine::general_purpose::STANDARD
                        .decode(value)
                        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                        .unwrap_or_else(|_| value.clone());
                    if let Some(expected) = scram_signature.clone() {
                        if let Err(error) = sasl::verify_server_signature(&decoded, &expected) {
                            let _ = events.send(BackendEvent::Error(error.clone()));
                            let _ = client.send_sasl("*");
                            scram = None;
                            scram_signature = None;
                            break;
                        }
                        scram_signature = None;
                        let _ = send_sasl_payload(&client, "+");
                        sasl_step = 3;
                    } else if let Some(client_state) = scram.clone() {
                        match client_state.parse_server_first(&decoded) {
                            Ok(server_first) => {
                                match client_state
                                    .client_final_with_server_first(&server_first, &decoded)
                                {
                                    Ok((final_message, expected)) => {
                                        scram_signature = Some(expected);
                                        let _ = send_sasl_payload(&client, &final_message);
                                    }
                                    Err(error) => {
                                        let _ = events.send(BackendEvent::Error(error));
                                    }
                                }
                            }
                            Err(error) => {
                                let _ = events.send(BackendEvent::Error(error));
                            }
                        }
                    }
                }
            }
            Command::Response(response, args)
                if matches!(
                    response,
                    irc::proto::Response::RPL_SASLSUCCESS
                        | irc::proto::Response::RPL_SASLMECHS
                        | irc::proto::Response::ERR_SASLFAIL
                        | irc::proto::Response::ERR_SASLTOOLONG
                        | irc::proto::Response::ERR_SASLABORT
                        | irc::proto::Response::ERR_SASLALREADY
                ) =>
            {
                if response == &irc::proto::Response::RPL_SASLSUCCESS
                    || response == &irc::proto::Response::ERR_SASLALREADY
                {
                    let _ = client.send(Command::CAP(None, CapSubCommand::END, None, None));
                } else {
                    let _ = events.send(BackendEvent::Error(format!(
                        "SASL failed: {}",
                        args.join(" ")
                    )));
                    sasl_step = 0;
                    if sasl.is_some() {
                        // The user configured authentication; do not silently
                        // register as an anonymous session instead.
                        break;
                    }
                    let _ = client.send(Command::CAP(None, CapSubCommand::END, None, None));
                }
            }
            Command::Response(response, args) if response == &irc::proto::Response::RPL_WELCOME => {
                state.write().expect("state").connected = true;
                let account = sages_protocol::Account {
                    id: config.user_id(),
                    user_id: args
                        .first()
                        .cloned()
                        .unwrap_or_else(|| config.nickname.clone()),
                    display_name: Some(config.nickname.clone()),
                    avatar: None,
                    endpoint: config.address(),
                    protocol: ProtocolKind::Irc,
                };
                let _ = events.send(BackendEvent::Connected(account));
                for channel in &config.channels {
                    let _ = client.send_join(channel);
                }
                if caps.has("draft/metadata-2") {
                    let _ = client.send(Command::Raw(metadata.subscribe_command(), Vec::new()));
                }
                *sts_force.write().expect("sts") = None;
                if caps.has("draft/webpush") || caps.has("soju.im/webpush") {
                    if let Some(sub) = state.read().expect("state").webpush.clone() {
                        let _ = client.send(Command::Raw(
                            format!(
                                "WEBPUSH REGISTER {} auth={};p256dh={}",
                                sub.endpoint, sub.auth, sub.p256dh
                            ),
                            Vec::new(),
                        ));
                    }
                }
                if caps.has("monitor") {
                    let watch = state.read().expect("state").monitor.clone();
                    for line in monitor_commands('+', &watch) {
                        let _ = client.send(Command::Raw(line, Vec::new()));
                    }
                }
                if caps.supports_chathistory() && isupport.accepts_history_timestamps() {
                    let from = iso8601(0);
                    let now = iso8601(now_ms());
                    let limit = isupport.chat_history_limit().max(1);
                    let _ = client.send(Command::Raw(
                        format!("CHATHISTORY TARGETS timestamp={from} timestamp={now} {limit}"),
                        Vec::new(),
                    ));
                }
            }
            Command::BATCH(reference, subcommand, args) if reference.starts_with('+') => {
                let kind = match subcommand {
                    Some(BatchSubCommand::CUSTOM(kind)) => kind.as_str(),
                    Some(BatchSubCommand::NETSPLIT) => "netsplit",
                    Some(BatchSubCommand::NETJOIN) => "netjoin",
                    _ => "",
                };
                if history::is_history_batch(kind) {
                    let target = args
                        .as_ref()
                        .and_then(|args| args.first())
                        .map(|target| chat_id_for(target))
                        .unwrap_or_default();
                    state.write().expect("state").history_batches.insert(
                        reference.trim_start_matches('+').to_owned(),
                        HistoryBatch {
                            target,
                            messages: Vec::new(),
                        },
                    );
                }
                if kind.eq_ignore_ascii_case("draft/multiline")
                    || kind.eq_ignore_ascii_case("multiline")
                {
                    let target = args
                        .as_ref()
                        .and_then(|args| args.first())
                        .cloned()
                        .unwrap_or_default();
                    if state.read().expect("state").batch.is_some() {
                        // Nested multiline batches: keep the first one rather
                        // than discarding its collected lines.
                        tracing::warn!(batch = %reference, "multiline batch opened while another is active");
                    } else {
                        state.write().expect("state").batch = Some(BatchState {
                            id: reference.trim_start_matches('+').to_owned(),
                            target,
                            lines: Vec::new(),
                            prefix: None,
                            tags: None,
                        });
                    }
                }
            }
            Command::BATCH(reference, _, _) if reference.starts_with('-') => {
                let closing = reference.trim_start_matches('-');
                let history_batch = state
                    .write()
                    .expect("state")
                    .history_batches
                    .remove(closing);
                if let Some(batch) = history_batch
                    && !batch.messages.is_empty()
                {
                    let _ = events.send(BackendEvent::Timeline {
                        chat_id: batch.target,
                        diff: TimelineDiff::Prepend(batch.messages),
                    });
                }
                let mut locked = state.write().expect("state");
                let matches = locked
                    .batch
                    .as_ref()
                    .is_some_and(|batch| batch.id == closing);
                let batch = if matches { locked.batch.take() } else { None };
                drop(locked);
                if let Some(batch) = batch {
                    let joined = batch::join(&batch.lines);
                    if !joined.is_empty() {
                        let synthetic = IrcMessage {
                            tags: batch.tags,
                            prefix: batch.prefix,
                            command: Command::PRIVMSG(batch.target.clone(), joined.clone()),
                        };
                        ingest_message(
                            &synthetic,
                            &batch.target,
                            &joined,
                            MessageKind::Text,
                            &state,
                            &caps,
                            &events,
                        );
                    }
                }
            }
            Command::ERROR(body) => {
                let _ = events.send(BackendEvent::Disconnected {
                    reason: Some(body.clone()),
                });
                break;
            }
            Command::PRIVMSG(target, body) => {
                let batch_tag = message.tags.as_ref().and_then(|tags| {
                    tags.iter()
                        .find(|tag| tag.0 == "batch")
                        .and_then(|tag| tag.1.clone())
                });
                if let Some(batch_tag) = batch_tag {
                    let mut locked = state.write().expect("state");
                    if locked
                        .batch
                        .as_ref()
                        .is_some_and(|batch| batch.id == batch_tag)
                    {
                        let concat = message.tags.as_ref().is_some_and(|tags| {
                            tags.iter().any(|tag| tag.0 == "draft/multiline-concat")
                        });
                        let batch = locked.batch.as_mut().expect("checked above");
                        if batch.prefix.is_none() {
                            batch.prefix = message.prefix.clone();
                            batch.tags = message.tags.clone();
                        }
                        batch.lines.push((body.clone(), concat));
                        continue;
                    }
                }
                ingest_message(
                    &message,
                    target,
                    body,
                    MessageKind::Text,
                    &state,
                    &caps,
                    &events,
                );
            }
            Command::NOTICE(target, body) => {
                ingest_message(
                    &message,
                    target,
                    body,
                    MessageKind::Notice,
                    &state,
                    &caps,
                    &events,
                );
            }
            Command::Raw(name, args) if name.eq_ignore_ascii_case("TAGMSG") => {
                if let Some(target) = args.first() {
                    ingest_tagmsg(&message, target, &state, &events);
                }
            }
            Command::Raw(name, args) if name == "354" => {
                if let Some(entry) = whox::parse(args, isupport.bot_mode_letter()) {
                    let mut locked = state.write().expect("state");
                    if let Some(account) = entry.account.clone() {
                        locked.accounts.insert(entry.nick.clone(), account);
                    }
                    locked.profiles.insert(
                        entry.nick.clone(),
                        Profile {
                            user_id: entry.nick.clone(),
                            display_name: Some(entry.nick.clone()),
                            avatar: None,
                            status: if entry.bot {
                                Some(Status {
                                    emoji: None,
                                    text: "bot".to_owned(),
                                })
                            } else if entry.away {
                                Some(Status {
                                    emoji: None,
                                    text: "away".to_owned(),
                                })
                            } else if entry.oper {
                                Some(Status {
                                    emoji: None,
                                    text: "oper".to_owned(),
                                })
                            } else {
                                None
                            },
                        },
                    );
                    drop(locked);
                    let _ = events.send(BackendEvent::Presence {
                        user_id: entry.nick,
                        presence: if entry.away {
                            Presence::Away
                        } else {
                            Presence::Online
                        },
                    });
                }
            }
            Command::Raw(name, args) if name.eq_ignore_ascii_case("METADATA") => {
                let applied = metadata.apply(args);
                if applied > 0 {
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
            Command::Response(response, args)
                if response == &irc::proto::Response::RPL_WHOISUSER =>
            {
                // <client> <nick> <user> <host> * :<realname>
                if let (Some(nick), Some(real)) = (args.get(1), args.get(5)) {
                    let mut locked = state.write().expect("state");
                    let entry = locked
                        .profiles
                        .entry(nick.clone())
                        .or_insert_with(|| Profile {
                            user_id: nick.clone(),
                            display_name: Some(nick.clone()),
                            avatar: None,
                            status: None,
                        });
                    if !real.trim().is_empty() {
                        entry.display_name = Some(real.clone());
                    }
                }
            }
            Command::Response(response, args) if response == &irc::proto::Response::RPL_AWAY => {
                if let (Some(nick), Some(reason)) = (args.get(1), args.get(2)) {
                    let mut locked = state.write().expect("state");
                    if let Some(profile) = locked.profiles.get_mut(nick) {
                        profile.status = Some(Status {
                            emoji: None,
                            text: reason.clone(),
                        });
                    }
                }
            }
            // RPL_WHOISACCOUNT has no typed variant: <client> <nick> <account> :is logged in as
            Command::Raw(name, args) if name == "330" => {
                if let (Some(nick), Some(account)) = (args.get(1), args.get(2)) {
                    state
                        .write()
                        .expect("state")
                        .accounts
                        .insert(nick.clone(), account.clone());
                }
            }
            Command::Raw(name, args) if matches!(name.as_str(), "FAIL" | "WARN" | "NOTE") => {
                let _ = events.send(BackendEvent::Error(format!("{name} {}", args.join(" "))));
            }
            Command::Response(response, args)
                if response == &irc::proto::Response::RPL_NAMREPLY =>
            {
                // <client> <symbol> <channel> :<names>
                if let (Some(channel), Some(names)) = (args.get(2), args.get(3)) {
                    let count = names.split_whitespace().count() as u64;
                    let mut locked = state.write().expect("state");
                    if let Some(chat) = locked.chats.get_mut(channel) {
                        chat.member_count = count as u32;
                    }
                }
            }
            Command::Response(response, args) if response == &irc::proto::Response::RPL_TOPIC => {
                if let (Some(channel), Some(topic)) = (args.get(1), args.get(2)) {
                    let mut locked = state.write().expect("state");
                    if let Some(chat) = locked.chats.get_mut(channel) {
                        chat.topic = Some(topic.clone());
                    }
                }
            }
            Command::Response(response, args)
                if response == &irc::proto::Response::RPL_ISUPPORT =>
            {
                isupport.apply(args);
                caps.set_denied_tags(isupport.denied_client_tags());
                if observe_sts(
                    isupport.get("STS").as_deref(),
                    &config,
                    sts_store.as_deref(),
                    &sts_force,
                ) {
                    let _ = events.send(BackendEvent::Disconnected {
                        reason: Some("STS: reconnecting over TLS".to_owned()),
                    });
                    break;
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
            Command::JOIN(channel, _, _) => {
                let name = message.source_nickname().unwrap_or("").to_owned();
                let my_nick = state.read().expect("state").nick.clone();
                if name.eq_ignore_ascii_case(&my_nick) {
                    let mut locked = state.write().expect("state");
                    locked.last_channel = channel.clone();
                    let chat = locked
                        .chats
                        .entry(channel.clone())
                        .or_insert_with(|| NeutralChat {
                            id: channel.clone(),
                            name: channel.clone(),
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
                    chat.member_count += 1;
                }
                if caps.supports_chathistory() {
                    let count = isupport.chat_history_limit().max(1);
                    let cursor = state
                        .read()
                        .expect("state")
                        .messages
                        .get(&chat_id_for(&channel))
                        .and_then(|history| history.iter().rev().find_map(history::server_msgid))
                        .map(str::to_owned);
                    let command = match cursor {
                        Some(cursor) => history::after_command(&channel, &cursor, count),
                        None => history::latest_command(&channel, count),
                    };
                    let _ = client.send(Command::Raw(command, Vec::new()));
                }
                if isupport.supports_whox() {
                    let _ = client.send(Command::Raw(whox::command(&channel), Vec::new()));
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
            Command::NICK(nick) => {
                let old = message.source_nickname().unwrap_or("").to_owned();
                let mut locked = state.write().expect("state");
                let is_me = locked.nick.eq_ignore_ascii_case(&old);
                if is_me {
                    locked.nick = nick.clone();
                    locked.accounts.remove(&old);
                }
                if let Some(profile) = locked.profiles.remove(&old) {
                    locked.profiles.insert(nick.clone(), profile);
                }
                drop(locked);
                if is_me {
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
            Command::PART(channel, _) => {
                let name = message.source_nickname().unwrap_or("").to_owned();
                let my_nick = state.read().expect("state").nick.clone();
                let typing_changes;
                {
                    let mut locked = state.write().expect("state");
                    typing_changes = clear_typing(&mut locked, &name);
                    if name.eq_ignore_ascii_case(&my_nick) {
                        locked.chats.remove(channel);
                        if locked.last_channel == *channel {
                            locked.last_channel.clear();
                        }
                    } else if let Some(chat) = locked.chats.get_mut(channel) {
                        chat.member_count = chat.member_count.saturating_sub(1);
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
                for (chat_id, users) in typing_changes {
                    let _ = events.send(BackendEvent::Typing { chat_id, users });
                }
            }
            Command::QUIT(_) => {
                let name = message.source_nickname().unwrap_or("").to_owned();
                let my_nick = state.read().expect("state").nick.clone();
                let typing_changes;
                {
                    let mut locked = state.write().expect("state");
                    typing_changes = clear_typing(&mut locked, &name);
                    if name.eq_ignore_ascii_case(&my_nick) {
                        locked.chats.clear();
                    } else {
                        for chat in locked.chats.values_mut() {
                            if chat.kind == ChatKind::Channel {
                                chat.member_count = chat.member_count.saturating_sub(1);
                            }
                        }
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
                for (chat_id, users) in typing_changes {
                    let _ = events.send(BackendEvent::Typing { chat_id, users });
                }
            }
            Command::KICK(channel, user, _) => {
                let my_nick = state.read().expect("state").nick.clone();
                {
                    let mut locked = state.write().expect("state");
                    if user.eq_ignore_ascii_case(&my_nick) {
                        locked.chats.remove(channel);
                        if locked.last_channel == *channel {
                            locked.last_channel.clear();
                        }
                    } else if let Some(chat) = locked.chats.get_mut(channel) {
                        chat.member_count = chat.member_count.saturating_sub(1);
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
            Command::TOPIC(channel, topic) => {
                {
                    let mut locked = state.write().expect("state");
                    if let Some(chat) = locked.chats.get_mut(channel) {
                        chat.topic = topic.clone();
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
            Command::AWAY(reason) => {
                let user = message.source_nickname().unwrap_or("").to_owned();
                let presence = if reason.is_some() {
                    Presence::Away
                } else {
                    Presence::Online
                };
                let _ = events.send(BackendEvent::Presence {
                    user_id: user,
                    presence,
                });
            }
            Command::INVITE(target, channel) => {
                if target.eq_ignore_ascii_case(&state.read().expect("state").nick) {
                    handle_invite(
                        message.source_nickname().unwrap_or("server"),
                        channel,
                        &state,
                        &events,
                    );
                }
            }
            Command::Raw(name, args) if name.eq_ignore_ascii_case("WEBPUSH") => {
                tracing::info!("{} {}", name, args.join(" "));
            }
            Command::Raw(name, args)
                if name.eq_ignore_ascii_case("CHATHISTORY")
                    && args
                        .first()
                        .is_some_and(|sub| sub.eq_ignore_ascii_case("TARGETS")) =>
            {
                if let (Some(target), Some(timestamp)) = (args.get(1), args.get(2))
                    && timestamp.starts_with("timestamp=")
                    && !target.starts_with(['#', '&', '+', '!', '~'])
                {
                    let chat_id = chat_id_for(target);
                    {
                        let mut locked = state.write().expect("state");
                        locked
                            .chats
                            .entry(chat_id.clone())
                            .or_insert_with(|| NeutralChat {
                                id: chat_id.clone(),
                                name: target.clone(),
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
                        locked.messages.entry(chat_id.clone()).or_default();
                    }
                    let count = isupport.chat_history_limit().max(1);
                    let cursor = state
                        .read()
                        .expect("state")
                        .messages
                        .get(&chat_id)
                        .and_then(|history| history.iter().rev().find_map(history::server_msgid))
                        .map(str::to_owned);
                    let command = match cursor {
                        Some(cursor) => history::after_command(target, &cursor, count),
                        None => history::latest_command(target, count),
                    };
                    let _ = client.send(Command::Raw(command, Vec::new()));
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
            Command::Raw(name, args) if name.eq_ignore_ascii_case("RENAME") => {
                if let (Some(old), Some(new)) = (args.first(), args.get(1)) {
                    let old_id = chat_id_for(old);
                    let new_id = chat_id_for(new);
                    let mut locked = state.write().expect("state");
                    if let Some(mut chat) = locked.chats.remove(&old_id) {
                        chat.id = new_id.clone();
                        chat.name = new.clone();
                        locked.chats.insert(new_id.clone(), chat);
                        if let Some(messages) = locked.messages.remove(&old_id) {
                            locked.messages.insert(new_id.clone(), messages);
                        }
                        if locked.last_channel == old_id {
                            locked.last_channel = new_id;
                        }
                    }
                    drop(locked);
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
            Command::Raw(name, args) if name.eq_ignore_ascii_case("RELAYMSG") => {
                if let (Some(target), Some(relay_nick), Some(body)) =
                    (args.first(), args.get(1), args.get(2))
                {
                    let wire = IrcMessage {
                        tags: message.tags.clone(),
                        prefix: Some(irc::proto::Prefix::Nickname(
                            relay_nick.clone(),
                            String::new(),
                            String::new(),
                        )),
                        command: Command::PRIVMSG(target.clone(), body.clone()),
                    };
                    ingest_message(
                        &wire,
                        target,
                        body,
                        MessageKind::Text,
                        &state,
                        &caps,
                        &events,
                    );
                }
            }
            Command::Raw(name, args)
                if name.eq_ignore_ascii_case("REGISTER") || name.eq_ignore_ascii_case("VERIFY") =>
            {
                if args
                    .first()
                    .is_some_and(|status| status.eq_ignore_ascii_case("VERIFICATION_REQUIRED"))
                {
                    let _ = events.send(BackendEvent::Error(format!(
                        "{name} verification required: {}",
                        args.get(1..).unwrap_or(&[]).join(" ")
                    )));
                } else {
                    tracing::info!("{} {}", name, args.join(" "));
                }
            }
            Command::Raw(name, args) if name == "730" => {
                let raw = args.get(1..).unwrap_or(&[]).join(",");
                for entry in raw
                    .split(',')
                    .map(str::trim)
                    .filter(|entry| !entry.is_empty())
                {
                    let (target, account) = match entry.split_once(' ') {
                        Some((target, account)) => {
                            let account = account.trim();
                            (
                                target,
                                (!account.is_empty() && account != "*").then_some(account),
                            )
                        }
                        None => (entry, None),
                    };
                    let nick = target.split('!').next().unwrap_or(target);
                    let mut locked = state.write().expect("state");
                    if let Some(account) = account {
                        locked.accounts.insert(nick.to_owned(), account.to_owned());
                    }
                    locked
                        .profiles
                        .entry(nick.to_owned())
                        .or_insert_with(|| Profile {
                            user_id: nick.to_owned(),
                            display_name: Some(nick.to_owned()),
                            avatar: None,
                            status: None,
                        });
                    drop(locked);
                    let _ = events.send(BackendEvent::Presence {
                        user_id: nick.to_owned(),
                        presence: Presence::Online,
                    });
                }
            }
            Command::Raw(name, args) if name == "731" => {
                let raw = args.get(1..).unwrap_or(&[]).join(",");
                for entry in raw
                    .split(',')
                    .map(str::trim)
                    .filter(|entry| !entry.is_empty())
                {
                    let nick = entry
                        .split('!')
                        .next()
                        .unwrap_or(entry)
                        .split(' ')
                        .next()
                        .unwrap_or(entry);
                    let _ = events.send(BackendEvent::Presence {
                        user_id: nick.to_owned(),
                        presence: Presence::Offline,
                    });
                }
            }
            Command::Raw(name, args) if name == "732" => {
                let raw = args.get(1..).unwrap_or(&[]).join(",");
                for entry in raw
                    .split(',')
                    .map(str::trim)
                    .filter(|entry| !entry.is_empty())
                {
                    monitor_pages.push(entry.split('!').next().unwrap_or(entry).to_owned());
                }
            }
            Command::Raw(name, args) if name == "733" => {
                state.write().expect("state").monitor = clean_watchlist(&monitor_pages);
                monitor_pages.clear();
            }
            Command::Raw(name, args) if name == "734" => {
                let limit = args.get(1).map(String::as_str).unwrap_or("?");
                let rejected = args.get(2).map(String::as_str).unwrap_or("");
                let _ = events.send(BackendEvent::Error(format!(
                    "MONITOR list full (limit {limit}): {rejected}"
                )));
            }
            Command::Response(response, args) => {
                if response == &irc::proto::Response::RPL_TOPIC {
                    if let Some(channel) = args.first() {
                        if let Some(chat) = state.write().expect("state").chats.get_mut(channel) {
                            chat.topic = args.get(1).cloned();
                        }
                    }
                }
                if response == &irc::proto::Response::ERR_NICKCOLLISION
                    || response == &irc::proto::Response::ERR_ERRONEOUSNICKNAME
                {
                    let _ = events.send(BackendEvent::Error(args.join(" ")));
                }
            }
            _ => {}
        }
        if let Some(store) = &store {
            store.mark_dirty();
        }
    }
    if let Some(store) = &store {
        store.flush(&state.read().expect("state"));
    }
    state.write().expect("state").connected = false;
    let _ = events.send(BackendEvent::Disconnected {
        reason: Some("IRC connection closed".to_owned()),
    });
}

fn ingest_message(
    wire: &IrcMessage,
    target: &str,
    body: &str,
    kind: MessageKind,
    state: &Arc<RwLock<IrcState>>,
    caps: &NegotiatedCaps,
    events: &broadcast::Sender<BackendEvent>,
) {
    let tags = wire.tags.as_deref().unwrap_or(&[]);
    let tag = |name: &str| -> Option<String> {
        tags.iter().find(|t| t.0 == name).and_then(|t| t.1.clone())
    };
    let sender = wire.source_nickname().unwrap_or("server").to_owned();
    let target = target.trim_start_matches('=').to_owned();
    let chat_id = chat_id_for(&target);
    let timestamp = if caps.supports_server_time() {
        tag("time")
            .and_then(|value| parse_rfc3339(&value))
            .unwrap_or_else(now_ms)
    } else {
        now_ms()
    };
    let reply_to = tag("+reply")
        .or_else(|| tag("+draft/reply"))
        .map(|id| format!("irc:{id}"));
    let body = body
        .trim_start_matches('\u{1}')
        .trim_end_matches('\u{1}')
        .to_owned();
    let (kind, body) = if let Some(rest) = body.strip_prefix("ACTION ") {
        (MessageKind::Emote, rest.to_owned())
    } else {
        (kind, body)
    };
    let id = tag("msgid")
        .map(|value| format!("irc:{value}"))
        .unwrap_or_else(|| {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            timestamp.hash(&mut hasher);
            sender.hash(&mut hasher);
            body.hash(&mut hasher);
            format!("irc:{timestamp}:{:x}", hasher.finish())
        });
    let message = NeutralMessage {
        id: id.clone(),
        chat_id: chat_id.clone(),
        sender: sender.clone(),
        sender_name: tag("account").or_else(|| Some(sender.clone())),
        body,
        formatted_body: None,
        timestamp_ms: timestamp,
        kind,
        state: NeutralMessageState::Sent,
        trust: TrustState::Unsupported,
        reply_to: reply_to.clone(),
        thread_root: None,
        edit_of: None,
        redacted: false,
        attachments: Vec::new(),
        reactions: Vec::new(),
        mentions: Default::default(),
    };
    let nick = state.read().expect("state").nick.clone();
    let mut locked = state.write().expect("state");
    let bot = tag("bot").is_some();
    let oper = tag("oper").is_some() || tag("draft/oper").is_some();
    locked.profiles.insert(
        sender.clone(),
        Profile {
            user_id: sender.clone(),
            display_name: Some(sender.clone()),
            avatar: None,
            status: if bot {
                Some(Status {
                    emoji: None,
                    text: "bot".to_owned(),
                })
            } else if oper {
                Some(Status {
                    emoji: None,
                    text: "oper".to_owned(),
                })
            } else {
                None
            },
        },
    );
    // The label is consumed by this echo; keeping it would leak entries.
    let local_for_label = tag("label").and_then(|label| locked.labels.remove(&label));
    if !locked.chats.contains_key(&chat_id) {
        let (kind, name) = match chat_id.strip_prefix("irc-dm:") {
            Some(nick) => (ChatKind::Direct, nick.to_owned()),
            None => (ChatKind::Channel, chat_id.clone()),
        };
        locked.chats.insert(
            chat_id.clone(),
            NeutralChat {
                id: chat_id.clone(),
                name,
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
            },
        );
    }
    let history = locked.messages.entry(chat_id.clone()).or_default();
    if history.iter().any(|existing| existing.id == id) {
        return;
    }
    if let Some(local_id) = local_for_label {
        if let Some(existing) = history.iter_mut().find(|item| item.id == local_id) {
            let old_id = existing.id.clone();
            existing.id = message.id.clone();
            existing.timestamp_ms = timestamp;
            existing.state = NeutralMessageState::Sent;
            let updated = existing.clone();
            drop(locked);
            // The server id replaces the local one, so consumers must drop it.
            let _ = events.send(BackendEvent::Timeline {
                chat_id: chat_id.clone(),
                diff: TimelineDiff::Remove(old_id),
            });
            let _ = events.send(BackendEvent::Timeline {
                chat_id,
                diff: TimelineDiff::Append(vec![updated]),
            });
            return;
        }
    }
    // Without labeled-response the echo of our own message arrives under the
    // server id, so match it to the local copy instead of appending a duplicate.
    if sender == nick
        && let Some(existing) = history.iter_mut().rev().find(|item| {
            item.id.starts_with("irc-")
                && !item.id.starts_with("irc-dm:")
                && item.body == message.body
                && timestamp.saturating_sub(item.timestamp_ms) < 10_000
        })
    {
        let old_id = existing.id.clone();
        existing.id = message.id.clone();
        existing.timestamp_ms = timestamp;
        existing.state = NeutralMessageState::Sent;
        let updated = existing.clone();
        drop(locked);
        let _ = events.send(BackendEvent::Timeline {
            chat_id: chat_id.clone(),
            diff: TimelineDiff::Remove(old_id),
        });
        let _ = events.send(BackendEvent::Timeline {
            chat_id,
            diff: TimelineDiff::Append(vec![updated]),
        });
        return;
    }
    history.push_back(message.clone());
    if history.len() > 5000 {
        history.pop_front();
    }
    let batch_id = tag("batch");
    let historical = batch_id
        .as_deref()
        .is_some_and(|batch| locked.history_batches.contains_key(batch));
    if let Some(chat) = locked.chats.get_mut(&chat_id)
        && !historical
    {
        chat.last_activity_ms = Some(timestamp);
        chat.preview = Some(sages_protocol::MessagePreview {
            sender: message.sender.clone(),
            body: message.body.clone(),
            timestamp_ms: timestamp,
            encrypted: false,
        });
        if reply_to.is_some() || message.body.contains(&nick) {
            chat.unread.mentions += 1;
        } else {
            chat.unread.messages += 1;
        }
    }
    if historical
        && let Some(batch) = batch_id
        && let Some(entry) = locked.history_batches.get_mut(&batch)
    {
        entry.messages.push(message.clone());
    }
    drop(locked);
    if !historical {
        let _ = events.send(BackendEvent::Timeline {
            chat_id,
            diff: TimelineDiff::Append(vec![message]),
        });
    }
}

/// Remove a nick from every typing list, invalidating its expiry timers.
fn clear_typing(state: &mut IrcState, nick: &str) -> Vec<(String, Vec<String>)> {
    let mut changes = Vec::new();
    for (chat, users) in state.typing.iter_mut() {
        if users.iter().any(|user| user == nick) {
            users.retain(|user| user != nick);
            changes.push((chat.clone(), users.clone()));
        }
    }
    for (chat, _) in &changes {
        state
            .typing_generations
            .remove(&(chat.clone(), nick.to_owned()));
    }
    changes
}

fn ingest_tagmsg(
    wire: &IrcMessage,
    target: &str,
    state: &Arc<RwLock<IrcState>>,
    events: &broadcast::Sender<BackendEvent>,
) {
    let tags = wire.tags.as_deref().unwrap_or(&[]);
    let tag = |name: &str| -> Option<String> {
        tags.iter().find(|t| t.0 == name).and_then(|t| t.1.clone())
    };
    let sender = wire.source_nickname().unwrap_or("").to_owned();
    let target = target.trim_start_matches('=');
    let chat_id = chat_id_for(target);
    if let Some(value) = tag("+typing") {
        let mut locked = state.write().expect("state");
        let generation = {
            let entry = locked
                .typing_generations
                .entry((chat_id.clone(), sender.clone()))
                .or_insert(0);
            *entry = entry.wrapping_add(1);
            *entry
        };
        let users = locked.typing.entry(chat_id.clone()).or_default();
        let active = matches!(value.as_str(), "active" | "paused");
        if active {
            if !users.contains(&sender) {
                users.push(sender.clone());
            }
        } else {
            users.retain(|user| user != &sender);
        }
        let users = users.clone();
        drop(locked);
        let _ = events.send(BackendEvent::Typing {
            chat_id: chat_id.clone(),
            users,
        });
        if active {
            // Expire the indicator if no further typing event arrives.
            let state = state.clone();
            let events = events.clone();
            let chat = chat_id;
            let user = sender;
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(10)).await;
                let mut locked = state.write().expect("state");
                let key = (chat.clone(), user.clone());
                if locked.typing_generations.get(&key).copied() != Some(generation) {
                    return;
                }
                locked.typing_generations.remove(&key);
                let Some(users) = locked.typing.get_mut(&chat) else {
                    return;
                };
                users.retain(|item| item != &user);
                let users = users.clone();
                drop(locked);
                let _ = events.send(BackendEvent::Typing {
                    chat_id: chat,
                    users,
                });
            });
        }
        return;
    }
    if let Some(key) = tag("+draft/react").or_else(|| tag("+draft/unreact")) {
        let reply = tag("+reply")
            .or_else(|| tag("+draft/reply"))
            .map(|id| format!("irc:{id}"));
        let mut locked = state.write().expect("state");
        if let Some(message) = locked.messages.get_mut(&chat_id).and_then(|history| {
            history
                .iter_mut()
                .find(|m| Some(m.id.as_str()) == reply.as_deref())
        }) {
            let reaction = message
                .reactions
                .iter_mut()
                .find(|reaction| reaction.key == key);
            if tag("+draft/unreact").is_some() {
                if let Some(reaction) = reaction {
                    reaction.senders.retain(|user| user != &sender);
                }
                // A reaction nobody sent any more is gone, not an empty chip.
                message
                    .reactions
                    .retain(|reaction| !reaction.senders.is_empty());
            } else if let Some(reaction) = reaction {
                if !reaction.senders.contains(&sender) {
                    reaction.senders.push(sender.clone());
                }
            } else {
                message.reactions.push(NeutralReaction {
                    key,
                    senders: vec![sender],
                });
            }
            let updated = message.clone();
            drop(locked);
            let _ = events.send(BackendEvent::Timeline {
                chat_id,
                diff: TimelineDiff::Update(updated),
            });
        }
    }
}

fn sts_cap_value(caps: &[String]) -> Option<&str> {
    caps.iter().find_map(|cap| {
        let (name, value) = cap.split_once('=')?;
        name.eq_ignore_ascii_case("sts").then_some(value)
    })
}

fn observe_sts(
    value: Option<&str>,
    config: &IrcNetwork,
    store: Option<&sts::StsStore>,
    force: &RwLock<Option<u16>>,
) -> bool {
    let Some(directive) = value.and_then(sts::parse) else {
        return false;
    };
    let plaintext = !config.tls && force.read().expect("sts").is_none();
    let now = now_ms();
    if plaintext {
        let port = directive.port.unwrap_or(config.port);
        *force.write().expect("sts") = Some(port);
    }
    if let Some(duration) = directive.duration_sec
        && let Some(store) = store
    {
        let _ = store.set(
            &config.server,
            sts::StsPolicy {
                port: directive.port,
                until_ms: now.saturating_add(duration.saturating_mul(1000)),
            },
        );
    }
    plaintext
}

fn clean_watchlist(nicks: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    nicks
        .iter()
        .map(|nick| nick.trim())
        .filter(|nick| {
            !nick.is_empty() && !nick.contains([',', ' ']) && seen.insert(nick.to_ascii_lowercase())
        })
        .map(str::to_owned)
        .collect()
}

fn monitor_commands(sign: char, nicks: &[String]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for nick in clean_watchlist(nicks) {
        if !current.is_empty() && current.len() + 1 + nick.len() > 400 {
            lines.push(format!("MONITOR {sign} {current}"));
            current.clear();
        }
        if !current.is_empty() {
            current.push(',');
        }
        current.push_str(&nick);
    }
    if !current.is_empty() {
        lines.push(format!("MONITOR {sign} {current}"));
    }
    lines
}

fn handle_invite(
    inviter: &str,
    channel: &str,
    state: &Arc<RwLock<IrcState>>,
    events: &broadcast::Sender<BackendEvent>,
) {
    let chat_id = chat_id_for(channel);
    let message = NeutralMessage {
        id: format!("irc-invite:{}:{channel}", now_ms()),
        chat_id: chat_id.clone(),
        sender: inviter.to_owned(),
        sender_name: None,
        body: format!("{inviter} invited you to {channel}"),
        formatted_body: None,
        timestamp_ms: now_ms(),
        kind: MessageKind::System,
        state: NeutralMessageState::Sent,
        trust: TrustState::Unsupported,
        reply_to: None,
        thread_root: None,
        edit_of: None,
        redacted: false,
        attachments: Vec::new(),
        reactions: Vec::new(),
        mentions: Default::default(),
    };
    let mut locked = state.write().expect("state");
    locked
        .chats
        .entry(chat_id.clone())
        .or_insert_with(|| NeutralChat {
            id: chat_id.clone(),
            name: channel.to_owned(),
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
    locked
        .messages
        .entry(chat_id.clone())
        .or_default()
        .push_back(message.clone());
    drop(locked);
    let _ = events.send(BackendEvent::ChatsChanged(
        state
            .read()
            .expect("state")
            .chats
            .values()
            .cloned()
            .collect(),
    ));
    let _ = events.send(BackendEvent::Timeline {
        chat_id,
        diff: TimelineDiff::Append(vec![message]),
    });
}

fn parse_rfc3339(value: &str) -> Option<u64> {
    let date = value.get(0..10)?;
    let time = value.get(11..19)?;
    let mut parts = date.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    let mut parts = time.split(':');
    let hour: i64 = parts.next()?.parse().ok()?;
    let minute: i64 = parts.next()?.parse().ok()?;
    let second: i64 = parts.next()?.parse().ok()?;
    let days = days_from_civil(year, month, day);
    let millis = value
        .get(20..23)
        .and_then(|fraction| fraction.parse::<u64>().ok())
        .unwrap_or(0);
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second;
    Some((seconds.max(0) as u64).saturating_mul(1000) + millis)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - if month <= 2 { 1 } else { 0 };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_match_irc_features() {
        let backend =
            IrcBackend::new(IrcNetwork::new("libera", "irc.libera.chat", "sages")).unwrap();
        let caps = backend.capabilities();
        assert_eq!(backend.protocol(), ProtocolKind::Irc);
        assert!(caps.reactions && caps.typing && caps.moderation && caps.search);
        assert!(!caps.encryption && !calls(caps) && !caps.location);
    }

    fn calls(caps: Capabilities) -> bool {
        caps.calls
    }

    #[test]
    fn factory_login_persists_and_restores() {
        let dir = std::env::temp_dir().join(format!("sages-irc-factory-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let factory = IrcFactory;
            assert_eq!(factory.protocol(), ProtocolKind::Irc);
            assert!(factory.probe("irc.libera.chat").await.unwrap().password);
            let backend = factory
                .login(
                    Credentials::Password {
                        user: "mages@irc.libera.chat:6697".to_owned(),
                        password: "secret".to_owned(),
                    },
                    &dir,
                )
                .await
                .unwrap();
            assert_eq!(backend.protocol(), ProtocolKind::Irc);
            let session = factory.stored_session(&dir).unwrap();
            assert_eq!(session.protocol, ProtocolKind::Irc);
            assert_eq!(session.user_id, "irc:irc.libera.chat");
            let restored = factory.restore(&dir).await.unwrap();
            assert_eq!(restored.account().endpoint, "irc.libera.chat:6697");
        });
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn iso8601_round_trip() {
        let stamp = 1_700_000_000_123u64;
        let parsed = parse_rfc3339(&iso8601(stamp)).unwrap();
        assert_eq!(parsed, stamp);
    }

    #[test]
    fn dm_chat_ids_are_namespaced() {
        let backend = IrcBackend::new(IrcNetwork::new("test", "irc.example.org", "sages")).unwrap();
        assert_eq!(backend.channel("alice"), "irc-dm:alice");
        assert_eq!(backend.channel("#mages"), "#mages");
        assert_eq!(backend.wire_target("irc-dm:alice"), "alice");
    }

    #[test]
    fn factory_restore_recovers_persisted_state() {
        let dir = std::env::temp_dir().join(format!("sages-irc-persist-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let factory = IrcFactory;
            let backend = factory
                .login(
                    Credentials::Password {
                        user: "mages@irc.libera.chat:6697".to_owned(),
                        password: "secret".to_owned(),
                    },
                    &dir,
                )
                .await
                .unwrap();
            backend
                .as_any()
                .downcast_ref::<IrcBackend>()
                .unwrap()
                .ensure_chat("#mages", ChatKind::Channel, Some("#mages".to_owned()));
            backend.disconnect().await.unwrap();
            drop(backend);

            let restored = factory.restore(&dir).await.unwrap();
            let restored = restored.as_any().downcast_ref::<IrcBackend>().unwrap();
            assert_eq!(restored.chats().await.unwrap().len(), 1);
            assert!(restored.chat("#mages").await.is_ok());
            restored.disconnect().await.unwrap();
        });
        let _ = std::fs::remove_dir_all(dir);
    }
}
