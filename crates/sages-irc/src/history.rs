use sages_protocol::Message as NeutralMessage;

pub fn latest_command(target: &str, limit: usize) -> String {
    format!("CHATHISTORY LATEST {target} * {limit}")
}

pub fn before_command(target: &str, msgid: &str, limit: usize) -> String {
    format!("CHATHISTORY BEFORE {target} {msgid} {limit}")
}

pub fn after_command(target: &str, msgid: &str, limit: usize) -> String {
    format!("CHATHISTORY AFTER {target} {msgid} {limit}")
}

pub fn is_history_batch(kind: &str) -> bool {
    kind.eq_ignore_ascii_case("chathistory")
        || kind.eq_ignore_ascii_case("draft/chathistory")
        || kind.eq_ignore_ascii_case("znc.in/playback")
        || kind.eq_ignore_ascii_case("draft/event-playback")
}

pub fn msgid(id: &str) -> Option<&str> {
    id.strip_prefix("irc:").filter(|id| !id.is_empty())
}

pub fn server_msgid(message: &NeutralMessage) -> Option<&str> {
    msgid(&message.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chathistory_commands_use_msgid_cursors() {
        assert_eq!(
            latest_command("#mages", 50),
            "CHATHISTORY LATEST #mages * 50"
        );
        assert_eq!(
            before_command("#mages", "abc", 25),
            "CHATHISTORY BEFORE #mages abc 25"
        );
        assert_eq!(
            after_command("#mages", "abc", 25),
            "CHATHISTORY AFTER #mages abc 25"
        );
        assert!(is_history_batch("chathistory"));
        assert!(is_history_batch("DRAFT/CHATHISTORY"));
        assert!(!is_history_batch("draft/multiline"));
    }
}
