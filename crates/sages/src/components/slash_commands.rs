use sages_core::MessageSendType;

use crate::app::show_snackbar;
use crate::components::message_sheets::RoomMemberTarget;
use crate::store::{Command, Route, Store};

pub struct SlashSuggestion {
    pub command: &'static str,
    pub usage: &'static str,
    pub description: &'static str,
}

struct Spec {
    aliases: &'static [&'static str],
    usage: &'static str,
    description: &'static str,
    thread_supported: bool,
    dev_only: bool,
}

const SPECS: &[Spec] = &[
    Spec {
        aliases: &["/me"],
        usage: "/me <message>",
        description: "Send an emote message",
        thread_supported: true,
        dev_only: false,
    },
    Spec {
        aliases: &["/plain"],
        usage: "/plain <message>",
        description: "Send plain text",
        thread_supported: true,
        dev_only: false,
    },
    Spec {
        aliases: &["/shrug"],
        usage: "/shrug [message]",
        description: "Prefix with shrug",
        thread_supported: true,
        dev_only: false,
    },
    Spec {
        aliases: &["/lenny"],
        usage: "/lenny [message]",
        description: "Prefix with lenny face",
        thread_supported: true,
        dev_only: false,
    },
    Spec {
        aliases: &["/tableflip"],
        usage: "/tableflip [message]",
        description: "Prefix with table flip",
        thread_supported: true,
        dev_only: false,
    },
    Spec {
        aliases: &["/unflip"],
        usage: "/unflip [message]",
        description: "Prefix with table unflip",
        thread_supported: true,
        dev_only: false,
    },
    Spec {
        aliases: &["/ban"],
        usage: "/ban <@user:server> [reason]",
        description: "Ban a user",
        thread_supported: false,
        dev_only: false,
    },
    Spec {
        aliases: &["/unban"],
        usage: "/unban <@user:server> [reason]",
        description: "Unban a user",
        thread_supported: false,
        dev_only: false,
    },
    Spec {
        aliases: &["/kick", "/remove"],
        usage: "/kick <@user:server> [reason]",
        description: "Kick a user",
        thread_supported: false,
        dev_only: false,
    },
    Spec {
        aliases: &["/invite"],
        usage: "/invite <@user:server>",
        description: "Invite a user",
        thread_supported: false,
        dev_only: false,
    },
    Spec {
        aliases: &["/ignore"],
        usage: "/ignore <@user:server>",
        description: "Ignore a user",
        thread_supported: false,
        dev_only: false,
    },
    Spec {
        aliases: &["/unignore"],
        usage: "/unignore <@user:server>",
        description: "Unignore a user",
        thread_supported: false,
        dev_only: false,
    },
    Spec {
        aliases: &["/roomname"],
        usage: "/roomname <name>",
        description: "Set room name",
        thread_supported: false,
        dev_only: false,
    },
    Spec {
        aliases: &["/topic"],
        usage: "/topic <topic>",
        description: "Set room topic",
        thread_supported: false,
        dev_only: false,
    },
    Spec {
        aliases: &["/nick"],
        usage: "/nick <display-name>",
        description: "Set your display name",
        thread_supported: true,
        dev_only: false,
    },
    Spec {
        aliases: &["/myroomnick", "/roomnick"],
        usage: "/myroomnick <display-name>",
        description: "Set your display name in this room",
        thread_supported: false,
        dev_only: false,
    },
    Spec {
        aliases: &["/whois"],
        usage: "/whois <@user:server>",
        description: "Show user information",
        thread_supported: true,
        dev_only: false,
    },
    Spec {
        aliases: &["/rainbow"],
        usage: "/rainbow <message>",
        description: "Send a rainbow message",
        thread_supported: true,
        dev_only: false,
    },
    Spec {
        aliases: &["/rainbowme"],
        usage: "/rainbowme <message>",
        description: "Send a rainbow emote",
        thread_supported: true,
        dev_only: false,
    },
    Spec {
        aliases: &["/spoiler"],
        usage: "/spoiler <message>",
        description: "Send a spoiler message",
        thread_supported: true,
        dev_only: false,
    },
    Spec {
        aliases: &["/later"],
        usage: "/later <minutes> <message>",
        description: "Schedule a message to send later",
        thread_supported: false,
        dev_only: false,
    },
    Spec {
        aliases: &["/latercancel"],
        usage: "/latercancel <delay-id>",
        description: "Cancel a scheduled message",
        thread_supported: false,
        dev_only: false,
    },
    Spec {
        aliases: &["/join", "/j", "/goto"],
        usage: "/join <#alias:server|!id:server>",
        description: "Join a room",
        thread_supported: false,
        dev_only: false,
    },
    Spec {
        aliases: &["/leave", "/part"],
        usage: "/leave",
        description: "Leave current room",
        thread_supported: false,
        dev_only: false,
    },
    Spec {
        aliases: &["/devtools"],
        usage: "/devtools",
        description: "Open developer settings",
        thread_supported: true,
        dev_only: true,
    },
    Spec {
        aliases: &["/crash"],
        usage: "/crash",
        description: "Crash the application",
        thread_supported: true,
        dev_only: true,
    },
    Spec {
        aliases: &["/roomavatar"],
        usage: "/roomavatar <mxc-url>",
        description: "Set the room avatar",
        thread_supported: false,
        dev_only: true,
    },
    Spec {
        aliases: &["/myavatar"],
        usage: "/myavatar <mxc-url>",
        description: "Set your avatar",
        thread_supported: true,
        dev_only: true,
    },
    Spec {
        aliases: &["/myroomavatar"],
        usage: "/myroomavatar <mxc-url>",
        description: "Set your avatar in this room",
        thread_supported: false,
        dev_only: true,
    },
    Spec {
        aliases: &["/upgraderoom"],
        usage: "/upgraderoom <version>",
        description: "Upgrade this room",
        thread_supported: false,
        dev_only: true,
    },
];

