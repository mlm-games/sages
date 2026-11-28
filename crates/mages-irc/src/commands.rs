//! HexDroid-style slash commands mapped onto IRC wire commands.
//!
//! Commands are parsed before they ever reach the network so the UI can show
//! an error locally instead of waiting for a server response.

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IrcCommand {
    Privmsg {
        target: String,
        body: String,
    },
    Action {
        target: String,
        body: String,
    },
    Notice {
        target: String,
        body: String,
    },
    Join {
        channel: String,
        key: Option<String>,
    },
    Part {
        channel: String,
        reason: Option<String>,
    },
    Quit(Option<String>),
    Nick(String),
    Topic {
        channel: String,
        topic: Option<String>,
    },
    Invite {
        channel: String,
        nick: String,
    },
    Kick {
        channel: String,
        nick: String,
        reason: Option<String>,
    },
    Mode {
        target: String,
        mode: String,
    },
    Whois(String),
    Away(Option<String>),
    Raw(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub message: String,
}

impl ParseError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

fn split_args(input: &str) -> Vec<&str> {
    input.split_whitespace().collect()
}

fn target_and_body(input: &str) -> Option<(String, String)> {
    let trimmed = input.trim_start();
    let end = trimmed.find(char::is_whitespace)?;
    let target = trimmed[..end].to_owned();
    let body = trimmed[end..].trim().to_owned();
    if target.is_empty() || body.is_empty() {
        return None;
    }
    Some((target, body))
}

/// Parse a line typed by the user. Anything not starting with `/` is treated
/// as a message to the active chat.
pub fn parse(input: &str, active: &str) -> Result<IrcCommand, ParseError> {
    let trimmed = input.trim();
    if !trimmed.starts_with('/') {
        return Ok(IrcCommand::Privmsg {
            target: active.to_owned(),
            body: trimmed.to_owned(),
        });
    }
    let mut parts = trimmed.strip_prefix('/').unwrap_or(trimmed).splitn(2, ' ');
    let name = parts.next().unwrap_or("").to_ascii_uppercase();
    let rest = parts.next().unwrap_or("").trim();
    match name.as_str() {
        "ME" => {
            if active.is_empty() || rest.is_empty() {
                return Err(ParseError::new("/me needs a message"));
            }
            Ok(IrcCommand::Action {
                target: active.to_owned(),
                body: rest.to_owned(),
            })
        }
        "MSG" | "QUERY" => {
            let (target, body) = target_and_body(rest)
                .ok_or_else(|| ParseError::new("/msg needs a target and a message"))?;
            Ok(IrcCommand::Privmsg { target, body })
        }
        "NOTICE" => {
            let (target, body) = target_and_body(rest)
                .ok_or_else(|| ParseError::new("/notice needs a target and a message"))?;
            Ok(IrcCommand::Notice { target, body })
        }
        "JOIN" | "J" => {
            let args = split_args(rest);
            let channel = args
                .first()
                .ok_or_else(|| ParseError::new("/join needs a channel"))?
                .to_string();
            Ok(IrcCommand::Join {
                channel,
                key: args.get(1).map(|key| (*key).to_owned()),
            })
        }
        "PART" | "LEAVE" => Ok(IrcCommand::Part {
            channel: split_args(rest)
                .first()
                .copied()
                .unwrap_or(active)
                .to_owned(),
            reason: split_args(rest).get(1).map(|reason| (*reason).to_owned()),
        }),
        "QUIT" => Ok(IrcCommand::Quit(
            (!rest.is_empty()).then(|| rest.to_owned()),
        )),
        "NICK" => {
            let args = split_args(rest);
            let nick = args
                .first()
                .ok_or_else(|| ParseError::new("/nick needs a nickname"))?;
            Ok(IrcCommand::Nick((*nick).to_owned()))
        }
        "TOPIC" => {
            let args = split_args(rest);
            let channel = args.first().copied().unwrap_or(active).to_owned();
            let topic = args.get(1..).map(|parts| parts.join(" "));
            Ok(IrcCommand::Topic {
                channel,
                topic: topic.filter(|topic| !topic.is_empty()),
            })
        }
        "INVITE" => {
            let args = split_args(rest);
            if args.len() < 2 {
                return Err(ParseError::new("/invite needs a channel and a nick"));
            }
            Ok(IrcCommand::Invite {
                channel: args[0].to_owned(),
                nick: args[1].to_owned(),
            })
        }
        "KICK" => {
            let args = split_args(rest);
            if args.len() < 2 {
                return Err(ParseError::new("/kick needs a channel and a nick"));
            }
            Ok(IrcCommand::Kick {
                channel: args[0].to_owned(),
                nick: args[1].to_owned(),
                reason: args.get(2..).map(|parts| parts.join(" ")),
            })
        }
        "MODE" => {
            let args = split_args(rest);
            if args.len() < 2 {
                return Err(ParseError::new("/mode needs a target and modes"));
            }
            Ok(IrcCommand::Mode {
                target: args[0].to_owned(),
                mode: args[1..].join(" "),
            })
        }
        "WHOIS" => {
            let args = split_args(rest);
            let nick = args
                .first()
                .ok_or_else(|| ParseError::new("/whois needs a nick"))?;
            Ok(IrcCommand::Whois((*nick).to_owned()))
        }
        "AWAY" => Ok(IrcCommand::Away(
            (!rest.is_empty()).then(|| rest.to_owned()),
        )),
        "RAW" => Ok(IrcCommand::Raw(rest.to_owned())),
        other => Err(ParseError::new(format!("unknown command /{other}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_goes_to_the_active_chat() {
        assert_eq!(
            parse("hello world", "#mages").unwrap(),
            IrcCommand::Privmsg {
                target: "#mages".to_owned(),
                body: "hello world".to_owned(),
            }
        );
    }

    #[test]
    fn slash_commands_map_to_irc() {
        assert_eq!(
            parse("/me waves", "#mages").unwrap(),
            IrcCommand::Action {
                target: "#mages".to_owned(),
                body: "waves".to_owned()
            }
        );
        assert_eq!(
            parse("/join #rust", "").unwrap(),
            IrcCommand::Join {
                channel: "#rust".to_owned(),
                key: None
            }
        );
        assert_eq!(
            parse("/msg alice hi there", "#mages").unwrap(),
            IrcCommand::Privmsg {
                target: "alice".to_owned(),
                body: "hi there".to_owned()
            }
        );
    }

    #[test]
    fn bad_commands_fail_locally() {
        assert!(parse("/join", "#mages").is_err());
        assert!(parse("/whois", "#mages").is_err());
        assert!(parse("/nope", "#mages").is_err());
    }
}
