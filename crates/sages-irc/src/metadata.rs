//! IRCv3 `draft/metadata-2` value storage.
//!
//! Metadata is delivered as `METADATA <target> LIST|SYNC <key> :<value>` lines
//! (or as a batch). We keep the last value per target/key and expose it to the
//! neutral `Profile` so display names, avatars and statuses from Halloy's
//! metadata keys are visible in Sages.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

pub const SUBSCRIBED_KEYS: &[&str] = &[
    "display-name",
    "avatar",
    "color",
    "status",
    "pronouns",
    "homepage",
    "bio",
    "soju.im/muted",
];

#[derive(Clone, Debug, Default)]
pub struct MetadataStore {
    values: Arc<RwLock<HashMap<String, HashMap<String, String>>>>,
}

impl MetadataStore {
    pub fn set(&self, target: &str, key: &str, value: String) {
        self.values
            .write()
            .expect("metadata")
            .entry(target.to_owned())
            .or_default()
            .insert(key.to_owned(), value);
    }

    pub fn remove(&self, target: &str, key: &str) {
        if let Some(entry) = self.values.write().expect("metadata").get_mut(target) {
            entry.remove(key);
        }
    }

    pub fn get(&self, target: &str, key: &str) -> Option<String> {
        self.values
            .read()
            .expect("metadata")
            .get(target)
            .and_then(|entry| entry.get(key))
            .cloned()
    }

    pub fn subscribe_command(&self) -> String {
        format!("METADATA * SUB {}", SUBSCRIBED_KEYS.join(" "))
    }

    /// Apply `METADATA <target> LIST|SYNC <key> :<value>` arguments.
    /// Returns the number of values applied.
    pub fn apply(&self, args: &[String]) -> usize {
        if args.len() < 4 {
            return 0;
        }
        let target = &args[0];
        let verb = args[1].to_ascii_uppercase();
        if verb != "LIST" && verb != "SYNC" && verb != "GET" {
            return 0;
        }
        let mut applied = 0;
        for pair in args[2..].chunks(2) {
            if pair.len() < 2 {
                break;
            }
            if pair[1].is_empty() {
                self.remove(target, &pair[0]);
            } else {
                self.set(target, &pair[0], pair[1].clone());
                applied += 1;
            }
        }
        applied
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn applies_list_values() {
        let store = MetadataStore::default();
        let applied = store.apply(&args(&[
            "alice",
            "LIST",
            "display-name",
            "Alice",
            "color",
            "#ff0000",
        ]));
        assert_eq!(applied, 2);
        assert_eq!(store.get("alice", "display-name").as_deref(), Some("Alice"));
        assert_eq!(store.get("alice", "color").as_deref(), Some("#ff0000"));
    }

    #[test]
    fn empty_value_removes_a_key() {
        let store = MetadataStore::default();
        store.set("alice", "status", "away".to_owned());
        store.apply(&args(&["alice", "SYNC", "status", ""]));
        assert!(store.get("alice", "status").is_none());
    }

    #[test]
    fn ignores_unrelated_verbs_and_short_lines() {
        let store = MetadataStore::default();
        assert_eq!(store.apply(&args(&["alice", "SUB"])), 0);
        assert_eq!(store.apply(&args(&["alice", "GET", "display-name"])), 0);
    }

    #[test]
    fn subscribe_command_lists_the_supported_keys() {
        let store = MetadataStore::default();
        let command = store.subscribe_command();
        assert!(command.starts_with("METADATA * SUB "));
        assert!(command.contains("display-name"));
        assert!(command.contains("soju.im/muted"));
    }
}
