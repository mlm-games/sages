use nostr::nips::nip11::RelayInformationDocument;
use nostr::prelude::*;
use serde_json::{Value, json};

use crate::nips::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Follow {
    pub pubkey: PublicKey,
    pub relay: Option<String>,
    pub petname: Option<String>,
}

pub fn contact_list(follows: &[Follow]) -> EventBuilder {
    let mut builder = EventBuilder::new(Kind::ContactList, "");
    for follow in follows {
        let mut values = vec!["p".to_owned(), follow.pubkey.to_hex()];
        values.push(follow.relay.clone().unwrap_or_default());
        values.push(follow.petname.clone().unwrap_or_default());
        let refs: Vec<&str> = values.iter().map(String::as_str).collect();
        builder = builder.tag(Tag::parse(refs).expect("valid p tag"));
    }
    builder
}

pub fn parse_contacts(event: &Event) -> Vec<Follow> {
    event
        .tags
        .iter()
        .filter(|t| t.kind() == "p")
        .filter_map(|t| {
            let slice = t.as_slice();
            Follow {
                pubkey: PublicKey::from_hex(slice.get(1)?.as_str()).ok()?,
                relay: slice.get(2).filter(|s| !s.is_empty()).cloned(),
                petname: slice.get(3).filter(|s| !s.is_empty()).cloned(),
            }
            .into()
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Badge {
    pub definition_id: String,
    pub name: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
}

pub fn parse_badge_definition(event: &Event) -> Option<Badge> {
    let definition_id = first_tag(event, "d")?.to_owned();
    Some(Badge {
        definition_id,
        name: first_tag(event, "name").map(str::to_owned),
        description: first_tag(event, "description").map(str::to_owned),
        image: first_tag(event, "image").map(str::to_owned),
    })
}

pub fn set_profile_badges(definitions: &[String]) -> EventBuilder {
    let mut builder = EventBuilder::new(Kind::Custom(KIND_BADGE_PROFILE), "");
    for definition in definitions {
        builder = builder.tag(Tag::parse(["a", definition]).expect("valid a tag"));
    }
    builder
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZapRequestInfo {
    pub recipient: PublicKey,
    pub amount_msats: Option<u64>,
    pub event: Option<EventId>,
    pub relays: Vec<String>,
    pub comment: String,
}

pub fn parse_zap_request(event: &Event) -> Option<ZapRequestInfo> {
    let recipient = PublicKey::from_hex(first_tag(event, "p")?).ok()?;
    let amount = first_tag(event, "amount").and_then(|v| v.parse().ok());
    let referenced = first_tag(event, "e").and_then(|id| EventId::from_hex(id).ok());
    let relays = first_tag(event, "relays")
        .map(|v| v.split(',').map(str::to_owned).collect())
        .unwrap_or_default();
    Some(ZapRequestInfo {
        recipient,
        amount_msats: amount,
        event: referenced,
        relays,
        comment: event.content.clone(),
    })
}

pub fn parse_zap_receipt(event: &Event) -> Option<(String, Option<EventId>)> {
    let bolt11 = first_tag(event, "bolt11")?.to_owned();
    let request = first_tag(event, "description")
        .and_then(|json| Event::from_json(json).ok())
        .and_then(|req| parse_zap_request(&req));
    Some((bolt11, request.and_then(|r| r.event)))
}

pub fn nwc_request_event(wallet: PublicKey, method: &str, params: Value) -> EventBuilder {
    let content = json!({ "method": method, "params": params }).to_string();
    EventBuilder::new(Kind::WalletConnectRequest, content).tag(Tag::public_key(wallet))
}

pub fn nut_zap_info_event(mint: &str, relay: &str) -> EventBuilder {
    EventBuilder::new(Kind::Custom(KIND_NUT_ZAP_INFO), "")
        .tag(Tag::parse(["mint", mint]).expect("valid mint tag"))
        .tag(Tag::parse(["relay", relay]).expect("valid relay tag"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Imeta {
    pub url: String,
    pub mime: Option<String>,
    pub sha256: Option<String>,
    pub dimensions: Option<(u32, u32)>,
}

pub fn parse_imeta(event: &Event) -> Vec<Imeta> {
    event
        .tags
        .iter()
        .filter(|t| t.kind() == "imeta")
        .filter_map(|t| {
            let mut imeta = Imeta {
                url: String::new(),
                mime: None,
                sha256: None,
                dimensions: None,
            };
            for value in t.as_slice().iter().skip(1) {
                if let Some((key, val)) = value.split_once(' ') {
                    match key {
                        "url" => imeta.url = val.to_owned(),
                        "m" => imeta.mime = Some(val.to_owned()),
                        "sha256" => imeta.sha256 = Some(val.to_owned()),
                        "dim" => {
                            let mut dims = val.split_whitespace();
                            imeta.dimensions =
                                Some((dims.next()?.parse().ok()?, dims.next()?.parse().ok()?));
                        }
                        _ => {}
                    }
                }
            }
            (!imeta.url.is_empty()).then_some(imeta)
        })
        .collect()
}

pub fn file_metadata_event(url: &str, mime: Option<&str>, sha256: Option<&str>) -> EventBuilder {
    let mut builder = EventBuilder::new(Kind::FileMetadata, "");
    builder = builder.tag(Tag::parse(["url", url]).expect("valid url tag"));
    if let Some(mime) = mime {
        builder = builder.tag(Tag::parse(["m", mime]).expect("valid m tag"));
    }
    if let Some(hash) = sha256 {
        builder = builder.tag(Tag::parse(["sha256", hash]).expect("valid hash tag"));
    }
    builder
}

pub fn nostr_uri(pubkey: PublicKey) -> Option<String> {
    let npub = crate::nips::npub(pubkey)?;
    Some(format!("nostr:{npub}"))
}

pub fn parse_nostr_uri(uri: &str) -> Option<Nip19> {
    crate::nips::bech32_decode(uri.strip_prefix("nostr:")?)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mentions {
    pub users: Vec<PublicKey>,
    pub topics: Vec<String>,
}

pub fn parse_mentions(content: &str) -> Mentions {
    let mut users = Vec::new();
    let mut topics = Vec::new();
    for word in content.split_whitespace() {
        let token =
            word.trim_matches(|c: char| !c.is_alphanumeric() && c != ':' && c != '@' && c != '#');
        let candidate = token.strip_prefix("nostr:").unwrap_or(token);
        if let Some(decoded) = crate::nips::bech32_decode(candidate) {
            match decoded {
                Nip19::Pubkey(pubkey) => users.push(pubkey),
                Nip19::Profile(profile) => users.push(profile.public_key),
                Nip19::Event(event) => {
                    if let Some(author) = event.author {
                        users.push(author);
                    }
                }
                Nip19::Coordinate(coordinate) => users.push(coordinate.public_key),
                Nip19::Secret(_) | Nip19::EncryptedSecret(_) | Nip19::EventId(_) => {}
            }
        }
        if let Some(topic) = token.strip_prefix('#') {
            if !topic.is_empty() {
                topics.push(topic.to_owned());
            }
        }
    }
    Mentions { users, topics }
}

pub fn emoji_tags(shortcodes: &[String], mapping: &[(String, String)]) -> Vec<Tag> {
    shortcodes
        .iter()
        .filter_map(|code| {
            let (_, url) = mapping.iter().find(|(name, _)| name == code)?;
            Some(Tag::parse(["emoji", code, url]).expect("valid emoji tag"))
        })
        .collect()
}

pub fn secret_chat_event(kind: u16, recipient: PublicKey, payload: &str) -> EventBuilder {
    secret_session_event(kind, recipient, payload)
}

pub fn mls_key_package_event(group: &str, package: &str) -> EventBuilder {
    mls_event(KIND_MLS_KEY_PACKAGE, group, package)
}

pub fn mls_welcome_event(group: &str, welcome: &str) -> EventBuilder {
    mls_event(KIND_MLS_WELCOME, group, welcome)
}

pub fn mls_message_event(group: &str, message: &str) -> EventBuilder {
    mls_event(KIND_MLS_MESSAGE, group, message)
}

pub fn call_event(recipient: PublicKey, signal: &str) -> EventBuilder {
    call_signal(recipient, signal)
}

pub fn push_subscription_event(subscription: &EventId, kinds: &[u16]) -> EventBuilder {
    push_subscription(subscription, kinds)
}

pub fn remote_signer_event(recipient: PublicKey, payload: &str) -> EventBuilder {
    remote_signer_request(recipient, payload)
}

pub fn http_auth(url: &str, method: &str) -> EventBuilder {
    http_auth_event(url, method)
}

pub fn blossom_auth(file_hash: &str, size: Option<u64>) -> EventBuilder {
    blossom_auth_event(file_hash, size)
}

pub fn app_data(d_tag: &str, value: &str) -> EventBuilder {
    app_data_event(d_tag, value)
}

pub fn is_supported_nip(info: &RelayInformationDocument, nip: u16) -> bool {
    info.supported_nips
        .as_ref()
        .is_some_and(|list| list.contains(&nip))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn keys() -> Keys {
        Keys::new(
            SecretKey::from_str("6b911fd37cdf5c81d4c0adb1ab7fa822ed253ab0ad9aa18d77257c88b29b718e")
                .unwrap(),
        )
    }

    #[test]
    fn contact_list_round_trip() {
        let other = Keys::generate();
        let event = contact_list(&[Follow {
            pubkey: other.public_key(),
            relay: Some("wss://relay.one".into()),
            petname: Some("bob".into()),
        }])
        .finalize(&keys())
        .unwrap();
        let parsed = parse_contacts(&event);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].pubkey, other.public_key());
        assert_eq!(parsed[0].petname.as_deref(), Some("bob"));
    }

    #[test]
    fn zap_request_parsing() {
        let recipient = Keys::generate().public_key();
        let event =
            crate::nips::zap_request(recipient, 1000, &["wss://relay.one".into()], None, "nice")
                .finalize(&keys())
                .unwrap();
        let parsed = parse_zap_request(&event).unwrap();
        assert_eq!(parsed.recipient, recipient);
        assert_eq!(parsed.amount_msats, Some(1000));
    }

    #[test]
    fn imeta_parsing() {
        let tag = Tag::parse([
            "imeta",
            "url https://example.com/a.jpg",
            "m image/jpeg",
            "sha256 abc",
            "dim 640 480",
        ])
        .unwrap();
        let event = EventBuilder::new(Kind::Custom(KIND_TEXT_NOTE), "media")
            .tag(tag)
            .finalize(&keys())
            .unwrap();
        let parsed = parse_imeta(&event);
        assert_eq!(parsed[0].url, "https://example.com/a.jpg");
        assert_eq!(parsed[0].dimensions, Some((640, 480)));
    }

    #[test]
    fn nostr_uri_and_mentions() {
        let key = Keys::generate();
        let uri = nostr_uri(key.public_key()).unwrap();
        let mentions = parse_mentions(&format!("hello {uri} #nostr"));
        assert_eq!(mentions.users, vec![key.public_key()]);
        assert_eq!(mentions.topics, vec!["nostr"]);
        assert_eq!(parse_nostr_uri(&uri), Some(Nip19::Pubkey(key.public_key())));
    }
}

#[cfg(test)]
mod mention_tests {
    use super::*;

    #[test]
    fn bare_npub_and_nprofile_are_mentions() {
        let keys = Keys::generate();
        let npub = crate::nips::npub(keys.public_key()).unwrap();
        let mentions = parse_mentions(&format!("hey {npub}"));
        assert_eq!(mentions.users, vec![keys.public_key()]);
        let profile = nostr::nips::nip19::Nip19Profile::new(
            keys.public_key(),
            Vec::<nostr::types::RelayUrl>::new(),
        );
        let nprofile = crate::nips::bech32_encode(&Nip19::Profile(profile)).unwrap();
        let mentions = parse_mentions(&format!("nostr:{nprofile}"));
        assert_eq!(mentions.users, vec![keys.public_key()]);
    }
}
