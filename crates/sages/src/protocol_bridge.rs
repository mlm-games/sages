use sages_core::{
    AttachmentInfo as CoreAttachment, AttachmentKind as CoreAttachmentKind, EncFile, EventType,
    FfiRoomNotificationMode, LatestRoomEvent, MessageEvent, ReactionSummary, ReplyPreview,
    ReplyPreviewKind, RoomListEntry, RoomListMembership, SendFailureReason, SendState,
};
use sages_protocol::{
    Attachment as ProtocolAttachment, AttachmentKind as ProtocolAttachmentKind, Chat, ChatKind,
    MediaRef, Message, MessageKind, MessageState, Reaction,
};

pub fn chat_to_room(chat: &Chat) -> RoomListEntry {
    let preview = chat.preview.as_ref();
    let last_ts = chat
        .last_activity_ms
        .or_else(|| preview.map(|preview| preview.timestamp_ms))
        .unwrap_or(0);
    RoomListEntry {
        room_id: chat.id.clone(),
        name: if chat.name.trim().is_empty() {
            chat.id.clone()
        } else {
            chat.name.clone()
        },
        last_ts,
        notifications: chat.unread.messages,
        messages: chat.unread.messages,
        mentions: chat.unread.mentions,
        notification_mode: if chat.muted {
            FfiRoomNotificationMode::Mute
        } else {
            FfiRoomNotificationMode::AllMessages
        },
        marked_unread: false,
        is_favourite: chat.favourite,
        is_low_priority: false,
        is_invited: false,
        is_space: matches!(chat.kind, ChatKind::Space | ChatKind::Community),
        membership: RoomListMembership::Joined,
        avatar_url: chat.avatar.as_ref().map(|media| media.uri().to_owned()),
        is_dm: matches!(chat.kind, ChatKind::Direct),
        is_encrypted: preview.is_some_and(|preview| preview.encrypted),
        member_count: chat.member_count,
        topic: chat.topic.clone(),
        latest_event: preview.map(|preview| LatestRoomEvent {
            event_id: format!("{}:{}", chat.id, preview.timestamp_ms),
            thread_id: None,
            sender: preview.sender.clone(),
            sender_display_name: None,
            body: Some(preview.body.clone()),
            msgtype: Some("m.text".to_owned()),
            event_type: "m.room.message".to_owned(),
            timestamp: preview.timestamp_ms as i64,
            is_redacted: false,
            is_encrypted: preview.encrypted,
            sticker: None,
            attachment: None,
            call_type: None,
        }),
        peer_status_emoji: None,
        peer_status_text: None,
        peer_call_joined_ts_ms: None,
    }
}

pub fn message_to_event(
    message: &Message,
    messages: &[Message],
    my_user_id: Option<&str>,
) -> MessageEvent {
    let reply_source = message
        .reply_to
        .as_deref()
        .and_then(|id| messages.iter().find(|candidate| candidate.id == id));
    let event_type = match message.kind {
        MessageKind::Emote => EventType::Emote,
        MessageKind::Poll => EventType::Poll,
        MessageKind::Call => EventType::CallNotification,
        MessageKind::Location => EventType::Location,
        _ => EventType::Message,
    };
    let send_failure = match &message.state {
        MessageState::Failed(_) => Some(SendFailureReason::Unknown),
        _ => None,
    };
    MessageEvent {
        item_id: message.id.clone(),
        event_id: message.id.clone(),
        room_id: message.chat_id.clone(),
        sender: message.sender.clone(),
        sender_display_name: message.sender_name.clone(),
        sender_avatar_url: None,
        body: message.body.clone(),
        formatted_body: message.formatted_body.clone(),
        mentioned_user_ids: message.mentions.users.clone(),
        mentions_room: message.mentions.room,
        timestamp_ms: message.timestamp_ms,
        send_state: Some(match &message.state {
            MessageState::Sending => SendState::Sending,
            MessageState::Sent => SendState::Sent,
            MessageState::Failed(_) => SendState::Failed,
        }),
        edit_send_state: None,
        redaction_send_state: None,
        txn_id: None,
        reply_to_event_id: message.reply_to.clone(),
        reply_to_sender: reply_source.map(|source| source.sender.clone()),
        reply_to_sender_display_name: reply_source.and_then(|source| source.sender_name.clone()),
        reply_to_body: reply_source.map(|source| source.body.clone()),
        reply_preview: reply_source.map(|source| ReplyPreview {
            kind: ReplyPreviewKind::Text,
            text: Some(source.body.clone()),
            attachment: None,
            sticker: None,
        }),
        attachment: message.attachments.first().map(attachment_info),
        sticker: None,
        thread_root_event_id: message.thread_root.clone(),
        thread_reply_count: None,
        is_edited: message.edit_of.is_some(),
        poll_data: None,
        reactions: message
            .reactions
            .iter()
            .map(|reaction| reaction_summary(reaction, my_user_id))
            .collect(),
        event_type,
        is_redacted: message.redacted,
        state_event_type: None,
        call_type: None,
        call_declined: false,
        call_expires_at_ms: None,
        call_is_ring: false,
        live_location: None,
        raw_json: None,
        delay_id: None,
        shield: None,
        send_failure,
        utd: None,
        read_receipts: Vec::new(),
    }
}

fn attachment_info(attachment: &ProtocolAttachment) -> CoreAttachment {
    CoreAttachment {
        kind: match attachment.kind {
            ProtocolAttachmentKind::Image => CoreAttachmentKind::Image,
            ProtocolAttachmentKind::Video => CoreAttachmentKind::Video,
            ProtocolAttachmentKind::Audio => CoreAttachmentKind::Audio,
            ProtocolAttachmentKind::File | ProtocolAttachmentKind::Location => {
                CoreAttachmentKind::File
            }
        },
        mxc_uri: attachment.media.uri().to_owned(),
        file_name: attachment.name.clone(),
        mime: attachment.mime.clone(),
        size_bytes: attachment.size,
        width: attachment.width,
        height: attachment.height,
        duration_ms: attachment.duration_ms,
        thumbnail_mxc_uri: attachment
            .thumbnail
            .as_ref()
            .map(|thumbnail| thumbnail.uri().to_owned()),
        encrypted: encrypted_file(&attachment.media),
        thumbnail_encrypted: attachment.thumbnail.as_ref().and_then(encrypted_file),
        waveform: None,
        is_voice: None,
        blurhash: None,
    }
}

fn encrypted_file(media: &MediaRef) -> Option<EncFile> {
    match media {
        MediaRef::Encrypted { url, metadata } => Some(EncFile {
            url: url.clone(),
            json: metadata.to_string(),
        }),
        _ => None,
    }
}

fn reaction_summary(reaction: &Reaction, my_user_id: Option<&str>) -> ReactionSummary {
    ReactionSummary {
        key: reaction.key.clone(),
        count: reaction.senders.len() as u32,
        mine: my_user_id.is_some_and(|me| reaction.senders.iter().any(|sender| sender == me)),
        user_ids: reaction.senders.clone(),
    }
}
