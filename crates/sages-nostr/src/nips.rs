use std::collections::HashMap;

use nostr::nips::nip19::{FromBech32, Nip19, ToBech32};
use nostr::prelude::*;
use serde_json::{Value, json};

pub const KIND_METADATA: u16 = 0;
pub const KIND_TEXT_NOTE: u16 = 1;
pub const KIND_RECOMMEND_RELAY: u16 = 2;
pub const KIND_CONTACT_LIST: u16 = 3;
pub const KIND_DELETION: u16 = 5;
pub const KIND_REPOST: u16 = 6;
pub const KIND_REACTION: u16 = 7;
pub const KIND_BADGE_AWARD: u16 = 8;
pub const KIND_CHANNEL_CREATE: u16 = 40;
pub const KIND_CHANNEL_METADATA: u16 = 41;
pub const KIND_CHANNEL_MESSAGE: u16 = 42;
pub const KIND_CHANNEL_HIDE: u16 = 43;
pub const KIND_CHANNEL_MUTE: u16 = 44;
pub const KIND_ZAP_REQUEST: u16 = 9734;
pub const KIND_ZAP_RECEIPT: u16 = 9735;
pub const KIND_MUTE_LIST: u16 = 10000;
pub const KIND_PIN_LIST: u16 = 10001;
pub const KIND_RELAY_LIST: u16 = 10002;
pub const KIND_CHANNEL_LIST: u16 = 10005;
pub const KIND_GROUP_LIST: u16 = 10009;
pub const KIND_DM_RELAY_LIST: u16 = 10050;
pub const KIND_KEY_PACKAGE_LIST: u16 = 10051;
pub const KIND_NUT_ZAP_INFO: u16 = 10019;
pub const KIND_LONGFORM: u16 = 30023;
pub const KIND_CATEGORIZED_PEOPLE: u16 = 30000;
pub const KIND_ARTICLE_BOOKMARKS: u16 = 30001;
pub const KIND_BOOKMARKS: u16 = 30003;
pub const KIND_BADGE_PROFILE: u16 = 30008;
pub const KIND_BADGE_DEFINITION: u16 = 30009;
pub const KIND_GROUP_METADATA: u16 = 39000;
pub const KIND_GROUP_ADMINS: u16 = 39001;
pub const KIND_GROUP_MEMBERS: u16 = 39002;
pub const KIND_GROUP_CREATE: u16 = 9007;
pub const KIND_GROUP_JOIN: u16 = 9021;
pub const KIND_GROUP_LEAVE: u16 = 9022;
pub const KIND_HTTP_AUTH: u16 = 27235;
pub const KIND_BLOSSOM_AUTH: u16 = 24242;
pub const KIND_REMOTE_SIGNER: u16 = 24133;
pub const KIND_NWC_REQUEST: u16 = 23194;
pub const KIND_NWC_RESPONSE: u16 = 23195;
pub const KIND_PUSH_SUBSCRIPTION: u16 = 22456;
pub const KIND_CALL_SIGNAL: u16 = 25050;
pub const KIND_SECRET_SESSION_REQUEST: u16 = 10100;
pub const KIND_SECRET_SESSION_ACCEPT: u16 = 10101;
pub const KIND_SECRET_SESSION_REJECT: u16 = 10102;
pub const KIND_SECRET_SESSION_UPDATE: u16 = 10103;
pub const KIND_SECRET_SESSION_CLOSE: u16 = 10104;
pub const KIND_MLS_KEY_PACKAGE: u16 = 443;
pub const KIND_MLS_WELCOME: u16 = 444;
pub const KIND_MLS_MESSAGE: u16 = 445;
pub const KIND_MLS_KEY_PACKAGE_LIST: u16 = 10051;
pub const KIND_NUT_ZAP: u16 = 7337;
pub const KIND_NUT_ZAP_CLAIM: u16 = 7376;
pub const KIND_APP_DATA: u16 = 30078;
pub const KIND_GIFT_WRAP: u16 = 1059;
pub const KIND_SEAL: u16 = 13;
pub const KIND_DM_RUMOR: u16 = 14;
pub const KIND_FILE_DM: u16 = 15;
pub const KIND_NIP04_DM: u16 = 4;
pub const KIND_NIP44_DM: u16 = 44;
pub const KIND_AUTH: u16 = 22242;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Nip05 {
    pub name: String,
    pub domain: String,
    pub pubkey: Option<String>,
    pub relays: Vec<String>,
}

