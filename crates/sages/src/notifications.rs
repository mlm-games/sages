use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use sages_core::{
    AttachmentKind, CoreClient, FfiRoomNotificationMode, NotificationContent,
    NotificationContentKind, NotificationKind, PushTarget, driver::SessionGuard,
};
use serde_json::Value;

use crate::{
    l10n, platform,
    settings::Settings,
    store::{self, DetachedHandle, Event, EventSender, Store, spawn_detached},
};

#[derive(Clone, PartialEq, Eq)]
pub enum Source {
    #[cfg(not(target_family = "wasm"))]
    UnifiedPush(String),
    #[cfg(target_family = "wasm")]
    Browser,
}

impl Source {
    async fn target(
        &self,
        _core: &CoreClient,
        _account: &str,
        _guard: &SessionGuard,
    ) -> Result<Option<PushTarget>, String> {
        match self {
            #[cfg(not(target_family = "wasm"))]
            Self::UnifiedPush(endpoint) => Ok(Some(PushTarget::UnifiedPush(endpoint.clone()))),
            #[cfg(target_family = "wasm")]
            Self::Browser => crate::web_push::subscribe(_core, _account, _guard).await,
        }
    }
}

pub struct Registration {
    guard: SessionGuard,
    source: Source,
    lang: String,
    failed: Arc<AtomicBool>,
    task: DetachedHandle,
}

