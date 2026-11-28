//! WHOX (ISUPPORT `WHOX`) reply parsing.
//!
//! `WHO <target> %tuhsnfar,<want>` replies with numeric 354, which `irc-proto`
//! exposes as a raw command. The field layout is fixed by the format string we
//! send, so parsing stays a pure function that can be tested offline.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WhoEntry {
    pub nick: String,
    pub ident: String,
    pub host: String,
    pub account: Option<String>,
    pub away: bool,
    pub bot: bool,
    pub oper: bool,
}

/// Parse `354 <client> <target> <ident> <host> <nick> <flags> <account>`.
/// Some servers omit the trailing account; unknown flags are ignored.
pub fn parse(args: &[String], bot_letter: Option<char>) -> Option<WhoEntry> {
    if args.len() < 6 {
        return None;
    }
    let ident = args[2].clone();
    let host = args[3].clone();
    let nick = args[4].clone();
    if nick.is_empty() || nick == "0" {
        return None;
    }
    let flags = &args[5];
    let account = args
        .get(6)
        .filter(|account| account.as_str() != "0" && !account.is_empty())
        .cloned();
    Some(WhoEntry {
        nick,
        ident,
        host,
        account,
        away: flags.contains('G'),
        bot: flags.contains('B')
            || bot_letter
                .map(|letter| flags.contains(letter))
                .unwrap_or(false),
        oper: flags.contains('*'),
    })
}

pub fn command(target: &str) -> String {
    format!("WHO {target} %tuhsnfar,42")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn parses_a_whox_reply() {
        let entry = parse(
            &args(&[
                "mages",
                "#mages",
                "alice",
                "example.org",
                "alice",
                "H@",
                "alice",
            ]),
            Some('B'),
        )
        .unwrap();
        assert_eq!(entry.nick, "alice");
        assert_eq!(entry.ident, "alice");
        assert_eq!(entry.host, "example.org");
        assert_eq!(entry.account.as_deref(), Some("alice"));
        assert!(!entry.away && !entry.bot && !entry.oper);
    }

    #[test]
    fn recognises_away_bot_and_oper_flags() {
        let entry = parse(
            &args(&["mages", "#mages", "bot", "host", "bot", "GB*", "0"]),
            Some('B'),
        )
        .unwrap();
        assert!(entry.away);
        assert!(entry.bot);
        assert!(entry.oper);
        assert!(entry.account.is_none());
    }

    #[test]
    fn rejects_short_or_empty_replies() {
        assert!(parse(&args(&["mages", "#mages"]), None).is_none());
        assert!(parse(&args(&["mages", "#mages", "u", "h", "0", "H"]), None).is_none());
    }

    #[test]
    fn command_matches_the_documented_format() {
        assert_eq!(command("#mages"), "WHO #mages %tuhsnfar,42");
    }
}
