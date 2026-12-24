use std::rc::Rc;

use chrono::{Datelike, Days, NaiveDate};
use repose_core::animation::{AnimationSpec, Easing, SpringSpec};
use repose_core::prelude::*;
use repose_material::material3::*;
use repose_material::{Icon, Symbol};
use repose_ui::anim::animate_f32;
use repose_ui::anim_ext::{
    AnimatedVisibilityConfig, AnimatedVisibilityLazy, EnterTransition, ExitTransition,
};
use repose_ui::*;
use sages_core::{CoreClient, DelayedContent, FfiError};
use serde::{Deserialize, Serialize};
use web_time::Duration;

use super::{core::pad_hv, format};
use crate::{
    l10n,
    request::Request,
    store::{Command, Store},
    symbols::Symbols,
};

const MINUTE_MS: u64 = 60_000;

fn default_kind() -> String {
    "text".to_owned()
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
enum Recovery {
    Edit(String),
    Retry { event: DelayedContent, delay: u64 },
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    account: String,
    room: String,
    id: String,
    body: String,
    send_at: i64,
    created_at: i64,
    cancel_on_reply: bool,
    #[serde(default = "default_kind")]
    kind: String,
    #[serde(default)]
    formatted_body: Option<String>,
    #[serde(default)]
    attachment_json: Option<String>,
    #[serde(default)]
    poll_question: Option<String>,
    #[serde(default)]
    poll_answers: Vec<String>,
    #[serde(default)]
    poll_max_selections: u32,
    #[serde(default)]
    event_type: Option<String>,
    #[serde(default)]
    content_json: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recovery: Option<Recovery>,
}

impl Entry {
    pub fn draft(&self) -> &str {
        match &self.recovery {
            Some(Recovery::Edit(text)) => text,
            _ => &self.body,
        }
    }

    fn same_event(&self, other: &Self) -> bool {
        self.account == other.account && self.room == other.room && self.id == other.id
    }

    fn status(&self) -> Option<String> {
        self.recovery.as_ref().map(|state| {
            l10n::text(match state {
                Recovery::Edit(_) => "editing",
                Recovery::Retry { .. } => "send_failed",
            })
        })
    }

    pub fn is_text(&self) -> bool {
        self.kind == "text"
    }

    fn content(&self) -> Result<DelayedContent, FfiError> {
        match self.kind.as_str() {
            "attachment" => {
                let attachment =
                    serde_json::from_str(self.attachment_json.as_deref().unwrap_or_default())
                        .map_err(|error| FfiError::Msg(error.to_string()))?;
                DelayedContent::attachment(
                    attachment,
                    (!self.body.trim().is_empty()).then(|| self.body.clone()),
                    self.formatted_body.clone(),
                )
            }
            "poll" => DelayedContent::poll(
                self.poll_question.clone().unwrap_or_default(),
                self.poll_answers.clone(),
                self.poll_max_selections,
            ),
            "raw" => DelayedContent::raw(
                self.event_type.clone().unwrap_or_default(),
                self.content_json.as_deref().unwrap_or_default(),
            ),
            "text" => DelayedContent::text(&self.body, self.formatted_body.as_deref()),
            _ => Err(FfiError::Msg(format!(
                "unknown scheduled kind: {}",
                self.kind
            ))),
        }
    }

    async fn prepare(
        core: &CoreClient,
        account: String,
        room: String,
        body: &str,
        payload: &Payload,
    ) -> Result<Self, FfiError> {
        let mut entry = Self {
            account,
            room,
            body: body.trim().to_owned(),
            id: String::new(),
            created_at: 0,
            send_at: 0,
            cancel_on_reply: false,
            kind: default_kind(),
            formatted_body: None,
            attachment_json: None,
            poll_question: None,
            poll_answers: Vec::new(),
            poll_max_selections: 0,
            event_type: None,
            content_json: None,
            recovery: None,
        };
        match payload {
            Payload::Text | Payload::Attachment { .. } => {
                if let Some(parsed) = super::markdown::parse_composer_markdown(&entry.body) {
                    entry.body = parsed.plain_body;
                    entry.formatted_body = Some(parsed.formatted_body);
                }
                if let Payload::Attachment {
                    path,
                    mime,
                    filename,
                    ..
                } = payload
                {
                    entry.kind = "attachment".into();
                    entry.attachment_json = Some(
                        core.upload_attachment_for_delayed(
                            path.clone(),
                            mime.clone(),
                            filename.clone(),
                        )
                        .await?,
                    );
                }
            }
            Payload::RawText | Payload::Edit(_) => {}
            Payload::Poll {
                question,
                answers,
                max_selections,
            } => {
                entry.kind = "poll".into();
                entry.poll_question = Some(question.clone());
                entry.poll_answers = answers.clone();
                entry.poll_max_selections = *max_selections;
            }
            Payload::Raw {
                event_type,
                content_json,
            } => {
                entry.kind = "raw".into();
                entry.event_type = Some(event_type.clone());
                entry.content_json = Some(content_json.clone());
            }
        }
        Ok(entry)
    }
}

#[derive(Clone, PartialEq)]
enum Payload {
    Text,
    RawText,
    Edit(String),
    Attachment {
        selection: uuid::Uuid,
        path: String,
        mime: String,
        filename: String,
    },
    Poll {
        question: String,
        answers: Vec<String>,
        max_selections: u32,
    },
    Raw {
        event_type: String,
        content_json: String,
    },
}

#[derive(Clone, Copy)]
struct Schedule {
    delay: u64,
    cancel_on_reply: bool,
}

#[derive(Clone)]
pub enum MessageAction {
    Reaction(String),
    Vote(String),
    EndPoll,
}

#[derive(Clone)]
pub struct PendingAction {
    room: String,
    event_id: String,
    action: MessageAction,
}

impl PendingAction {
    fn payload(&self) -> (String, Payload) {
        let reference = serde_json::json!({"rel_type": "m.reference", "event_id": self.event_id});
        let (body, event_type, content) = match &self.action {
            MessageAction::Reaction(key) => (
                key.as_str(),
                "m.reaction",
                serde_json::json!({
                    "m.relates_to": {"rel_type": "m.annotation", "event_id": self.event_id, "key": key}
                }),
            ),
            MessageAction::Vote(option) => (
                option.as_str(),
                "org.matrix.msc3381.poll.response",
                serde_json::json!({
                    "org.matrix.msc3381.poll.response": {"answers": [option]},
                    "m.relates_to": reference
                }),
            ),
            MessageAction::EndPoll => (
                "Poll ended",
                "org.matrix.msc3381.poll.end",
                serde_json::json!({
                    "org.matrix.msc1767.text": "Poll ended",
                    "org.matrix.msc3381.poll.end": {},
                    "m.relates_to": reference
                }),
            ),
        };
        (
            body.to_owned(),
            Payload::Raw {
                event_type: event_type.to_owned(),
                content_json: content.to_string(),
            },
        )
    }
}

pub fn schedule_action(store: &Store, room: &str, event_id: &str, action: MessageAction) {
    if store.thread_root_id.get().is_none()
        && store.active_room.get().as_deref() == Some(room)
        && !event_id.trim().is_empty()
    {
        store.schedule_action.set(Some(PendingAction {
            room: room.to_owned(),
            event_id: event_id.to_owned(),
            action,
        }));
    }
}

pub fn send_later_click(
    modifier: Modifier,
    click: impl Fn() + 'static,
    schedule: impl Fn() + 'static,
) -> Modifier {
    modifier.combined_clickable(
        true,
        None,
        None,
        Some(l10n::text("send_later")),
        click,
        Some(schedule),
        None::<fn()>,
    )
}

pub fn message_schedule_overlay(store: &Rc<Store>) -> View {
    let state = remember_with_key("room:schedule-action", SheetState::modal);
    let pending = store.schedule_action.get();
    super::sheets::sync_sheet_request(&state, pending.is_some(), || {
        store.schedule_action.set(None)
    });
    let store = store.clone();
    schedule_sheet(
        state,
        store.settings.get().use_24_hour_time,
        move |schedule| {
            let Some(pending) = &pending else {
                return false;
            };
            if store.active_room.get().as_ref() != Some(&pending.room) {
                return false;
            }
            let (body, payload) = pending.payload();
            let accepted = start(
                &store,
                &pending.room,
                Action::Create {
                    draft: body,
                    body: None,
                    payload,
                    schedule,
                },
            );
            if accepted {
                store.schedule_action.set(None);
            }
            accepted
        },
    )
}

enum Action {
    Create {
        draft: String,
        body: Option<String>,
        payload: Payload,
        schedule: Schedule,
    },
    Remove {
        entry: Entry,
        mode: RemoveMode,
    },
    Reschedule {
        entry: Entry,
        schedule: Schedule,
        retry: Option<DelayedContent>,
    },
    CancelId {
        id: String,
        draft: String,
    },
}

#[derive(Clone, Copy)]
enum RemoveMode {
    Cancel,
    SendNow,
    Edit,
}

pub struct Operation {
    pub account: String,
    room: String,
    action: Action,
}

pub enum Outcome {
    Saved(Entry),
    Removed,
    Failed(String),
    ReplacementFailed(String, DelayedContent),
}

impl Operation {
    fn key(&self) -> String {
        let id = match &self.action {
            Action::Create {
                payload:
                    Payload::Raw {
                        event_type,
                        content_json,
                    },
                ..
            } => {
                return format!(
                    "{}:action:{}:{event_type}:{content_json}",
                    self.account, self.room
                );
            }
            Action::Create {
                payload: Payload::Poll { .. },
                ..
            } => return format!("{}:poll:{}", self.account, self.room),
            Action::Create { .. } => return draft_key(&self.account, &self.room),
            Action::Remove { entry, .. } | Action::Reschedule { entry, .. } => entry.id.as_str(),
            Action::CancelId { id, .. } => id,
        };
        format!("{}:event:{id}", self.account)
    }

    pub async fn execute(&self, core: Option<&CoreClient>) -> Outcome {
        let Some(core) = core else {
            return Outcome::Failed(l10n::text("no_connection"));
        };
        if matches!(
            self.action,
            Action::Create { .. } | Action::Reschedule { .. }
        ) {
            match core.supports_delayed_events().await {
                Ok(true) => {}
                Ok(false) => return Outcome::Failed(l10n::text("send_later_unsupported")),
                Err(error) => return Outcome::Failed(error.to_string()),
            }
        }
        let (mut entry, schedule) = match &self.action {
            Action::Remove { entry, mode } => {
                return match core
                    .update_scheduled_message(entry.id.clone(), matches!(mode, RemoveMode::SendNow))
                    .await
                {
                    Ok(()) => Outcome::Removed,
                    Err(error) => Outcome::Failed(error.to_string()),
                };
            }
            Action::CancelId { id, .. } => {
                return match core.update_scheduled_message(id.clone(), false).await {
                    Ok(()) => Outcome::Removed,
                    Err(error) => Outcome::Failed(error.to_string()),
                };
            }
            Action::Reschedule {
                entry, schedule, ..
            } => (entry.clone(), schedule),
            Action::Create {
                draft,
                body,
                payload,
                schedule,
                ..
            } => {
                let entry = match Entry::prepare(
                    core,
                    self.account.clone(),
                    self.room.clone(),
                    body.as_ref().unwrap_or(draft),
                    payload,
                )
                .await
                {
                    Ok(entry) => entry,
                    Err(error) => return Outcome::Failed(error.to_string()),
                };
                (entry, schedule)
            }
        };
        let room = match core.require_room(&self.room) {
            Ok(room) => room,
            Err(error) => return Outcome::Failed(error.to_string()),
        };
        let retry = match &self.action {
            Action::Reschedule { retry, .. } => retry.as_ref(),
            _ => None,
        };
        let event = match retry.cloned().map_or_else(|| entry.content(), Ok) {
            Ok(event) => event,
            Err(error) => return Outcome::Failed(error.to_string()),
        };
        let replacing = matches!(self.action, Action::Reschedule { .. });
        if replacing
            && retry.is_none()
            && let Err(error) = core.update_scheduled_message(entry.id.clone(), false).await
        {
            return Outcome::Failed(error.to_string());
        }
        entry.id = match event.clone().send(&room, schedule.delay).await {
            Ok(id) => id,
            Err(error) if replacing => return Outcome::ReplacementFailed(error.to_string(), event),
            Err(error) => return Outcome::Failed(error.to_string()),
        };
        entry.created_at = crate::components::format::local_now().timestamp_millis();
        entry.send_at = entry.created_at.saturating_add(schedule.delay as i64);
        entry.cancel_on_reply = schedule.cancel_on_reply;
        entry.recovery = None;
        Outcome::Saved(entry)
    }
}

impl Entry {
    pub fn from_server(account: &str, info: &sages_core::DelayedEventInfo) -> Entry {
        let content: serde_json::Value =
            serde_json::from_str(&info.content_json).unwrap_or(serde_json::Value::Null);
        let body = content
            .get("body")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_owned();
        let msgtype = content.get("msgtype").and_then(|value| value.as_str());
        let is_plain_text = info.event_type == "m.room.message"
            && content.is_object()
            && content.get("body").is_some()
            && content.get("ciphertext").is_none()
            && matches!(msgtype, None | Some("m.text" | "m.notice" | "m.emote"));
        Entry {
            account: account.to_owned(),
            room: info.room_id.clone(),
            id: info.delay_id.clone(),
            body,
            send_at: info.send_at_ms,
            created_at: (info.send_at_ms - info.delay_ms).max(0),
            cancel_on_reply: false,
            kind: if is_plain_text {
                "text".to_owned()
            } else {
                "raw".to_owned()
            },
            formatted_body: content
                .get("formatted_body")
                .and_then(|value| value.as_str())
                .map(str::to_owned),
            attachment_json: None,
            poll_question: None,
            poll_answers: Vec::new(),
            poll_max_selections: 0,
            event_type: Some(info.event_type.clone()),
            content_json: Some(info.content_json.clone()),
            recovery: None,
        }
    }
}

pub fn server_entries(account: &str, infos: &[sages_core::DelayedEventInfo]) -> Vec<Entry> {
    infos
        .iter()
        .map(|info| Entry::from_server(account, info))
        .collect()
}

fn draft_key(account: &str, room: &str) -> String {
    format!("{account}:draft:{room}")
}

pub fn active_entries(store: &Store) -> Vec<Entry> {
    let account = store.active_account.get();
    let now = crate::components::format::local_now().timestamp_millis();
    let mut entries: Vec<_> = store
        .settings
        .get()
        .scheduled_messages
        .into_iter()
        .filter(|entry| {
            account.as_ref() == Some(&entry.account)
                && (entry.recovery.is_some() || entry.send_at > now)
        })
        .collect();
    let known: std::collections::HashSet<String> =
        entries.iter().map(|entry| entry.id.clone()).collect();
    entries.extend(store.scheduled_server.get().into_iter().filter(|entry| {
        account.as_ref() == Some(&entry.account)
            && entry.send_at > now
            && !known.contains(&entry.id)
    }));
    entries.sort_by_key(|entry| entry.send_at);
    entries
}

pub fn list_view(store: &Rc<Store>, entries: &[Entry]) -> View {
    let rooms = store.rooms.get();
    let mut rows = vec![super::core::section_header(
        l10n::text("send_later"),
        Some(entries.len()),
        Some(
            Icon(Symbols::schedule)
                .size(Sp(18.0))
                .color(theme().primary),
        ),
    )];
    for entry in entries {
        let when = entry.status().unwrap_or_else(|| {
            format::format_pinned_timestamp(
                entry.send_at as u64,
                store.settings.get().use_24_hour_time,
            )
        });
        let detail = rooms
            .iter()
            .find(|room| room.room_id == entry.room)
            .map_or_else(|| when.clone(), |room| format!("{} · {when}", room.name));
        let (open_store, cancel_store, entry) = (store.clone(), store.clone(), entry.clone());
        let room = entry.room.clone();
        rows.push(ListItem(
            display_body(entry.draft()),
            Some(detail),
            None,
            None,
            Some(
                IconButton(
                    Icon(Symbols::close),
                    move || {
                        if entry.recovery.is_some() {
                            discard(&cancel_store, &entry);
                            return;
                        }
                        start(
                            &cancel_store,
                            &entry.room,
                            Action::Remove {
                                entry: entry.clone(),
                                mode: RemoveMode::Cancel,
                            },
                        );
                    },
                    Default::default(),
                )
                .semantics(Semantics::new(Role::Button).with_label(l10n::text("cancel"))),
            ),
            Some(Rc::new({
                let fallback = rooms
                    .iter()
                    .find(|entry| entry.room_id == room)
                    .map_or_else(|| room.clone(), |entry| entry.name.clone());
                move || {
                    let _ = open_store.commands.send(Command::OpenScheduledRoom {
                        room_id: room.clone(),
                        fallback: fallback.clone(),
                    });
                }
            })),
            None,
            ListItemConfig::default(),
        ));
        rows.push(super::core::list_item_divider());
    }
    crate::screens::layout::scrolling(
        "rooms:scheduled",
        Column(Modifier::new().fill_max_width()).with_children(rows),
    )
}

fn room_entries(store: &Store, room: &str) -> Vec<Entry> {
    let editing = store.scheduled_edit.get();
    active_entries(store)
        .into_iter()
        .filter(|entry| {
            entry.room == room
                && !editing
                    .as_ref()
                    .is_some_and(|active| entry.same_event(active))
        })
        .collect()
}

fn start(store: &Store, room: &str, action: Action) -> bool {
    let Some(account) = store.active_account.get() else {
        return false;
    };
    if let Action::Remove { entry, .. } | Action::Reschedule { entry, .. } = &action
        && (entry.account != account || entry.room != room)
    {
        return false;
    }
    let operation = Operation {
        account,
        room: room.to_owned(),
        action,
    };
    let key = operation.key();
    let mut pending = store.scheduled_pending.get();
    if pending.contains(&key) {
        return false;
    }
    if store.commands.send(Command::Scheduled(operation)).is_ok() {
        pending.insert(key);
        store.scheduled_pending.set(pending);
        true
    } else {
        crate::app::show_snackbar(l10n::text("no_connection"));
        false
    }
}

pub fn save_edit(store: &Store) {
    let Some(edit) = store.scheduled_edit.get() else {
        return;
    };
    let text = store.message_text.get();
    let needs_change = store
        .settings
        .get()
        .scheduled_messages
        .iter()
        .any(|e| e.same_event(&edit) && e.draft() != text);
    if needs_change {
        store.update_settings(|settings| {
            if let Some(entry) = settings
                .scheduled_messages
                .iter_mut()
                .find(|e| e.same_event(&edit))
            {
                entry.recovery = if text == entry.body {
                    if matches!(&entry.recovery, Some(Recovery::Edit(_))) {
                        None
                    } else {
                        entry.recovery.clone()
                    }
                } else {
                    Some(Recovery::Edit(text))
                };
            }
        });
    }
}

pub fn resume_edit(store: &Store, room: &str) {
    if store.scheduled_edit.get().is_none()
        && let Some(edit) = room_entries(store, room)
            .into_iter()
            .find(|e| matches!(e.recovery, Some(Recovery::Edit(_))))
    {
        store.begin_scheduled_edit(edit);
    }
}

pub fn discard(store: &Store, entry: &Entry) {
    if store.active_account.get().as_ref() != Some(&entry.account)
        || store
            .scheduled_pending
            .get()
            .contains(&format!("{}:event:{}", entry.account, entry.id))
        || pending(store, &entry.room)
    {
        return;
    }
    if store
        .scheduled_edit
        .get()
        .is_some_and(|e| e.same_event(entry))
    {
        store.finish_scheduling(&entry.room);
    }
    store.update_settings(|settings| {
        settings
            .scheduled_messages
            .retain(|e| !e.same_event(entry) || e.recovery.is_none());
    });
}

fn retry(store: &Store, entry: &Entry) {
    if !store.settings.get().scheduled_messages.contains(entry) {
        return;
    }
    if let Some(Recovery::Retry { event, delay }) = &entry.recovery {
        start(
            store,
            &entry.room,
            Action::Reschedule {
                entry: entry.clone(),
                schedule: Schedule {
                    delay: *delay,
                    cancel_on_reply: entry.cancel_on_reply,
                },
                retry: Some(event.clone()),
            },
        );
    }
}

fn refresh_server(store: &Store, account: String, removed: impl Fn(&str) -> bool) {
    let mut server = store.scheduled_server.get();
    server.retain(|entry| entry.account != account || !removed(&entry.id));
    store.scheduled_server.set(server);
    let revision = store.scheduled_revision.get().wrapping_add(1);
    store.scheduled_revision.set(revision);
    let _ = store
        .commands
        .send(Command::RefreshServerScheduled { account, revision });
}

pub fn complete(
    store: &Rc<Store>,
    operation: Operation,
    outcome: Outcome,
    guard: Option<sages_core::driver::SessionGuard>,
) {
    let current_session = guard.as_ref().is_none_or(|guard| guard.is_current());
    if current_session {
        let mut pending = store.scheduled_pending.get();
        pending.remove(&operation.key());
        store.scheduled_pending.set(pending);
    }
    if !store
        .accounts
        .get()
        .iter()
        .any(|account| account.id == operation.account)
    {
        return;
    }
    let active_account =
        current_session && store.active_account.get().as_ref() == Some(&operation.account);
    let active_room = active_account
        && store.active_room.get().as_ref() == Some(&operation.room)
        && store.thread_root_id.get().is_none();
    let mut recovery = None;
    let saved = match outcome {
        Outcome::Failed(error) => {
            if active_account {
                crate::app::show_snackbar(error);
            }
            return;
        }
        Outcome::ReplacementFailed(error, event) => {
            if let Action::Reschedule {
                entry, schedule, ..
            } = &operation.action
            {
                let mut failed = entry.clone();
                failed.cancel_on_reply = schedule.cancel_on_reply;
                failed.recovery = Some(Recovery::Retry {
                    event,
                    delay: schedule.delay,
                });
                recovery = Some(failed.clone());
                if active_account {
                    let store = Rc::downgrade(store);
                    crate::app::show_retry(error, move || {
                        if let Some(store) = store.upgrade()
                            && guard.as_ref().is_some_and(|guard| guard.is_current())
                        {
                            retry(&store, &failed);
                        }
                    });
                }
            }
            None
        }
        Outcome::Removed => {
            if let Action::Remove {
                entry,
                mode: RemoveMode::Edit,
            } = &operation.action
            {
                let mut edit = entry.clone();
                edit.recovery = Some(Recovery::Edit(entry.body.clone()));
                recovery = Some(edit);
            }
            None
        }
        Outcome::Saved(entry) => Some(entry),
    };
    if active_room
        && matches!(&operation.action, Action::Create { .. })
        && let Some(entry) = &saved
    {
        crate::app::show_snackbar(l10n::text_with("scheduled_message_saved", &[&entry.id]));
    }
    store.update_settings(|settings| {
        let entries = &mut settings.scheduled_messages;
        match &operation.action {
            Action::Create {
                payload: Payload::Edit(id),
                ..
            } => {
                entries.retain(|e| e.account != operation.account || e.id != *id);
            }
            Action::Create { .. } => {}
            Action::Remove { entry, .. } | Action::Reschedule { entry, .. } => {
                entries.retain(|item| item.account != entry.account || item.id != entry.id);
            }
            Action::CancelId { id, .. } => {
                entries.retain(|item| item.account != operation.account || item.id != *id);
            }
        }
        if let Some(entry) = saved {
            entries.push(entry);
        }
        if let Some(entry) = recovery.clone() {
            entries.push(entry);
        }
    });
    if active_account {
        refresh_server(store, operation.account.clone(), |id| {
            match &operation.action {
                Action::Remove { entry, .. } | Action::Reschedule { entry, .. } => id == entry.id,
                Action::CancelId { id: canceled, .. } => id == canceled,
                Action::Create { .. } => false,
            }
        });
    }
    if let Action::Create {
        draft,
        payload: Payload::Text | Payload::RawText | Payload::Attachment { .. },
        ..
    }
    | Action::CancelId { draft, .. } = &operation.action
    {
        store.clear_scheduled_draft(&operation.account, &operation.room, draft);
    }
    if let Action::Create {
        payload: Payload::Attachment { selection, .. },
        ..
    } = &operation.action
        && active_account
    {
        store
            .attachments
            .update(|items| items.retain(|item| item.selection != *selection));
    }
    if !active_room {
        return;
    }
    match operation.action {
        Action::Create {
            payload: Payload::Edit(id),
            draft,
            ..
        } if store.scheduled_edit.get().is_some_and(|e| e.id == id) => {
            let current = store.message_text.get();
            store.finish_scheduling(&operation.room);
            if current != draft {
                store.message_text.set(current.clone());
                store.save_room_draft(&operation.room, &current);
            }
        }
        Action::Remove {
            entry,
            mode: RemoveMode::Edit,
        } if entry.is_text()
            && store.editing.get().is_none()
            && store.scheduled_edit.get().is_none() =>
        {
            if let Some(edit) = recovery {
                store.begin_scheduled_edit(edit);
            }
        }
        _ => {}
    }
}

pub fn cancel_on_new_message(store: &Store, room: &str, arrivals: &[sages_core::MessageEvent]) {
    let Some(user) = store.active_user_id() else {
        return;
    };
    let Some(latest) = arrivals
        .iter()
        .filter(|message| message.sender != user && message.timestamp_ms > 0)
        .map(|message| message.timestamp_ms)
        .max()
    else {
        return;
    };
    for entry in room_entries(store, room) {
        if entry.recovery.is_none() && entry.cancel_on_reply && latest >= entry.created_at as u64 {
            start(
                store,
                room,
                Action::Remove {
                    entry,
                    mode: RemoveMode::Cancel,
                },
            );
        }
    }
}

pub fn forget_fired(store: &Store, arrivals: &[sages_core::MessageEvent]) {
    let fired: std::collections::HashSet<_> = arrivals
        .iter()
        .filter_map(|message| message.delay_id.as_deref())
        .filter(|id| !id.trim().is_empty())
        .map(ToOwned::to_owned)
        .collect();
    if fired.is_empty() {
        return;
    }
    let Some(account) = store.active_account.get() else {
        return;
    };
    let matches = |entry: &Entry| entry.account == account && fired.contains(&entry.id);
    if !store.settings.get().scheduled_messages.iter().any(&matches)
        && !store.scheduled_server.get().iter().any(matches)
    {
        return;
    }
    store.update_settings(|settings| {
        settings
            .scheduled_messages
            .retain(|entry| entry.account != account || !fired.contains(&entry.id));
    });
    refresh_server(store, account, |id| fired.contains(id));
}

pub fn editing(store: &Store, room: &str) -> bool {
    store.scheduled_edit.get().is_some_and(|entry| {
        entry.room == room && store.active_account.get().as_ref() == Some(&entry.account)
    })
}

pub fn pending(store: &Store, room: &str) -> bool {
    store.active_account.get().is_some_and(|account| {
        store
            .scheduled_pending
            .get()
            .contains(&draft_key(&account, room))
    })
}

pub fn confirm_edit(store: &Store, room: &str) {
    if let Some(entry) = store.scheduled_edit.get() {
        let draft = store.message_text.get();
        if draft.trim().is_empty() {
            return;
        }
        start(
            store,
            room,
            Action::Create {
                draft,
                body: None,
                payload: Payload::Edit(entry.id.clone()),
                schedule: Schedule {
                    delay: (entry.send_at - entry.created_at).max(MINUTE_MS as i64) as u64,
                    cancel_on_reply: entry.cancel_on_reply,
                },
            },
        );
    }
}

pub fn handle_command(store: &Store, room: &str, draft: &str) -> bool {
    let mut tokens = draft.trim().splitn(2, char::is_whitespace);
    let command = tokens.next().unwrap_or_default();
    let arguments = tokens.next().unwrap_or_default().trim();
    match command {
        "/later" => {
            let mut arguments = arguments.splitn(2, char::is_whitespace);
            let minutes = arguments.next().and_then(|value| value.parse::<u64>().ok());
            let body = arguments.next().unwrap_or_default().trim();
            if let Some(minutes) =
                minutes.filter(|minutes| (1..=525_600).contains(minutes) && !body.is_empty())
            {
                start(
                    store,
                    room,
                    Action::Create {
                        draft: draft.to_owned(),
                        body: Some(body.to_owned()),
                        payload: Payload::RawText,
                        schedule: Schedule {
                            delay: MINUTE_MS * minutes,
                            cancel_on_reply: true,
                        },
                    },
                );
            } else {
                crate::app::show_snackbar(l10n::text("send_later_command_usage"));
            }
            true
        }
        "/latercancel" => {
            if arguments.is_empty() {
                crate::app::show_snackbar(l10n::text("cancel_later_command_usage"));
            } else {
                start(
                    store,
                    room,
                    Action::CancelId {
                        id: arguments.to_owned(),
                        draft: draft.to_owned(),
                    },
                );
            }
            true
        }
        _ => false,
    }
}

pub fn capability_sheet_result(
    capability: &Request<bool>,
    sheet: &SheetState,
    available: bool,
) -> Option<bool> {
    match capability.take()? {
        Ok(supported) if *supported && available => {
            sheet.show();
            Some(true)
        }
        Ok(supported) if !*supported => {
            crate::app::show_snackbar(l10n::text("send_later_unsupported"));
            Some(false)
        }
        Ok(_) => None,
        Err(error) => {
            crate::app::show_snackbar(error);
            Some(false)
        }
    }
}

pub fn composer_controls(
    store: &Rc<Store>,
    room: &str,
    available: bool,
) -> (Rc<dyn Fn()>, Option<View>, View) {
    let sheet = remember_with_key(format!("schedule:composer:{room}"), SheetState::modal);
    let capability = remember_with_key(format!("schedule:capability:{room}"), Request::<bool>::new);
    let _ = capability_sheet_result(&capability, &sheet, available);
    let open: Rc<dyn Fn()> = Rc::new({
        let store = store.clone();
        move || {
            if !capability.pending() {
                capability.start(&store, |core| async move {
                    core.supports_delayed_events().await
                });
            }
        }
    });
    let button = if available && store.settings.get().show_send_later_button {
        let open = open.clone();
        Some(
            IconButton(
                Icon(Symbols::schedule).size(Sp(24.0)),
                move || open(),
                Default::default(),
            )
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("send_later"))),
        )
    } else {
        None
    };
    let overlay = if available {
        let (store, room) = (store.clone(), room.to_owned());
        let use_24_hour = store.settings.get().use_24_hour_time;
        schedule_sheet(sheet, use_24_hour, move |schedule| {
            let attachments = store.attachments.get();
            if attachments.len() > 1 {
                crate::app::show_snackbar(l10n::text("schedule_one_attachment"));
                return false;
            }
            let attachment = attachments.first().cloned();
            let payload = match attachment.as_ref() {
                Some(att) => Payload::Attachment {
                    selection: att.selection,
                    path: att.path.clone(),
                    mime: att.mime.clone(),
                    filename: att.file_name.clone(),
                },
                None => Payload::Text,
            };
            start(
                &store,
                &room,
                Action::Create {
                    draft: store.message_text.get(),
                    body: None,
                    payload,
                    schedule,
                },
            )
        })
    } else {
        sheet.dismiss();
        hidden_schedule_sheet(sheet)
    };
    (open, button, overlay)
}