impl Registration {
    pub fn start(
        slot: &mut Option<Self>,
        session: &(String, Arc<CoreClient>),
        guard: &SessionGuard,
        source: Source,
        lang: String,
        force: bool,
        tx: EventSender,
    ) {
        if let Some(current) = slot {
            if current.guard.is_current()
                && source == current.source
                && current.lang == lang
                && !current.failed.load(Ordering::Acquire)
                && (!force || !current.task.is_finished())
            {
                return;
            }
            current.task.abort();
        }
        let failed = Arc::new(AtomicBool::new(false));
        let task = {
            let (account, core) = session.clone();
            let (guard, source, lang, failed) =
                (guard.clone(), source.clone(), lang.clone(), failed.clone());
            spawn_detached(async move {
                for delay in [0, 2, 10] {
                    if delay > 0 {
                        matrix_sdk::sleep::sleep(Duration::from_secs(delay)).await;
                    }
                    if !guard.is_current() {
                        return;
                    }
                    let result = match source.target(&core, &account, &guard).await {
                        Ok(Some(target)) if guard.is_current() => core
                            .register_pusher(
                                target,
                                account.clone(),
                                platform::device_model(),
                                lang.clone(),
                            )
                            .await
                            .map_err(|e| e.to_string()),
                        Ok(_) => return,
                        Err(e) => Err(e),
                    };
                    match result {
                        Ok(()) => {
                            log::info!("Matrix pusher registered");
                            return;
                        }
                        Err(error) => {
                            log::warn!("Matrix pusher registration failed: {error}");
                            if delay == 10 && guard.is_current() {
                                failed.store(true, Ordering::Release);
                                let _ = tx.send(Event::SlashActionMessage(error));
                            }
                        }
                    }
                }
            })
        };
        *slot = Some(Self {
            guard: guard.clone(),
            source,
            lang,
            failed,
            task,
        });
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Push {
    Event(String, String),
    Counts {
        room: Option<String>,
        unread: Option<u64>,
        mentions: Option<u64>,
    },
    Activation(String, String),
}

pub fn parse(raw: &str) -> Vec<Push> {
    parse_with_owner(raw)
        .into_iter()
        .map(|(_, push)| push)
        .collect()
}

pub fn parse_with_owner(raw: &str) -> Vec<(Option<String>, Push)> {
    let Ok(root) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let owner = |value: &Value| -> Option<String> {
        value
            .get("sages_account")
            .and_then(Value::as_str)
            .filter(|v| !v.trim().is_empty())
            .map(str::to_owned)
    };
    let root_owner = owner(&root);
    let mut items = Vec::new();
    for entry in root
        .get("notification")
        .into_iter()
        .chain([&root])
        .chain(
            ["events", "notifications"]
                .into_iter()
                .filter_map(|k| root[k].as_array())
                .flatten(),
        )
        .take(64)
    {
        let field = |k: &str| {
            entry[k]
                .as_str()
                .filter(|v| !v.trim().is_empty())
                .map(str::to_owned)
        };
        let room = field("room_id");
        let account = owner(entry).or_else(|| root_owner.clone());
        let item = if let (Some(id), Some(token)) = (field("app_id"), field("ack_token")) {
            return vec![(account, Push::Activation(id, token))];
        } else if let Some(id) = field("event_id") {
            let Some(room) = room else {
                continue;
            };
            Push::Event(room, id)
        } else if let Some(counts) = entry["counts"].as_object() {
            let count = |k: &str| {
                counts
                    .get(k)
                    .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
            };
            Push::Counts {
                room,
                unread: count("unread"),
                mentions: count("mentions"),
            }
        } else {
            continue;
        };
        if !items.iter().any(|(_, existing)| existing == &item) {
            items.push((account, item));
        }
    }
    items
}

pub fn summary(pushes: &[Push]) -> String {
    if pushes.is_empty() {
        return "unparsed payload".to_owned();
    }
    pushes
        .iter()
        .map(|push| match push {
            Push::Event(room, id) => format!("event {id} in {room}"),
            Push::Counts {
                room,
                unread,
                mentions,
            } => format!(
                "counts room={} unread={} mentions={}",
                room.as_deref().unwrap_or("null"),
                unread.map_or_else(|| "null".into(), |n| n.to_string()),
                mentions.map_or_else(|| "null".into(), |n| n.to_string())
            ),
            Push::Activation(..) => "Web Push activation".to_string(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn mode_allows(mode: &FfiRoomNotificationMode, mention: bool) -> bool {
    match mode {
        FfiRoomNotificationMode::AllMessages => true,
        FfiRoomNotificationMode::MentionsAndKeywordsOnly => mention,
        FfiRoomNotificationMode::Mute => false,
    }
}

pub fn visible_tag(store: &Store) -> Option<String> {
    if store.app_in_background.get()
        || !store.window_focused.get()
        || store.app_locked.get()
        || store.settings.get().notify_while_room_open
    {
        return None;
    }
    #[cfg(target_family = "wasm")]
    if web_sys::window()?.document()?.hidden() {
        return None;
    }
    match store.current_route()? {
        store::Route::Room { room_id, .. } => {
            store.notification_key(&room_id, None).map(|key| key.tag())
        }
        store::Route::Thread {
            room_id,
            root_event_id,
            ..
        } => store
            .notification_key(&room_id, Some(&root_event_id))
            .map(|key| key.tag()),
        _ => None,
    }
}

fn message_content(
    body: &str,
    file: Option<&sages_core::AttachmentInfo>,
    sticker: Option<&sages_core::StickerInfo>,
) -> NotificationContent {
    if let Some(file) = file {
        NotificationContent::media(file, body.to_owned())
    } else if let Some(sticker) = sticker {
        NotificationContent::sticker(sticker)
    } else {
        NotificationContent::text(body.to_owned(), None)
    }
}

pub fn rooms_changed(
    store: &Store,
    previous: &[sages_core::RoomListEntry],
    rooms: &[sages_core::RoomListEntry],
) {
    rooms_changed_with(
        &store.notifications,
        &store.settings.get(),
        store.active_account.get().as_deref().unwrap_or(""),
        previous,
        rooms,
        |room_id| {
            let _ = store.commands.send(store::Command::AcceptInvite {
                room_id: room_id.to_owned(),
            });
        },
        |message| store.notifications.sync(store, message),
    );
}

pub fn rooms_changed_background(
    notifications: &Arc<Notifications>,
    core: &Arc<CoreClient>,
    account: &str,
    previous: &[sages_core::RoomListEntry],
    rooms: &[sages_core::RoomListEntry],
) {
    let settings = crate::settings_file::load_settings();
    let number = 0;
    rooms_changed_with(
        notifications,
        &settings,
        account,
        previous,
        rooms,
        |_| {},
        |message| {
            if core.whoami().as_deref() == Some(message.sender_id) {
                return;
            }
            notifications.post(&settings, account, message, number, None, None);
        },
    );
}

fn rooms_changed_with(
    notifications: &Notifications,
    settings: &Settings,
    account: &str,
    previous: &[sages_core::RoomListEntry],
    rooms: &[sages_core::RoomListEntry],
    mut accept_invite: impl FnMut(&str),
    mut present: impl FnMut(Message<'_>),
) {
    if previous.is_empty() {
        return;
    }
    let by_id = previous
        .iter()
        .map(|room| (room.room_id.as_str(), room))
        .collect::<HashMap<_, _>>();
    for room in rooms {
        let old = by_id.get(room.room_id.as_str());
        if room.notifications == 0
            && room.mentions == 0
            && old.is_some_and(|r| r.notifications > 0 || r.mentions > 0)
        {
            notifications.clear_key(&crate::notification_key::NotificationKey::new(
                account,
                crate::notification_key::protocol_for(account),
                &room.room_id,
                None,
            ));
        }
        let invite = room.is_invited && !old.is_some_and(|r| r.is_invited);
        if invite && settings.block_invites {
            continue;
        }
        if invite && settings.auto_join_invites {
            accept_invite(&room.room_id);
            continue;
        }
        let mention = room.mentions > old.map_or(0, |r| r.mentions);
        if !invite && !mention && room.notifications <= old.map_or(0, |r| r.notifications) {
            continue;
        }
        let Some(latest) = &room.latest_event else {
            continue;
        };
        if latest.is_redacted
            || !mode_allows(&room.notification_mode, mention)
            || matches!(
                latest.event_type.as_str(),
                "m.rtc.notification" | "m.call.invite"
            )
            || (!invite && latest.event_type == "m.room.member")
        {
            continue;
        }
        let sender = latest
            .sender_display_name
            .clone()
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| crate::components::format::format_display_name(&latest.sender));
        present(Message {
            room: &room.room_id,
            thread: latest.thread_id.as_deref(),
            event: &latest.event_id,
            timestamp: latest.timestamp.max(0) as u64,
            sender_id: &latest.sender,
            sender: &sender,
            self_name: None,
            room_name: &room.name,
            dm: room.is_dm,
            noisy: true,
            content: if invite {
                NotificationContent::invite()
            } else {
                message_content(
                    latest.body.as_deref().unwrap_or(""),
                    latest.attachment.as_ref(),
                    latest.sticker.as_ref(),
                )
            },
        });
    }
}

pub fn timeline_message(store: &Store, event: &sages_core::MessageEvent) {
    use sages_core::EventType::*;
    if event.is_redacted
        || event.is_edited
        || event.event_id.is_empty()
        || !matches!(
            event.event_type,
            Message | Sticker | Poll | LiveLocation | Location | Emote
        )
        || event.timestamp_ms < store::now_ms().saturating_sub(60_000)
    {
        return;
    }
    let rooms = store.rooms.get();
    let Some(room) = rooms.iter().find(|r| r.room_id == event.room_id) else {
        return;
    };
    let mention = event.mentions_room
        || store
            .active_user_id()
            .is_some_and(|me| event.mentioned_user_ids.contains(&me));
    if !mode_allows(&room.notification_mode, mention) {
        return;
    }
    let sender = event
        .sender_display_name
        .clone()
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| crate::components::format::format_display_name(&event.sender));
    store.notifications.sync(
        store,
        self::Message {
            room: &event.room_id,
            thread: event.thread_root_event_id.as_deref(),
            event: &event.event_id,
            timestamp: event.timestamp_ms,
            sender_id: &event.sender,
            sender: &sender,
            self_name: None,
            room_name: &room.name,
            dm: room.is_dm,
            noisy: true,
            content: message_content(
                &event.body,
                event.attachment.as_ref(),
                event.sticker.as_ref(),
            ),
        },
    );
}

#[derive(Default)]
struct State {
    visible: Option<String>,
    posted: HashMap<String, u64>,
    alerted: HashSet<String>,
    recent: VecDeque<(String, String, String, String, u64)>,
    pending: HashSet<(String, String, String)>,
}

#[derive(Default)]
pub struct Notifications(Mutex<State>);

pub struct Message<'a> {
    pub room: &'a str,
    pub thread: Option<&'a str>,
    pub event: &'a str,
    pub timestamp: u64,
    pub sender_id: &'a str,
    pub sender: &'a str,
    pub self_name: Option<&'a str>,
    pub room_name: &'a str,
    pub dm: bool,
    pub noisy: bool,
    pub content: NotificationContent,
}

pub struct Alert<'a> {
    pub title: &'a str,
    pub sender: &'a str,
    pub body: &'a str,
    pub account: &'a str,
    pub protocol: &'a sages_protocol::ProtocolKind,
    pub room: &'a str,
    pub thread: Option<&'a str>,
    pub event: &'a str,
    pub timestamp: u64,
    pub vibrate: bool,
    pub sound: bool,
    pub number: u32,
    pub avatar: Option<&'a [u8]>,
    pub media: Option<&'a [u8]>,
    pub media_mime: Option<&'a str>,
    pub self_name: Option<&'a str>,
    pub group_conversation: bool,
    pub call: bool,
}

impl Alert<'_> {
    pub fn key(&self) -> crate::notification_key::NotificationKey {
        crate::notification_key::NotificationKey::new(
            self.account,
            self.protocol.clone(),
            self.room,
            self.thread.map(str::to_owned),
        )
    }

    pub fn tag(&self) -> String {
        self.key().tag()
    }

    pub fn link(&self) -> String {
        let event = self.event.starts_with('$').then_some(self.event);
        self.key().link(event)
    }
}

pub fn test(settings: &Settings) {
    let protocol = sages_protocol::ProtocolKind::Matrix;
    platform::notify_room(Alert {
        title: "Sages",
        sender: "Sages",
        body: &l10n::text("test_notification_body"),
        account: "__test__",
        protocol: &protocol,
        room: "__test__",
        thread: None,
        event: "",
        timestamp: store::now_ms(),
        sound: settings.notification_sound,
        vibrate: settings.notification_vibrate,
        number: 0,
        avatar: None,
        media: None,
        media_mime: None,
        self_name: None,
        group_conversation: true,
        call: false,
    });
}

fn name(text: &str) -> String {
    let text = text.trim();
    if text.chars().nth(40).is_some() {
        format!("{}…", text.chars().take(39).collect::<String>())
    } else {
        text.to_owned()
    }
}

impl Message<'_> {
    fn presentation(&self, preview: bool) -> (String, String, String) {
        use NotificationContentKind as Kind;
        let sender = name(self.sender);
        let room = name(self.room_name);
        let content = &self.content;
        let title =
            if self.dm || room.is_empty() || matches!(content.kind, Kind::Invite | Kind::Call) {
                sender.clone()
            } else {
                room.clone()
            };
        let title = if title.is_empty() {
            "Sages".into()
        } else {
            title
        };
        if !preview {
            return (title.clone(), title, l10n::text("notif_new_message"));
        }
        let body = match content.kind {
            Kind::Invite => l10n::text_with("notif_invited_you", &[&sender, &room]),
            Kind::Call => l10n::text_with("notif_incoming_call_for", &[&room]),
            Kind::Poll => content
                .question
                .clone()
                .unwrap_or_else(|| l10n::text("notif_new_message")),
            Kind::Location => l10n::text("location"),
            Kind::Reaction => format!(
                "{sender} {}",
                content.reaction_key.as_deref().unwrap_or_default()
            ),
            Kind::Sticker => l10n::text("image"),
            Kind::Media if content.body.trim().is_empty() => content
                .file_name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| {
                    l10n::text(match content.attachment_kind {
                        Some(AttachmentKind::Image) => "photo",
                        Some(AttachmentKind::Video) => "video",
                        Some(AttachmentKind::Audio) if content.is_voice == Some(true) => {
                            "voice_message"
                        }
                        Some(AttachmentKind::Audio) => "audio_message",
                        _ => "file",
                    })
                }),
            _ if content.body.trim().is_empty() => l10n::text("notif_new_message"),
            _ => content.body.trim().to_owned(),
        };
        let body = if !cfg!(target_os = "android")
            && !sender.is_empty()
            && title != sender
            && !matches!(content.kind, Kind::Invite | Kind::Call | Kind::Reaction)
        {
            format!("{sender}: {body}")
        } else {
            body
        };
        (title, sender, body.chars().take(240).collect())
    }
}

