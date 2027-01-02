//! ISUPPORT (005) parsing, as used by Halloy for WHOX, bot modes, chat
//! history limits and bouncer file hosts.
//!
//! ISUPPORT tokens are advertised at registration and may be withdrawn later
//! with a `-TOKEN` prefix. We keep the last known value for each key.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

#[derive(Clone, Debug, Default)]
pub struct Isupport {
    tokens: Arc<RwLock<HashMap<String, Option<String>>>>,
}

impl Isupport {
    pub fn clear(&self) {
        self.tokens.write().expect("isupport").clear();
    }

    pub fn apply(&self, args: &[String]) {
        let mut tokens = self.tokens.write().expect("isupport");
        for arg in args {
            let (key, value) = arg
                .split_once('=')
                .map(|(key, value)| (key, Some(value.to_owned())))
                .unwrap_or((arg.as_str(), None));
            if let Some(key) = key.strip_prefix('-') {
                tokens.remove(&key.to_ascii_uppercase());
            } else {
                tokens.insert(key.to_ascii_uppercase(), value);
            }
        }
    }

    pub fn get(&self, key: &str) -> Option<String> {
        self.tokens
            .read()
            .expect("isupport")
            .get(&key.to_ascii_uppercase())
            .cloned()
            .flatten()
    }

    pub fn has(&self, key: &str) -> bool {
        self.tokens
            .read()
            .expect("isupport")
            .contains_key(&key.to_ascii_uppercase())
    }

    pub fn network(&self) -> Option<String> {
        self.get("NETWORK")
    }

    pub fn bot_mode_letter(&self) -> Option<char> {
        self.get("BOT").and_then(|value| value.chars().next())
    }

    pub fn chat_history_limit(&self) -> usize {
        self.get("CHATHISTORY")
            .and_then(|value| value.parse().ok())
            .unwrap_or(50)
    }

    pub fn supports_whox(&self) -> bool {
        self.has("WHOX")
    }

    pub fn file_host(&self) -> Option<String> {
        self.get("soju.im/FILEHOST")
            .or_else(|| self.get("FILEHOST"))
    }

    pub fn denied_client_tags(&self) -> Vec<String> {
        self.get("CLIENTTAGDENY")
            .map(|value| value.split(',').map(str::to_owned).collect())
            .unwrap_or_default()
    }

    pub fn vapid(&self) -> Option<String> {
        self.get("VAPID")
    }

    pub fn icon_url(&self) -> Option<String> {
        self.get("ICON").or_else(|| self.get("draft/ICON"))
    }

    pub fn monitor_limit(&self) -> Option<usize> {
        self.get("MONITOR")
            .filter(|value| !value.trim().is_empty())
            .and_then(|value| value.parse().ok())
    }

    pub fn accepts_history_timestamps(&self) -> bool {
        match self.get("MSGREFTYPES") {
            Some(value) => value
                .split(',')
                .any(|token| token.trim().eq_ignore_ascii_case("timestamp")),
            None => true,
        }
    }

    pub fn all(&self) -> Vec<(String, Option<String>)> {
        self.tokens
            .read()
            .expect("isupport")
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_halloy_relevant_tokens() {
        let support = Isupport::default();
        support.apply(&[
            "NETWORK=Libera.Chat".to_owned(),
            "CHATHISTORY=100".to_owned(),
            "BOT=B".to_owned(),
            "WHOX".to_owned(),
            "CLIENTTAGDENY=*,-+typing".to_owned(),
            "soju.im/FILEHOST=https://upload.example.org".to_owned(),
        ]);
        assert_eq!(support.network().as_deref(), Some("Libera.Chat"));
        assert_eq!(support.bot_mode_letter(), Some('B'));
        assert_eq!(support.chat_history_limit(), 100);
        assert!(support.supports_whox());
        assert_eq!(
            support.file_host().as_deref(),
            Some("https://upload.example.org")
        );
        assert_eq!(support.denied_client_tags(), vec!["*", "-+typing"]);
    }

    #[test]
    fn withdrawn_tokens_are_removed() {
        let support = Isupport::default();
        support.apply(&["WHOX".to_owned(), "BOT=B".to_owned()]);
        assert!(support.supports_whox());
        support.apply(&["-WHOX".to_owned()]);
        assert!(!support.supports_whox());
        assert_eq!(support.bot_mode_letter(), Some('B'));
    }
}