pub fn poll_schedule_overlay(
    store: &Rc<Store>,
    room: &str,
    state: Rc<SheetState>,
    definition: &sages_core::PollDefinition,
) -> View {
    let (store, room) = (store.clone(), room.to_owned());
    let use_24_hour = store.settings.get().use_24_hour_time;
    let (question, answers, max_selections) = (
        definition.question.clone(),
        definition.answers.clone(),
        definition.max_selections,
    );
    schedule_sheet(state, use_24_hour, move |schedule| {
        let accepted = start(
            &store,
            &room,
            Action::Create {
                draft: question.clone(),
                body: Some(question.clone()),
                payload: Payload::Poll {
                    question: question.clone(),
                    answers: answers.clone(),
                    max_selections,
                },
                schedule,
            },
        );
        if accepted {
            store.poll_editor.set(None);
        }
        accepted
    })
}

pub fn location_schedule_overlay(
    store: &Rc<Store>,
    room: &str,
    state: Rc<SheetState>,
    geo_uri: String,
    on_chosen: Rc<dyn Fn()>,
) -> View {
    let (store, room) = (store.clone(), room.to_owned());
    let use_24_hour = store.settings.get().use_24_hour_time;
    schedule_sheet(state, use_24_hour, move |schedule| {
        let content = serde_json::json!({
            "msgtype": "m.location",
            "body": "Location",
            "geo_uri": geo_uri,
        });
        let accepted = start(
            &store,
            &room,
            Action::Create {
                draft: geo_uri.clone(),
                body: Some("Location".to_owned()),
                payload: Payload::Raw {
                    event_type: "m.room.message".to_owned(),
                    content_json: content.to_string(),
                },
                schedule,
            },
        );
        if accepted {
            on_chosen();
        }
        accepted
    })
}

