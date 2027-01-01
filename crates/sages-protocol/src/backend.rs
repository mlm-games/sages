use crate::error::ProtocolError;
use crate::types::{
    Account, BackendEvent, Capabilities, Chat, Device, MediaRef, Message, Presence, Profile,
    ProtocolKind, SendMessage, Status, TrustState,
};
use async_trait::async_trait;
use futures_core::Stream;
use std::any::Any;
use std::pin::Pin;
use std::sync::Arc;

pub type EventStream = Pin<Box<dyn Stream<Item = BackendEvent> + Send>>;
pub type BackendRef = Arc<dyn ChatBackend>;

#[async_trait]
pub trait ChatBackend: Any + Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn protocol(&self) -> ProtocolKind;
    fn account(&self) -> &Account;
    fn capabilities(&self) -> Capabilities;

    async fn connect(&self) -> Result<(), ProtocolError> {
        Ok(())
    }

    async fn disconnect(&self) -> Result<(), ProtocolError> {
        Ok(())
    }

    fn subscribe(&self) -> EventStream;

    async fn chats(&self) -> Result<Vec<Chat>, ProtocolError>;
    async fn chat(&self, chat_id: &str) -> Result<Chat, ProtocolError>;
    async fn messages(
        &self,
        chat_id: &str,
        before: Option<&str>,
        limit: u32,
    ) -> Result<Vec<Message>, ProtocolError>;
    async fn send(&self, message: SendMessage) -> Result<(), ProtocolError>;

    async fn edit(
        &self,
        _chat_id: &str,
        _message_id: &str,
        _body: &str,
    ) -> Result<(), ProtocolError> {
        Err(ProtocolError::unsupported("editing"))
    }

    async fn redact(&self, _chat_id: &str, _message_id: &str) -> Result<(), ProtocolError> {
        Err(ProtocolError::unsupported("redaction"))
    }

    async fn mark_read(&self, chat_id: &str, message_id: &str) -> Result<(), ProtocolError>;
    async fn set_typing(&self, chat_id: &str, typing: bool) -> Result<(), ProtocolError>;
    async fn profile(&self, user_id: &str) -> Result<Profile, ProtocolError>;

    fn as_reactions(&self) -> Option<&dyn Reactions> {
        None
    }

    fn as_media_transfer(&self) -> Option<&dyn MediaTransfer> {
        None
    }

    fn as_moderation(&self) -> Option<&dyn Moderation> {
        None
    }

    fn as_search_chats(&self) -> Option<&dyn SearchChats> {
        None
    }

    fn as_spaces(&self) -> Option<&dyn Spaces> {
        None
    }

    fn as_encryption(&self) -> Option<&dyn Encryption> {
        None
    }

    fn as_presence_api(&self) -> Option<&dyn PresenceApi> {
        None
    }

    fn as_recipients(&self) -> Option<&dyn Recipients> {
        None
    }

    fn as_threads(&self) -> Option<&dyn Threads> {
        None
    }
}

#[macro_export]
macro_rules! impl_backend_any {
    ($t:ty) => {
        fn as_any(&self) -> &dyn ::std::any::Any {
            self
        }
    };
}

#[async_trait]
pub trait Reactions: ChatBackend {
    async fn react(&self, chat_id: &str, message_id: &str, key: &str) -> Result<(), ProtocolError>;
    async fn remove_reaction(
        &self,
        chat_id: &str,
        message_id: &str,
        key: &str,
    ) -> Result<(), ProtocolError>;
}

#[async_trait]
pub trait Threads: ChatBackend {
    async fn thread_messages(
        &self,
        chat_id: &str,
        root: &str,
        before: Option<&str>,
        limit: u32,
    ) -> Result<Vec<Message>, ProtocolError>;
    async fn send_thread(&self, message: SendMessage) -> Result<(), ProtocolError>;
}

#[async_trait]
pub trait MediaTransfer: ChatBackend {
    async fn upload(&self, path: &str, mime: Option<&str>) -> Result<MediaRef, ProtocolError>;
    async fn download(&self, media: &MediaRef, path: &str) -> Result<(), ProtocolError>;
}

#[async_trait]
pub trait Moderation: ChatBackend {
    async fn kick(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError>;
    async fn ban(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError>;
    async fn unban(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError>;
}

#[async_trait]
pub trait SearchChats: ChatBackend {
    async fn search_users(&self, query: &str) -> Result<Vec<Profile>, ProtocolError>;
    async fn search_messages(
        &self,
        chat_id: &str,
        query: &str,
        limit: u32,
    ) -> Result<Vec<Message>, ProtocolError>;
}

#[async_trait]
pub trait Spaces: ChatBackend {
    async fn spaces(&self) -> Result<Vec<Chat>, ProtocolError>;
    async fn add_to_space(&self, space_id: &str, chat_id: &str) -> Result<(), ProtocolError>;
    async fn remove_from_space(&self, space_id: &str, chat_id: &str) -> Result<(), ProtocolError>;
}

#[async_trait]
pub trait Encryption: ChatBackend {
    async fn trust(&self, user_id: &str) -> Result<TrustState, ProtocolError>;
    async fn devices(&self) -> Result<Vec<Device>, ProtocolError>;
}

#[async_trait]
pub trait PresenceApi: ChatBackend {
    async fn set_presence(&self, presence: Presence) -> Result<(), ProtocolError>;
    async fn set_status(&self, status: Option<Status>) -> Result<(), ProtocolError>;
}

#[async_trait]
pub trait Recipients: ChatBackend {
    async fn create_chat(
        &self,
        users: &[String],
        name: Option<&str>,
    ) -> Result<Chat, ProtocolError>;
    async fn invite(&self, chat_id: &str, user_id: &str) -> Result<(), ProtocolError>;
    async fn join(&self, chat_id: &str) -> Result<Chat, ProtocolError>;
    async fn leave(&self, chat_id: &str) -> Result<(), ProtocolError>;
}
