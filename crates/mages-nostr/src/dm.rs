use nostr::event::UnsignedEvent;
use nostr::nips::{nip04, nip44, nip59};
use nostr::prelude::*;
use std::time::Duration;

use crate::nips::{KIND_DM_RUMOR, KIND_GIFT_WRAP, KIND_NIP04_DM, KIND_NIP44_DM};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncryptionScheme {
    Nip04,
    Nip44,
    Nip17,
}

impl EncryptionScheme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Nip04 => "nip04",
            Self::Nip44 => "nip44",
            Self::Nip17 => "nip17",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecryptedDm {
    pub sender: PublicKey,
    pub body: String,
    pub scheme: EncryptionScheme,
    pub reply_to: Option<EventId>,
    pub timestamp_ms: u64,
    pub kind: u16,
}

pub fn nip04_dm(
    keys: &Keys,
    receiver: PublicKey,
    body: &str,
) -> Result<Event, nostr::error::Error> {
    let content = nip04::encrypt(keys.secret_key(), &receiver, body)?;
    EventBuilder::new(Kind::Custom(KIND_NIP04_DM), content)
        .tag(Tag::public_key(receiver))
        .finalize(keys)
}

pub fn nip44_dm(
    keys: &Keys,
    receiver: PublicKey,
    body: &str,
) -> Result<Event, nostr::error::Error> {
    let content = nip44::encrypt(
        keys.secret_key(),
        &receiver,
        body,
        nip44::Version::default(),
    )?;
    EventBuilder::new(Kind::Custom(KIND_NIP44_DM), content)
        .tag(Tag::public_key(receiver))
        .finalize(keys)
}

pub fn private_dm(
    keys: &Keys,
    receiver: PublicKey,
    body: &str,
    expiration: Option<Duration>,
) -> Result<Event, nostr::error::Error> {
    let mut builder = PrivateDirectMessageBuilder::new(receiver, body);
    if let Some(duration) = expiration {
        builder = builder.expiration(duration);
    }
    builder.finalize(keys)
}

pub fn gift_wrap(
    keys: &Keys,
    receiver: PublicKey,
    rumor: UnsignedEvent,
    expiration: Option<Duration>,
) -> Result<Event, nostr::error::Error> {
    let mut builder = GiftWrapBuilder::new(receiver, rumor);
    if let Some(duration) = expiration {
        builder = builder.expiration(duration);
    }
    builder.finalize(keys)
}

pub fn rumor(sender: PublicKey, _receiver: PublicKey, body: &str) -> UnsignedEvent {
    UnsignedEvent::new(
        sender,
        Timestamp::now(),
        Kind::Custom(KIND_DM_RUMOR),
        Vec::new(),
        body,
    )
}

pub fn decrypt(keys: &Keys, event: &Event) -> Result<DecryptedDm, nostr::error::Error> {
    match event.kind.as_u16() {
        KIND_GIFT_WRAP => {
            let unwrapped = nip59::UnwrappedGift::from_gift_wrap(keys, event)?;
            let body = match unwrapped.rumor.kind.as_u16() {
                KIND_DM_RUMOR => unwrapped.rumor.content.clone(),
                15 => unwrapped
                    .rumor
                    .tags
                    .iter()
                    .find(|t| t.kind() == "file-type")
                    .and_then(|t| t.content())
                    .map(|mime| format!("[file:{mime}] {}", unwrapped.rumor.content))
                    .unwrap_or(unwrapped.rumor.content.clone()),
                _ => unwrapped.rumor.content.clone(),
            };
            let reply_to = unwrapped
                .rumor
                .tags
                .iter()
                .find(|t| t.kind() == "e")
                .and_then(|t| t.content())
                .and_then(|id| EventId::from_hex(id).ok());
            Ok(DecryptedDm {
                sender: unwrapped.sender,
                body,
                scheme: EncryptionScheme::Nip17,
                reply_to,
                timestamp_ms: unwrapped.rumor.created_at.as_secs() * 1000,
                kind: unwrapped.rumor.kind.as_u16(),
            })
        }
        KIND_NIP04_DM => Ok(DecryptedDm {
            sender: event.pubkey,
            body: nip04::decrypt(keys.secret_key(), &event.pubkey, &event.content)?,
            scheme: EncryptionScheme::Nip04,
            reply_to: first_event_tag(event),
            timestamp_ms: event.created_at.as_secs() * 1000,
            kind: event.kind.as_u16(),
        }),
        KIND_NIP44_DM => {
            let body = match nip44::decrypt(keys.secret_key(), &event.pubkey, &event.content) {
                Ok(body) => body,
                Err(_) => nip04::decrypt(keys.secret_key(), &event.pubkey, &event.content)?,
            };
            Ok(DecryptedDm {
                sender: event.pubkey,
                body,
                scheme: EncryptionScheme::Nip44,
                reply_to: first_event_tag(event),
                timestamp_ms: event.created_at.as_secs() * 1000,
                kind: event.kind.as_u16(),
            })
        }
        _ => Err(nostr::error::Error::with_static_message(
            nostr::error::ErrorKind::Invalid,
            "not an encrypted direct message",
        )),
    }
}

fn first_event_tag(event: &Event) -> Option<EventId> {
    event
        .tags
        .iter()
        .find(|t| t.kind() == "e")
        .and_then(|t| t.content())
        .and_then(|id| EventId::from_hex(id).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn keys(seed: u8) -> Keys {
        let mut hex = "11".repeat(32);
        hex.replace_range(62..64, &format!("{:02x}", seed + 1));
        Keys::new(SecretKey::from_str(&hex).unwrap())
    }

    #[test]
    fn nip04_round_trip() {
        let a = keys(1);
        let b = keys(2);
        let event = nip04_dm(&a, b.public_key(), "hello").unwrap();
        let decoded = decrypt(&b, &event).unwrap();
        assert_eq!(decoded.body, "hello");
        assert_eq!(decoded.sender, a.public_key());
        assert_eq!(decoded.scheme, EncryptionScheme::Nip04);
    }

    #[test]
    fn nip44_round_trip() {
        let a = keys(3);
        let b = keys(4);
        let event = nip44_dm(&a, b.public_key(), "secret").unwrap();
        let decoded = decrypt(&b, &event).unwrap();
        assert_eq!(decoded.body, "secret");
        assert_eq!(decoded.scheme, EncryptionScheme::Nip44);
    }

    #[test]
    fn gift_wrap_round_trip() {
        let a = keys(5);
        let b = keys(6);
        let event = private_dm(&a, b.public_key(), "wrapped", None).unwrap();
        let decoded = decrypt(&b, &event).unwrap();
        assert_eq!(decoded.body, "wrapped");
        assert_eq!(decoded.sender, a.public_key());
        assert_eq!(decoded.scheme, EncryptionScheme::Nip17);
    }
}