pub fn suggestions_for(query: &str, in_thread: bool, developer_mode: bool) -> Vec<SlashSuggestion> {
    let normalized = query.to_lowercase();
    let needle = format!("/{normalized}");
    let mut out = Vec::new();
    for spec in SPECS {
        if in_thread && !spec.thread_supported {
            continue;
        }
        if spec.dev_only && !developer_mode {
            continue;
        }
        for alias in spec.aliases {
            if alias.starts_with(&needle) {
                out.push(SlashSuggestion {
                    command: alias,
                    usage: spec.usage,
                    description: spec.description,
                });
                if out.len() >= 12 {
                    return out;
                }
            }
        }
    }
    out
}

#[derive(Clone)]
pub enum SlashAction {
    Send {
        message: String,
        send_type: MessageSendType,
        as_plain: bool,
    },
    Rainbow {
        message: String,
        send_type: MessageSendType,
    },
    Spoiler(String),
    Ban {
        user_id: String,
        reason: Option<String>,
    },
    Unban {
        user_id: String,
        reason: Option<String>,
    },
    Kick {
        user_id: String,
        reason: Option<String>,
    },
    Invite {
        user_id: String,
    },
    Ignore {
        user_id: String,
    },
    Unignore {
        user_id: String,
    },
    SetRoomName(String),
    SetRoomTopic(String),
    SetDisplayName(String),
    SetRoomDisplayName(String),
    ShowUser(String),
    JoinRoom(String),
    LeaveRoom,
    DevTools,
    Crash,
    SetRoomAvatarFromMxc(String),
    SetMyAvatarFromMxc(String),
    UpgradeRoom(String),
}

pub enum ParsedSlash {
    NotCommand,
    Error(String),
    Command(SlashAction),
}

fn looks_like_user_id(value: &str) -> bool {
    value.starts_with('@') && value.contains(':') && value.len() > 3
}

fn looks_like_room_id_or_alias(value: &str) -> bool {
    (value.starts_with('!') || value.starts_with('#')) && value.contains(':')
}

fn prefix_message(prefix: &str, message: &str) -> String {
    let body = message.trim();
    if body.is_empty() {
        prefix.to_string()
    } else {
        format!("{prefix} {body}")
    }
}

fn required_message(token: &str, args: &str) -> Result<String, ParsedSlash> {
    if args.trim().is_empty() {
        Err(ParsedSlash::Error(format!("Usage: {token} <message>")))
    } else {
        Ok(args.to_string())
    }
}

fn required_user(token: &str, args: &str) -> Result<String, ParsedSlash> {
    let user_id = args.split_whitespace().next().unwrap_or_default();
    if user_id.is_empty() {
        Err(ParsedSlash::Error(format!("Usage: {token} <@user:server>")))
    } else if !looks_like_user_id(user_id) {
        Err(ParsedSlash::Error(format!("Invalid user id: {user_id}")))
    } else {
        Ok(user_id.to_string())
    }
}