impl Notifications {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_visible(&self, tag: Option<String>) {
        let mut state = self.state();
        if state.visible == tag {
            return;
        }
        state.visible = tag.clone();
        if let Some(tag) = tag
            && let Some(key) = store::split_notification_tag(&tag)
        {
            state.posted.remove(&tag);
            state
                .alerted
                .remove(&format!("{}\u{1f}{}", key.account, key.room));
            drop(state);
            platform::cancel_room_notifications(&tag);
        }
    }

    pub fn clear_key(&self, key: &crate::notification_key::NotificationKey) {
        let mut state = self.state();
        let alert_key = format!("{}\u{1f}{}", key.account, key.room);
        state.alerted.remove(&alert_key);
        state
            .pending
            .retain(|(account, room, _)| account != &key.account || room != &key.room);
        let mut tags = vec![key.room_key().tag()];
        state.posted.retain(|tag, _| {
            let Some(posted) = store::split_notification_tag(tag) else {
                return true;
            };
            if posted.account != key.account || posted.room != key.room {
                return true;
            }
            tags.push(tag.clone());
            false
        });
        drop(state);
        for tag in tags {
            platform::cancel_room_notifications(&tag);
        }
    }

    pub fn reset(&self) {
        let old = std::mem::take(&mut *self.state());
        for tag in old.posted.keys() {
            platform::cancel_room_notifications(tag);
        }
    }

