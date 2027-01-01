use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use sages_protocol::{
    BackendRef, Capabilities, Credentials, EventStream, ProtocolError, ProtocolKind,
};

use crate::BackendRegistry;

pub struct ActiveProtocolSession {
    pub account_id: String,
    pub user_id: String,
    pub protocol: ProtocolKind,
    pub backend: BackendRef,
    pub generation: u64,
    pub capabilities: Capabilities,
}

pub struct SwitchOutcome {
    pub account_id: String,
    pub user_id: String,
    pub protocol: ProtocolKind,
    pub backend: BackendRef,
    pub events: EventStream,
    pub generation: u64,
    pub capabilities: Capabilities,
}

/// Owns at most one live protocol-agnostic backend session.
///
/// A switch resolves and restores the target before disconnecting the current
/// session, so a failed restore leaves the active session intact. Every switch
/// bumps the generation; consumers drop events whose generation is stale.
pub struct BackendSwitcher {
    registry: BackendRegistry,
    generation: Arc<AtomicU64>,
    active: Option<ActiveProtocolSession>,
}

impl BackendSwitcher {
    pub fn new() -> Self {
        Self::with_registry(BackendRegistry::new())
    }

    pub fn with_registry(registry: BackendRegistry) -> Self {
        Self {
            registry,
            generation: Arc::new(AtomicU64::new(0)),
            active: None,
        }
    }

    pub fn registry(&self) -> &BackendRegistry {
        &self.registry
    }

    pub fn generation_handle(&self) -> Arc<AtomicU64> {
        self.generation.clone()
    }

    pub fn is_current(&self, generation: u64) -> bool {
        self.generation.load(Ordering::SeqCst) == generation
    }

    pub fn active(&self) -> Option<&ActiveProtocolSession> {
        self.active.as_ref()
    }

    pub fn capabilities(&self) -> Option<Capabilities> {
        self.active.as_ref().map(|session| session.capabilities)
    }

    pub async fn switch_to(
        &mut self,
        account_id: &str,
        protocol: ProtocolKind,
        store_dir: &Path,
    ) -> Result<SwitchOutcome, ProtocolError> {
        let factory = self.registry.factory(protocol.clone())?;
        let session = factory.stored_session(store_dir).ok_or_else(|| {
            ProtocolError::Auth(format!("no stored {protocol:?} session for {account_id}"))
        })?;
        let backend = factory.restore(store_dir).await?;
        backend.connect().await?;
        let events = backend.subscribe();
        let user_id = session.user_id;
        let generation = self
            .replace(
                account_id,
                user_id.clone(),
                protocol.clone(),
                backend.clone(),
            )
            .await;
        Ok(SwitchOutcome {
            account_id: account_id.to_owned(),
            user_id,
            protocol,
            backend,
            events,
            generation,
            capabilities: self.capabilities().unwrap_or_default(),
        })
    }

    pub async fn login(
        &mut self,
        account_id: &str,
        protocol: ProtocolKind,
        credentials: Credentials,
        store_dir: &Path,
    ) -> Result<SwitchOutcome, ProtocolError> {
        let factory = self.registry.factory(protocol.clone())?;
        let backend = factory.login(credentials, store_dir).await?;
        backend.connect().await?;
        let events = backend.subscribe();
        let user_id = backend.account().user_id.clone();
        let generation = self
            .replace(
                account_id,
                user_id.clone(),
                protocol.clone(),
                backend.clone(),
            )
            .await;
        Ok(SwitchOutcome {
            account_id: account_id.to_owned(),
            user_id,
            protocol,
            backend,
            events,
            generation,
            capabilities: self.capabilities().unwrap_or_default(),
        })
    }

    pub async fn disconnect(&mut self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        if let Some(old) = self.active.take() {
            let _ = old.backend.disconnect().await;
        }
    }

    async fn replace(
        &mut self,
        account_id: &str,
        user_id: String,
        protocol: ProtocolKind,
        backend: BackendRef,
    ) -> u64 {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let capabilities = backend.capabilities();
        if let Some(old) = self.active.take() {
            let _ = old.backend.disconnect().await;
        }
        self.active = Some(ActiveProtocolSession {
            account_id: account_id.to_owned(),
            user_id,
            protocol,
            backend,
            generation,
            capabilities,
        });
        generation
    }
}

impl Default for BackendSwitcher {
    fn default() -> Self {
        Self::new()
    }
}

