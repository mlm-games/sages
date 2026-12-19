//! IRCv3 capability negotiation, matching HexDroid's authoritative source list.
//!
//! Names come from HexDroid's `buildCapReqList()` (v1.7.9), not its shortened
//! marketing page. `sts`, `account-extban`, `WHOX` and `network-icon` are
//! ISUPPORT tokens rather than capabilities and are deliberately absent.
//! Negotiated caps are recorded so tag handling can be gated on them.

use std::collections::HashSet;
use std::sync::{Arc, RwLock};

use irc::client::prelude::{Capability, Client, NegotiationVersion};

/// Capabilities HexDroid requests by default. Draft aliases are kept next to
/// their graduated names so both old and new servers are handled.
pub const HEXDROID_CAPS: &[&str] = &[
    "message-tags",
    "server-time",
    "echo-message",
    "labeled-response",
    "batch",
    "utf8only",
    "message-ids",
    "standard-replies",
    "draft/standard-replies",
    "draft/extended-isupport",
    "draft/multiline",
    "multiline",
    "draft/chathistory",
    "chathistory",
    "draft/event-playback",
    "draft/read-marker",
    "soju.im/read",
    "account-notify",
    "away-notify",
    "chghost",
    "extended-join",
    "multi-prefix",
    "userhost-in-names",
    "invite-notify",
    "setname",
    "pre-away",
    "draft/pre-away",
    "monitor",
    "extended-monitor",
    "draft/extended-monitor",
    "account-tag",
    "sasl",
    "draft/channel-rename",
    "draft/no-implicit-names",
    "no-implicit-names",
    "soju.im/no-implicit-names",
    "draft/metadata-2",
    "draft/account-registration",
    "draft/message-reactions",
    "draft/message-redaction",
    "message-redaction",
    "draft/webpush",
    "soju.im/webpush",
    "znc.in/server-time-iso",
    "znc.in/playback",
    "soju.im/bouncer-networks",
    "soju.im/bouncer-networks-notify",
    "soju.im/search",
];

/// Capabilities that gate a client tag or wire feature rather than being
/// negotiated themselves.
pub const CLIENT_TAGS: &[&str] = &[
    "+typing",
    "+replies",
    "+draft/reply",
    "+reply",
    "+draft/react",
    "+draft/unreact",
    "+draft/react-removed",
    "+hexdroid.org/read",
    "+draft/channel-context",
];

#[derive(Clone, Default)]
pub struct NegotiatedCaps {
    enabled: Arc<RwLock<HashSet<String>>>,
    denied_tags: Arc<RwLock<HashSet<String>>>,
}

impl NegotiatedCaps {
    pub fn has(&self, cap: &str) -> bool {
        let cap = cap.split('=').next().unwrap_or(cap);
        self.enabled.read().expect("caps").contains(cap)
    }

    pub fn set(&self, caps: impl IntoIterator<Item = String>) {
        self.enabled.write().expect("caps").extend(caps);
    }

    pub fn remove(&self, caps: impl IntoIterator<Item = String>) {
        let mut enabled = self.enabled.write().expect("caps");
        for cap in caps {
            enabled.remove(&cap);
        }
    }

    pub fn clear(&self) {
        self.enabled.write().expect("caps").clear();
        self.denied_tags.write().expect("caps").clear();
    }

    pub fn all(&self) -> Vec<String> {
        self.enabled.read().expect("caps").iter().cloned().collect()
    }

    pub fn set_denied_tags(&self, tags: impl IntoIterator<Item = String>) {
        *self.denied_tags.write().expect("caps") = tags.into_iter().collect();
    }

    pub fn tag_allowed(&self, tag: &str) -> bool {
        let denied = self.denied_tags.read().expect("caps");
        if denied.contains("*") {
            return denied.contains(&format!("-{tag}"));
        }
        !denied.contains(tag)
    }

    pub fn supports_typing(&self) -> bool {
        self.has("message-tags") && self.tag_allowed("+typing")
    }

    pub fn supports_replies(&self) -> bool {
        self.has("message-tags") && self.tag_allowed("+reply")
    }

    pub fn supports_reactions(&self) -> bool {
        self.has("draft/message-reactions") && self.tag_allowed("+draft/react")
    }

    pub fn supports_server_time(&self) -> bool {
        self.has("server-time")
    }

    pub fn supports_chathistory(&self) -> bool {
        self.has("chathistory") || self.has("draft/chathistory")
    }

    pub fn supports_read_marker(&self) -> bool {
        self.has("draft/read-marker") || self.has("soju.im/read")
    }

    pub fn supports_sasl(&self) -> bool {
        self.has("sasl")
    }
}

/// Ask the server for the intersection of HexDroid's set and what the server
/// advertised. `CAP LS 302` must have been sent first.
/// The capabilities this client wants that the server offered.
pub fn wanted(available: &[String]) -> Vec<&'static str> {
    HEXDROID_CAPS
        .iter()
        .copied()
        .filter(|cap| {
            available
                .iter()
                .any(|offered| cap_name(offered).eq_ignore_ascii_case(cap))
        })
        .collect()
}

pub async fn request(client: &Client, available: &[String]) -> Result<usize, String> {
    let wanted: Vec<Capability> = HEXDROID_CAPS
        .iter()
        .filter(|cap| {
            available
                .iter()
                .any(|offered| cap_name(offered).eq_ignore_ascii_case(cap))
        })
        .map(|cap| Capability::Custom(cap))
        .collect();
    // HexDroid chunks CAP REQ at 400 chars. The irc crate sends one line, so
    // split into batches that fit.
    let chunks = wanted.chunks(12).count();
    for chunk in wanted.chunks(12) {
        client
            .send_cap_req(chunk)
            .map_err(|error| error.to_string())?;
    }
    Ok(chunks)
}

pub fn begin(client: &Client) -> Result<(), String> {
    client
        .send_cap_ls(NegotiationVersion::V302)
        .map_err(|error| error.to_string())
}

fn cap_name(value: &str) -> &str {
    let name = value.split('=').next().unwrap_or(value);
    name.trim_start_matches('-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hexdroid_caps_cover_the_source_list() {
        for required in [
            "message-tags",
            "server-time",
            "echo-message",
            "labeled-response",
            "batch",
            "draft/chathistory",
            "draft/message-reactions",
            "draft/message-redaction",
            "draft/read-marker",
            "monitor",
            "sasl",
            "draft/metadata-2",
        ] {
            assert!(HEXDROID_CAPS.contains(&required), "missing {required}");
        }
        for excluded in ["sts", "account-extban", "2WHOX", "network-icon"] {
            assert!(
                !HEXDROID_CAPS.contains(&excluded),
                "{excluded} is an ISUPPORT token, not a CAP"
            );
        }
    }

    #[test]
    fn negotiated_caps_track_capabilities_and_denied_tags() {
        let caps = NegotiatedCaps::default();
        assert!(!caps.supports_typing());
        caps.set(["message-tags".to_owned(), "+typing".to_owned()]);
        assert!(caps.supports_typing());
        assert!(caps.supports_replies());
        assert!(!caps.supports_read_marker());
        caps.set_denied_tags(["+typing".to_owned(), "+reply".to_owned()]);
        assert!(!caps.supports_typing());
        assert!(!caps.supports_replies());
        caps.set_denied_tags(["*".to_owned(), "-+typing".to_owned()]);
        assert!(caps.tag_allowed("+typing"));
        assert!(!caps.tag_allowed("+reply"));
        caps.remove(["+typing".to_owned()]);
        assert!(!caps.has("+typing"));
    }
}