pub fn parse_nip05(value: &str) -> Option<Nip05> {
    let (name, domain) = value.split_once('@')?;
    if name.is_empty() || domain.is_empty() {
        return None;
    }
    Some(Nip05 {
        name: name.to_owned(),
        domain: domain.to_owned(),
        ..Default::default()
    })
}

pub fn resolve_nip05_url(id: &Nip05) -> String {
    format!(
        "https://{}/.well-known/nostr.json?name={}",
        id.domain,
        urlencode(&id.name)
    )
}

fn urlencode(value: &str) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileMetadata {
    pub name: Option<String>,
    pub about: Option<String>,
    pub picture: Option<String>,
    pub banner: Option<String>,
    pub nip05: Option<String>,
    pub lud16: Option<String>,
    pub lud06: Option<String>,
    pub display_name: Option<String>,
    pub website: Option<String>,
}

pub fn parse_metadata(json: &str) -> ProfileMetadata {
    let Ok(value) = serde_json::from_str::<Value>(json) else {
        return ProfileMetadata::default();
    };
    let string = |key: &str| -> Option<String> {
        value
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    ProfileMetadata {
        name: string("name"),
        about: string("about"),
        picture: string("picture"),
        banner: string("banner"),
        nip05: string("nip05"),
        lud16: string("lud16"),
        lud06: string("lud06"),
        display_name: string("display_name"),
        website: string("website"),
    }
}

pub fn metadata_json(profile: &ProfileMetadata) -> String {
    let mut map = serde_json::Map::new();
    if let Some(v) = &profile.name {
        map.insert("name".into(), json!(v));
    }
    if let Some(v) = &profile.about {
        map.insert("about".into(), json!(v));
    }
    if let Some(v) = &profile.picture {
        map.insert("picture".into(), json!(v));
    }
    if let Some(v) = &profile.banner {
        map.insert("banner".into(), json!(v));
    }
    if let Some(v) = &profile.nip05 {
        map.insert("nip05".into(), json!(v));
    }
    if let Some(v) = &profile.lud16 {
        map.insert("lud16".into(), json!(v));
    }
    if let Some(v) = &profile.lud06 {
        map.insert("lud06".into(), json!(v));
    }
    if let Some(v) = &profile.display_name {
        map.insert("display_name".into(), json!(v));
    }
    if let Some(v) = &profile.website {
        map.insert("website".into(), json!(v));
    }
    Value::Object(map).to_string()
}

fn tag(values: &[&str]) -> Tag {
    Tag::parse(values.iter().copied()).expect("valid nostr tag")
}

pub fn profile_event(profile: &ProfileMetadata) -> EventBuilder {
    EventBuilder::new(Kind::Custom(KIND_METADATA), metadata_json(profile))
}

pub fn text_note(body: &str) -> EventBuilder {
    EventBuilder::new(Kind::TextNote, body)
}

pub fn reply_event(
    body: &str,
    root: EventId,
    reply: Option<EventId>,
    mentions: &[PublicKey],
) -> EventBuilder {
    let mut builder =
        EventBuilder::new(Kind::TextNote, body).tag(tag(&["e", &root.to_hex(), "", "root"]));
    if let Some(reply) = reply {
        builder = builder.tag(tag(&["e", &reply.to_hex(), "", "reply"]));
    }
    for pubkey in mentions {
        builder = builder.tag(tag(&["p", &pubkey.to_hex()]));
    }
    builder
}

pub fn reaction_event(
    event_id: EventId,
    pubkey: PublicKey,
    emoji: &str,
    reacted_kind: u16,
) -> EventBuilder {
    EventBuilder::new(Kind::Custom(KIND_REACTION), emoji)
        .tag(tag(&["e", &event_id.to_hex()]))
        .tag(tag(&["p", &pubkey.to_hex()]))
        .tag(tag(&["k", &reacted_kind.to_string()]))
}

pub fn repost_event(event: &Event, relay: Option<&str>) -> EventBuilder {
    let e_tag = match relay {
        Some(relay) => tag(&["e", &event.id.to_hex(), relay]),
        None => tag(&["e", &event.id.to_hex()]),
    };
    EventBuilder::new(Kind::Repost, event.as_json())
        .tag(e_tag)
        .tag(tag(&["p", &event.pubkey.to_hex()]))
}

pub fn quote_event(body: &str, quoted: EventId, pubkey: PublicKey) -> EventBuilder {
    EventBuilder::new(Kind::TextNote, body)
        .tag(tag(&["q", &quoted.to_hex()]))
        .tag(tag(&["p", &pubkey.to_hex()]))
}

pub fn deletion_event(ids: &[EventId], reason: &str) -> EventBuilder {
    let mut builder = EventBuilder::new(Kind::Custom(KIND_DELETION), reason);
    for id in ids {
        builder = builder.tag(tag(&["e", &id.to_hex()]));
    }
    builder
}

pub fn expiration_event(kind: u16, body: &str, expires_at: Timestamp) -> EventBuilder {
    EventBuilder::new(Kind::Custom(kind), body).tag(tag(&["expiration", &expires_at.to_string()]))
}

pub fn is_expired(event: &Event) -> bool {
    event
        .tags
        .iter()
        .find(|t| t.kind() == "expiration")
        .and_then(|t| t.content()?.parse::<u64>().ok())
        .is_some_and(|ts| ts <= Timestamp::now().as_secs())
}

pub fn longform_event(title: &str, body: &str, d_tag: &str, summary: Option<&str>) -> EventBuilder {
    let mut builder = EventBuilder::new(Kind::Custom(KIND_LONGFORM), body)
        .tag(tag(&["d", d_tag]))
        .tag(tag(&["title", title]));
    if let Some(summary) = summary {
        builder = builder.tag(tag(&["summary", summary]));
    }
    builder
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventCoordinate {
    pub kind: u16,
    pub pubkey: String,
    pub d_tag: String,
}

impl EventCoordinate {
    pub fn to_tag_value(&self) -> String {
        format!("{}:{}:{}", self.kind, self.pubkey, self.d_tag)
    }

    pub fn parse(value: &str) -> Option<Self> {
        let mut parts = value.splitn(3, ':');
        Some(Self {
            kind: parts.next()?.parse().ok()?,
            pubkey: parts.next()?.to_owned(),
            d_tag: parts.next()?.to_owned(),
        })
    }
}

pub fn app_data_event(d_tag: &str, value: &str) -> EventBuilder {
    EventBuilder::new(Kind::Custom(KIND_APP_DATA), value).tag(tag(&["d", d_tag]))
}

pub fn auth_event(relay: &str, challenge: &str) -> EventBuilder {
    EventBuilder::new(Kind::Custom(KIND_AUTH), "")
        .tag(tag(&["relay", relay]))
        .tag(tag(&["challenge", challenge]))
}

pub fn search_filter(query: &str) -> Filter {
    Filter::new().search(query)
}

pub fn bech32_decode(value: &str) -> Option<Nip19> {
    Nip19::from_bech32(value).ok()
}

pub fn bech32_encode(value: &Nip19) -> Option<String> {
    value.to_bech32().ok()
}

pub fn npub(pubkey: PublicKey) -> Option<String> {
    bech32_encode(&Nip19::Pubkey(pubkey))
}

pub fn nsec(secret: SecretKey) -> Option<String> {
    bech32_encode(&Nip19::Secret(secret))
}

pub fn note_id(id: EventId) -> Option<String> {
    bech32_encode(&Nip19::EventId(id))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RelaySpec {
    pub url: String,
    pub read: bool,
    pub write: bool,
}

pub fn relay_list_event(relays: &[RelaySpec]) -> EventBuilder {
    let mut builder = EventBuilder::new(Kind::RelayList, "");
    for relay in relays {
        let marker = match (relay.read, relay.write) {
            (true, false) => "read",
            (false, true) => "write",
            _ => "",
        };
        if marker.is_empty() {
            builder = builder.tag(tag(&["r", &relay.url]));
        } else {
            builder = builder.tag(tag(&["r", &relay.url, marker]));
        }
    }
    builder
}

pub fn parse_relay_list(event: &Event) -> Vec<RelaySpec> {
    event
        .tags
        .iter()
        .filter(|t| t.kind() == "r")
        .map(|t| {
            let marker = t.as_slice().get(2).map(String::as_str);
            RelaySpec {
                url: t.content().unwrap_or_default().to_owned(),
                read: marker != Some("write"),
                write: marker != Some("read"),
            }
        })
        .collect()
}

pub fn contact_list_event(
    contacts: &[(PublicKey, Option<String>, Option<String>)],
) -> EventBuilder {
    let mut builder = EventBuilder::new(Kind::ContactList, "");
    for (pubkey, relay, petname) in contacts {
        let mut values = vec!["p".to_owned(), pubkey.to_hex()];
        values.push(relay.clone().unwrap_or_default());
        values.push(petname.clone().unwrap_or_default());
        let refs: Vec<&str> = values.iter().map(String::as_str).collect();
        builder = builder.tag(tag(&refs));
    }
    builder
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListEntry {
    pub kind: u16,
    pub value: String,
}

pub fn simple_list_event(kind: u16, entries: &[String]) -> EventBuilder {
    let mut builder = EventBuilder::new(Kind::Custom(kind), "");
    for value in entries {
        builder = builder.tag(tag(&["p", value]));
    }
    builder
}

pub fn categorized_people_event(
    identifier: &str,
    people: &[PublicKey],
    encrypted: Option<&str>,
) -> EventBuilder {
    let content = encrypted.unwrap_or("").to_owned();
    let mut builder = EventBuilder::new(Kind::Custom(KIND_CATEGORIZED_PEOPLE), content)
        .tag(tag(&["d", identifier]));
    for person in people {
        builder = builder.tag(tag(&["p", &person.to_hex()]));
    }
    builder
}

pub fn badge_definition(
    name: &str,
    description: Option<&str>,
    image: Option<&str>,
) -> EventBuilder {
    let mut builder =
        EventBuilder::new(Kind::Custom(KIND_BADGE_DEFINITION), "").tag(tag(&["d", name]));
    if let Some(description) = description {
        builder = builder.tag(tag(&["description", description]));
    }
    if let Some(image) = image {
        builder = builder.tag(tag(&["image", image, "1x"]));
    }
    builder
}

pub fn badge_award(recipient: PublicKey, badge_id: &str) -> EventBuilder {
    EventBuilder::new(Kind::BadgeAward, "")
        .tag(tag(&["a", badge_id]))
        .tag(tag(&["p", &recipient.to_hex()]))
}

pub fn channel_create(name: &str, about: Option<&str>, picture: Option<&str>) -> EventBuilder {
    let mut metadata = json!({ "name": name });
    if let Some(about) = about {
        metadata["about"] = json!(about);
    }
    if let Some(picture) = picture {
        metadata["picture"] = json!(picture);
    }
    EventBuilder::new(Kind::ChannelCreation, metadata.to_string())
}

pub fn channel_message(channel: EventId, body: &str) -> EventBuilder {
    EventBuilder::new(Kind::ChannelMessage, body).tag(tag(&["e", &channel.to_hex()]))
}

pub fn group_join_event(group: &str, relay: &str) -> EventBuilder {
    EventBuilder::new(Kind::Custom(KIND_GROUP_JOIN), "")
        .tag(tag(&["h", group]))
        .tag(tag(&["relay", relay]))
}

pub fn group_metadata_event(group: &str, name: &str, relay: &str) -> EventBuilder {
    EventBuilder::new(Kind::Custom(KIND_GROUP_METADATA), "")
        .tag(tag(&["d", group]))
        .tag(tag(&["name", name]))
        .tag(tag(&["relay", relay]))
}

pub fn zap_request(
    recipient: PublicKey,
    amount_msats: u64,
    relays: &[String],
    event: Option<EventId>,
    comment: &str,
) -> EventBuilder {
    let mut builder = EventBuilder::new(Kind::Custom(KIND_ZAP_REQUEST), comment)
        .tag(tag(&["p", &recipient.to_hex()]))
        .tag(tag(&["amount", &amount_msats.to_string()]))
        .tag({
            let mut values = vec!["relays".to_owned()];
            values.extend(relays.iter().cloned());
            let refs: Vec<&str> = values.iter().map(String::as_str).collect();
            tag(&refs)
        });
    if let Some(event) = event {
        builder = builder.tag(tag(&["e", &event.to_hex()]));
    }
    builder
}

pub fn http_auth_event(url: &str, method: &str) -> EventBuilder {
    EventBuilder::new(Kind::Custom(KIND_HTTP_AUTH), "")
        .tag(tag(&["u", url]))
        .tag(tag(&["method", method]))
}

pub fn blossom_auth_event(file_hash: &str, size: Option<u64>) -> EventBuilder {
    let mut builder = EventBuilder::new(Kind::Custom(KIND_BLOSSOM_AUTH), "upload")
        .tag(tag(&["t", "upload"]))
        .tag(tag(&["x", file_hash]));
    if let Some(size) = size {
        builder = builder.tag(tag(&["size", &size.to_string()]));
    }
    builder
}

pub fn remote_signer_request(recipient: PublicKey, content: &str) -> EventBuilder {
    EventBuilder::new(Kind::Custom(KIND_REMOTE_SIGNER), content)
        .tag(tag(&["p", &recipient.to_hex()]))
}

pub fn nwc_request(wallet: PublicKey, content: &str) -> EventBuilder {
    EventBuilder::new(Kind::WalletConnectRequest, content).tag(tag(&["p", &wallet.to_hex()]))
}

pub fn push_subscription(event_id: &EventId, kinds: &[u16]) -> EventBuilder {
    let mut builder = EventBuilder::new(Kind::Custom(KIND_PUSH_SUBSCRIPTION), "")
        .tag(tag(&["e", &event_id.to_hex()]));
    for kind in kinds {
        builder = builder.tag(tag(&["kinds", &kind.to_string()]));
    }
    builder
}

pub fn call_signal(recipient: PublicKey, payload: &str) -> EventBuilder {
    EventBuilder::new(Kind::Custom(KIND_CALL_SIGNAL), payload).tag(tag(&["p", &recipient.to_hex()]))
}

pub fn secret_session_event(kind: u16, recipient: PublicKey, payload: &str) -> EventBuilder {
    EventBuilder::new(Kind::Custom(kind), payload).tag(tag(&["p", &recipient.to_hex()]))
}

pub fn mls_event(kind: u16, group: &str, payload: &str) -> EventBuilder {
    EventBuilder::new(Kind::Custom(kind), payload).tag(tag(&["h", group]))
}

pub fn nut_zap_event(recipient: PublicKey, token: &str) -> EventBuilder {
    EventBuilder::new(Kind::Custom(KIND_NUT_ZAP), token).tag(tag(&["p", &recipient.to_hex()]))
}

pub fn tag_values<'a>(event: &'a Event, name: &str) -> Vec<&'a str> {
    event
        .tags
        .iter()
        .filter(|t| t.kind() == name)
        .filter_map(|t| t.content())
        .collect()
}

pub fn first_tag<'a>(event: &'a Event, name: &str) -> Option<&'a str> {
    tag_values(event, name).into_iter().next()
}