fn user_and_reason(token: &str, args: &str) -> Result<(String, Option<String>), ParsedSlash> {
    let user_id = args.split_whitespace().next().unwrap_or_default();
    if user_id.is_empty() {
        return Err(ParsedSlash::Error(format!(
            "Usage: {token} <@user:server> [reason]"
        )));
    }
    if !looks_like_user_id(user_id) {
        return Err(ParsedSlash::Error(format!("Invalid user id: {user_id}")));
    }
    let reason = args[user_id.len()..].trim();
    Ok((
        user_id.to_string(),
        (!reason.is_empty()).then(|| reason.to_string()),
    ))
}

pub fn parse(raw: &str, enabled: bool, in_thread: bool, developer_mode: bool) -> ParsedSlash {
    if !enabled {
        return ParsedSlash::NotCommand;
    }
    let input = raw.trim();
    if !input.starts_with('/') || input == "/" || input.starts_with("//") {
        return ParsedSlash::NotCommand;
    }
    let token = input
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_lowercase();
    let args = input[token.len()..].trim();
    if matches!(token.as_str(), "/later" | "/latercancel") && !in_thread {
        return ParsedSlash::NotCommand;
    }
    let Some(spec) = SPECS
        .iter()
        .find(|spec| spec.aliases.contains(&token.as_str()))
    else {
        return ParsedSlash::Error(format!("Unknown slash command: {token}"));
    };
    if spec.dev_only && !developer_mode {
        return ParsedSlash::Error(format!("Unknown slash command: {token}"));
    }
    if in_thread && !spec.thread_supported {
        return ParsedSlash::Error(format!("{token} is not supported in threads"));
    }
    let send = |message: String, send_type: MessageSendType, as_plain: bool| {
        ParsedSlash::Command(SlashAction::Send {
            message,
            send_type,
            as_plain,
        })
    };
    match token.as_str() {
        "/me" => match required_message(&token, args) {
            Ok(message) => send(message, MessageSendType::Emote, false),
            Err(error) => error,
        },
        "/plain" => match required_message(&token, args) {
            Ok(message) => send(message, MessageSendType::Text, true),
            Err(error) => error,
        },
        "/shrug" => send(
            prefix_message("\u{AF}\\_(\u{30C4})_/\u{AF}", args),
            MessageSendType::Text,
            false,
        ),
        "/lenny" => send(
            prefix_message("( \u{361}\u{B0} \u{35C}\u{296} \u{361}\u{B0})", args),
            MessageSendType::Text,
            false,
        ),
        "/tableflip" => send(
            prefix_message(
                "(\u{256F}\u{B0}\u{25A1}\u{B0}\u{FF09}\u{256F}\u{FE35} \u{253B}\u{2501}\u{253B}",
                args,
            ),
            MessageSendType::Text,
            false,
        ),
        "/unflip" => send(
            prefix_message(
                "\u{252C}\u{2500}\u{2500}\u{252C} \u{30CE}( \u{309C}-\u{309C}\u{30CE})",
                args,
            ),
            MessageSendType::Text,
            false,
        ),
        "/ban" => match user_and_reason(&token, args) {
            Ok((user_id, reason)) => ParsedSlash::Command(SlashAction::Ban { user_id, reason }),
            Err(error) => error,
        },
        "/unban" => match user_and_reason(&token, args) {
            Ok((user_id, reason)) => ParsedSlash::Command(SlashAction::Unban { user_id, reason }),
            Err(error) => error,
        },
        "/kick" | "/remove" => match user_and_reason(&token, args) {
            Ok((user_id, reason)) => ParsedSlash::Command(SlashAction::Kick { user_id, reason }),
            Err(error) => error,
        },
        "/invite" => match required_user(&token, args) {
            Ok(user_id) => ParsedSlash::Command(SlashAction::Invite { user_id }),
            Err(error) => error,
        },
        "/ignore" => match required_user(&token, args) {
            Ok(user_id) => ParsedSlash::Command(SlashAction::Ignore { user_id }),
            Err(error) => error,
        },
        "/unignore" => match required_user(&token, args) {
            Ok(user_id) => ParsedSlash::Command(SlashAction::Unignore { user_id }),
            Err(error) => error,
        },
        "/roomname" => match required_message(&token, args) {
            Ok(name) => ParsedSlash::Command(SlashAction::SetRoomName(name)),
            Err(error) => error,
        },
        "/topic" => match required_message(&token, args) {
            Ok(topic) => ParsedSlash::Command(SlashAction::SetRoomTopic(topic)),
            Err(error) => error,
        },
        "/nick" => match required_message(&token, args) {
            Ok(name) => ParsedSlash::Command(SlashAction::SetDisplayName(name)),
            Err(error) => error,
        },
        "/myroomnick" | "/roomnick" => match required_message(&token, args) {
            Ok(name) => ParsedSlash::Command(SlashAction::SetRoomDisplayName(name)),
            Err(error) => error,
        },
        "/whois" => match required_user(&token, args) {
            Ok(user_id) => ParsedSlash::Command(SlashAction::ShowUser(user_id)),
            Err(error) => error,
        },
        "/rainbow" => match required_message(&token, args) {
            Ok(message) => ParsedSlash::Command(SlashAction::Rainbow {
                message,
                send_type: MessageSendType::Text,
            }),
            Err(error) => error,
        },
        "/rainbowme" => match required_message(&token, args) {
            Ok(message) => ParsedSlash::Command(SlashAction::Rainbow {
                message,
                send_type: MessageSendType::Emote,
            }),
            Err(error) => error,
        },
        "/spoiler" => match required_message(&token, args) {
            Ok(message) => ParsedSlash::Command(SlashAction::Spoiler(message)),
            Err(error) => error,
        },
        "/join" | "/j" | "/goto" => {
            let room = args.split_whitespace().next().unwrap_or_default();
            if room.is_empty() {
                ParsedSlash::Error("Usage: /join <#alias:server|!id:server>".to_string())
            } else if !looks_like_room_id_or_alias(room) {
                ParsedSlash::Error(format!("Invalid room id or alias: {room}"))
            } else {
                ParsedSlash::Command(SlashAction::JoinRoom(room.to_string()))
            }
        }
        "/leave" | "/part" => {
            if !args.is_empty() {
                ParsedSlash::Error("Usage: /leave".to_string())
            } else {
                ParsedSlash::Command(SlashAction::LeaveRoom)
            }
        }
        "/devtools" => ParsedSlash::Command(SlashAction::DevTools),
        "/crash" => ParsedSlash::Command(SlashAction::Crash),
        "/roomavatar" | "/myroomavatar" => match required_message(&token, args) {
            Ok(mxc) => ParsedSlash::Command(SlashAction::SetRoomAvatarFromMxc(mxc)),
            Err(error) => error,
        },
        "/myavatar" => match required_message(&token, args) {
            Ok(mxc) => ParsedSlash::Command(SlashAction::SetMyAvatarFromMxc(mxc)),
            Err(error) => error,
        },
        "/upgraderoom" => match required_message(&token, args) {
            Ok(version) => ParsedSlash::Command(SlashAction::UpgradeRoom(version)),
            Err(error) => error,
        },
        _ => ParsedSlash::Error(format!("Unknown slash command: {token}")),
    }
}

