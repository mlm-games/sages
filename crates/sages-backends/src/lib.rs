use std::collections::HashMap;
use std::sync::Arc;

#[cfg(feature = "chatmail")]
use sages_chatmail::ChatmailFactory;
#[cfg(feature = "irc")]
use sages_irc::IrcFactory;
use sages_matrix::MatrixFactory;
#[cfg(feature = "nostr")]
use sages_nostr::NostrFactory;
use sages_protocol::{BackendFactory, ProtocolError, ProtocolKind};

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
        registry.register(Arc::new(MatrixFactory::default()));
        #[cfg(feature = "chatmail")]
        registry.register(Arc::new(ChatmailFactory));
        #[cfg(feature = "nostr")]
        registry.register(Arc::new(NostrFactory));
        #[cfg(feature = "irc")]
        registry.register(Arc::new(IrcFactory));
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
        assert!(registry.protocols().contains(&ProtocolKind::Matrix));
        #[cfg(feature = "chatmail")]
        assert!(registry.protocols().contains(&ProtocolKind::Chatmail));
        #[cfg(feature = "nostr")]
        assert!(registry.protocols().contains(&ProtocolKind::Nostr));
        #[cfg(feature = "irc")]
        assert!(registry.protocols().contains(&ProtocolKind::Irc));
        assert!(registry.factory(ProtocolKind::Matrix).is_ok());
        #[cfg(feature = "chatmail")]
        assert!(registry.factory(ProtocolKind::Chatmail).is_ok());
        #[cfg(feature = "nostr")]
        assert!(registry.factory(ProtocolKind::Nostr).is_ok());
        #[cfg(feature = "irc")]
        assert!(registry.factory(ProtocolKind::Irc).is_ok());
    }
}