pub fn timeline_section(store: &Rc<Store>, room: &str) -> (Option<View>, View) {
    let entries = room_entries(store, room);
    let expanded = remember_with_key(format!("schedule:expanded:{room}"), || signal(true));
    let selected = remember_with_key(format!("schedule:selected:{room}"), || {
        signal(None::<Entry>)
    });
    let reschedule = remember_with_key(format!("schedule:reschedule:{room}"), SheetState::modal);
    let overlay = if let Some(entry) = selected.get().filter(|selected| entries.contains(selected))
    {
        let (store, room) = (store.clone(), room.to_owned());
        let use_24_hour = store.settings.get().use_24_hour_time;
        schedule_sheet(reschedule.clone(), use_24_hour, move |schedule| {
            start(
                &store,
                &room,
                Action::Reschedule {
                    entry: entry.clone(),
                    schedule,
                    retry: None,
                },
            )
        })
    } else {
        reschedule.dismiss();
        hidden_schedule_sheet(reschedule.clone())
    };
    if entries.is_empty() {
        return (None, overlay);
    }
    let visible = expanded.get();
    let rotation = animate_f32(
        format!("schedule:arrow:{room}"),
        if visible { std::f32::consts::PI } else { 0.0 },
        AnimationSpec::tween(Duration::from_millis(250), Easing::FastOutSlowIn),
    );
    let flip = {
        let expanded = expanded.clone();
        move || expanded.set(!expanded.get())
    };
    let toggle = Button(
        Modifier::new().semantics(
            Semantics::new(Role::Button)
                .with_label(l10n::text("send_later"))
                .with_expanded(visible),
        ),
        flip,
        ButtonConfig {
            container_color: Some(theme().secondary_container),
            content_color: Some(theme().on_secondary_container),
            content_padding: Some(pad_hv(Dp(16.0), Dp(8.0))),
            shape_radius: Dp(50.0),
            ..Default::default()
        },
        || {
            Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                Text(l10n::text("send_later")),
                Box(Modifier::new().size(Dp(18.0), Dp(18.0)).rotate(rotation))
                    .child(Icon(Symbols::keyboard_arrow_down).size(Sp(18.0))),
            ))
        },
    );
    let cards = AnimatedVisibilityLazy(
        visible,
        || {
            let rows = entries
                .into_iter()
                .map(|entry| {
                    let key = format!("schedule:{}:{}", entry.account, entry.id);
                    repose_core::runtime::keyed(key, || {
                        Box(Modifier::new()
                            .fill_max_width()
                            .padding_values(pad_hv(Dp(12.0), Dp(8.0))))
                        .child(scheduled_card(
                            store,
                            entry,
                            selected.clone(),
                            reschedule.clone(),
                        ))
                    })
                })
                .collect::<Vec<_>>();
            Column(Modifier::new().fill_max_width()).with_children(rows)
        },
        AnimatedVisibilityConfig {
            key: format!("schedule:cards:{room}"),
            enter: EnterTransition::fade_in() + EnterTransition::expand_vertically(),
            exit: ExitTransition::fade_out() + ExitTransition::shrink_vertically(),
            ..Default::default()
        },
    );
    let section = Column(
        Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER)
            .clip_to_bounds()
            .animate_content_size(AnimationSpec::spring(SpringSpec::new(1.0, 400.0))),
    )
    .child((toggle, cards));
    (Some(section), overlay)
}