    fn claim(
        &self,
        key: &crate::notification_key::NotificationKey,
        message: &Message<'_>,
        settings: &Settings,
    ) -> Option<bool> {
        let tag = key.tag();
        let alert_key = format!("{}\u{1f}{}", key.account, key.room);
        let mut state = self.state();
        if state.recent.iter().any(|(account, room, id, sender, ts)| {
            account == &key.account
                && room == message.room
                && if !id.is_empty() && !message.event.is_empty() {
                    id == message.event
                } else {
                    sender == message.sender_id && *ts == message.timestamp
                }
        }) {
            return None;
        }
        if state.recent.len() == 512 {
            state.recent.pop_front();
        }
        state.recent.push_back((
            key.account.clone(),
            message.room.to_owned(),
            message.event.to_owned(),
            message.sender_id.to_owned(),
            message.timestamp,
        ));
        if (!settings.notify_while_room_open && state.visible.as_ref() == Some(&tag))
            || state
                .posted
                .get(&tag)
                .is_some_and(|ts| *ts > message.timestamp)
        {
            return None;
        }
        state.posted.insert(tag, message.timestamp);
        let alert = message.noisy
            && (settings.notification_sound || settings.notification_vibrate)
            && !crate::settings::in_quiet_hours(settings)
            && (!settings.notify_sound_once_per_room || state.alerted.insert(alert_key));
        Some(alert)
    }

