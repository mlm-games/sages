use std::collections::HashMap;
use std::sync::Arc;

#[cfg(feature = "irc")]
use sages_irc::IrcFactory;
#[cfg(feature = "matrix")]
use sages_matrix::MatrixFactory;
#[cfg(feature = "nostr")]
use sages_nostr::NostrFactory;
#[cfg(feature = "xmpp")]
use sages_xmpp::XmppFactory;
use sages_protocol::{BackendFactory, ProtocolError, ProtocolKind};

pub mod switcher;
pub use switcher::{ActiveProtocolSession, BackendSwitcher, SwitchOutcome, store_dir_for};

pub struct BackendRegistry {
    factories: HashMap<ProtocolKind, Arc<dyn BackendFactory>>,
}

impl Default for BackendRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl BackendRegistry {
    pub fn new() -> Self {
        let mut registry = Self {
            factories: HashMap::new(),
        };
        #[cfg(feature = "matrix")]
        registry.register(Arc::new(MatrixFactory::default()));
        #[cfg(feature = "nostr")]
        registry.register(Arc::new(NostrFactory));
        #[cfg(feature = "irc")]
        registry.register(Arc::new(IrcFactory));
        #[cfg(feature = "xmpp")]
        registry.register(Arc::new(XmppFactory));
        registry
    }

    pub fn register(&mut self, factory: Arc<dyn BackendFactory>) {
        self.factories.insert(factory.protocol(), factory);
    }

    pub fn factory(
        &self,
        protocol: ProtocolKind,
    ) -> Result<Arc<dyn BackendFactory>, ProtocolError> {
        self.factories
            .get(&protocol)
            .cloned()
            .ok_or_else(|| ProtocolError::unsupported("unregistered backend"))
    }

    pub fn protocols(&self) -> Vec<ProtocolKind> {
        self.factories.keys().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_exposes_matrix() {
        let registry = BackendRegistry::new();
        #[cfg(feature = "matrix")]
        assert!(registry.protocols().contains(&ProtocolKind::Matrix));
        #[cfg(feature = "nostr")]
        assert!(registry.protocols().contains(&ProtocolKind::Nostr));
        #[cfg(feature = "irc")]
        assert!(registry.protocols().contains(&ProtocolKind::Irc));
        #[cfg(feature = "matrix")]
        assert!(registry.factory(ProtocolKind::Matrix).is_ok());
        #[cfg(feature = "nostr")]
        assert!(registry.factory(ProtocolKind::Nostr).is_ok());
        #[cfg(feature = "irc")]
        assert!(registry.factory(ProtocolKind::Irc).is_ok());
        #[cfg(feature = "xmpp")]
        assert!(registry.factory(ProtocolKind::Xmpp).is_ok());
    }
}
