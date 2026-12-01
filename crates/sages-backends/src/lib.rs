use std::collections::HashMap;
use std::sync::Arc;

use sages_chatmail::ChatmailFactory;
use sages_matrix::MatrixFactory;
use sages_irc::IrcFactory;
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
        registry.register(Arc::new(ChatmailFactory));
        registry.register(Arc::new(NostrFactory));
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
        assert!(registry.protocols().contains(&ProtocolKind::Chatmail));
        assert!(registry.protocols().contains(&ProtocolKind::Nostr));
        assert!(registry.protocols().contains(&ProtocolKind::Irc));
        assert!(registry.factory(ProtocolKind::Matrix).is_ok());
        assert!(registry.factory(ProtocolKind::Chatmail).is_ok());
        assert!(registry.factory(ProtocolKind::Nostr).is_ok());
        assert!(registry.factory(ProtocolKind::Irc).is_ok());
    }
}
