use sages_protocol::ProtocolKind;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NotificationKey {
    pub account: String,
    pub protocol: ProtocolKind,
    pub room: String,
    pub thread: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationLink {
    pub account: Option<String>,
    pub protocol: Option<ProtocolKind>,
    pub room: String,
    pub event: Option<String>,
    pub thread: Option<String>,
}

pub fn protocol_for(account: &str) -> ProtocolKind {
    crate::accounts::load_accounts(&crate::store::base_store_dir())
        .accounts
        .iter()
        .find(|a| a.id == account)
        .map(|a| a.protocol.clone())
        .unwrap_or(ProtocolKind::Matrix)
}

pub fn account_label(account: &str) -> String {
    let accounts = crate::accounts::load_accounts(&crate::store::base_store_dir());
    accounts
        .accounts
        .iter()
        .find(|a| a.id == account)
        .map(|a| {
            a.user_id
                .split_once(':')
                .map(|(local, _)| local.trim_start_matches('@').to_owned())
                .unwrap_or_else(|| a.user_id.clone())
        })
        .unwrap_or_else(|| account.to_owned())
}

fn escape(value: &str) -> String {
    value.replace('%', "%25").replace('\u{1f}', "%1F")
}

fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch == '%' {
            let hex: String = chars.by_ref().take(2).collect();
            if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                out.push(byte as char);
                continue;
            }
            out.push('%');
            out.push_str(&hex);
        } else {
            out.push(ch);
        }
    }
    out
}

impl NotificationKey {
    pub fn new(
        account: impl Into<String>,
        protocol: ProtocolKind,
        room: impl Into<String>,
        thread: Option<String>,
    ) -> Self {
        Self {
            account: account.into(),
            protocol,
            room: room.into(),
            thread,
        }
    }

    pub fn tag(&self) -> String {
        let protocol =
            serde_json::to_string(&self.protocol).unwrap_or_else(|_| "\"Matrix\"".into());
        format!(
            "{}\u{1f}{}\u{1f}{}\u{1f}{}",
            protocol,
            escape(&self.account),
            escape(&self.room),
            self.thread.as_deref().map(escape).unwrap_or_default()
        )
    }

    pub fn parse_tag(tag: &str) -> Option<Self> {
        let parts: Vec<&str> = tag.split('\u{1f}').collect();
        if parts.len() != 4 {
            return None;
        }
        let protocol = serde_json::from_str::<ProtocolKind>(parts[0]).ok()?;
        let thread = unescape(parts[3]);
        Some(Self {
            protocol,
            account: unescape(parts[1]),
            room: unescape(parts[2]),
            thread: (!thread.is_empty()).then_some(thread),
        })
    }

    pub fn room_key(&self) -> Self {
        Self {
            thread: None,
            ..self.clone()
        }
    }

    pub fn group_key(&self) -> String {
        format!("org.mlm.sages.account.{}", escape(&self.account))
    }

    pub fn shortcut_id(&self) -> String {
        format!("conv_{}", self.tag())
    }

    pub fn request_code(&self) -> i32 {
        let mut hash: u32 = 2166136261;
        for byte in self.tag().bytes() {
            hash ^= byte as u32;
            hash = hash.wrapping_mul(16777619);
        }
        (hash as i32) & i32::MAX
    }

    pub fn link(&self, event: Option<&str>) -> String {
        let mut pairs = url::form_urlencoded::Serializer::new(String::new());
        pairs.append_pair("account", &self.account);
        pairs.append_pair(
            "protocol",
            &serde_json::to_string(&self.protocol).unwrap_or_else(|_| "\"Matrix\"".into()),
        );
        pairs.append_pair("id", &self.room);
        if let Some(event) = event.filter(|value| !value.is_empty()) {
            pairs.append_pair("event", event);
        }
        if let Some(thread) = &self.thread {
            pairs.append_pair("thread", thread);
        }
        format!("sages://room?{}", pairs.finish())
    }

    pub fn parse_link(raw: &str) -> Option<NotificationLink> {
        let url = url::Url::parse(raw).ok()?;
        if url.scheme() != "sages" || url.host_str() != Some("room") {
            return None;
        }
        let mut link = NotificationLink {
            account: None,
            protocol: None,
            room: String::new(),
            event: None,
            thread: None,
        };
        for (key, value) in url.query_pairs() {
            match key.as_ref() {
                "account" => link.account = Some(value.into_owned()),
                "protocol" => link.protocol = serde_json::from_str(value.as_ref()).ok(),
                "id" => link.room = value.into_owned(),
                "event" => link.event = Some(value.into_owned()),
                "thread" => link.thread = Some(value.into_owned()),
                _ => {}
            }
        }
        (!link.room.is_empty()).then_some(link)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinct_accounts_in_same_room_have_distinct_identities() {
        let a = NotificationKey::new(
            "acct_a",
            ProtocolKind::Matrix,
            "!room:example.org",
            Some("$root".to_owned()),
        );
        let b = NotificationKey::new(
            "acct_b",
            ProtocolKind::Matrix,
            "!room:example.org",
            Some("$root".to_owned()),
        );
        assert_ne!(a.tag(), b.tag());
        assert_ne!(a.request_code(), b.request_code());
        assert_ne!(a.shortcut_id(), b.shortcut_id());
        assert_ne!(a.group_key(), b.group_key());
        assert_ne!(a.link(Some("$event")), b.link(Some("$event")));
        assert_eq!(NotificationKey::parse_tag(&a.tag()), Some(a.clone()));
        let parsed = NotificationKey::parse_link(&a.link(Some("$event"))).unwrap();
        assert_eq!(parsed.account.as_deref(), Some("acct_a"));
        assert_eq!(parsed.room, "!room:example.org");
        assert_eq!(parsed.event.as_deref(), Some("$event"));
        assert_eq!(parsed.thread.as_deref(), Some("$root"));
        assert_eq!(a.protocol, ProtocolKind::Matrix);
    }

    #[test]
    fn special_characters_round_trip_in_tag() {
        let key = NotificationKey::new(
            "acct\u{1f}x",
            ProtocolKind::Other("custom\u{1f}proto".to_owned()),
            "#chan%1Fname",
            None,
        );
        assert_eq!(NotificationKey::parse_tag(&key.tag()), Some(key));
    }
}
