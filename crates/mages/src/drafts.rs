use std::collections::HashMap;

pub fn decode_room_drafts(raw: &str) -> HashMap<String, String> {
    if raw.trim().is_empty() {
        return HashMap::new();
    }
    match serde_json::from_str::<HashMap<String, String>>(raw) {
        Ok(map) => map
            .into_iter()
            .map(|(k, v)| (k, v.replace('\n', " ").trim().to_string()))
            .filter(|(_, v)| !v.is_empty())
            .collect(),
        Err(e) => {
            log::warn!("corrupt room_drafts_json, ignoring: {e}");
            HashMap::new()
        }
    }
}

pub fn encode_room_drafts(drafts: &HashMap<String, String>) -> String {
    serde_json::to_string(drafts).unwrap_or_else(|_| "{}".to_string())
}
