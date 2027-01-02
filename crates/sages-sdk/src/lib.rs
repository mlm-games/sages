use std::collections::HashMap;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use async_stream::stream;
use futures_core::Stream;
use sages_backends::{BackendRegistry, BackendSwitcher, SwitchOutcome};
use sages_protocol::{
    BackendEvent, BackendFactory, BackendRef, Capabilities, Chat, ChatBackend, Credentials, Device,
    EventStream, MediaRef, Message, Presence, Profile, ProtocolError, ProtocolKind, SendMessage,
    Status, TimelineDiff, TrustState,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SdkAccount {
    pub id: String,
    pub protocol: ProtocolKind,
    pub user_id: String,
    pub store_dir: PathBuf,
}

#[cfg(not(target_family = "wasm"))]
pub type SdkEventStream = Pin<Box<dyn Stream<Item = SdkEvent> + Send>>;
#[cfg(target_family = "wasm")]
pub type SdkEventStream = Pin<Box<dyn Stream<Item = SdkEvent>>>;

#[derive(Clone, Debug)]
pub enum SdkEvent {
    Connected {
        account_id: String,
        user_id: String,
    },
    Disconnected {
        account_id: String,
        reason: Option<String>,
    },
    ChatsChanged {
        account_id: String,
        chats: Vec<Chat>,
    },
    ChatChanged {
        account_id: String,
        chat: Chat,
    },
    Timeline {
        account_id: String,
        chat_id: String,
        diff: TimelineDiff,
    },
    Typing {
        account_id: String,
        chat_id: String,
        users: Vec<String>,
    },
    Receipt {
        account_id: String,
        chat_id: String,
        message_id: String,
    },
    Presence {
        account_id: String,
        user_id: String,
        presence: Presence,
    },
    Sent {
        account_id: String,
        txn_id: String,
        message: Message,
    },
    Failed {
        account_id: String,
        txn_id: String,
        error: String,
    },
    Error {
        account_id: String,
        message: String,
    },
}

fn map_event(account_id: &str, event: BackendEvent) -> SdkEvent {
    match event {
        BackendEvent::Connected(account) => SdkEvent::Connected {
            account_id: account_id.to_owned(),
            user_id: account.user_id,
        },
        BackendEvent::Disconnected { reason } => SdkEvent::Disconnected {
            account_id: account_id.to_owned(),
            reason,
        },
        BackendEvent::ChatsChanged(chats) => SdkEvent::ChatsChanged {
            account_id: account_id.to_owned(),
            chats,
        },
        BackendEvent::ChatChanged(chat) => SdkEvent::ChatChanged {
            account_id: account_id.to_owned(),
            chat,
        },
        BackendEvent::Timeline { chat_id, diff } => SdkEvent::Timeline {
            account_id: account_id.to_owned(),
            chat_id,
            diff,
        },
        BackendEvent::Typing { chat_id, users } => SdkEvent::Typing {
            account_id: account_id.to_owned(),
            chat_id,
            users,
        },
        BackendEvent::Receipt {
            chat_id,
            message_id,
        } => SdkEvent::Receipt {
            account_id: account_id.to_owned(),
            chat_id,
            message_id,
        },
        BackendEvent::Presence { user_id, presence } => SdkEvent::Presence {
            account_id: account_id.to_owned(),
            user_id,
            presence,
        },
        BackendEvent::Sent { txn_id, message } => SdkEvent::Sent {
            account_id: account_id.to_owned(),
            txn_id,
            message,
        },
        BackendEvent::Failed { txn_id, error } => SdkEvent::Failed {
            account_id: account_id.to_owned(),
            txn_id,
            error,
        },
        BackendEvent::Error(message) => SdkEvent::Error {
            account_id: account_id.to_owned(),
            message,
        },
    }
}

fn guarded_events(
    account_id: &str,
    generation: Arc<AtomicU64>,
    expected: u64,
    mut events: EventStream,
) -> SdkEventStream {
    let account_id = account_id.to_owned();
    Box::pin(stream! {
        while generation.load(Ordering::SeqCst) == expected {
            let Some(event) = std::future::poll_fn(|cx| events.as_mut().poll_next(cx)).await else {
                break;
            };
            if generation.load(Ordering::SeqCst) != expected {
                break;
            }
            yield map_event(&account_id, event);
        }
    })
}

pub struct SdkSession {
    pub account: SdkAccount,
    pub capabilities: Capabilities,
    pub generation: u64,
    pub events: SdkEventStream,
    backend: BackendRef,
}

impl SdkSession {
    fn from_outcome(
        account: SdkAccount,
        outcome: SwitchOutcome,
        generation: Arc<AtomicU64>,
    ) -> Self {
        let current = outcome.generation;
        let events = guarded_events(&account.id, generation, current, outcome.events);
        Self {
            account,
            capabilities: outcome.capabilities,
            generation: current,
            events,
            backend: outcome.backend,
        }
    }

    pub fn backend(&self) -> &BackendRef {
        &self.backend
    }

    fn require(&self, supported: bool, feature: &str) -> Result<(), ProtocolError> {
        if supported {
            Ok(())
        } else {
            Err(ProtocolError::unsupported(feature))
        }
    }

    pub async fn chats(&self) -> Result<Vec<Chat>, ProtocolError> {
        self.backend.chats().await
    }

    pub async fn chat(&self, chat_id: &str) -> Result<Chat, ProtocolError> {
        self.backend.chat(chat_id).await
    }

    pub async fn messages(
        &self,
        chat_id: &str,
        before: Option<&str>,
        limit: u32,
    ) -> Result<Vec<Message>, ProtocolError> {
        self.backend.messages(chat_id, before, limit).await
    }

    pub async fn send(&self, message: SendMessage) -> Result<(), ProtocolError> {
        self.backend.send(message).await
    }

    pub async fn edit(
        &self,
        chat_id: &str,
        message_id: &str,
        body: &str,
    ) -> Result<(), ProtocolError> {
        self.require(self.capabilities.edits, "editing")?;
        self.backend.edit(chat_id, message_id, body).await
    }

    pub async fn redact(&self, chat_id: &str, message_id: &str) -> Result<(), ProtocolError> {
        self.require(self.capabilities.redaction, "redaction")?;
        self.backend.redact(chat_id, message_id).await
    }

    pub async fn mark_read(&self, chat_id: &str, message_id: &str) -> Result<(), ProtocolError> {
        self.backend.mark_read(chat_id, message_id).await
    }

    pub async fn set_typing(&self, chat_id: &str, typing: bool) -> Result<(), ProtocolError> {
        self.require(self.capabilities.typing, "typing")?;
        self.backend.set_typing(chat_id, typing).await
    }

    pub async fn profile(&self, user_id: &str) -> Result<Profile, ProtocolError> {
        self.backend.profile(user_id).await
    }

    pub async fn react(
        &self,
        chat_id: &str,
        message_id: &str,
        key: &str,
    ) -> Result<(), ProtocolError> {
        self.require(self.capabilities.reactions, "reactions")?;
        self.backend
            .as_reactions()
            .ok_or_else(|| ProtocolError::unsupported("reactions"))?
            .react(chat_id, message_id, key)
            .await
    }

    pub async fn remove_reaction(
        &self,
        chat_id: &str,
        message_id: &str,
        key: &str,
    ) -> Result<(), ProtocolError> {
        self.require(self.capabilities.reactions, "reactions")?;
        self.backend
            .as_reactions()
            .ok_or_else(|| ProtocolError::unsupported("reactions"))?
            .remove_reaction(chat_id, message_id, key)
            .await
    }

    pub async fn upload(&self, path: &str, mime: Option<&str>) -> Result<MediaRef, ProtocolError> {
        self.require(self.capabilities.media_upload, "media upload")?;
        self.backend
            .as_media_transfer()
            .ok_or_else(|| ProtocolError::unsupported("media upload"))?
            .upload(path, mime)
            .await
    }

    pub async fn download(&self, media: &MediaRef, path: &str) -> Result<(), ProtocolError> {
        self.backend
            .as_media_transfer()
            .ok_or_else(|| ProtocolError::unsupported("media transfer"))?
            .download(media, path)
            .await
    }

    pub async fn search_users(&self, query: &str) -> Result<Vec<Profile>, ProtocolError> {
        self.require(self.capabilities.search, "search")?;
        self.backend
            .as_search_chats()
            .ok_or_else(|| ProtocolError::unsupported("search"))?
            .search_users(query)
            .await
    }

    pub async fn search_messages(
        &self,
        chat_id: &str,
        query: &str,
        limit: u32,
    ) -> Result<Vec<Message>, ProtocolError> {
        self.require(self.capabilities.search, "search")?;
        self.backend
            .as_search_chats()
            .ok_or_else(|| ProtocolError::unsupported("search"))?
            .search_messages(chat_id, query, limit)
            .await
    }

    pub async fn create_chat(
        &self,
        users: &[String],
        name: Option<&str>,
    ) -> Result<Chat, ProtocolError> {
        self.backend
            .as_recipients()
            .ok_or_else(|| ProtocolError::unsupported("recipient management"))?
            .create_chat(users, name)
            .await
    }

    pub async fn invite(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        self.backend
            .as_recipients()
            .ok_or_else(|| ProtocolError::unsupported("recipient management"))?
            .invite(chat_id, user_id)
            .await
    }

    pub async fn join(&self, chat_id: &str) -> Result<Chat, ProtocolError> {
        self.backend
            .as_recipients()
            .ok_or_else(|| ProtocolError::unsupported("recipient management"))?
            .join(chat_id)
            .await
    }

    pub async fn leave(&self, chat_id: &str) -> Result<(), ProtocolError> {
        self.backend
            .as_recipients()
            .ok_or_else(|| ProtocolError::unsupported("recipient management"))?
            .leave(chat_id)
            .await
    }

    pub async fn kick(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        self.require(self.capabilities.moderation, "moderation")?;
        self.backend
            .as_moderation()
            .ok_or_else(|| ProtocolError::unsupported("moderation"))?
            .kick(chat_id, user_id)
            .await
    }

    pub async fn ban(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        self.require(self.capabilities.moderation, "moderation")?;
        self.backend
            .as_moderation()
            .ok_or_else(|| ProtocolError::unsupported("moderation"))?
            .ban(chat_id, user_id)
            .await
    }

    pub async fn unban(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError> {
        self.require(self.capabilities.moderation, "moderation")?;
        self.backend
            .as_moderation()
            .ok_or_else(|| ProtocolError::unsupported("moderation"))?
            .unban(chat_id, user_id)
            .await
    }

    pub async fn set_presence(&self, presence: Presence) -> Result<(), ProtocolError> {
        self.require(self.capabilities.presence, "presence")?;
        self.backend
            .as_presence_api()
            .ok_or_else(|| ProtocolError::unsupported("presence"))?
            .set_presence(presence)
            .await
    }

    pub async fn set_status(&self, status: Option<Status>) -> Result<(), ProtocolError> {
        self.require(self.capabilities.presence, "presence")?;
        self.backend
            .as_presence_api()
            .ok_or_else(|| ProtocolError::unsupported("presence"))?
            .set_status(status)
            .await
    }

    pub async fn thread_messages(
        &self,
        chat_id: &str,
        root: &str,
        before: Option<&str>,
        limit: u32,
    ) -> Result<Vec<Message>, ProtocolError> {
        self.require(self.capabilities.threads, "threads")?;
        self.backend
            .as_threads()
            .ok_or_else(|| ProtocolError::unsupported("threads"))?
            .thread_messages(chat_id, root, before, limit)
            .await
    }

    pub async fn send_thread(&self, message: SendMessage) -> Result<(), ProtocolError> {
        self.require(self.capabilities.threads, "threads")?;
        self.backend
            .as_threads()
            .ok_or_else(|| ProtocolError::unsupported("threads"))?
            .send_thread(message)
            .await
    }

    pub async fn trust(&self, user_id: &str) -> Result<TrustState, ProtocolError> {
        self.require(self.capabilities.encryption, "encryption")?;
        self.backend
            .as_encryption()
            .ok_or_else(|| ProtocolError::unsupported("encryption"))?
            .trust(user_id)
            .await
    }

    pub async fn devices(&self) -> Result<Vec<Device>, ProtocolError> {
        self.require(self.capabilities.encryption, "encryption")?;
        self.backend
            .as_encryption()
            .ok_or_else(|| ProtocolError::unsupported("encryption"))?
            .devices()
            .await
    }

    pub async fn spaces(&self) -> Result<Vec<Chat>, ProtocolError> {
        self.require(self.capabilities.spaces, "spaces")?;
        self.backend
            .as_spaces()
            .ok_or_else(|| ProtocolError::unsupported("spaces"))?
            .spaces()
            .await
    }

    pub async fn add_to_space(&self, space_id: &str, chat_id: &str) -> Result<(), ProtocolError> {
        self.require(self.capabilities.spaces, "spaces")?;
        self.backend
            .as_spaces()
            .ok_or_else(|| ProtocolError::unsupported("spaces"))?
            .add_to_space(space_id, chat_id)
            .await
    }

    pub async fn remove_from_space(
        &self,
        space_id: &str,
        chat_id: &str,
    ) -> Result<(), ProtocolError> {
        self.require(self.capabilities.spaces, "spaces")?;
        self.backend
            .as_spaces()
            .ok_or_else(|| ProtocolError::unsupported("spaces"))?
            .remove_from_space(space_id, chat_id)
            .await
    }
}

/// Single entry point for protocol-agnostic sessions.
///
/// The SDK owns the registry, registered accounts and a live session per
/// account. Changing the foreground account does not rebuild or disconnect
/// other sessions. Every switch bumps the generation that guards the emitted
/// event stream, so stale backend events never reach the UI.
pub struct SagesSdk {
    switcher: BackendSwitcher,
    accounts: HashMap<String, SdkAccount>,
    sessions: HashMap<String, SdkSession>,
    foreground: Option<String>,
}

impl SagesSdk {
    pub fn new() -> Self {
        Self::with_registry(BackendRegistry::new())
    }

    pub fn with_registry(registry: BackendRegistry) -> Self {
        Self {
            switcher: BackendSwitcher::with_registry(registry),
            accounts: HashMap::new(),
            sessions: HashMap::new(),
            foreground: None,
        }
    }

    pub fn registry(&self) -> &BackendRegistry {
        self.switcher.registry()
    }

    pub fn register_account(&mut self, account: SdkAccount) {
        self.accounts.insert(account.id.clone(), account);
    }

    pub fn account(&self, id: &str) -> Option<&SdkAccount> {
        self.accounts.get(id)
    }

    pub fn session(&self) -> Option<&SdkSession> {
        self.foreground
            .as_deref()
            .and_then(|id| self.sessions.get(id))
    }

    pub fn session_for(&self, account_id: &str) -> Option<&SdkSession> {
        self.sessions.get(account_id)
    }

    pub fn capabilities(&self) -> Capabilities {
        self.session()
            .map(|session| session.capabilities)
            .unwrap_or_default()
    }

    pub fn events_mut(&mut self) -> Option<&mut SdkEventStream> {
        let id = self.foreground.as_deref()?;
        self.sessions.get_mut(id).map(|session| &mut session.events)
    }

    pub async fn switch_to(&mut self, account_id: &str) -> Result<&SdkSession, ProtocolError> {
        let account = self
            .accounts
            .get(account_id)
            .cloned()
            .ok_or_else(|| ProtocolError::NotFound(format!("unknown account {account_id}")))?;
        let generation = self.switcher.generation_handle();
        let outcome = self
            .switcher
            .switch_to(&account.id, account.protocol.clone(), &account.store_dir)
            .await?;
        self.sessions.insert(
            account.id.clone(),
            SdkSession::from_outcome(account, outcome, generation),
        );
        self.foreground = Some(account_id.to_owned());
        Ok(self.sessions.get(account_id).expect("session just set"))
    }

    pub async fn login(
        &mut self,
        account: SdkAccount,
        credentials: Credentials,
    ) -> Result<&SdkSession, ProtocolError> {
        let generation = self.switcher.generation_handle();
        let outcome = self
            .switcher
            .login(
                &account.id,
                account.protocol.clone(),
                credentials,
                &account.store_dir,
            )
            .await?;
        let id = account.id.clone();
        self.accounts.insert(id.clone(), account.clone());
        self.sessions.insert(
            id.clone(),
            SdkSession::from_outcome(account, outcome, generation),
        );
        self.foreground = Some(id.clone());
        Ok(self.sessions.get(&id).expect("session just set"))
    }

    pub async fn disconnect(&mut self) {
        self.switcher.disconnect().await;
        self.sessions.clear();
        self.foreground = None;
    }

    pub fn disconnect_active(&mut self) {
        if let Some(id) = self.foreground.take() {
            self.sessions.remove(&id);
        }
        self.switcher.disconnect_active();
    }

    pub async fn remove_account(&mut self, account_id: &str) {
        if self.foreground.as_deref() == Some(account_id) {
            self.foreground = None;
        }
        self.accounts.remove(account_id);
        self.sessions.remove(account_id);
        self.switcher.remove_account(account_id).await;
    }
}

impl Default for SagesSdk {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "irc")]
pub use irc_login::{IrcLoginOptions, IrcSasl, load_irc_options};

#[cfg(feature = "irc")]
mod irc_login {
    use std::path::Path;
    use std::sync::Arc;

    use sages_irc::IrcBackend;
    use sages_irc::config::{IrcNetwork, SaslConfig, SaslMechanism};

    use super::*;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum IrcSasl {
        None,
        Plain,
        ScramSha256,
        External,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct IrcLoginOptions {
        pub nickname: String,
        pub server: String,
        pub port: u16,
        pub tls: bool,
        pub password: Option<String>,
        pub sasl: IrcSasl,
        pub sasl_password: Option<String>,
        pub channels: Vec<String>,
        pub bouncer: Option<String>,
    }

    impl IrcLoginOptions {
        pub fn user_id(&self) -> String {
            format!("{}@{}:{}", self.nickname, self.server, self.port)
        }
    }

    pub fn load_irc_options(store_dir: &Path) -> Option<IrcLoginOptions> {
        let network = IrcNetwork::load_any(store_dir).ok()?;
        let (sasl, sasl_password) = match &network.sasl {
            Some(config) => (
                match config.mechanism {
                    SaslMechanism::Plain => IrcSasl::Plain,
                    SaslMechanism::ScramSha256 => IrcSasl::ScramSha256,
                    SaslMechanism::External => IrcSasl::External,
                },
                config.password.clone(),
            ),
            None => (IrcSasl::None, None),
        };
        Some(IrcLoginOptions {
            nickname: network.nickname,
            server: network.server,
            port: network.port,
            tls: network.tls,
            password: network.password,
            sasl,
            sasl_password,
            channels: network.channels,
            bouncer: network.bouncer,
        })
    }

    impl SagesSdk {
        pub async fn login_irc(
            &mut self,
            account: SdkAccount,
            options: IrcLoginOptions,
        ) -> Result<&SdkSession, ProtocolError> {
            std::fs::create_dir_all(&account.store_dir)
                .map_err(|error| ProtocolError::Transport(error.to_string()))?;
            let mut network = IrcNetwork::new(
                options.server.clone(),
                options.server.clone(),
                options.nickname.clone(),
            );
            network.port = options.port;
            network.tls = options.tls;
            network.password = options.password.filter(|value| !value.is_empty());
            network.bouncer = options.bouncer.filter(|value| !value.is_empty());
            network.channels = options.channels;
            if options.sasl != IrcSasl::None {
                network.sasl = Some(SaslConfig {
                    mechanism: match options.sasl {
                        IrcSasl::Plain => SaslMechanism::Plain,
                        IrcSasl::ScramSha256 => SaslMechanism::ScramSha256,
                        IrcSasl::External => SaslMechanism::External,
                        IrcSasl::None => unreachable!(),
                    },
                    username: options.nickname.clone(),
                    password: options.sasl_password.filter(|value| !value.is_empty()),
                });
            }
            network.save(&account.store_dir)?;
            if self.sessions.contains_key(&account.id) {
                self.switcher.remove_account(&account.id).await;
            }
            self.sessions.remove(&account.id);
            let backend: BackendRef = sages_protocol::backend_ref(IrcBackend::with_store(
                network,
                Some(&account.store_dir),
            )?);
            let generation = self.switcher.generation_handle();
            let outcome = self
                .switcher
                .activate(&account.id, ProtocolKind::Irc, backend)
                .await?;
            let id = account.id.clone();
            self.accounts.insert(id.clone(), account.clone());
            self.sessions.insert(
                id.clone(),
                SdkSession::from_outcome(account, outcome, generation),
            );
            self.foreground = Some(id.clone());
            Ok(self.sessions.get(&id).expect("session just set"))
        }
    }
}

pub mod conformance {
    use sages_protocol::{BackendRef, Capabilities};

    /// Checks that advertised capabilities are backed by the matching trait
    /// implementation. Backends call this from their test suites.
    pub fn assert_capability_contract(backend: &BackendRef) -> Result<(), String> {
        let caps: Capabilities = backend.capabilities();
        let checks: &[(bool, &str, bool)] = &[
            (
                caps.reactions,
                "reactions",
                backend.as_reactions().is_some(),
            ),
            (
                caps.media_upload,
                "media upload",
                backend.as_media_transfer().is_some(),
            ),
            (caps.search, "search", backend.as_search_chats().is_some()),
            (
                caps.moderation,
                "moderation",
                backend.as_moderation().is_some(),
            ),
            (caps.spaces, "spaces", backend.as_spaces().is_some()),
            (
                caps.encryption,
                "encryption",
                backend.as_encryption().is_some(),
            ),
            (
                caps.presence,
                "presence",
                backend.as_presence_api().is_some(),
            ),
            (caps.threads, "threads", backend.as_threads().is_some()),
        ];
        for &(advertised, feature, implemented) in checks {
            if advertised && !implemented {
                return Err(format!(
                    "advertises {feature} without implementing its trait"
                ));
            }
        }
        if backend.account().protocol != backend.protocol() {
            return Err("account protocol does not match backend protocol".to_owned());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use sages_protocol::{Account, LoginOptions, Session, impl_backend_any};

    struct MockBackend {
        capabilities: Capabilities,
        account: Account,
    }

    #[async_trait]
    impl ChatBackend for MockBackend {
        impl_backend_any!(MockBackend);

        fn protocol(&self) -> ProtocolKind {
            ProtocolKind::Irc
        }

        fn account(&self) -> &Account {
            &self.account
        }

        fn capabilities(&self) -> Capabilities {
            self.capabilities
        }

        fn subscribe(&self) -> EventStream {
            Box::pin(stream! {
                yield BackendEvent::Error("stale".to_owned());
            })
        }

        async fn chats(&self) -> Result<Vec<Chat>, ProtocolError> {
            Ok(Vec::new())
        }

        async fn chat(&self, _: &str) -> Result<Chat, ProtocolError> {
            Err(ProtocolError::NotFound("mock".to_owned()))
        }

        async fn messages(
            &self,
            _: &str,
            _: Option<&str>,
            _: u32,
        ) -> Result<Vec<Message>, ProtocolError> {
            Ok(Vec::new())
        }

        async fn send(&self, _: SendMessage) -> Result<(), ProtocolError> {
            Ok(())
        }

        async fn mark_read(&self, _: &str, _: &str) -> Result<(), ProtocolError> {
            Ok(())
        }

        async fn set_typing(&self, _: &str, _: bool) -> Result<(), ProtocolError> {
            Ok(())
        }

        async fn profile(&self, _: &str) -> Result<Profile, ProtocolError> {
            Err(ProtocolError::NotFound("mock".to_owned()))
        }
    }

    fn mock_account() -> Account {
        Account {
            id: "irc:a".to_owned(),
            user_id: "irc:user".to_owned(),
            display_name: None,
            avatar: None,
            endpoint: "irc.libera.chat:6697".to_owned(),
            protocol: ProtocolKind::Irc,
        }
    }

    struct MockFactory {
        capabilities: Capabilities,
    }

    #[async_trait]
    impl BackendFactory for MockFactory {
        fn protocol(&self) -> ProtocolKind {
            ProtocolKind::Irc
        }

        async fn probe(&self, _: &str) -> Result<LoginOptions, ProtocolError> {
            Ok(LoginOptions::default())
        }

        async fn login(
            &self,
            _: Credentials,
            _: &std::path::Path,
        ) -> Result<BackendRef, ProtocolError> {
            Ok(Arc::new(MockBackend {
                capabilities: self.capabilities,
                account: mock_account(),
            }))
        }

        async fn restore(&self, _: &std::path::Path) -> Result<BackendRef, ProtocolError> {
            Ok(Arc::new(MockBackend {
                capabilities: self.capabilities,
                account: mock_account(),
            }))
        }

        fn stored_session(&self, store_dir: &std::path::Path) -> Option<Session> {
            store_dir.join("session").exists().then(|| Session {
                protocol: ProtocolKind::Irc,
                user_id: "irc:user".to_owned(),
                display_name: None,
            })
        }
    }

    #[tokio::test]
    async fn sdk_gates_capabilities_and_invalidates_old_events() {
        let dir = std::env::temp_dir().join(format!("sages-sdk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("session"), b"ok").unwrap();

        let mut registry = BackendRegistry::new();
        registry.register(Arc::new(MockFactory {
            capabilities: Capabilities {
                reactions: false,
                edits: false,
                ..Capabilities::default()
            },
        }));
        let mut sdk = SagesSdk::with_registry(registry);
        sdk.register_account(SdkAccount {
            id: "a".to_owned(),
            protocol: ProtocolKind::Irc,
            user_id: "irc:user".to_owned(),
            store_dir: dir.clone(),
        });
        let session = sdk.switch_to("a").await.unwrap();
        let first_generation = session.generation;
        assert!(conformance::assert_capability_contract(session.backend()).is_ok());
        assert!(matches!(
            session.edit("c", "m", "new").await,
            Err(ProtocolError::Unsupported(_))
        ));
        assert!(matches!(
            session.react("c", "m", "+").await,
            Err(ProtocolError::Unsupported(_))
        ));
        drop(session);

        sdk.disconnect().await;
        assert!(sdk.session().is_none());
        let session = sdk.switch_to("a").await.unwrap();
        assert_ne!(session.generation, first_generation);
        let _ = std::fs::remove_dir_all(dir);
    }
}
