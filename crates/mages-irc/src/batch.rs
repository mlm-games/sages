//! IRCv3 `draft/multiline` BATCH wire helpers.
//!
//! A multiline message is one BATCH containing one PRIVMSG per line. The
//! receiver joins lines with a newline unless the `draft/multiline-concat`
//! client tag was used.

use irc::proto::{BatchSubCommand, Command};

pub fn start_command(id: &str, target: &str) -> Command {
    Command::BATCH(
        format!("+{id}"),
        Some(BatchSubCommand::CUSTOM("draft/multiline".to_owned())),
        Some(vec![target.to_owned()]),
    )
}

pub fn end_command(id: &str) -> Command {
    Command::BATCH(format!("-{id}"), None, None)
}

pub fn join(lines: &[String], concat: bool) -> String {
    if concat {
        lines.join("")
    } else {
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_and_end_commands_are_symmetric() {
        let start = start_command("abc", "#mages");
        assert_eq!(
            start,
            Command::BATCH(
                "+abc".to_owned(),
                Some(BatchSubCommand::CUSTOM("draft/multiline".to_owned())),
                Some(vec!["#mages".to_owned()])
            )
        );
        assert_eq!(
            end_command("abc"),
            Command::BATCH("-abc".to_owned(), None, None)
        );
    }

    #[test]
    fn lines_join_with_newline_unless_concat() {
        let lines = vec!["one".to_owned(), "two".to_owned()];
        assert_eq!(join(&lines, false), "one\ntwo");
        assert_eq!(join(&lines, true), "onetwo");
    }
}
