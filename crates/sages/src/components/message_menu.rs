pub const DEFAULT_QUICK_REACTIONS: [&str; 8] = ["👍", "❤️", "😂", "😮", "😢", "🎉", "🔥", "💀"];

pub fn parse_quick_reactions(encoded: &str) -> Vec<String> {
    let trimmed = encoded.trim();
    let defaults = || {
        DEFAULT_QUICK_REACTIONS
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
    };
    if trimmed.is_empty() {
        return defaults();
    }
    let parts: Vec<String> = if trimmed.starts_with('[') {
        serde_json::from_str::<Vec<String>>(trimmed)
            .map(|v| v.into_iter().map(|s| s.trim().to_string()).collect())
            .unwrap_or_else(|_| {
                trimmed
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .split(',')
                    .map(|s| s.trim().trim_matches('"').to_string())
                    .collect()
            })
    } else {
        trimmed.split(',').map(|s| s.trim().to_string()).collect()
    };
    let mut out: Vec<String> = Vec::with_capacity(parts.len());
    for part in parts {
        if !part.is_empty() && !out.iter().any(|p| p == &part) {
            out.push(part);
        }
    }
    if out.is_empty() { defaults() } else { out }
}

pub const MENU_ORDER: [&str; 11] = [
    "Reply",
    "ReplyInThread",
    "Edit",
    "Copy",
    "Forward",
    "Share",
    "Pin",
    "Bookmark",
    "MarkRead",
    "Select",
    "Info",
];

pub fn parse_message_menu_order(raw: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::with_capacity(MENU_ORDER.len());
    for name in raw.split(',') {
        let name = name.trim();
        if let Some(action) = MENU_ORDER.iter().find(|m| **m == name) {
            if !out.iter().any(|m| m == action) {
                out.push(action);
            }
        }
    }
    for action in MENU_ORDER {
        if !out.iter().any(|m| m == &action) {
            out.push(action);
        }
    }
    out
}

pub fn encode_message_menu_order(order: &[&str]) -> String {
    order.join(",")
}

pub fn action_label_key(action: &str) -> String {
    match action {
        "Reply" => "reply_action",
        "ReplyInThread" => "reply_in_thread",
        "Edit" => "edit",
        "Copy" => "copy",
        "Forward" => "forward",
        "Share" => {
            if cfg!(target_family = "wasm") {
                "download"
            } else {
                "share"
            }
        }
        "Pin" => "pin",
        "Bookmark" => "bookmark",
        "MarkRead" => "mark_as_read_here",
        "Select" => "select",
        "Info" => "message_info",
        _ => "reply_action",
    }
    .to_string()
}

pub fn action_icon(action: &str) -> repose_material::Symbol {
    use crate::symbols::Symbols;
    match action {
        "Reply" => Symbols::reply,
        "ReplyInThread" => Symbols::gesture,
        "Edit" => Symbols::edit,
        "Copy" => Symbols::content_copy,
        "Forward" => Symbols::forward,
        "Share" => {
            if cfg!(target_family = "wasm") {
                Symbols::download
            } else {
                Symbols::share
            }
        }
        "Pin" => Symbols::push_pin,
        "Bookmark" => Symbols::bookmark,
        "MarkRead" => Symbols::done,
        "Select" => Symbols::deselect,
        "Info" => Symbols::info,
        _ => Symbols::reply,
    }
}