fn scheduled_card(
    store: &Rc<Store>,
    entry: Entry,
    selected: Rc<Signal<Option<Entry>>>,
    reschedule: Rc<SheetState>,
) -> View {
    if let Some(recovery) = &entry.recovery {
        let editing = matches!(recovery, Recovery::Edit(_));
        let (resume, item) = (store.clone(), entry.clone());
        let (remove, discarded) = (store.clone(), entry.clone());
        return ListItem(
            display_body(entry.draft()),
            Some(l10n::text(if editing { "edit" } else { "retry" })),
            None,
            Some(Icon(Symbols::schedule)),
            Some(
                IconButton(
                    Icon(Symbols::delete),
                    move || discard(&remove, &discarded),
                    Default::default(),
                )
                .semantics(
                    Semantics::new(Role::Button).with_label(l10n::text("delete_without_sending")),
                ),
            ),
            Some(Rc::new(move || {
                if editing {
                    resume.begin_scheduled_edit(item.clone());
                } else {
                    retry(&resume, &item);
                }
            })),
            None,
            ListItemConfig::default(),
        );
    }
    let actions = remember_with_key(
        format!("schedule:actions:{}:{}", entry.account, entry.id),
        || SheetState::new(Dp(260.0)),
    );
    let open = Rc::new({
        let entry = entry.clone();
        move || {
            selected.set(Some(entry.clone()));
            reschedule.show();
        }
    });
    let th = theme();
    let date = format::format_date(entry.send_at as u64);
    let clock = format::format_time(entry.send_at as u64, store.settings.get().use_24_hour_time);
    let show_actions = actions.clone();
    let card = Column(send_later_click(
        Modifier::new()
            .max_width(Dp(320.0))
            .clip_rounded(Dp(16.0))
            .border_dashed(Dp(2.0), th.outline, Dp(16.0), Dp(8.0), Dp(6.0))
            .background(th.surface_container_low.with_alpha_f32(0.5))
            .padding_values(pad_hv(Dp(12.0), Dp(8.0)))
            .semantics(Semantics::new(Role::Button)),
        {
            let open = open.clone();
            move || open()
        },
        move || show_actions.show(),
    ))
    .child((
        Text(display_body(&entry.body))
            .max_lines(4)
            .overflow_ellipsize(),
        Text(format!("{date} {clock}")).type_style(th.typography.body_small),
    ));
    let remove_row = |label: &'static str, icon: Symbol, mode: RemoveMode| {
        let (store, entry, actions) = (store.clone(), entry.clone(), actions.clone());
        ListItem(
            l10n::text(label),
            None,
            None,
            Some(Icon(icon)),
            None,
            Some(Rc::new(move || {
                actions.dismiss();
                start(
                    &store,
                    &entry.room,
                    Action::Remove {
                        entry: entry.clone(),
                        mode,
                    },
                );
            })),
            None,
            ListItemConfig::default(),
        )
    };
    let mut rows = vec![remove_row("send_now", Symbols::send, RemoveMode::SendNow)];
    if entry.is_text() {
        rows.push(remove_row("edit", Symbols::edit, RemoveMode::Edit));
    }
    let (open, actions) = (open.clone(), actions.clone());
    let dismiss = actions.clone();
    rows.push(ListItem(
        l10n::text("reschedule"),
        None,
        None,
        Some(Icon(Symbols::schedule)),
        None,
        Some(Rc::new(move || {
            dismiss.dismiss();
            open();
        })),
        None,
        ListItemConfig::default(),
    ));
    rows.push(remove_row(
        "delete_without_sending",
        Symbols::delete,
        RemoveMode::Cancel,
    ));
    let action_sheet = ModalBottomSheet(
        actions,
        Modifier::new(),
        Column(
            Modifier::new()
                .fill_max_width()
                .padding_values(repose_core::PaddingValues {
                    bottom: crate::theme::spacing::XL,
                    ..Default::default()
                }),
        )
        .with_children(rows),
        Default::default(),
    );
    let card_row = Row(Modifier::new()
        .fill_max_width()
        .justify_content(JustifyContent::END))
    .child((card,));
    ZStack(Modifier::new().fill_max_width()).child((card_row, action_sheet))
}