pub(super) fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn adjust_xyz(value: f64) -> f64 {
    if value > 0.2069 {
        value.powf(3.0)
    } else {
        0.1284 * value - 0.01771
    }
}

fn gamma_correct(value: f64) -> f64 {
    let clipped = value.clamp(0.0, 1.0);
    if clipped <= 0.0031308 {
        12.92 * clipped
    } else {
        1.055 * clipped.powf(1.0 / 2.4) - 0.055
    }
}

fn lab_to_rgb(lightness: f64, a: f64, b: f64) -> String {
    let y = (lightness + 16.0) / 116.0;
    let x = adjust_xyz(y + a / 500.0) * 0.9505;
    let z = adjust_xyz(y - b / 200.0) * 1.0890;
    let y = adjust_xyz(y);
    let channel = |value: f64| {
        let rounded = (gamma_correct(value).clamp(0.0, 1.0) * 255.0).round() as i32;
        format!("{rounded:02x}")
    };
    let red = 3.24096994 * x - 1.53738318 * y - 0.49861076 * z;
    let green = -0.96924364 * x + 1.8759675 * y + 0.04155506 * z;
    let blue = 0.05563008 * x - 0.20397696 * y + 1.05697151 * z;
    format!("{}{}{}", channel(red), channel(green), channel(blue))
}

pub fn rainbow_html(text: &str) -> String {
    let parts: Vec<char> = text.chars().collect();
    let frequency = 2.0 * std::f64::consts::PI / (parts.len().max(1) as f64);
    parts
        .iter()
        .enumerate()
        .map(|(index, part)| {
            if *part == ' ' {
                " ".to_string()
            } else {
                let hue = index as f64 * frequency;
                let color = lab_to_rgb(75.0, 127.0 * hue.cos(), 127.0 * hue.sin());
                format!(
                    "<font color=\"#{color}\">{}</font>",
                    escape_html(&part.to_string())
                )
            }
        })
        .collect()
}