pub fn event_metadata(event: &Event) -> HashMap<String, String> {
    event
        .tags
        .iter()
        .map(|t| {
            (
                t.kind().to_owned(),
                t.content().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nostr::key::{Keys, SecretKey};
    use std::str::FromStr;

    fn keys() -> Keys {
        Keys::new(
            SecretKey::from_str("6b911fd37cdf5c81d4c0adb1ab7fa822ed253ab0ad9aa18d77257c88b29b718e")
                .unwrap(),
        )
    }

    #[test]
    fn profile_metadata_round_trip() {
        let profile = ProfileMetadata {
            name: Some("alice".into()),
            nip05: Some("alice@example.com".into()),
            lud16: Some("alice@example.com".into()),
            ..Default::default()
        };
        let parsed = parse_metadata(&metadata_json(&profile));
        assert_eq!(parsed.name.as_deref(), Some("alice"));
        assert_eq!(parsed.nip05.as_deref(), Some("alice@example.com"));
    }

    #[test]
    fn nip05_parsing_and_url() {
        let id = parse_nip05("alice@example.com").unwrap();
        assert_eq!(id.name, "alice");
        assert_eq!(id.domain, "example.com");
        assert!(resolve_nip05_url(&id).ends_with("?name=alice"));
    }

    #[test]
    fn event_coordinate_round_trip() {
        let coord = EventCoordinate {
            kind: 30023,
            pubkey: "ab".repeat(32),
            d_tag: "post".into(),
        };
        assert_eq!(EventCoordinate::parse(&coord.to_tag_value()), Some(coord));
    }

    #[test]
    fn bech32_round_trip() {
        let keys = keys();
        let encoded = npub(keys.public_key()).unwrap();
        assert!(encoded.starts_with("npub1"));
        match bech32_decode(&encoded).unwrap() {
            Nip19::Pubkey(p) => assert_eq!(p, keys.public_key()),
            _ => panic!("wrong variant"),
        }
        let n = nsec(keys.secret_key().clone()).unwrap();
        assert!(n.starts_with("nsec1"));
    }

    #[test]
    fn relay_list_markers() {
        let relays = vec![
            RelaySpec {
                url: "wss://a".into(),
                read: true,
                write: false,
            },
            RelaySpec {
                url: "wss://b".into(),
                read: false,
                write: true,
            },
        ];
        let event = relay_list_event(&relays).finalize(&keys()).unwrap();
        let parsed = parse_relay_list(&event);
        assert_eq!(parsed.len(), 2);
        assert!(parsed[0].read && !parsed[0].write);
        assert!(parsed[1].write && !parsed[1].read);
    }

    #[test]
    fn thread_and_reaction_tags() {
        let keys = keys();
        let root = EventBuilder::new(Kind::TextNote, "root")
            .finalize(&keys)
            .unwrap();
        let reply = reply_event("hi", root.id, None, &[keys.public_key()])
            .finalize(&keys)
            .unwrap();
        assert_eq!(first_tag(&reply, "e"), Some(root.id.to_hex().as_str()));
        let reaction = reaction_event(root.id, keys.public_key(), "+", KIND_TEXT_NOTE)
            .finalize(&keys)
            .unwrap();
        assert_eq!(first_tag(&reaction, "k"), Some("1"));
    }

    #[test]
    fn expiration_expiry() {
        let past = Timestamp::from((Timestamp::now().as_secs() - 10) as u64);
        let event = expiration_event(KIND_TEXT_NOTE, "gone", past)
            .finalize(&keys())
            .unwrap();
        assert!(is_expired(&event));
    }
}

pub fn file_metadata_event_for(
    name: &str,
    mime: Option<&str>,
    sha256: Option<&str>,
) -> EventBuilder {
    let mut builder = EventBuilder::new(Kind::FileMetadata, name).tag(tag(&["name", name]));
    if let Some(mime) = mime {
        builder = builder.tag(tag(&["m", mime]));
    }
    if let Some(hash) = sha256 {
        builder = builder.tag(tag(&["sha256", hash]));
    }
    builder
}

pub fn channel_moderation_event(chat_id: &str, action: &str, user_id: &str) -> EventBuilder {
    let kind = match action {
        "add" => 9002,
        "remove" => 9003,
        "kick" => 9003,
        "ban" => 9001,
        _ => 9000,
    };
    EventBuilder::new(Kind::Custom(kind), action)
        .tag(tag(&["h", chat_id]))
        .tag(tag(&["p", user_id]))
}

pub fn space_membership_event(space_id: &str, chat_id: &str, add: bool) -> EventBuilder {
    EventBuilder::new(Kind::Custom(if add { 9002 } else { 9003 }), "")
        .tag(tag(&["h", space_id]))
        .tag(tag(&["p", chat_id]))
}

pub fn channel_invite_event(chat_id: &str, user_id: &str) -> EventBuilder {
    EventBuilder::new(Kind::Custom(9023), "")
        .tag(tag(&["h", chat_id]))
        .tag(tag(&["p", user_id]))
}

pub fn group_leave_event(group: &str) -> EventBuilder {
    EventBuilder::new(Kind::Custom(KIND_GROUP_LEAVE), "").tag(tag(&["h", group]))
}

#[cfg(test)]
mod review_tests {
    use super::*;
    use std::str::FromStr;

    fn keys() -> Keys {
        Keys::new(
            SecretKey::from_str("6b911fd37cdf5c81d4c0adb1ab7fa822ed253ab0ad9aa18d77257c88b29b718e")
                .unwrap(),
        )
    }

    #[test]
    fn zap_relays_are_separate_tag_elements() {
        let recipient = Keys::generate().public_key();
        let event = zap_request(
            recipient,
            1000,
            &["wss://a".into(), "wss://b".into()],
            None,
            "",
        )
        .finalize(&keys())
        .unwrap();
        let tag = event
            .tags
            .iter()
            .find(|t| t.kind() == "relays")
            .expect("relays tag");
        assert_eq!(tag.as_slice(), &["relays", "wss://a", "wss://b"]);
    }

    #[test]
    fn moderation_uses_nip29_kinds_and_group_tag() {
        let event = channel_moderation_event("group-id", "ban", "user-id")
            .finalize(&keys())
            .unwrap();
        assert_eq!(event.kind.as_u16(), 9001);
        assert_eq!(first_tag(&event, "h"), Some("group-id"));
        assert_eq!(first_tag(&event, "p"), Some("user-id"));
    }

    #[test]
    fn reaction_kind_is_preserved() {
        let target = Keys::generate().public_key();
        let event = reaction_event(
            EventId::from_hex(&"00".repeat(32)).unwrap(),
            target,
            "+",
            KIND_CHANNEL_MESSAGE,
        )
        .finalize(&keys())
        .unwrap();
        assert_eq!(
            first_tag(&event, "k"),
            Some(KIND_CHANNEL_MESSAGE.to_string().as_str())
        );
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListTag {
    People(String),
    Event(String),
    Coordinate(String),
    Group(String),
    Hashtag(String),
    Word(String),
}

impl ListTag {
    fn as_parts(&self) -> (&'static str, &str) {
        match self {
            Self::People(v) => ("p", v),
            Self::Event(v) => ("e", v),
            Self::Coordinate(v) => ("a", v),
            Self::Group(v) => ("h", v),
            Self::Hashtag(v) => ("t", v),
            Self::Word(v) => ("word", v),
        }
    }
}

pub fn categorized_list_event(kind: u16, identifier: &str, entries: &[ListTag]) -> EventBuilder {
    let mut builder = EventBuilder::new(Kind::Custom(kind), "").tag(tag(&["d", identifier]));
    for entry in entries {
        let (name, value) = entry.as_parts();
        builder = builder.tag(tag(&[name, value]));
    }
    builder
}

pub fn parse_categorized_list(event: &Event) -> Vec<ListTag> {
    event
        .tags
        .iter()
        .filter_map(|t| {
            let value = t.content()?.to_owned();
            Some(match t.kind() {
                "p" => ListTag::People(value),
                "e" => ListTag::Event(value),
                "a" => ListTag::Coordinate(value),
                "h" => ListTag::Group(value),
                "t" => ListTag::Hashtag(value),
                "word" => ListTag::Word(value),
                _ => return None,
            })
        })
        .collect()
}

pub fn encrypted_remote_signer_request(
    keys: &Keys,
    signer: PublicKey,
    request: &nostr::nips::nip46::NostrConnectRequest,
) -> Result<Event, nostr::error::Error> {
    let message = nostr::nips::nip46::NostrConnectMessage::request(request);
    let json = serde_json::to_string(&message).map_err(|e| nostr::error::Error::other(e))?;
    let content = nostr::nips::nip44::encrypt(
        keys.secret_key(),
        &signer,
        json,
        nostr::nips::nip44::Version::default(),
    )?;
    EventBuilder::new(Kind::Custom(KIND_REMOTE_SIGNER), content)
        .tag(tag(&["p", &signer.to_hex()]))
        .finalize(keys)
}

pub fn parse_remote_signer_event(
    keys: &Keys,
    event: &Event,
) -> Result<nostr::nips::nip46::NostrConnectMessage, nostr::error::Error> {
    let json = match nostr::nips::nip44::decrypt(keys.secret_key(), &event.pubkey, &event.content) {
        Ok(json) => json,
        Err(_) => nostr::nips::nip04::decrypt(keys.secret_key(), &event.pubkey, &event.content)?,
    };
    serde_json::from_str(&json).map_err(|e| nostr::error::Error::other(e))
}

pub fn client_auth_event(
    challenge: &str,
    relay: &str,
) -> Result<EventBuilder, nostr::error::Error> {
    let url = nostr::types::RelayUrl::parse(relay).map_err(|e| nostr::error::Error::other(e))?;
    Ok(nostr::nips::nip42::ClientAuthentication::new(challenge, url).into_event_builder())
}

pub fn auth_challenge(relay_message: &str) -> Option<String> {
    match nostr::message::RelayMessage::from_json(relay_message).ok()? {
        nostr::message::RelayMessage::Auth { challenge } => Some(challenge.into_owned()),
        _ => None,
    }
}

#[cfg(test)]
mod protocol_gap_tests {
    use super::*;
    use nostr::nips::nip46::{NostrConnectMethod, NostrConnectRequest};
    use std::str::FromStr;

    fn keys() -> Keys {
        Keys::new(
            SecretKey::from_str("6b911fd37cdf5c81d4c0adb1ab7fa822ed253ab0ad9aa18d77257c88b29b718e")
                .unwrap(),
        )
    }

    #[test]
    fn nip51_list_uses_kind_specific_tags() {
        let entries = vec![
            ListTag::People("aa".repeat(32)),
            ListTag::Event("bb".repeat(32)),
            ListTag::Coordinate("30023:cc:slug".into()),
            ListTag::Group("group".into()),
        ];
        let event = categorized_list_event(KIND_BOOKMARKS, "books", &entries)
            .finalize(&keys())
            .unwrap();
        let parsed = parse_categorized_list(&event);
        assert_eq!(parsed, entries);
    }

    #[test]
    fn nip46_request_is_encrypted_and_parses() {
        let signer = Keys::generate();
        let request = NostrConnectRequest::GetPublicKey;
        let event =
            encrypted_remote_signer_request(&keys(), signer.public_key(), &request).unwrap();
        assert_eq!(event.kind.as_u16(), KIND_REMOTE_SIGNER);
        assert_ne!(event.content, "get_public_key");
        let parsed = parse_remote_signer_event(&signer, &event).unwrap();
        match parsed {
            nostr::nips::nip46::NostrConnectMessage::Request { method, .. } => {
                assert_eq!(method, NostrConnectMethod::GetPublicKey);
            }
            _ => panic!("expected request"),
        }
    }

    #[test]
    fn nip42_auth_challenge_is_extracted() {
        let message = r#"["AUTH","challenge-abc"]"#;
        assert_eq!(auth_challenge(message).as_deref(), Some("challenge-abc"));
        assert!(auth_challenge(r#"["EOSE","sub"]"#).is_none());
    }
}