pub fn store_dir_for(base: &Path, account_id: &str) -> PathBuf {
    base.join("accounts").join(account_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use sages_protocol::{
        Account, BackendFactory, ChatBackend, LoginOptions, Session, impl_backend_any,
    };
    use std::sync::atomic::AtomicUsize;

    #[derive(Default)]
    struct MockMetrics {
        connects: AtomicUsize,
        disconnects: AtomicUsize,
        restores: AtomicUsize,
    }

    struct MockBackend {
        protocol: ProtocolKind,
        capabilities: Capabilities,
        metrics: Arc<MockMetrics>,
    }

    #[async_trait]
    impl ChatBackend for MockBackend {
        impl_backend_any!(MockBackend);

        fn protocol(&self) -> ProtocolKind {
            self.protocol.clone()
        }

        fn account(&self) -> &Account {
            unreachable!("mock backend account is not read in switcher tests")
        }

        fn capabilities(&self) -> Capabilities {
            self.capabilities
        }

        async fn connect(&self) -> Result<(), ProtocolError> {
            self.metrics.connects.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        async fn disconnect(&self) -> Result<(), ProtocolError> {
            self.metrics.disconnects.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        fn subscribe(&self) -> EventStream {
            Box::pin(futures_util::stream::empty())
        }

        async fn chats(&self) -> Result<Vec<sages_protocol::Chat>, ProtocolError> {
            Ok(Vec::new())
        }

        async fn chat(&self, _: &str) -> Result<sages_protocol::Chat, ProtocolError> {
            Err(ProtocolError::NotFound("mock".to_owned()))
        }

        async fn messages(
            &self,
            _: &str,
            _: Option<&str>,
            _: u32,
        ) -> Result<Vec<sages_protocol::Message>, ProtocolError> {
            Ok(Vec::new())
        }

        async fn send(&self, _: sages_protocol::SendMessage) -> Result<(), ProtocolError> {
            Ok(())
        }

        async fn mark_read(&self, _: &str, _: &str) -> Result<(), ProtocolError> {
            Ok(())
        }

        async fn set_typing(&self, _: &str, _: bool) -> Result<(), ProtocolError> {
            Ok(())
        }

        async fn profile(&self, _: &str) -> Result<sages_protocol::Profile, ProtocolError> {
            Err(ProtocolError::NotFound("mock".to_owned()))
        }
    }

    struct MockFactory {
        protocol: ProtocolKind,
        capabilities: Capabilities,
        metrics: Arc<MockMetrics>,
    }

    #[async_trait]
    impl BackendFactory for MockFactory {
        fn protocol(&self) -> ProtocolKind {
            self.protocol.clone()
        }

        async fn probe(&self, _: &str) -> Result<LoginOptions, ProtocolError> {
            Ok(LoginOptions::default())
        }

        async fn login(&self, _: Credentials, _: &Path) -> Result<BackendRef, ProtocolError> {
            Ok(self.make_backend())
        }

        async fn restore(&self, store_dir: &Path) -> Result<BackendRef, ProtocolError> {
            if !store_dir.join("session").exists() {
                return Err(ProtocolError::Auth("missing session".to_owned()));
            }
            self.metrics.restores.fetch_add(1, Ordering::SeqCst);
            Ok(self.make_backend())
        }

        fn stored_session(&self, store_dir: &Path) -> Option<Session> {
            store_dir.join("session").exists().then(|| Session {
                protocol: self.protocol.clone(),
                user_id: format!("{}:user", self.protocol_name()),
                display_name: None,
            })
        }
    }

    impl MockFactory {
        fn protocol_name(&self) -> &'static str {
            match self.protocol {
                ProtocolKind::Irc => "irc",
                _ => "chatmail",
            }
        }

        fn make_backend(&self) -> BackendRef {
            Arc::new(MockBackend {
                protocol: self.protocol.clone(),
                capabilities: self.capabilities,
                metrics: self.metrics.clone(),
            })
        }
    }

    #[tokio::test]
    async fn switching_invalidates_old_generation_and_disconnects_old_backend() {
        let first_metrics = Arc::new(MockMetrics::default());
        let second_metrics = Arc::new(MockMetrics::default());
        let mut registry = BackendRegistry::new();
        let mut capabilities = Capabilities::default();
        capabilities.encryption = true;
        registry.register(Arc::new(MockFactory {
            protocol: ProtocolKind::Chatmail,
            capabilities,
            metrics: first_metrics.clone(),
        }));
        let mut irc_caps = Capabilities::default();
        irc_caps.reactions = true;
        registry.register(Arc::new(MockFactory {
            protocol: ProtocolKind::Irc,
            capabilities: irc_caps,
            metrics: second_metrics.clone(),
        }));

        let dir = std::env::temp_dir().join(format!("sages-switcher-{}", std::process::id()));
        let chatmail_dir = dir.join("chatmail");
        let irc_dir = dir.join("irc");
        let empty_dir = dir.join("empty");
        std::fs::create_dir_all(&chatmail_dir).unwrap();
        std::fs::create_dir_all(&irc_dir).unwrap();
        std::fs::write(chatmail_dir.join("session"), b"ok").unwrap();
        std::fs::write(irc_dir.join("session"), b"ok").unwrap();

        let mut switcher = BackendSwitcher::with_registry(registry);
        let first = switcher
            .switch_to("a", ProtocolKind::Chatmail, &chatmail_dir)
            .await
            .unwrap();
        assert!(switcher.is_current(first.generation));
        assert!(switcher.capabilities().unwrap().encryption);

        let second = switcher
            .switch_to("b", ProtocolKind::Irc, &irc_dir)
            .await
            .unwrap();
        assert!(switcher.is_current(second.generation));
        assert!(!switcher.is_current(first.generation));
        assert_eq!(first_metrics.disconnects.load(Ordering::SeqCst), 1);
        assert_eq!(second_metrics.restores.load(Ordering::SeqCst), 1);
        assert!(switcher.capabilities().unwrap().reactions);

        assert!(matches!(
            switcher.switch_to("c", ProtocolKind::Irc, &empty_dir).await,
            Err(ProtocolError::Auth(_))
        ));
        assert!(switcher.is_current(second.generation));
        assert_eq!(second_metrics.disconnects.load(Ordering::SeqCst), 0);

        switcher.disconnect().await;
        assert!(!switcher.is_current(second.generation));
        assert_eq!(second_metrics.disconnects.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