fn hidden_schedule_sheet(state: Rc<SheetState>) -> View {
    let date = remember_with_key(state.key("date-dialog"), DialogState::new);
    let time = remember_with_key(state.key("time-dialog"), DialogState::new);
    ZStack(Modifier::new()).child((
        ModalBottomSheet(
            state,
            Modifier::new(),
            Space(Modifier::new()),
            Default::default(),
        ),
        super::core::dismiss_dialog(date),
        super::core::dismiss_dialog(time),
    ))
}

fn schedule_sheet(
    state: Rc<SheetState>,
    use_24_hour: bool,
    choose: impl Fn(Schedule) -> bool + 'static,
) -> View {
    if !state.is_visible() {
        return hidden_schedule_sheet(state);
    }
    let cancel_on_reply = remember_with_key(state.key("cancel-on-reply"), || signal(true));
    let now = crate::components::format::local_now();
    let today = now.date_naive();
    let date_dialog = remember_with_key(state.key("date-dialog"), DialogState::new);
    let time_dialog = remember_with_key(state.key("time-dialog"), DialogState::new);
    let date = remember_with_key(state.key("date"), || signal(today));
    let choose = Rc::new({
        let state = state.clone();
        let cancel_on_reply = cancel_on_reply.clone();
        move |delay| {
            if choose(Schedule {
                delay,
                cancel_on_reply: cancel_on_reply.get(),
            }) {
                state.dismiss();
            }
        }
    });
    let next_day = |weekday: u32| {
        today + Days::new(((weekday + 7 - today.weekday().num_days_from_monday()) % 7).into())
    };
    let options = [
        ("send_later_in_an_hour", Symbols::schedule, 3_600_000),
        ("send_later_in_two_hours", Symbols::history, 7_200_000),
        (
            "send_later_this_evening",
            Symbols::bedtime,
            delay_until(today, 18, 0),
        ),
        (
            "send_later_tomorrow",
            Symbols::sunny,
            delay_until(today + Days::new(1), 9, 0),
        ),
        (
            "send_later_next_weekend",
            Symbols::calendar_month,
            delay_until(next_day(6), 9, 0),
        ),
        (
            "send_later_next_week",
            Symbols::date_range,
            delay_until(next_day(0), 9, 0),
        ),
    ];
    let mut rows: Vec<_> = options
        .into_iter()
        .map(|(label, icon, delay)| {
            let choose = choose.clone();
            ListItem(
                l10n::text(label),
                Some(format::format_time(
                    (now.timestamp_millis() + delay as i64) as u64,
                    true,
                )),
                None,
                Some(Icon(icon)),
                None,
                Some(Rc::new(move || choose(delay))),
                None,
                ListItemConfig {
                    supporting_font_size: Some(theme().typography.body_small.font_size),
                    supporting_line_height: Some(theme().typography.body_small.line_height),
                    ..Default::default()
                },
            )
        })
        .collect();
    rows.push(ListItem(
        l10n::text("send_later_pick_date_and_time"),
        None,
        None,
        Some(Icon(Symbols::event)),
        None,
        Some(Rc::new({
            let dialog = date_dialog.clone();
            move || dialog.show()
        })),
        None,
        ListItemConfig::default(),
    ));
    let checked = cancel_on_reply.get();
    let content = Column(
        Modifier::new()
            .fill_max_width()
            .padding_values(pad_hv(Dp(16.0), Dp::ZERO)),
    )
    .child((
        Text(l10n::text("schedule_message")).type_style(theme().typography.title_medium),
        super::sheets::scroll_sheet_content(
            &state,
            Column(Modifier::new().fill_max_width()).with_children(rows),
        ),
        HorizontalDivider(DividerConfig::default()),
        Row(Modifier::new()
            .fill_max_width()
            .padding_values(pad_hv(Dp::ZERO, Dp(12.0)))
            .gap(Dp(8.0))
            .align_items(AlignItems::CENTER))
        .child((
            Icon(Symbols::mail),
            Text(l10n::text("send_later_cancel_on_new_message"))
                .type_style(theme().typography.body_medium)
                .modifier(Modifier::new().weight(1.0)),
            Switch(
                checked,
                move |checked| cancel_on_reply.set(checked),
                Default::default(),
            ),
        )),
    ));
    let sheet = ModalBottomSheet(state, Modifier::new(), content, Default::default());
    let date_picker = if date_dialog.is_visible() {
        let calendar = remember_with_key(date_dialog.key("calendar"), DatePickerState::unselected);
        DatePickerDialog(
            date_dialog,
            calendar,
            Rc::new({
                let (date, time_dialog) = (date.clone(), time_dialog.clone());
                move |year, month, day| {
                    if let Some(chosen) = NaiveDate::from_ymd_opt(year, month, day) {
                        date.set(chosen);
                        time_dialog.show();
                    }
                }
            }),
            Rc::new(|| {}),
            DatePickerDialogConfig {
                confirm_label: l10n::text("next"),
                dismiss_label: l10n::text("cancel"),
                ..Default::default()
            },
        )
    } else {
        super::core::dismiss_dialog(date_dialog)
    };
    let picker = if time_dialog.is_visible() {
        let use_24_hour = remember_with_key(time_dialog.key("hour-cycle"), || {
            crate::platform::system_uses_24_hour_time().unwrap_or(use_24_hour)
        });
        let time = remember_with_key(time_dialog.key("time"), || TimePickerState::new(0, 0));
        let title = Text(l10n::text("send_later_pick_date_and_time"))
            .type_style(theme().typography.label_medium)
            .color(theme().on_surface_variant);
        let submit = move |hour, minute| choose(delay_until(date.get(), hour, minute));
        if *use_24_hour {
            let cancel = time_dialog.clone();
            let confirm = time_dialog.clone();
            TimePicker24HourDialog(
                time_dialog,
                time.clone(),
                title,
                TextButton(
                    Modifier::new(),
                    move || cancel.dismiss(),
                    Default::default(),
                    || Text(l10n::text("cancel")),
                ),
                TextButton(
                    Modifier::new(),
                    move || {
                        let (hour, minute) = time.selected_time();
                        confirm.dismiss();
                        submit(hour, minute);
                    },
                    Default::default(),
                    || Text(l10n::text("send")),
                ),
            )
        } else {
            TimePickerDialog(
                time_dialog,
                time,
                Rc::new(submit),
                Rc::new(|| {}),
                TimePickerDialogConfig {
                    title: Some(title),
                    show_mode_toggle: false,
                    confirm_label: l10n::text("send"),
                    dismiss_label: l10n::text("cancel"),
                    ..Default::default()
                },
            )
        }
    } else {
        super::core::dismiss_dialog(time_dialog)
    };
    ZStack(Modifier::new()).child((sheet, date_picker, picker))
}