    fn post(
        &self,
        settings: &Settings,
        account: &str,
        message: Message<'_>,
        number: u64,
        avatar: Option<&[u8]>,
        media: Option<&[u8]>,
    ) {
        let granted = platform::notifications_granted();
        if !settings.notifications_enabled || !granted {
            log::info!(
                "notification skipped for {} event {}: enabled={} granted={}",
                message.room,
                message.event,
                settings.notifications_enabled,
                granted
            );
            return;
        }
        if let Some(root) = message.thread
            && settings
                .thread_read_marks
                .get(&store::thread_read_key(account, message.room, root))
                .is_some_and(|ts| *ts >= message.timestamp)
        {
            log::info!(
                "notification skipped for {} event {}: thread read",
                message.room,
                message.event
            );
            return;
        }
        let key = crate::notification_key::NotificationKey::new(
            account,
            crate::notification_key::protocol_for(account),
            message.room,
            message.thread.map(str::to_owned),
        );
        let Some(alert) = self.claim(&key, &message, settings) else {
            log::info!(
                "notification skipped for {} event {}: claimed elsewhere",
                message.room,
                message.event
            );
            return;
        };
        let (title, sender, body) = message.presentation(settings.notification_show_preview);
        let titled = if crate::accounts::load_accounts(&store::base_store_dir())
            .accounts
            .iter()
            .filter(|a| a.token_valid)
            .count()
            > 1
        {
            format!(
                "{} · {}",
                crate::notification_key::account_label(&key.account),
                title
            )
        } else {
            title
        };
        platform::notify_room(Alert {
            title: &titled,
            sender: &sender,
            body: &body,
            account: &key.account,
            protocol: &key.protocol,
            room: message.room,
            thread: message.thread,
            event: message.event,
            timestamp: message.timestamp,
            vibrate: alert && settings.notification_vibrate,
            sound: alert && settings.notification_sound,
            number: if settings.show_total_unread_badge {
                number.min(i32::MAX as u64) as u32
            } else {
                0
            },
            avatar,
            media: media
                .filter(|_| settings.notification_show_preview && settings.notification_show_media),
            media_mime: message.content.mime.as_deref(),
            self_name: message.self_name,
            group_conversation: !message.dm
                && !message.room_name.trim().is_empty()
                && !message.sender.trim().is_empty(),
            call: message.content.kind == NotificationContentKind::Call,
        });
        log::info!(
            "notification posted for {} event {}",
            message.room,
            message.event
        );
    }

