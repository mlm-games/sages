use std::collections::HashMap;

pub fn preview_room_drafts(map: &HashMap<String, String>) -> HashMap<String, String> {
    map.iter()
        .filter(|(k, _)| !k.starts_with("thread:"))
        .map(|(k, v)| (k.clone(), v.replace('\n', " ").trim().to_string()))
        .filter(|(_, v)| !v.is_empty())
        .collect()
}

pub fn decode_room_drafts(raw: &str) -> HashMap<String, String> {
    if raw.trim().is_empty() {
        return HashMap::new();
    }
    match serde_json::from_str::<HashMap<String, String>>(raw) {
        Ok(map) => preview_room_drafts(&map),
        Err(e) => {
            log::warn!("corrupt room_drafts_json, ignoring: {e}");
            HashMap::new()
        }
    }
}

pub fn encode_room_drafts(drafts: &HashMap<String, String>) -> String {
    serde_json::to_string(drafts).unwrap_or_else(|_| "{}".to_string())
}