fn delay_until(date: NaiveDate, hour: u32, minute: u32) -> u64 {
    let now = crate::components::format::local_now();
    date.and_hms_opt(hour, minute, 0)
        .and_then(|date| crate::components::format::local_from_naive(&date))
        .map_or(MINUTE_MS, |target| {
            (target - now).num_milliseconds().max(MINUTE_MS as i64) as u64
        })
}

fn display_body(draft: &str) -> String {
    draft.replace(sages_core::ROOM_MENTION_LINK, "@room")
}

#[cfg(test)]
mod tests {
    use super::Entry;

    #[test]
    fn stored_entries_without_kind_are_still_text() {
        let old = r#"{"account":"a","room":"!r","id":"d","body":"hi","send_at":1,"created_at":0,"cancel_on_reply":true}"#;
        let entry: Entry = serde_json::from_str(old).unwrap();
        assert!(entry.is_text());
        assert_eq!(entry.draft(), "hi");
    }

    #[test]
    fn scheduled_entry_kind_survives_a_round_trip() {
        let entry = Entry {
            account: "a".into(),
            room: "!r".into(),
            id: "d".into(),
            body: "poll".into(),
            send_at: 1,
            created_at: 0,
            cancel_on_reply: true,
            kind: "poll".into(),
            formatted_body: None,
            attachment_json: None,
            poll_question: Some("poll".into()),
            poll_answers: vec!["yes".into(), "no".into()],
            poll_max_selections: 1,
            event_type: None,
            content_json: None,
            recovery: None,
        };
        let json = serde_json::to_string(&entry).unwrap();
        let decoded: Entry = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.poll_question.as_deref(), Some("poll"));
        assert_eq!(decoded.poll_answers.len(), 2);
        assert!(!decoded.is_text());
    }
}