    pub fn sync(&self, store: &Store, message: Message<'_>) {
        let Some(account) = store.active_account.get() else {
            return;
        };
        if store.active_user_id().as_deref() == Some(message.sender_id) {
            return;
        }
        let avatar = store.room_avatar_bytes(message.room);
        self.post(
            &store.settings.get(),
            &account,
            message,
            store.total_unread.get() as u64,
            avatar.as_deref(),
            None,
        );
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn receive(
        self: &Arc<Self>,
        session: &(String, Arc<CoreClient>),
        guard: &SessionGuard,
        tx: &EventSender,
        push: Push,
    ) {
        self.receive_with(session, guard, Some(tx.clone()), push);
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn receive_background(
        self: &Arc<Self>,
        session: &(String, Arc<CoreClient>),
        guard: &SessionGuard,
        push: Push,
    ) {
        self.receive_with(session, guard, None, push);
    }

    #[cfg(not(target_family = "wasm"))]
    fn receive_with(
        self: &Arc<Self>,
        session: &(String, Arc<CoreClient>),
        guard: &SessionGuard,
        tx: Option<EventSender>,
        push: Push,
    ) {
        let (account, core) = session.clone();
        let (guard, this, tx) = (guard.clone(), self.clone(), tx);
        match push {
            Push::Counts {
                room,
                unread: Some(0),
                mentions: None | Some(0),
            } => {
                let protocol = crate::notification_key::protocol_for(&account);
                if let Some(room) = room {
                    self.clear_key(&crate::notification_key::NotificationKey::new(
                        &account, protocol, room, None,
                    ));
                    return;
                }
                let rooms = self
                    .state()
                    .posted
                    .keys()
                    .filter_map(|tag| store::split_notification_tag(tag))
                    .filter(|key| key.account == account)
                    .map(|tag| tag.room)
                    .collect::<HashSet<_>>();
                spawn_detached(async move {
                    for room in rooms {
                        if let Ok(Some(stats)) = core.room_unread_stats(room.clone()).await
                            && stats.notifications == 0
                            && stats.mentions == 0
                            && guard.is_current()
                        {
                            this.clear_key(&crate::notification_key::NotificationKey::new(
                                &account,
                                protocol.clone(),
                                room,
                                None,
                            ));
                        }
                    }
                });
            }
            Push::Event(room, id) => {
                let key = (account.clone(), room, id);
                {
                    let mut state = self.state();
                    if state.pending.len() >= 32 || !state.pending.insert(key.clone()) {
                        return;
                    }
                }
                spawn_detached(async move {
                    let mut handled = false;
                    for delay in [0, 1, 4] {
                        if delay > 0 {
                            matrix_sdk::sleep::sleep(Duration::from_secs(delay)).await;
                        }
                        if !guard.is_current() || !this.state().pending.contains(&key) {
                            break;
                        }
                        match core.fetch_notification(&key.0, &key.1).await {
                            sages_core::NotificationLookup::Suppressed => {
                                log::info!("push lookup suppressed {} event {}", key.0, key.1);
                                handled = true;
                                break;
                            }
                            sages_core::NotificationLookup::Filtered => {
                                log::info!(
                                    "push lookup filtered {} event {}; using fallback",
                                    key.0,
                                    key.1
                                );
                                handled = this
                                    .push_fallback(&core, &account, &guard, &key.0, &key.1)
                                    .await;
                                break;
                            }
                            sages_core::NotificationLookup::Retry => continue,
                            sages_core::NotificationLookup::Ready(n) => {
                                this.enriched(&core, &account, &guard, tx.as_ref(), n).await;
                                handled = true;
                                break;
                            }
                        }
                    }
                    if !handled && guard.is_current() && this.state().pending.contains(&key) {
                        log::info!(
                            "push lookup failed {} event {}; using fallback",
                            key.0,
                            key.1
                        );
                        this.push_fallback(&core, &account, &guard, &key.0, &key.1)
                            .await;
                    }
                    this.state().pending.remove(&key);
                });
            }
            _ => {}
        }
    }

    #[cfg(not(target_family = "wasm"))]
    async fn enriched(
        &self,
        core: &CoreClient,
        account: &str,
        guard: &SessionGuard,
        tx: Option<&EventSender>,
        n: sages_core::RenderedNotification,
    ) {
        use NotificationKind as Kind;
        if !guard.is_current() {
            log::info!(
                "push notification dropped: session replaced for {}",
                n.event_id
            );
            return;
        }
        let me = core.whoami();
        if me.as_deref() == Some(&n.sender_user_id) {
            log::info!("push notification dropped: own event {}", n.event_id);
            return;
        }
        if matches!(n.kind, Kind::StateEvent) {
            log::info!("push notification dropped: state event {}", n.event_id);
            return;
        }
        let settings = crate::settings_file::load_settings();
        if matches!(n.kind, Kind::Invite) {
            if settings.block_invites {
                log::info!("push notification dropped: blocked invite {}", n.event_id);
                return;
            }
            if settings.auto_join_invites {
                let _ = core.accept_invite(n.room_id).await;
                return;
            }
        }
        let call = matches!(n.kind, Kind::CallRing | Kind::CallInvite | Kind::CallNotify);
        if !settings.notifications_enabled || call && !settings.call_notifications_enabled {
            log::info!(
                "push notification dropped: disabled in settings for {}",
                n.event_id
            );
            return;
        }
        let mode = core
            .room_notification_mode(n.room_id.clone())
            .await
            .ok()
            .flatten()
            .unwrap_or_default();
        if matches!(mode, FfiRoomNotificationMode::Mute) {
            log::info!("push notification dropped: muted room {}", n.room_id);
            return;
        }
        if matches!(n.kind, Kind::Message | Kind::Reaction) {
            let read = match &n.thread_id {
                Some(root) => {
                    core.own_thread_last_read(n.room_id.clone(), root.clone())
                        .await
                }
                None => core.own_last_read(n.room_id.clone()).await,
            };
            if read.event_id.as_ref() == Some(&n.event_id)
                || read.ts_ms.is_some_and(|ts| n.ts_ms <= ts)
            {
                log::info!("push notification dropped: already read {}", n.event_id);
                return;
            }
        }
        if call {
            let expiry = n
                .expires_at_ms
                .unwrap_or_else(|| n.ts_ms.saturating_add(store::INCOMING_CALL_TIMEOUT_MS));
            if expiry <= store::now_ms() {
                log::info!("push notification dropped: expired call {}", n.event_id);
                return;
            }
            if let Some(tx) = tx
                && matches!(n.kind, Kind::CallRing | Kind::CallInvite)
                && guard.is_current()
            {
                let _ = tx.send(Event::PushCall(
                    guard.clone(),
                    store::IncomingCall {
                        room_id: n.room_id.clone(),
                        event_id: n.event_id.clone(),
                        room_name: n.room_name.clone(),
                        caller_id: n.sender_user_id.clone(),
                        caller_name: n.sender.clone(),
                        caller_avatar_url: n.sender_avatar_url.clone(),
                        expires_at_ms: expiry,
                        ts_ms: n.ts_ms,
                        is_voice_only: n.call_is_audio == Some(true),
                    },
                ));
            }
        }
        let (avatar, media) = tokio::join!(
            thumbnail(
                core,
                n.room_avatar_url
                    .as_deref()
                    .or(n.sender_avatar_url.as_deref()),
                128,
                false,
            ),
            preview(core, &n.content, &settings),
        );
        let number = core.total_unread_notifications().await;
        if !guard.is_current()
            || !self.state().pending.contains(&(
                account.to_owned(),
                n.room_id.clone(),
                n.event_id.clone(),
            ))
        {
            log::info!(
                "push notification dropped: no longer pending {}",
                n.event_id
            );
            return;
        }
        let self_name = if let Some(me) = me.as_deref() {
            Some(
                core.get_user_profile(me.to_owned())
                    .await
                    .ok()
                    .and_then(|profile| profile.display_name)
                    .unwrap_or_else(|| crate::components::format::format_display_name(me)),
            )
        } else {
            None
        };
        self.post(
            &crate::settings_file::load_settings(),
            account,
            Message {
                room: &n.room_id,
                event: &n.event_id,
                timestamp: n.ts_ms,
                thread: n.thread_id.as_deref(),
                sender: &n.sender,
                sender_id: &n.sender_user_id,
                self_name: self_name.as_deref(),
                room_name: &n.room_name,
                dm: n.is_dm,
                noisy: n.is_noisy,
                content: n.content,
            },
            number,
            avatar.as_deref(),
            media.as_deref(),
        );
    }
}

#[cfg(not(target_family = "wasm"))]
impl Notifications {
    async fn push_fallback(
        &self,
        core: &CoreClient,
        account: &str,
        guard: &SessionGuard,
        room_id: &str,
        event_id: &str,
    ) -> bool {
        let settings = crate::settings_file::load_settings();
        if !settings.notifications_enabled {
            return true;
        }
        let details = core
            .event_details(room_id.to_owned(), event_id.to_owned())
            .await
            .ok()
            .flatten();
        let me = core.whoami();
        if let Some(event) = &details {
            if me.as_deref() == Some(event.sender.as_str()) || event.is_redacted {
                log::info!(
                    "push fallback suppressed for {} event {}",
                    room_id,
                    event_id
                );
                return true;
            }
            let mode = core
                .room_notification_mode(room_id.to_owned())
                .await
                .ok()
                .flatten()
                .unwrap_or_default();
            if matches!(mode, FfiRoomNotificationMode::Mute) {
                log::info!(
                    "push fallback suppressed by muted room for {} event {}",
                    room_id,
                    event_id
                );
                return true;
            }
        } else if matches!(
            core.room_notification_mode(room_id.to_owned())
                .await
                .ok()
                .flatten(),
            Some(FfiRoomNotificationMode::Mute)
        ) {
            log::info!(
                "push fallback suppressed by mute for {} event {}",
                room_id,
                event_id
            );
            return true;
        }
        if !guard.is_current() {
            return true;
        }
        let profile = core.room_profile(room_id.to_owned()).await.ok().flatten();
        let room_name = profile
            .as_ref()
            .map(|profile| profile.name.clone())
            .unwrap_or_default();
        let avatar = thumbnail(
            core,
            profile
                .as_ref()
                .and_then(|profile| profile.avatar_url.as_deref()),
            128,
            false,
        )
        .await;
        let timestamp;
        let sender;
        let thread;
        let content = if let Some(event) = &details {
            timestamp = event.timestamp_ms;
            sender = event
                .sender_display_name
                .clone()
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| event.sender.clone());
            thread = event.thread_root_event_id.clone();
            message_content(
                &event.body,
                event.attachment.as_ref(),
                event.sticker.as_ref(),
            )
        } else {
            timestamp = store::now_ms();
            sender = String::new();
            thread = None;
            NotificationContent::unknown()
        };
        let self_name = if let Some(me) = me.as_deref() {
            Some(
                core.get_user_profile(me.to_owned())
                    .await
                    .ok()
                    .and_then(|profile| profile.display_name)
                    .unwrap_or_else(|| crate::components::format::format_display_name(me)),
            )
        } else {
            None
        };
        let message = Message {
            room: room_id,
            thread: thread.as_deref(),
            event: event_id,
            timestamp,
            sender_id: details.as_ref().map_or("", |event| event.sender.as_str()),
            sender: &sender,
            self_name: self_name.as_deref(),
            room_name: &room_name,
            dm: profile.as_ref().is_some_and(|profile| profile.is_dm),
            noisy: true,
            content,
        };
        let number = core.total_unread_notifications().await;
        self.post(&settings, account, message, number, avatar.as_deref(), None);
        true
    }
}

#[cfg(not(target_family = "wasm"))]
async fn thumbnail(
    core: &CoreClient,
    url: Option<&str>,
    size: u32,
    animated: bool,
) -> Option<Vec<u8>> {
    let url = url.filter(|u| u.starts_with("mxc://"))?;
    tokio::time::timeout(
        Duration::from_secs(2),
        core.media_thumbnail_bytes(url, size, size, animated),
    )
    .await
    .ok()?
    .ok()
    .filter(|bytes| !bytes.is_empty() && bytes.len() <= 4 * 1024 * 1024)
}

#[cfg(not(target_family = "wasm"))]
async fn preview(core: &CoreClient, c: &NotificationContent, s: &Settings) -> Option<Vec<u8>> {
    if !s.notification_show_preview
        || !s.notification_show_media
        || !matches!(
            c.attachment_kind,
            Some(AttachmentKind::Image | AttachmentKind::Video | AttachmentKind::Audio)
        )
        || c.is_voice == Some(true)
    {
        return None;
    }
    if let Some(file) = c.thumbnail_encrypted.as_ref().or_else(|| {
        if c.attachment_kind == Some(AttachmentKind::Image)
            && c.size_bytes.is_some_and(|n| n <= 4 * 1024 * 1024)
        {
            c.encrypted.as_ref()
        } else {
            None
        }
    }) {
        return tokio::time::timeout(Duration::from_secs(2), core.encrypted_media_bytes(file))
            .await
            .ok()?
            .ok()
            .filter(|bytes| !bytes.is_empty() && bytes.len() <= 4 * 1024 * 1024);
    }
    if c.encrypted.is_some() {
        return None;
    }
    let animated = matches!(
        c.mime.as_deref(),
        Some("image/gif" | "image/webp" | "image/apng")
    );
    let url = if animated {
        c.mxc_uri.as_deref()
    } else {
        c.thumbnail_mxc_uri.as_deref().or(c.mxc_uri.as_deref())
    };
    thumbnail(core, url, 512, animated).await
}