fn clear_composer(store: &Store, room: &str, thread_root: Option<&str>) {
    if thread_root.is_none()
        && store.settings.get().auto_mark_read_trigger
            == crate::settings::AutoMarkReadTrigger::OnSend
    {
        store.mark_room_read(room);
    }
    store.reply_to.set(None);
    store.message_text.set(String::new());
    let draft_key = match thread_root {
        Some(root) => crate::store::thread_draft_key(room, root),
        None => room.to_string(),
    };
    store.save_room_draft(&draft_key, "");
    store.persist_room_drafts();
}

fn send_typed(
    store: &Store,
    room: &str,
    body: String,
    formatted_body: Option<String>,
    send_type: MessageSendType,
    thread_root: Option<&str>,
    reply_to: Option<String>,
) -> bool {
    if store.message_too_long(room, &body, formatted_body.as_deref()) {
        show_snackbar(crate::l10n::text("message_too_long"));
        return false;
    }
    let _ = store.commands.send(Command::SendTypedMessage {
        revision: store.thread_revision.get(),
        account: store.active_account.get(),
        room_id: room.to_string(),
        body,
        formatted_body,
        send_type,
        thread_root: thread_root.map(str::to_owned),
        reply_to,
    });
    true
}

fn execute_send(
    store: &Store,
    room: &str,
    message: String,
    send_type: MessageSendType,
    as_plain: bool,
    thread_root: Option<&str>,
) -> bool {
    let (body, formatted_body) = if as_plain {
        (message, None)
    } else {
        crate::components::markdown::parse_composer_markdown(&message)
            .map(|parsed| (parsed.plain_body, Some(parsed.formatted_body)))
            .unwrap_or_else(|| (message.clone(), None))
    };
    let reply_to = store.reply_to.get().map(|event| event.event_id);
    send_typed(
        store,
        room,
        body,
        formatted_body,
        send_type,
        thread_root,
        reply_to,
    )
}

pub fn handle(store: &Store, room: &str, draft: &str, thread_root: Option<&str>) -> bool {
    let settings = store.settings.get();
    if !settings.enable_slash_commands {
        return false;
    }
    let token = draft
        .trim()
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_lowercase();
    if matches!(token.as_str(), "/later" | "/latercancel") && thread_root.is_none() {
        return crate::components::scheduled::handle_command(store, room, draft);
    }
    match parse(draft, true, thread_root.is_some(), settings.developer_mode) {
        ParsedSlash::NotCommand => false,
        ParsedSlash::Error(message) => {
            show_snackbar(message);
            true
        }
        ParsedSlash::Command(action) => {
            match action {
                SlashAction::Send {
                    message,
                    send_type,
                    as_plain,
                } => {
                    if !execute_send(store, room, message, send_type, as_plain, thread_root) {
                        return true;
                    }
                }
                SlashAction::Rainbow { message, send_type } => {
                    let formatted = rainbow_html(&message);
                    let reply_to = store.reply_to.get().map(|event| event.event_id);
                    if !send_typed(
                        store,
                        room,
                        message,
                        Some(formatted),
                        send_type,
                        thread_root,
                        reply_to,
                    ) {
                        return true;
                    }
                }
                SlashAction::Spoiler(message) => {
                    if !execute_send(
                        store,
                        room,
                        format!("||{message}||"),
                        MessageSendType::Text,
                        false,
                        thread_root,
                    ) {
                        return true;
                    }
                }
                SlashAction::ShowUser(user_id) => {
                    store.select_room_member(RoomMemberTarget::new(
                        room.to_string(),
                        user_id,
                        None,
                        None,
                        "",
                    ));
                }
                SlashAction::DevTools => {
                    store.push_route(Route::DeveloperTools);
                }
                SlashAction::Crash => panic!("crash slash command"),
                SlashAction::JoinRoom(target) => {
                    let _ = store.commands.send(Command::JoinRoomById {
                        room_id_or_alias: target,
                    });
                }
                other => {
                    let _ = store.commands.send(Command::SlashAction {
                        room_id: room.to_string(),
                        action: other,
                    });
                }
            }
            clear_composer(store, room, thread_root);
            true
        }
    }
}
