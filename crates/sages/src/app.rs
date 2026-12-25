use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use web_time::Duration;

use repose_core::prelude::*;

use sages_core::ConnectionState;
use sages_core::MessageEvent;
use sages_core::TimelineDiffKind;

use repose_core::{PaddingValues, RenderContext};
use repose_material::material3::{
    CircularProgressIndicator, CircularProgressIndicatorConfig, DialogState, MaterialTheme,
    SnackbarDuration, VerticalDivider, show_simple_snackbar,
};
use repose_navigation::{
    TransitionDir,
    scene::{SceneMotion, SceneTransitionHostWithMotion},
};
use repose_ui::overlay::{SnackbarAction, SnackbarController, SnackbarRequest};
use repose_ui::{Box as UiBox, Center, Column, Row, Text, TextStyle as _, ViewExt, ZStack};

use crate::accounts::StoredAccount;
use crate::screens::{
    about, bookmarks, connect, developer_tools, discover, forward_picker, image_pack_editor,
    join_room, media_cache, media_gallery, message_menu, notification_rules, quick_reactions,
    room_info, rooms, search, security, settings, space_detail, space_settings, spaces, thread,
    timeline, wallpaper,
};
use crate::store::{Command, CredentialPurpose, Event, QrPhase, Route, Store};

fn mutate_timeline_items(items: &mut Vec<MessageEvent>, diff: TimelineDiffKind) {
    match diff {
        TimelineDiffKind::Reset { values } => *items = values,
        TimelineDiffKind::Append { values } => items.extend(values),
        TimelineDiffKind::PushBack { value } => items.push(value),
        TimelineDiffKind::PushFront { value } => items.insert(0, value),
        TimelineDiffKind::PopBack => {
            items.pop();
        }
        TimelineDiffKind::PopFront => {
            if !items.is_empty() {
                items.remove(0);
            }
        }
        TimelineDiffKind::Truncate { length } => items.truncate(length as usize),
        TimelineDiffKind::Clear => items.clear(),
        TimelineDiffKind::InsertNear {
            predecessor_item_id,
            successor_item_id,
            value,
        } => {
            if let Some(existing) = items.iter_mut().find(|m| m.item_id == value.item_id) {
                *existing = value;
            } else {
                let pos = successor_item_id
                    .as_ref()
                    .and_then(|id| items.iter().position(|m| &m.item_id == id))
                    .or_else(|| {
                        predecessor_item_id
                            .as_ref()
                            .and_then(|id| items.iter().position(|m| &m.item_id == id))
                            .map(|p| p + 1)
                    })
                    .unwrap_or_else(|| {
                        items.partition_point(|m| m.timestamp_ms <= value.timestamp_ms)
                    });
                items.insert(pos.min(items.len()), value);
            }
        }
        TimelineDiffKind::UpdateByItemId { item_id, value }
        | TimelineDiffKind::UpsertByItemId { item_id, value } => {
            if let Some(existing) = items.iter_mut().find(|m| m.item_id == item_id) {
                *existing = value;
            } else {
                items.push(value);
            }
        }
        TimelineDiffKind::RemoveByItemId { item_id } => items.retain(|m| m.item_id != item_id),
    }
}

fn apply_timeline_diff(messages: &Signal<Rc<Vec<MessageEvent>>>, diff: TimelineDiffKind) {
    let mut items = (*messages.get()).clone();
    mutate_timeline_items(&mut items, diff);
    messages.set(Rc::new(items));
}

thread_local! {
    static SNACKBARS: std::cell::RefCell<std::rc::Weak<SnackbarController>> =
        const { std::cell::RefCell::new(std::rc::Weak::new()) };
}

fn post_snackbar(message: String, copy: bool) {
    let Some(controller) = SNACKBARS.with_borrow(std::rc::Weak::upgrade) else {
        return;
    };
    let normalized = message.split_whitespace().collect::<Vec<_>>().join(" ");
    let normalized = normalized.strip_prefix("Error: ").unwrap_or(&normalized);
    let normalized = normalized.strip_prefix("error: ").unwrap_or(normalized);
    show_simple_snackbar(
        &controller,
        normalized,
        copy.then(|| crate::l10n::text("copy")),
        copy.then(|| {
            Rc::new(move || {
                let _ = crate::platform::clipboard_write(&message);
            }) as Rc<dyn Fn()>
        }),
        SnackbarDuration::Short.to_millis(),
    );
}

pub fn show_snackbar(message: String) {
    post_snackbar(message, false);
}

pub fn show_error(message: String) {
    post_snackbar(message, true);
}

pub fn show_retry(message: String, retry: impl Fn() + 'static) {
    if let Some(controller) = SNACKBARS.with_borrow(std::rc::Weak::upgrade) {
        show_simple_snackbar(
            &controller,
            message,
            Some(crate::l10n::text("retry")),
            Some(Rc::new(retry)),
            SnackbarDuration::Long.to_millis(),
        );
    }
}

fn show_sending_paused(store: &Store, guard: Rc<sages_core::driver::SessionGuard>) {
    use repose_material::material3::{Snackbar, SnackbarConfig};
    let Some(controller) = SNACKBARS.with_borrow(std::rc::Weak::upgrade) else {
        return;
    };
    let commands = store.commands.clone();
    let resume_guard = guard.clone();
    let message = crate::l10n::text("sending_paused");
    let owner = controller.downgrade();
    controller.show(SnackbarRequest {
        message: message.clone(),
        duration_ms: SnackbarDuration::Indefinite.to_millis(),
        action: Some(SnackbarAction {
            label: crate::l10n::text("resume"),
            on_click: Rc::new(move || {
                if resume_guard.is_current() {
                    let _ = commands.send(Command::ResumeSending((*resume_guard).clone()));
                }
            }),
        }),
        on_finished: None,
        builder: Rc::new(move |dismissing| {
            let on_dismiss = owner.dismiss_callback();
            if !guard.is_current() {
                if !dismissing && let Some(dismiss) = on_dismiss {
                    dismiss();
                }
                return UiBox(Modifier::new());
            }
            let insets = repose_core::locals::window_insets();
            Snackbar(
                message.clone(),
                owner.current_action(),
                Modifier::new().offset_bottom(Px(insets.bottom.max(insets.ime_bottom)).to_dp()),
                SnackbarConfig {
                    on_dismiss,
                    ..Default::default()
                },
                dismissing,
            )
        }),
    });
}

fn clear_login_flow(store: &Store) {
    store.cancel_browser_login();
    store.qr_phase.set(QrPhase::Idle);
    store.qr_matrix.set(None);
    store.qr_user_code.set(None);
    store.qr_check_code.set(String::new());
}

fn connection_banner(state: &ConnectionState) -> Option<ConnectionState> {
    match state {
        ConnectionState::Disconnected
        | ConnectionState::Connecting
        | ConnectionState::Reconnecting { .. } => Some(state.clone()),
        ConnectionState::Connected | ConnectionState::Syncing => None,
    }
}

pub fn root_view(store: Rc<Store>, render_cx: &RenderContext, focused: bool) -> View {
    store.window_focused.set_neq(focused);
    let snackbars = remember_with_key("app:snackbars", || {
        let controller = SnackbarController::ambient();
        controller.set_queue_limit(32);
        controller
    });
    SNACKBARS.with_borrow_mut(|slot| *slot = Rc::downgrade(&snackbars));
    let settings = store.settings.get();
    let variation =
        (settings.app_font == crate::settings::AppFontFamily::GoogleSansFlex).then(|| {
            format!(
                "\"wdth\" {}, \"ROND\" {}",
                settings.app_font_width, settings.app_font_roundness
            )
        });
    let mut th = theme();
    if variation.is_some() {
        th.typography.font_family = Some(crate::theme::FONT_GOOGLE_SANS_FLEX);
    }
    MaterialTheme(th, || {
        let mut style = th.typography.body_large.to_text_style();
        style.font_variation_settings = variation;
        repose_core::locals::with_text_style(style, || root_view_inner(store, render_cx))
    })
}

fn root_view_inner(store: Rc<Store>, render_cx: &RenderContext) -> View {
    store.set_render_cx(render_cx.clone());
    let paused = remember_with_key("app:paused", || {
        std::cell::RefCell::new(std::rc::Weak::<sages_core::driver::SessionGuard>::new())
    });
    #[cfg(target_os = "android")]
    crate::platform::complete_picker();
    while let Ok(evt) = store.events.try_recv() {
        store.prune_incoming_calls();
        match evt {
            #[cfg(feature = "calls")]
            Event::CallStarted { attempt, result } => store.call_started(attempt, result),
            #[cfg(feature = "calls")]
            Event::CallEnded(attempt) => store.call_ended(attempt),
            Event::SharedIntent(shared) => store.receive_shared(shared),
            Event::MatrixLinkReady { link, joined } => {
                let thread_id = link.thread_id.clone();
                let event_id = link.event_id.clone();
                let (join_call, voice_only, incoming) =
                    (link.join_call, link.voice_only, link.incoming);
                if let Some(room_id) = joined {
                    store.open_room(&room_id, event_id.clone());
                    if let Some(thread) = thread_id {
                        store.open_thread(
                            room_id.clone(),
                            thread,
                            store.active_room_name.get(),
                            event_id,
                        );
                    }
                    if join_call {
                        let awaiting = store
                            .incoming_calls
                            .get()
                            .iter()
                            .find(|call| call.room_id == room_id)
                            .cloned();
                        if incoming && let Some(call) = awaiting {
                            store.answer_incoming_call(call);
                        } else {
                            store.join_call(voice_only);
                        }
                    }
                } else {
                    store.push_route(Route::JoinRoom(link));
                }
            }
            Event::ScheduledFinished(guard, operation, outcome) => {
                crate::components::scheduled::complete(&store, operation, outcome, guard);
            }
            Event::VerificationInboxError(message) => {
                let formatted = crate::l10n::text_with("verification_inbox_error", &[&message]);
                if let Some(active) = store.verification.get() {
                    store.verification.set(Some(crate::store::Verification {
                        phase: Some(sages_core::VerifEvent::Error { message: formatted }),
                        ..active
                    }));
                } else {
                    show_error(formatted);
                }
            }
            Event::Verification(verification) => {
                if verification.incoming && verification.phase.is_none() {
                    let _ = store.commands.send(Command::Verify {
                        user: verification.user.clone(),
                        device: verification.device.clone(),
                        incoming: Some(verification.flow.clone()),
                    });
                }
                store.verification.set(Some(verification));
            }
            Event::Connected { user_id, restored } => {
                store.pack_updates.reset();
                store.reset_scheduling();
                store.reset_read_markers();
                store.booting.set(false);
                clear_splash_gate();
                store.end_call();
                log::info!("connected as {user_id} (restored={restored})");
                clear_login_flow(&store);
                store.clear_images();
                store.password.set(String::new());
                store.status.set(None);
                store.adding_account.set(false);
                store.reload_accounts();
                if let Some(endpoint) = crate::platform::unified_push_endpoint() {
                    dispatch_register_pusher(&store, &endpoint);
                }
                let settings = store.settings.get();
                let _ = store.commands.send(Command::SetAutoDownloadRules {
                    rules: crate::store::auto_download_rules(&settings),
                });
                let (metered, roaming) = crate::store::auto_download_network();
                let _ = store
                    .commands
                    .send(Command::SetAutoDownloadNetwork { metered, roaming });
                {
                    let settings = store.settings.get();
                    let _ = store.commands.send(Command::SetPresence {
                        state: settings.presence,
                        status_msg: (!settings.status_message.trim().is_empty())
                            .then(|| settings.status_message.clone()),
                    });
                }
                let remembered = store
                    .accounts
                    .get()
                    .into_iter()
                    .find(|account| account.user_id == user_id)
                    .map(|account| account.homeserver.clone())
                    .unwrap_or_default();
                let homeserver =
                    if remembered.starts_with("http://") || remembered.starts_with("https://") {
                        remembered
                    } else {
                        user_id
                            .split_once(':')
                            .map(|(_, server)| server.to_owned())
                            .filter(|server| !server.trim().is_empty())
                            .unwrap_or(remembered)
                    };
                if !store.accounts.get().iter().any(|a| a.user_id == user_id) {
                    let id = format!("session_{user_id}");
                    let account = StoredAccount {
                        id: id.clone(),
                        user_id: user_id.clone(),
                        homeserver: homeserver.clone(),
                        added_at_ms: 0,
                        share_history_on_invite: true,
                        room_privacy: HashMap::new(),
                        token_valid: true,
                    };
                    let mut accounts = store.accounts.get();
                    accounts.push(account.clone());
                    store.accounts.set(accounts);
                    store.active_account.set(Some(id.clone()));
                    let mut file = crate::accounts::load_accounts(&store.data_dir);
                    if !file.accounts.iter().any(|a| a.id == id) {
                        file.accounts.push(account);
                        file.active_id = Some(id);
                        crate::accounts::save_accounts(&store.data_dir, &file);
                    }
                }
                if !homeserver.is_empty() {
                    store.homeserver.set(homeserver);
                }
                store.rooms_loading.set(true);
                store.rooms.set(Rc::new(Vec::new()));
                store.messages.set(Rc::new(Vec::new()));
                store.active_room.set(None);
                store
                    .parent_spaces
                    .set(Rc::new(std::collections::HashMap::new()));
                store.room_heroes.set(std::collections::HashMap::new());
                store.connection_state.set(None);
                store.offline_banner.set(None);
                store.nav.set(vec![Route::Rooms]);
            }
            Event::SignInRequired => {
                store.booting.set(false);
                clear_splash_gate();
                store.end_call();
                if store.is_current_probe(0) && !store.busy.get() {
                    store.begin_probe();
                }
            }
            Event::LoginFailed(msg) => {
                store.booting.set(false);
                clear_splash_gate();
                clear_login_flow(&store);
                store.reload_accounts();
                store.status.set(Some(if msg.trim().is_empty() {
                    crate::l10n::text("login_failed")
                } else {
                    msg
                }));
            }
            Event::BrowserLoginFailed { attempt, message } => {
                if store.is_current_browser_login(attempt) {
                    clear_login_flow(&store);
                    store.status.set(Some(message));
                }
            }
            Event::HomeserverProbeStarted(generation) => {
                if store.is_current_probe(generation) {
                    store.checking_server.set(true);
                }
            }
            Event::HomeserverProbeFinished(generation, details) => {
                if store.is_current_probe(generation) {
                    store.checking_server.set(false);
                    store.homeserver_details.set(details);
                }
            }
            Event::RoomsReset(items) => {
                store.rooms_loading.set(false);
                if items.is_empty()
                    && !store.rooms.get().is_empty()
                    && store.offline_banner.get().is_some()
                {
                    continue;
                }
                let previous_rooms = store.rooms.get();
                let ids: Vec<String> = items.iter().map(|r| r.room_id.clone()).collect();
                {
                    let me = store.active_user_id();
                    for entry in &items {
                        let Some(latest) = &entry.latest_event else {
                            continue;
                        };
                        if latest.event_type != "m.rtc.notification"
                            && latest.event_type != "m.call.invite"
                        {
                            continue;
                        }
                        if latest.is_redacted || me.as_deref() == Some(latest.sender.as_str()) {
                            continue;
                        }
                        let changed = previous_rooms
                            .iter()
                            .find(|r| r.room_id == entry.room_id)
                            .is_none_or(|previous| match &previous.latest_event {
                                None => true,
                                Some(prev) => {
                                    prev.event_id != latest.event_id
                                        || prev.timestamp != latest.timestamp
                                }
                            });
                        if !changed {
                            continue;
                        }
                        let ts_ms = latest.timestamp.max(0) as u64;
                        let event_id = if latest.event_id.is_empty() {
                            format!("{}:{}", entry.room_id, latest.timestamp)
                        } else {
                            latest.event_id.clone()
                        };
                        report_ringing(
                            &store,
                            crate::store::IncomingCall {
                                room_id: entry.room_id.clone(),
                                event_id,
                                caller_id: latest.sender.clone(),
                                caller_name: crate::components::format::format_display_name(
                                    &latest.sender,
                                ),
                                caller_avatar_url: None,
                                room_name: entry.name.clone(),
                                expires_at_ms: ts_ms + crate::store::INCOMING_CALL_TIMEOUT_MS,
                                ts_ms,
                                is_voice_only: latest.call_type.as_deref() == Some("audio"),
                            },
                        );
                    }
                }
                if !previous_rooms.is_empty() {
                    let me = store.active_user_id();
                    let active_room = store.active_room.get();
                    for entry in &items {
                        let increased = previous_rooms
                            .iter()
                            .find(|r| r.room_id == entry.room_id)
                            .is_some_and(|previous| {
                                entry.notifications > previous.notifications
                                    || entry.mentions > previous.mentions
                            });
                        if !increased || active_room.as_deref() == Some(entry.room_id.as_str()) {
                            continue;
                        }
                        let Some(latest) = &entry.latest_event else {
                            continue;
                        };
                        if me.as_deref() == Some(latest.sender.as_str()) {
                            continue;
                        }
                        let previous_mentions = previous_rooms
                            .iter()
                            .find(|r| r.room_id == entry.room_id)
                            .map(|p| p.mentions)
                            .unwrap_or(0);
                        let latest_body = latest.body.as_deref().unwrap_or("");
                        let is_mention = entry.mentions > previous_mentions
                            || latest_body.contains("@room")
                            || me
                                .as_ref()
                                .is_some_and(|me| latest_body.contains(me.as_str()));
                        if !mode_allows(&entry.notification_mode, is_mention) {
                            continue;
                        }
                        let title = if entry.name.trim().is_empty() {
                            crate::components::format::format_display_name(&latest.sender)
                        } else {
                            entry.name.clone()
                        };
                        maybe_notify(
                            &store,
                            &title,
                            latest.body.as_deref().unwrap_or(""),
                            &entry.room_id,
                            None,
                        );
                    }
                }
                for entry in &items {
                    if entry.notifications == 0
                        && previous_rooms.iter().any(|previous| {
                            previous.room_id == entry.room_id && previous.notifications > 0
                        })
                        && store.active_room.get().as_deref() != Some(entry.room_id.as_str())
                    {
                        crate::platform::cancel_room_notifications(&entry.room_id);
                    }
                }
                store.rooms.set(Rc::new(items));
                store.maybe_fetch_room_meta(&ids);
            }
            Event::RoomsCached(items) => {
                if store.rooms.get().is_empty() {
                    let ids: Vec<String> = items.iter().map(|room| room.room_id.clone()).collect();
                    store.rooms.set(Rc::new(items));
                    store.maybe_fetch_room_meta(&ids);
                }
            }
            Event::RoomListFailed(msg) => {
                store.rooms_loading.set(false);
                show_error(msg);
            }
            Event::TimelineDiff {
                revision,
                room_id,
                diff,
            } => {
                if store.room_revision.get() == revision
                    && store.active_room.get().as_deref() == Some(room_id.as_str())
                {
                    let arrivals = match &diff {
                        TimelineDiffKind::Append { values } => values.as_slice(),
                        TimelineDiffKind::PushBack { value } => std::slice::from_ref(value),
                        _ => &[],
                    };
                    let delta = match &diff {
                        TimelineDiffKind::Append { values }
                        | TimelineDiffKind::Reset { values } => values.as_slice(),
                        TimelineDiffKind::PushBack { value }
                        | TimelineDiffKind::PushFront { value }
                        | TimelineDiffKind::UpdateByItemId { value, .. }
                        | TimelineDiffKind::UpsertByItemId { value, .. }
                        | TimelineDiffKind::InsertNear { value, .. } => std::slice::from_ref(value),
                        _ => &[],
                    };
                    crate::components::scheduled::forget_fired(&store, delta);
                    if !matches!(&diff, TimelineDiffKind::Reset { .. }) && !delta.is_empty() {
                        crate::components::scheduled::cancel_on_new_message(
                            &store, &room_id, delta,
                        );
                    }
                    for event in arrivals {
                        detect_timeline_ringing(&store, event);
                    }
                    let previous = store
                        .messages
                        .get()
                        .iter()
                        .rev()
                        .find(|message| {
                            message.event_type == sages_core::EventType::RoomPowerLevels
                        })
                        .map(|message| message.event_id.clone());
                    let initial = matches!(&diff, TimelineDiffKind::Reset { .. })
                        && store.timeline_loading.get();
                    if matches!(
                        &diff,
                        TimelineDiffKind::Reset { .. } | TimelineDiffKind::Clear
                    ) {
                        store
                            .timeline_loading
                            .set_neq(matches!(&diff, TimelineDiffKind::Clear));
                    }
                    if store.app_in_background.get() {
                        let me = store.active_user_id();
                        let room_mode = store
                            .rooms
                            .get()
                            .iter()
                            .find(|r| r.room_id == room_id)
                            .map(|r| r.notification_mode.clone())
                            .unwrap_or_default();
                        let visible_thread = match store.current_route() {
                            Some(Route::Thread { root_event_id, .. }) => Some(root_event_id),
                            _ => None,
                        };
                        for event in arrivals {
                            if event.event_type != sages_core::EventType::Message
                                || event.is_redacted
                                || me.as_deref() == Some(event.sender.as_str())
                            {
                                continue;
                            }
                            if let Some(root_id) = &visible_thread
                                && event.thread_root_event_id.as_deref() == Some(root_id.as_str())
                            {
                                continue;
                            }
                            if let (Some(root), Some(account)) =
                                (&event.thread_root_event_id, store.active_account.get())
                                && store
                                    .settings
                                    .get()
                                    .thread_read_marks
                                    .get(&crate::store::thread_read_key(&account, &room_id, root))
                                    .is_some_and(|read| *read >= event.timestamp_ms)
                            {
                                continue;
                            }
                            let body = event.body.trim();
                            if body.is_empty() {
                                continue;
                            }
                            let is_mention = event.mentions_room
                                || me.as_ref().is_some_and(|me| {
                                    event.mentioned_user_ids.iter().any(|id| id == me)
                                });
                            if !mode_allows(&room_mode, is_mention) {
                                continue;
                            }
                            let title = event
                                .sender_display_name
                                .clone()
                                .filter(|name| !name.trim().is_empty())
                                .unwrap_or_else(|| {
                                    crate::components::format::format_display_name(&event.sender)
                                });
                            maybe_notify(
                                &store,
                                &title,
                                body,
                                &room_id,
                                event.thread_root_event_id.as_deref(),
                            );
                        }
                    }
                    apply_timeline_diff(&store.messages, diff);
                    store.resolve_read_markers();
                    if initial {
                        store.refresh_read_markers(&room_id);
                    }
                    if store.thread_room_id.get().as_ref() == Some(&room_id)
                        && let Some(id) = store.thread_root_id.get()
                        && let Some(root) = store.messages.get().iter().find(|m| m.event_id == id)
                    {
                        store.thread_messages.set(Rc::new(vec![root.clone()]));
                    }
                    let current = store
                        .messages
                        .get()
                        .iter()
                        .rev()
                        .find(|message| {
                            message.event_type == sages_core::EventType::RoomPowerLevels
                        })
                        .map(|message| message.event_id.clone());
                    if current.is_some() && current != previous {
                        let _ = store
                            .commands
                            .send(crate::store::Command::LoadChatPermissions {
                                room_id: room_id.clone(),
                            });
                        let _ = store
                            .commands
                            .send(crate::store::Command::LoadRoomProfile { room_id });
                    }
                }
            }
            Event::ThreadUnread {
                room_id,
                guard,
                counts,
            } => {
                if guard.is_current() && store.active_room.get().as_ref() == Some(&room_id) {
                    store.thread_unread.set(counts);
                }
            }
            Event::ChatPermissionsReady(permissions) => {
                if store.active_room.get().as_deref() == Some(permissions.room_id.as_str()) {
                    store.chat_permissions.set(Some(permissions));
                }
            }
            Event::RoomRetention {
                room_id,
                max_lifetime_ms,
            } => {
                if store.active_room.get().as_ref() == Some(&room_id) {
                    store.room_retention.set_neq(max_lifetime_ms);
                }
            }
            Event::TimelineFailed {
                revision,
                room_id,
                message,
            } => {
                if store.room_revision.get() == revision
                    && store.active_room.get().as_deref() == Some(room_id.as_str())
                {
                    store.timeline_loading.set(false);
                    store.timeline_error.set(Some(message));
                }
            }
            Event::LoggedOut => {
                clear_login_flow(&store);
                store.reset_account_state();
                store.total_unread.set(0);
                store.reload_accounts();
                store.rooms.set(Rc::new(Vec::new()));
                store.messages.set(Rc::new(Vec::new()));
                store.active_room.set(None);
                store.message_text.set(String::new());
                store.status.set(None);
                store.busy.set(false);
                store.rooms_loading.set(true);
                store
                    .parent_spaces
                    .set(Rc::new(std::collections::HashMap::new()));
                store.room_heroes.set(std::collections::HashMap::new());
                store.connection_state.set(None);
                store.offline_banner.set(None);
                store.nav.set(Vec::new());
                store.begin_probe();
                store.attachments.set(Vec::new());
                store.attachment_busy.set(None);
                store.attachment_progress.set(0.0);
                store
                    .attachment_stage
                    .set(crate::store::AttachmentStage::Preparing);
                store.message_selection.set(false);
                store.selected_messages.set(Vec::new());
            }
            Event::SessionExpired { account_id } => {
                store.reload_accounts();
                store.expired_account.set(Some(account_id));
            }
            Event::QrReady(matrix) => {
                store.qr_phase.set(QrPhase::Ready);
                store.qr_matrix.set(Some(matrix));
                store.qr_user_code.set(None);
                store.qr_check_code.set(String::new());
            }
            Event::QrScanned => {
                store.qr_phase.set(QrPhase::Scanned);
                store.qr_matrix.set(None);
            }
            Event::QrWaitingForToken { user_code } => {
                store.qr_phase.set(QrPhase::WaitingForToken);
                store.qr_user_code.set(Some(user_code));
            }
            Event::QrSyncingSecrets => {
                store.qr_phase.set(QrPhase::SyncingSecrets);
            }
            Event::ImageLoaded {
                guard,
                key,
                bytes,
                source,
                raster,
            } => {
                if guard.is_some_and(|guard| !guard.is_current()) {
                    continue;
                }
                const MAX_AVATAR_MEDIA_BYTES: usize = 4 * 1024 * 1024;
                let viewer_image = store
                    .avatar_viewer
                    .get()
                    .is_some_and(|(url, _)| Store::file_image_key(&url, 512) == key);
                let source =
                    source.filter(|_| !viewer_image || bytes.len() <= MAX_AVATAR_MEDIA_BYTES);
                let image = repose_core::ImageHandleGuard::new(render_cx);
                let handle = image.handle;
                if let Some((width, height, rgba)) = raster {
                    render_cx.set_image_rgba8(handle, width, height, rgba, true);
                    repose_core::set_image_intrinsic_size(handle, width, height);
                } else {
                    render_cx.set_image_encoded(handle, bytes, true);
                }
                store.image_loaded(key, image, source);
            }
            Event::AnimationLoaded {
                guard,
                key,
                animation,
            } => {
                if guard.is_current() {
                    store.install_animation(&key, render_cx, animation);
                }
            }
            Event::ImageFailed {
                guard,
                key,
                not_found,
            } => {
                if guard.is_some_and(|guard| !guard.is_current()) {
                    continue;
                }
                if not_found {
                    store.finish_image(key);
                } else {
                    store.finish_image_transient(key);
                }
            }
            Event::ServerScheduled {
                account,
                guard,
                revision,
                infos,
            } => {
                if guard.is_current()
                    && revision == store.scheduled_revision.get()
                    && store.active_account.get().as_ref() == Some(&account)
                {
                    store
                        .scheduled_server
                        .set(crate::components::scheduled::server_entries(
                            &account, &infos,
                        ));
                }
            }
            Event::LocalNetworkGate { homeserver } => {
                store.checking_server.set(false);
                store.homeserver_details.set(None);
                store.local_network_gate.set(Some(homeserver));
            }
            Event::LocalNetworkPermissionResult(granted) => {
                if granted {
                    store.local_network_gate.set(None);
                    store.begin_probe();
                } else {
                    store.local_network_asked.set(true);
                    store.local_network_gate.set(None);
                }
            }
            Event::QrFailed(msg) => {
                clear_login_flow(&store);
                store.status.set(Some(if msg.trim().is_empty() {
                    crate::l10n::text("qr_login_failed")
                } else {
                    msg
                }));
            }
            Event::SendingPaused(guard) => {
                if guard.is_current() && !paused.borrow().upgrade().is_some_and(|g| g.is_current())
                {
                    let guard = Rc::new(guard);
                    *paused.borrow_mut() = Rc::downgrade(&guard);
                    show_sending_paused(&store, guard);
                }
            }
            Event::SyncStateChanged(state) => {
                let banner = connection_banner(&state);
                if banner.is_some() && store.rooms.get().is_empty() {
                    store.rooms_loading.set(false);
                }
                store.connection_state.set(Some(state));
                let target = store.clone();
                store.offline_banner_debouncer.call(move || {
                    // Re-derive: a later state change must win over this one.
                    let banner = target
                        .connection_state
                        .get()
                        .and_then(|state| connection_banner(&state));
                    target.offline_banner.set(banner);
                });
            }
            Event::RecentEmojiChanged => {
                store
                    .recent_emoji_revision
                    .set(store.recent_emoji_revision.get().wrapping_add(1));
            }
            Event::RoomActionFailed(msg) => {
                show_error(msg);
            }
            Event::FavouriteSet { value } => show_snackbar(crate::l10n::text(if value {
                "added_to_favourites"
            } else {
                "removed_from_favourites"
            })),
            Event::LowPrioritySet { value } => show_snackbar(crate::l10n::text(if value {
                "marked_as_low_priority"
            } else {
                "removed_from_low_priority"
            })),
            Event::RoomTagFailed { message, favourite } => {
                show_snackbar(crate::components::core::user_message(
                    &message,
                    Some(if favourite {
                        "failed_to_update_favourite"
                    } else {
                        "failed_to_update_priority"
                    }),
                ))
            }
            Event::RedactBatchFinished { ok, total } => {
                if ok == total {
                    show_snackbar(crate::l10n::text_count("deleted_n_messages", ok));
                } else {
                    show_snackbar(crate::l10n::text_with(
                        "deleted_n_of_m_messages",
                        &[&ok.to_string(), &total.to_string()],
                    ));
                }
            }
            Event::TotalUnread(count) => store.total_unread.set_neq(count),
            Event::InvitesBlocked(blocked) => {
                if store.settings.get().block_invites != blocked {
                    store.update_settings(|settings| settings.block_invites = blocked);
                }
            }
            Event::MediaPreviews(mode) => {
                let mode = match mode {
                    sages_core::MediaPreviewMode::On => crate::settings::MediaPreviewsMode::On,
                    sages_core::MediaPreviewMode::Private => {
                        crate::settings::MediaPreviewsMode::Private
                    }
                    sages_core::MediaPreviewMode::Off => crate::settings::MediaPreviewsMode::Off,
                };
                if store.settings.get().media_previews != mode {
                    store.update_settings(|settings| settings.media_previews = mode);
                }
            }
            Event::ScheduledRoomOpened { room_id, name } => {
                store.open_room_named(&room_id, &name, None);
            }
            Event::ImagePacksChanged => store.invalidate_image_packs(),
            Event::ParentSpacesReady(map) => {
                store.parent_spaces.set(Rc::new(map));
            }
            Event::RoomHeroesReady(map) => {
                store.room_heroes.set(map);
            }
            Event::AliasCheckResult { generation, state } => {
                if store.alias_generation_matches(generation) {
                    store.alias_check.set(state);
                }
            }
            Event::RoomCreated {
                room_id,
                added_to_space,
            } => {
                if added_to_space {
                    show_snackbar(crate::l10n::text("room_added_to_space"));
                }
                store.create_room_busy.set(false);
                store.create_room_open.set(false);
                store.create_room_error.set(None);
                store
                    .alias_check
                    .set(crate::store::AliasCheckState::Unknown);
                store.open_room(&room_id, None);
            }
            Event::RoomCreateFailed { message, in_space } => {
                store.create_room_busy.set(false);
                store
                    .create_room_error
                    .set(Some(crate::components::core::user_message(
                        &message,
                        Some(if in_space {
                            "could_not_create_the_room_try_again"
                        } else {
                            "failed_to_create_room"
                        }),
                    )));
            }
            Event::AccountsChanged => {
                store.reload_accounts();
            }
            Event::InviterReady { room_id, name } => {
                if let Some(decline) = store.decline_invite.get() {
                    if decline.room_id == room_id {
                        store
                            .decline_invite
                            .set(Some(crate::store::DeclineInviteUi {
                                inviter_name: name,
                                ..decline
                            }));
                    }
                }
            }
            Event::InviteActionDone { success, message } => {
                if success {
                    store.decline_invite.set(None);
                } else {
                    if let Some(decline) = store.decline_invite.get() {
                        store
                            .decline_invite
                            .set(Some(crate::store::DeclineInviteUi {
                                is_loading: false,
                                ..decline
                            }));
                    }
                    if let Some(msg) = message {
                        show_snackbar(crate::components::core::user_message(
                            &msg,
                            Some("could_not_decline_the_invite_try_again"),
                        ));
                    }
                }
            }
            Event::SeenByReady { event_id, entries } => {
                if store
                    .read_receipts
                    .get()
                    .as_ref()
                    .is_some_and(|r| r.event_id == event_id)
                {
                    store
                        .read_receipts
                        .set(Some(crate::store::ReadReceiptsUi { event_id, entries }));
                }
            }
            Event::SeenByFailed { event_id } => {
                store.clear_seen_by_fetched(&event_id);
                if store
                    .read_receipts
                    .get()
                    .as_ref()
                    .is_some_and(|r| r.event_id == event_id)
                {
                    store.read_receipts.set(None);
                }
            }
            Event::LiveLocationShares { room_id, shares } => {
                if store.active_room.get().as_deref() == Some(room_id.as_str()) {
                    store.live_location.set(shares);
                }
            }
            Event::LiveLocationShareState { sharing_rooms } => {
                store.live_location_busy.set(false);
                if !sharing_rooms.is_empty() {
                    store.live_location_sheet_open.set(false);
                }
                store.live_sharing_rooms.set(sharing_rooms);
            }
            Event::LiveLocationShareError(message) => {
                store.live_location_busy.set(false);
                store.location_picker_sending.set(false);
                store.live_sharing_error.set(Some(message.clone()));
                show_error(message);
            }
            Event::LiveLocationStopped => {
                store.live_location_busy.set(false);
                show_snackbar(crate::l10n::text("location_sharing_stopped"));
            }
            Event::StaticLocationShared => {
                store.location_picker_sending.set(false);
                store.location_picker_open.set(false);
                show_snackbar(crate::l10n::text("location_shared"));
            }
            Event::CurrentLocationReady(position) => {
                let centering = store.picker_centering.get();
                store.picker_centering.set(false);
                store.picker_initial.set(position);
                store
                    .picker_center_seq
                    .set(store.picker_center_seq.get() + 1);
                if centering && position.is_none() {
                    show_snackbar(crate::l10n::text("could_not_get_location"));
                }
            }
            Event::LinkPreviewReady { event_id, preview } => {
                let mut previews = store.link_previews.get();
                previews.insert(event_id.clone(), preview);
                store.link_previews.set(previews);
                let mut inflight = store.link_preview_inflight.get();
                inflight.remove(&event_id);
                store.link_preview_inflight.set(inflight);
            }
            Event::SlashActionMessage(message) => show_snackbar(message),
            Event::SlashLeftRoom { room_id } => {
                if matches!(
                    store.current_route(),
                    Some(Route::Room { room_id: current, .. }) if current == room_id
                ) {
                    store.pop_route();
                }
            }
            Event::AppWentToBackground(at) => {
                if !store.app_in_background.get() {
                    store.mark_on_close();
                }
                store.set_backgrounded(true, at);
                #[cfg(feature = "calls")]
                if let Some(session) = store.call.get() {
                    session
                        .active
                        .handle
                        .set_lifecycle(sages_call::SessionLifecycle {
                            foreground_service: true,
                            app_in_foreground: false,
                            screen_off: false,
                            network_changed: false,
                        });
                }
                store.persist_room_drafts();
            }
            Event::AppWentToForeground(at) => {
                store.set_backgrounded(false, at);
                if let Some(Route::Room { room_id, .. }) = store.current_route() {
                    store.refresh_read_markers(&room_id);
                }
                #[cfg(feature = "calls")]
                if let Some(session) = store.call.get() {
                    session
                        .active
                        .handle
                        .set_lifecycle(sages_call::SessionLifecycle {
                            foreground_service: true,
                            app_in_foreground: true,
                            screen_off: false,
                            network_changed: false,
                        });
                }
                log::info!("app foregrounded");
                let (metered, roaming) = crate::store::auto_download_network();
                let _ = store
                    .commands
                    .send(Command::SetAutoDownloadNetwork { metered, roaming });
            }
            Event::AppCredentialResult { request, success } => {
                store.finish_credential(request, success)
            }
            Event::ThemeChanged => {
                crate::theme::apply(&store.settings.get());
            }
            Event::ScreenSecurityChanged(enabled) => {
                log::info!("screen security -> {enabled}");
                crate::platform::set_screen_security_enabled(enabled);
            }
            Event::PushReceived => {
                let _ = store.commands.send(Command::RefreshSync);
            }
            Event::PushPayload(raw) => {
                store.record_push_history(
                    if cfg!(target_os = "android") {
                        "Android"
                    } else {
                        "Desktop"
                    },
                    &raw,
                );
            }
            Event::PushEndpointReceived(endpoint) => {
                dispatch_register_pusher(&store, &endpoint);
            }
            Event::RecordAudioPermissionReady(ok) => {
                if ok {
                    let seq = store.record_audio_permission_seq.get();
                    store.record_audio_permission_seq.set(seq.wrapping_add(1));
                } else {
                    show_snackbar(crate::l10n::text("record_audio_permission_denied"));
                }
            }
            Event::NotificationPermissionReady(ok) => {
                show_snackbar(crate::l10n::text(if ok {
                    "notification_permission_granted"
                } else {
                    "notification_permission_denied"
                }));
                if ok && crate::platform::supports_unified_push() {
                    crate::platform::register_unified_push();
                }
            }
            Event::TypingUsers { room_id, users } => {
                if store.active_room.get().as_deref() == Some(room_id.as_str()) {
                    store.typing_users.set(users);
                }
            }
            Event::PinnedReady { room_id, ids } => {
                if store.active_room.get().as_deref() == Some(room_id.as_str()) {
                    store.pinned_ids.set(ids.clone());
                }
                let known = store.pinned_details.get();
                for id in ids {
                    if !known.contains_key(&id) {
                        let _ = store
                            .commands
                            .send(crate::store::Command::FetchEventDetails {
                                room_id: room_id.clone(),
                                event_id: id.clone(),
                                key: id,
                            });
                    }
                }
            }
            Event::PinnedFailed(_) => {}
            Event::PinFailed { message, pinned } => {
                show_snackbar(crate::components::core::user_message(
                    &message,
                    Some(if pinned {
                        "failed_to_pin"
                    } else {
                        "failed_to_unpin"
                    }),
                ))
            }
            Event::PinSucceeded { pinned } => show_snackbar(crate::l10n::text(if pinned {
                "message_pinned"
            } else {
                "message_unpinned"
            })),
            Event::PollEnded => show_snackbar(crate::l10n::text("poll_ended")),
            Event::MessageEdited { is_caption } => {
                store.finish_message_edit();
                show_snackbar(crate::l10n::text(if is_caption {
                    "caption_saved"
                } else {
                    "message_edited"
                }));
            }
            Event::EditFailed { message } => show_error(crate::components::core::user_message(
                &message,
                Some("could_not_save_the_edit_try_again"),
            )),
            Event::SendFailed { message, reply } => {
                show_snackbar(crate::components::core::user_message(
                    &message,
                    Some(if reply { "reply_failed" } else { "send_failed" }),
                ))
            }
            Event::BookmarkToggled { added } => show_snackbar(crate::l10n::text(if added {
                "bookmark_added"
            } else {
                "bookmark_removed"
            })),
            Event::EventDetailsReady { key, event } => {
                let mut map = store.pinned_details.get();
                map.insert(key, event);
                store.pinned_details.set(map);
            }
            Event::AttachmentDownloaded {
                key,
                path,
                destination,
            } => {
                use crate::store::AttachmentDownload;
                store.attachment_busy.set(None);
                match destination {
                    #[cfg(not(target_os = "android"))]
                    AttachmentDownload::Open => {
                        let _ = crate::platform::open_file(std::path::Path::new(&path), "");
                    }
                    #[cfg(not(target_os = "android"))]
                    AttachmentDownload::Reveal => {
                        if let Some(parent) = std::path::Path::new(&path).parent() {
                            let _ = crate::platform::open_file(parent, "");
                        }
                    }
                    #[cfg(not(target_os = "android"))]
                    AttachmentDownload::Save(_) => show_snackbar(crate::l10n::text("download")),
                    #[cfg(target_os = "android")]
                    AttachmentDownload::Export(filename) => {
                        crate::platform::export_file(path.into(), filename);
                    }
                    AttachmentDownload::Share(mime) => {
                        crate::platform::share_file(
                            std::path::Path::new(&path),
                            &mime,
                            &crate::l10n::text("sages"),
                        );
                    }
                    AttachmentDownload::OpenFile(mime) => {
                        crate::platform::open_file(std::path::Path::new(&path), &mime);
                    }
                    AttachmentDownload::PlayVoice => {
                        if store.take_voice_pending().as_deref() == Some(key.as_str()) {
                            let speed = store.voice_speed_for(&key);
                            let _ = store.commands.send(crate::store::Command::PlayVoice {
                                event_id: key,
                                path,
                                speed,
                            });
                        }
                    }
                }
            }
            Event::AttachmentDownloadFailed { .. } => {
                store.attachment_busy.set(None);
                show_error(crate::l10n::text("download_failed"));
            }
            Event::VoiceTick {
                event_id,
                position_ms,
            } => {
                store.voice_playing.set(Some(event_id));
                store.voice_position.set(position_ms);
            }
            Event::VoiceEnded => {
                store.voice_playing.set(None);
                store.voice_position.set(0);
            }
            Event::MutationDone => {
                show_snackbar(crate::l10n::text("report_submitted"));
            }
            Event::AccountSwitched { user_id } => {
                store.reset_account_state();
                show_snackbar(crate::l10n::text_with("switched_to_account", &[&user_id]))
            }
            Event::BookmarksReady(list) => {
                store.bookmarks_loading.set(false);
                store.bookmarks.set(list);
            }
            Event::BookmarksFailed(msg) => {
                store.bookmarks_loading.set(false);
                show_snackbar(crate::components::core::user_message(
                    &msg,
                    Some("failed_to_update_bookmark"),
                ));
            }
            Event::SearchResults {
                query,
                generation,
                hits,
                append,
                next_offset,
            } => {
                if generation == store.search_generation.load(Ordering::SeqCst)
                    && store.search_query.get().trim() == query
                {
                    store.search_loading.set(false);
                    store.search_appending.set(false);
                    let mut list = if append {
                        store.search_results.get()
                    } else {
                        Vec::new()
                    };
                    list.extend(hits);
                    store.search_results.set(list);
                    store.search_next_offset.set(next_offset);
                }
            }
            Event::SearchFailed {
                generation,
                message,
            } => {
                if generation == store.search_generation.load(Ordering::SeqCst) {
                    store.search_loading.set(false);
                    store.search_appending.set(false);
                    store.search_error.set(Some(message));
                }
            }
            Event::ThreadLiveDiff {
                revision,
                room_id,
                root_event_id,
                diff,
            } => {
                if store.thread_revision.get() == revision
                    && store.thread_room_id.get().as_deref() == Some(room_id.as_str())
                    && store.thread_root_id.get().as_deref() == Some(root_event_id.as_str())
                {
                    let initial = matches!(&diff, TimelineDiffKind::Reset { .. })
                        && store.thread_loading.get();
                    if matches!(&diff, TimelineDiffKind::Clear) {
                        store.thread_page.clear();
                        store.thread_loading.set(true);
                        store.thread_has_more.set(true);
                        store.thread_error.set(None);
                    }
                    apply_timeline_diff(&store.thread_live_messages, diff);
                    if initial {
                        store.thread_loading.set(false);
                        store.load_thread_page(20);
                    }
                }
            }
            Event::ThreadReadResult {
                guard,
                room_id,
                revision,
                event_id,
                timestamp_ms,
                success,
            } => {
                if guard.is_current() {
                    if store.thread_revision.get() == revision {
                        store.finish_thread_read(event_id, timestamp_ms, success);
                    }
                    if success && store.active_room.get().as_ref() == Some(&room_id) {
                        let _ = store.commands.send(Command::LoadThreadUnread { room_id });
                    }
                }
            }
            Event::ThreadSendResult {
                revision,
                account,
                room_id,
                thread_root,
                draft,
                failure,
            } => {
                if let Some(error) = failure {
                    let same_account = account.as_deref() == store.active_account.get().as_deref();
                    if same_account
                        && let (Some(root), Some(draft)) = (thread_root.as_deref(), draft)
                    {
                        let key = crate::store::thread_draft_key(&room_id, root);
                        let same_thread = store.thread_room_id.get().as_deref()
                            == Some(room_id.as_str())
                            && store.thread_root_id.get().as_deref() == Some(root);
                        if store.room_draft(&key).is_empty()
                            && (!same_thread
                                || (store.message_text.get().trim().is_empty()
                                    && store.editing.get().is_none()
                                    && store.reply_to.get().is_none()
                                    && store.attachments.get().is_empty()))
                        {
                            store.save_room_draft(&key, &draft.text);
                            if same_thread {
                                store.message_text.set(draft.text);
                                store.reply_to.set(draft.reply);
                            }
                        }
                    }
                    show_error(error);
                } else {
                    store.thread_sent(revision);
                }
            }
            Event::NotificationRulesReady {
                rules,
                defaults,
                keywords,
            } => {
                store.notification_rules_loading.set(false);
                store.notification_rules.set(
                    rules
                        .into_iter()
                        .map(|(id, enabled)| (id.clone(), id, enabled))
                        .collect(),
                );
                store.notification_defaults.set(defaults);
                store.notification_keywords.set(keywords);
            }
            Event::NotificationRulesFailed(_message) => {
                store.notification_rules_loading.set(false);
            }
            Event::PushRuleToggleFailed(_) => {
                store
                    .push_rules_revision
                    .set(store.push_rules_revision.get() + 1);
                let _ = store.commands.send(Command::LoadNotificationSettings);
            }
            Event::NotificationKeywordAddFailed(_) => {
                store.notification_keyword_add_failed.set(true);
            }
            Event::KeywordChanged { keywords } => {
                store.notification_keywords.set(keywords);
            }
            Event::NotificationModeChanged {
                is_encrypted,
                is_one_to_one,
                mode,
            } => {
                let slot = match (is_encrypted, is_one_to_one) {
                    (false, true) => 0,
                    (true, true) => 1,
                    (false, false) => 2,
                    (true, false) => 3,
                };
                let mut defaults = store.notification_defaults.get();
                if let Some(slot_mode) = defaults.get_mut(slot) {
                    *slot_mode = mode;
                }
                store.notification_defaults.set(defaults);
            }
            Event::PushRuleToggled { rule_id, enabled } => {
                store
                    .push_rules_revision
                    .set(store.push_rules_revision.get() + 1);
                let mut rules = store.notification_rules.get();
                for rule in rules.iter_mut() {
                    if rule.0 == rule_id {
                        rule.2 = enabled;
                    }
                }
                store.notification_rules.set(rules);
            }
            Event::WallpaperReady { global, rooms } => {
                store.wallpaper_loading.set(false);
                store.wallpaper.set(global);
                store.room_wallpapers.set(rooms);
            }
            Event::PublicRoomsReady(rooms) => {
                store.public_rooms_loading.set(false);
                store.public_rooms.set(rooms);
            }
            Event::PublicRoomsFailed(message) => {
                store.public_rooms_loading.set(false);
                show_error(message);
            }
            Event::ForwardRoomStatus(status) => {
                let mut statuses = store.forward_room_statuses.get();
                statuses.insert(status.room_id.clone(), status);
                store.forward_room_statuses.set(statuses);
            }
            Event::ForwardBatchProgress {
                completed_rooms,
                total_rooms,
                current_message,
                total_messages,
            } => {
                store.forward_submitting.set(true);
                store
                    .forward_batch_progress
                    .set(Some(crate::store::ForwardBatchProgress {
                        completed_rooms,
                        total_rooms,
                        current_message,
                        total_messages,
                    }));
            }
            Event::ForwardComplete { results } => {
                store.forward_submitting.set(false);
                store.forward_batch_progress.set(None);
                let successful = results
                    .iter()
                    .filter(|r| r.attempted > 0 && r.successful == r.attempted)
                    .count();
                let partial = results
                    .iter()
                    .filter(|r| r.successful > 0 && r.successful < r.attempted)
                    .count();
                let failed_rooms = results.iter().filter(|r| r.successful == 0).count();
                let total_rooms = results.len();
                if total_rooms == 1 && successful == 1 {
                    store.open_room(&results[0].room_id, None);
                } else {
                    store.pop_route();
                    let mut message = if total_rooms == 0 {
                        crate::l10n::text("nothing_was_forwarded")
                    } else if total_rooms == 1 {
                        crate::l10n::text_with(
                            "forwarded_room_one",
                            &[&successful.to_string(), &total_rooms.to_string()],
                        )
                    } else {
                        crate::l10n::text_with(
                            "forwarded_room_other",
                            &[&successful.to_string(), &total_rooms.to_string()],
                        )
                    };
                    if partial > 0 {
                        message.push_str(" \u{2022} ");
                        message.push_str(&crate::l10n::text_with(
                            "batch_summary_partial",
                            &[&partial.to_string()],
                        ));
                    }
                    if failed_rooms > 0 {
                        message.push_str(" \u{2022} ");
                        message.push_str(&crate::l10n::text_with(
                            "batch_summary_failed",
                            &[&failed_rooms.to_string()],
                        ));
                    }
                    show_snackbar(message);
                }
            }
            Event::JoinRoomResult {
                room_id,
                ok,
                message,
            } => {
                if ok {
                    if matches!(store.current_route(), Some(Route::JoinRoom(_))) {
                        store.pop_route();
                    }
                    store.open_room(&room_id, None);
                } else if let Some(message) = message {
                    let shown = if message.trim().is_empty() {
                        crate::l10n::text_with("failed_to_join_named", &[&room_id])
                    } else {
                        crate::components::core::user_message(&message, None)
                    };
                    show_error(shown);
                }
            }
            Event::MediaGalleryReady {
                room_id,
                events,
                limit,
            } => {
                if store.current_route().is_some_and(
                    |r| matches!(r, Route::MediaGallery { room_id: id } if id == room_id),
                ) {
                    store.media_gallery_loading.set(false);
                    let events_len = events.len();
                    let mut merged = (*store.media_gallery_events.get()).clone();
                    let before_merge = merged.len();
                    let mut seen: std::collections::HashSet<String> = merged
                        .iter()
                        .map(|e| {
                            if e.event_id.is_empty() {
                                e.item_id.clone()
                            } else {
                                e.event_id.clone()
                            }
                        })
                        .collect();
                    for event in events {
                        let key = if event.event_id.is_empty() {
                            event.item_id.clone()
                        } else {
                            event.event_id.clone()
                        };
                        if seen.insert(key) {
                            merged.push(event);
                        }
                    }
                    merged.sort_by_key(|e| std::cmp::Reverse(e.timestamp_ms));
                    let grew = merged.len() > before_merge;
                    store
                        .media_gallery_has_more
                        .set(events_len >= limit && grew);
                    let next_limit = merged.len() + crate::store::MEDIA_GALLERY_PAGE;
                    store.media_gallery_events.set(Rc::new(merged));
                    if grew && store.settings.get().auto_back_pagination {
                        let _ = store.commands.send(Command::LoadMediaGallery {
                            room_id: room_id.clone(),
                            limit: next_limit,
                        });
                        store.media_gallery_loading.set(true);
                    }
                }
            }
            Event::MediaGalleryFailed(message) => {
                store.media_gallery_loading.set(false);
                show_error(message);
            }
            Event::MediaCacheReady(items) => {
                store.media_cache_loading.set(false);
                store.media_items.set(items);
            }
            Event::MediaCacheOverviewReady(overview) => {
                store.media_overview.set(Some(overview));
            }
            Event::ReactionNotificationsReady(enabled) => {
                store.reaction_notifications.set(enabled);
            }
            Event::MediaCacheFailed(message) => {
                store.media_cache_loading.set(false);
                show_error(message);
            }
            Event::SpaceUnreadReady(map) => {
                store.space_unread.set(map);
            }
            Event::SpacesReady(spaces) => {
                store.spaces_loading.set(false);
                store.spaces.set(spaces);
            }
            Event::SpacesFailed(message) => {
                store.spaces_loading.set(false);
                show_snackbar(crate::components::core::user_message(
                    &message,
                    Some("failed_to_create_space"),
                ));
            }
            Event::SpaceCreated { room_id, name } => {
                show_snackbar(crate::l10n::text("space_created"));
                store.create_room_open.set(false);
                store.spaces_loading.set(true);
                let _ = store.commands.send(Command::LoadSpaces);
                store.push_route(Route::SpaceDetail {
                    space_id: room_id,
                    name,
                });
            }
            Event::SpaceHierarchyReady {
                space_id,
                page,
                append,
                generation,
            } => {
                if store.space_hierarchy_generation.get() == generation
                    && matches!(store.current_route(), Some(Route::SpaceDetail { space_id: id, .. }) if id == space_id)
                {
                    store.space_hierarchy_loading.set(false);
                    store.space_hierarchy_next.set(page.next_batch);
                    if append {
                        store.space_children.update(|children| {
                            let mut seen: std::collections::HashSet<_> =
                                children.iter().map(|child| child.room_id.clone()).collect();
                            children.extend(page.children.into_iter().filter(|child| {
                                child.room_id != space_id && seen.insert(child.room_id.clone())
                            }));
                        });
                    } else {
                        store.space_children.set(
                            page.children
                                .into_iter()
                                .filter(|child| child.room_id != space_id)
                                .collect(),
                        );
                    }
                }
            }
            Event::SpaceHierarchyFailed {
                space_id,
                generation,
                message,
            } => {
                if store.space_hierarchy_generation.get() == generation
                    && matches!(store.current_route(), Some(Route::SpaceDetail { space_id: id, .. }) if id == space_id)
                {
                    store.space_hierarchy_loading.set(false);
                    show_error(message);
                }
            }
            Event::WallpaperUploadStarted => {
                store.wallpaper_uploading.set(true);
            }
            Event::WallpaperUploaded { mxc, room_id } => {
                store.wallpaper_uploading.set(false);
                let _ = store.commands.send(Command::SetWallpaperImage {
                    mxc_url: mxc,
                    room_id,
                });
            }
            Event::WallpaperFailed(message) => {
                store.wallpaper_uploading.set(false);
                store.wallpaper_loading.set(false);
                show_error(message);
            }
            Event::RoomInfoReady(snapshot) => {
                if matches!(store.current_route(), Some(Route::RoomInfo { room_id } | Route::SpaceSettings { space_id: room_id }) if room_id == snapshot.room_id)
                {
                    if store.active_room.get().as_deref() == Some(snapshot.room_id.as_str()) {
                        store
                            .active_room_power_levels
                            .set(Some(Rc::new(snapshot.power_levels.clone())));
                    }
                    store.room_info_loading.set(false);
                    store.room_info.set(Some(snapshot));
                }
            }
            Event::RoomProfileReady { room_id, profile } => {
                if store.active_room.get().as_deref() == Some(room_id.as_str()) {
                    store.active_room_profile.set(Some(profile));
                }
            }
            Event::RoomPowerLevelsReady { room_id, levels } => {
                if store.active_room.get().as_deref() == Some(room_id.as_str()) {
                    store.active_room_power_levels.set(Some(Rc::new(levels)));
                }
            }
            Event::RoomInfoFailed(message) => {
                store.room_info_loading.set(false);
                show_snackbar(message);
            }
            Event::ThreadFailed {
                revision,
                room_id,
                root_event_id,
                message,
            } => {
                if store.thread_revision.get() == revision
                    && store.thread_room_id.get().as_deref() == Some(room_id.as_str())
                    && store.thread_root_id.get().as_deref() == Some(root_event_id.as_str())
                {
                    store.thread_loading.set(false);
                    store.thread_page.clear();
                    store.thread_has_more.set(false);
                    store.thread_error.set(Some(message));
                }
            }
            Event::ReadMarkersChanged { room_id, guard } => {
                if guard.is_current() {
                    store.refresh_read_markers(&room_id);
                }
            }
            Event::MarkedReadAt {
                room_id,
                guard,
                event_id,
                timestamp_ms,
            } => {
                if guard.is_current() {
                    store.record_read_marker(&room_id, event_id, timestamp_ms);
                }
            }
            Event::AttachmentUploadProgress {
                index,
                total,
                file_name,
                sent,
                total_bytes,
                room_id,
                txn_id,
            } => {
                let bytes = total_bytes.unwrap_or(0);
                let progress = if bytes > 0 {
                    (sent as f32 / bytes as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                store
                    .attachment_busy
                    .set(Some(format!("{file_name} ({}/{})", index + 1, total)));
                store.attachment_progress.set(progress);
                store
                    .attachment_txn
                    .set((!txn_id.is_empty()).then_some((room_id.clone(), txn_id.clone())));
                store.attachment_stage.set(if progress >= 1.0 {
                    crate::store::AttachmentStage::Sending
                } else if sent == 0 {
                    crate::store::AttachmentStage::Preparing
                } else {
                    crate::store::AttachmentStage::Uploading
                });
            }
            Event::AttachmentUploadFailed { message } => {
                store.attachment_busy.set(None);
                store.attachment_txn.set(None);
                store.attachment_progress.set(0.0);
                store
                    .attachment_stage
                    .set(crate::store::AttachmentStage::Preparing);
                show_snackbar(message);
            }
            Event::AttachmentUploadFinished => {
                store.attachment_busy.set(None);
                store.attachment_txn.set(None);
                store.attachment_progress.set(0.0);
                store
                    .attachment_stage
                    .set(crate::store::AttachmentStage::Preparing);
            }
        }
    }

    let nav = store.nav.get();
    store.finish_read_markers();
    crate::components::voice_recorder::finish_uploads(&store);
    store.pack_updates.finish();
    let back_store = store.clone();
    let back_check_store = store.clone();
    let back_check = nav.clone();
    repose_navigation::back::set_checked(
        Some(Rc::new(move || {
            if back_store.app_locked.get() {
                return true;
            }
            if back_store.avatar_viewer.get().is_some() {
                back_store.avatar_viewer.set(None);
                return true;
            }
            if back_store.location_viewer.get().is_some() {
                back_store.location_viewer.set(None);
                return true;
            }
            if back_store.location_picker_open.get() {
                back_store.location_picker_open.set(false);
                back_store.picker_initial.set(None);
                return true;
            }
            if back_store.expanded_message_id.get().is_some() {
                back_store.expanded_message_id.set(None);
                return true;
            }
            if back_store.viewer_event_id.get().is_some() {
                back_store.viewer_event_id.set(None);
                return true;
            }
            #[cfg(feature = "calls")]
            if back_store.call.peek().is_some() && sages_call_repose::minimize_active_call() {
                return true;
            }
            #[cfg(feature = "calls")]
            if back_store.call_connecting.peek().is_some() {
                return true;
            }
            back_store.pop_route();
            true
        })),
        Some(Rc::new(move || {
            back_check.len() > 1
                || back_check_store.app_locked.peek()
                || back_check_store.avatar_viewer.peek().is_some()
                || back_check_store.viewer_event_id.peek().is_some()
                || back_check_store.location_picker_open.peek()
                || back_check_store.expanded_message_id.peek().is_some()
                || back_check_store.location_viewer.peek().is_some()
                || back_check_store.call.peek().is_some()
                || back_check_store.call_connecting.peek().is_some()
        })),
    );
    let splash_cleared = remember_state_with_key("android-splash-clear", || false);
    if !*splash_cleared.borrow() {
        *splash_cleared.borrow_mut() = true;
        #[cfg(target_os = "android")]
        rlobkit_app_events::splash::set_keep_on_screen(false);
    }
    let lifecycle_registered = remember_state_with_key("app-lifecycle-listener", || false);
    if !*lifecycle_registered.borrow() {
        *lifecycle_registered.borrow_mut() = true;
        #[cfg(not(target_family = "wasm"))]
        {
            let tx = store.ui_events.clone();
            let commands = store.commands.clone();
            repose_platform::add_lifecycle_listener(Box::new(move |state| {
                let at = repose_platform::lifecycle_transition()
                    .map(|(_, instant)| instant)
                    .unwrap_or_else(web_time::Instant::now);
                let _ = commands.send(Command::SetAppBackgrounded(matches!(
                    state,
                    repose_platform::AppLifecycle::Background
                )));
                let _ = tx.send(match state {
                    repose_platform::AppLifecycle::Foreground => Event::AppWentToForeground(at),
                    repose_platform::AppLifecycle::Background => Event::AppWentToBackground(at),
                });
            }));
        }
    }
    let notif_permission_asked = remember_state_with_key("notif-permission-request", || false);
    if !*notif_permission_asked.borrow()
        && cfg!(target_os = "android")
        && !store.app_locked.get()
        && !store.app_in_background.get()
        && store.credential_request.get().is_none()
        && !crate::platform::notifications_granted()
    {
        *notif_permission_asked.borrow_mut() = true;
        #[cfg(target_os = "android")]
        {
            let tx = store.commands.clone();
            std::thread::spawn(move || {
                let ok = crate::platform::request_notification_permission();
                let _ = tx.send(Command::NotificationPermissionResult(ok));
            });
        }
    }
    let push_registered = remember_state_with_key("unified-push-init", || false);
    if !*push_registered.borrow()
        && crate::platform::supports_unified_push()
        && crate::platform::notifications_granted()
    {
        *push_registered.borrow_mut() = true;
        crate::platform::register_unified_push();
    }
    let notif_click_registered = remember_state_with_key("notif-click-handler", || false);
    if !*notif_click_registered.borrow() {
        *notif_click_registered.borrow_mut() = true;
        #[cfg(target_family = "wasm")]
        {
            let click_store = store.clone();
            crate::platform::set_notification_click_handler(move |tag| {
                let (room, thread) = crate::store::split_notification_tag(&tag);
                click_store.open_room(&room, None);
                if let Some(thread) = thread {
                    let name = click_store
                        .rooms
                        .get()
                        .iter()
                        .find(|entry| entry.room_id == room)
                        .map(|entry| entry.name.clone())
                        .unwrap_or_else(|| room.clone());
                    click_store.open_thread(room, thread, name, None);
                }
            });
        }
        #[cfg(not(any(target_os = "android", target_family = "wasm")))]
        {
            let tx = store.commands.clone();
            crate::platform::set_notification_click_handler(move |tag| {
                let (room, thread) = crate::store::split_notification_tag(&tag);
                let mut room_link = crate::matrix_links::RoomLink::room(room);
                room_link.thread_id = thread;
                let link = crate::matrix_links::MatrixLink::Room(room_link);
                let _ = tx.send(Command::OpenMatrixLink(link));
            });
        }
    }
    let hide_navigation_bar = store.settings.get().hide_navigation_bar;
    let last_navigation_hidden = remember_with_key("system:navigation-hidden", || {
        std::cell::Cell::new(!hide_navigation_bar)
    });
    if last_navigation_hidden.replace(hide_navigation_bar) != hide_navigation_bar {
        crate::platform::set_navigation_bar_hidden(hide_navigation_bar);
    }
    let active_room_now = store.active_room.get().unwrap_or_default();
    let last_clear_room = remember_state_with_key("notif-clear-room", String::new);
    if last_clear_room.replace(active_room_now.clone()) != active_room_now
        && !active_room_now.is_empty()
        && !store.settings.get().notify_while_room_open
    {
        for tag in store.take_notification_tags_for_room(&active_room_now) {
            crate::platform::cancel_room_notifications(&tag);
        }
    }
    let route = nav.last().cloned().unwrap_or(Route::Connect);
    let booting = store.booting.get() && nav.is_empty();
    let current = if booting {
        splash_screen()
    } else {
        screen_for_route(&store, &route)
    };
    let previous_depth = remember_state_with_key("mages:route-depth", || nav.len());
    let popped = nav.len() < previous_depth.replace(nav.len());
    let gesture_committed = popped && repose_core::back::take_committed();
    let split_panes = split_pane_route(&store, &route);
    let scene_key = if booting {
        "splash".to_owned()
    } else if split_panes {
        "rooms".to_owned()
    } else {
        match &route {
            Route::Connect => "connect".to_owned(),
            Route::Rooms => "rooms".to_owned(),
            Route::Room { room_id, .. } => format!("room:{room_id}"),
            Route::Thread {
                room_id,
                root_event_id,
                ..
            } => format!("thread:{room_id}:{root_event_id}"),
            Route::SpaceDetail { space_id, .. } => format!("space-detail:{space_id}"),
            Route::SpaceSettings { space_id } => format!("space-settings:{space_id}"),
            Route::RoomInfo { room_id } => format!("room-info:{room_id}"),
            Route::MediaGallery { room_id } => format!("media-gallery:{room_id}"),
            Route::RoomWallpaper { room_id } => format!("room-wallpaper:{room_id}"),
            Route::ImagePackEditor { room_id } => format!("image-pack:{room_id}"),
            Route::ForwardPicker { room_id, .. } => format!("forward:{room_id}"),
            Route::JoinRoom(_) => "join-room".to_owned(),
            other => format!("{other:?}"),
        }
    };
    use crate::settings::NavAnimation;
    let settings = store.settings.get();
    let motion = match (settings.nav_animation, settings.reduce_motion) {
        (NavAnimation::Fade, _) | (_, true) => SceneMotion::Fade,
        _ => SceneMotion::Slide,
    };
    let transition_spec = match motion {
        SceneMotion::Fade => {
            AnimationSpec::tween(Duration::from_millis(450), Easing::FastOutSlowIn)
        }
        _ => AnimationSpec::tween(Duration::from_millis(350), Easing::FastOutSlowIn),
    };
    fn predictive_vertical_offset(touch_delta_y: f32, scale: f32, height: f32, margin: f32) -> f32 {
        let travel_limit = height * (1.0 - scale) / 2.0 - margin;
        if travel_limit <= 0.0 || height <= 0.0 {
            return 0.0;
        }
        let travel = (touch_delta_y.abs() / (height / 2.0)).min(1.0);
        let decelerated = 1.0 - (1.0 - travel) * (1.0 - travel);
        travel_limit * decelerated * touch_delta_y.signum()
    }

    let gesture = repose_core::back::gesture();
    let touch_start = remember_state_with_key("predictive-back-touch-start", || f32::NAN);
    if gesture.active && touch_start.borrow().is_nan() {
        *touch_start.borrow_mut() = gesture.touch_y;
    }
    if !gesture.active && gesture.progress <= 0.0 {
        *touch_start.borrow_mut() = f32::NAN;
    }
    let touch_delta_y = if touch_start.borrow().is_nan() {
        0.0
    } else {
        gesture.touch_y - *touch_start.borrow()
    };
    let back_overlay_open = store.app_locked.get()
        || store.avatar_viewer.get().is_some()
        || store.location_viewer.get().is_some()
        || store.location_picker_open.get()
        || store.expanded_message_id.get().is_some()
        || store.viewer_event_id.get().is_some()
        || store.call.peek().is_some()
        || store.call_connecting.peek().is_some();
    let predictive = gesture.progress > 0.0
        && nav.len() > 1
        && !back_overlay_open
        && settings.nav_animation != NavAnimation::Instant
        && motion != SceneMotion::Fade
        && !split_panes;
    let base = if predictive {
        let previous = screen_for_route(&store, &nav[nav.len() - 2]);
        let width = Dp(get_window_container_width()).to_px().0;
        let (background, foreground) = if settings.nav_animation == NavAnimation::Aosp {
            let height = Dp(get_window_container_height()).to_px().0;
            let margin = Dp(8.0).to_px().0;
            let progress = gesture.progress.clamp(0.0, 1.0);
            let eased =
                Easing::Custom(repose_core::animation::CubicBezier::new(0.1, 0.1, 0.0, 1.0))
                    .interpolate(progress);
            let scale = 1.0 - 0.15 * eased;
            let slide_x = match gesture.edge {
                repose_core::back::SwipeEdge::Right => 0.0,
                repose_core::back::SwipeEdge::Left => {
                    (width * 0.15 / 2.0 - margin).max(0.0) * eased
                }
            };
            let shift_y = predictive_vertical_offset(touch_delta_y, scale, height, margin) / scale;
            let commit_phase = repose_core::back::commit_phase();
            let alpha = match commit_phase {
                Some(phase) => 1.0 - Easing::FastOutSlowIn.interpolate(phase),
                None => 1.0,
            };
            let settle = match commit_phase {
                Some(phase) => Easing::FastOutSlowIn.interpolate(phase),
                None => 0.0,
            };
            let scrim_alpha = if theme().background.relative_luminance() < 0.5 {
                0.8
            } else {
                0.2
            };
            let corner_radius = Px(repose_core::locals::window_insets().corner_radius).to_dp();
            let background_shift = -Dp(96.0).to_px().0 * (1.0 - settle);
            let background = UiBox(
                Modifier::new()
                    .fill_max_size()
                    .translate(background_shift, 0.0)
                    .clip_rounded(corner_radius),
            )
            .child(
                ZStack(Modifier::new().fill_max_size()).child((
                    previous,
                    UiBox(
                        Modifier::new()
                            .fill_max_size()
                            .background(Color::BLACK.with_alpha_f32(scrim_alpha * (1.0 - settle))),
                    )
                    .child(UiBox(Modifier::new())),
                )),
            );
            let foreground = Modifier::new()
                .scale(scale)
                .translate(slide_x, shift_y)
                .clip_rounded(corner_radius)
                .alpha(alpha);
            (background, foreground)
        } else {
            let progress = gesture.progress.clamp(0.0, 1.0);
            let (dx, background_dx) = match gesture.edge {
                repose_core::back::SwipeEdge::Left => (progress * width, -(1.0 - progress) * width),
                repose_core::back::SwipeEdge::Right => {
                    (-progress * width, (1.0 - progress) * width)
                }
            };
            (
                UiBox(
                    Modifier::new()
                        .fill_max_size()
                        .translate(background_dx, 0.0)
                        .alpha(progress),
                )
                .child(previous),
                Modifier::new().translate(dx, 0.0).alpha(1.0 - progress),
            )
        };
        ZStack(Modifier::new().fill_max_size()).child((
            background,
            UiBox(Modifier::new().fill_max_size().then(foreground)).child(current),
        ))
    } else {
        SceneTransitionHostWithMotion(
            "mages",
            scene_key,
            if gesture_committed || settings.nav_animation == NavAnimation::Instant {
                TransitionDir::None
            } else if popped {
                TransitionDir::Pop
            } else {
                TransitionDir::Push
            },
            motion,
            transition_spec,
            current,
        )
    };
    let locked = store.app_locked.get();
    if let Some(overlay) = repose_ui::overlay::ambient_overlay() {
        overlay.set_suspended(locked);
    }
    if !matches!(route, Route::Room { .. } | Route::Thread { .. }) {
        store.expanded_message_id.set_neq(None);
    }
    crate::components::message_bubble::full_message_overlay(store.clone());
    let lock_store = store.clone();
    let settings_now = store.settings.get();
    let ringing = if settings_now.call_notifications_enabled
        && settings_now.show_incoming_call_screen
        && store.call.peek().is_none()
        && store.call_connecting.peek().is_none()
    {
        store
            .incoming_calls
            .get()
            .into_iter()
            .find(|call| call.expires_at_ms > crate::store::now_ms())
    } else {
        None
    };
    let ringing_above_lock = locked && settings_now.answer_calls_when_locked;
    #[cfg(feature = "calls")]
    let content = match store.call.get() {
        Some(session) => {
            let screen = sages_call_repose::room_call_screen(
                session.active.handle.clone(),
                sages_call_repose::CallPresentation {
                    title: &session.active.room_name,
                    local_preview: session.active.preview(),
                    #[cfg(target_os = "android")]
                    set_media: Some(Rc::new(crate::platform::call_media::set_media)),
                    #[cfg(not(target_os = "android"))]
                    set_media: None,
                    audio_output: Some(session.active.audio_output()),
                    join: None,
                    invite_url: Some(format!(
                        "https://matrix.to/#/{room_id}",
                        room_id = session.active.room_id
                    )),
                    switch_camera: None,
                },
            );
            ZStack(Modifier::new().fill_max_size()).child((base, screen))
        }
        None => match store.call_connecting.get() {
            Some(title) => {
                let end_store = store.clone();
                sages_call_repose::connecting_call_screen(title, move || end_store.end_call())
            }
            None => base,
        },
    };
    #[cfg(not(feature = "calls"))]
    let content = base;
    let mut layers: Vec<View> = vec![content];
    if let Some(call) = &ringing {
        if !ringing_above_lock {
            layers.push(incoming_call_screen(&store, call.clone()));
        }
    }
    let expired_id = store.expired_account.get();
    let expired_state = remember_with_key("session-expired-dialog", DialogState::new);
    if let Some(expired_id) = expired_id {
        expired_state.show();
        layers.push(session_expired_dialog(&store, &expired_id, expired_state));
    } else {
        crate::components::core::dismiss_dialog(expired_state);
    }
    if locked {
        layers.clear();
        layers.push(app_lock_screen(&lock_store));
    }
    if let Some(call) = &ringing {
        if ringing_above_lock {
            layers.push(incoming_call_screen(&store, call.clone()));
        }
    }
    if layers.len() == 1 {
        layers.pop().expect("content layer")
    } else {
        ZStack(Modifier::new().fill_max_size()).with_children(layers)
    }
}

fn report_ringing(store: &Store, call: crate::store::IncomingCall) {
    let settings = store.settings.get();
    let show_screen = settings.show_incoming_call_screen;
    let caller = call.caller_name.clone();
    let room_name = call.room_name.clone();
    let room_id = call.room_id.clone();
    if !store.report_incoming_call(call) {
        return;
    }
    if store.app_in_background.get() || !show_screen {
        let target = if room_name.trim().is_empty() {
            caller.clone()
        } else {
            room_name.clone()
        };
        let body = crate::l10n::text_with("notif_incoming_call_for", &[&target]);
        maybe_notify(store, &caller, &body, &room_id, None);
    }
}

fn detect_timeline_ringing(store: &Store, event: &MessageEvent) {
    let ringing = event.event_type == sages_core::EventType::CallInvite
        || (event.event_type == sages_core::EventType::CallNotification && event.call_is_ring);
    if !ringing || event.is_redacted || event.call_declined {
        return;
    }
    if store.active_user_id().as_deref() == Some(event.sender.as_str()) {
        return;
    }
    let caller_name = event
        .sender_display_name
        .clone()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| crate::components::format::format_display_name(&event.sender));
    report_ringing(
        store,
        crate::store::IncomingCall {
            room_id: event.room_id.clone(),
            event_id: event.event_id.clone(),
            caller_id: event.sender.clone(),
            caller_name,
            caller_avatar_url: event.sender_avatar_url.clone(),
            room_name: store
                .rooms
                .get()
                .iter()
                .find(|entry| entry.room_id == event.room_id)
                .map(|entry| entry.name.clone())
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| crate::components::format::format_display_name(&event.sender)),
            expires_at_ms: event
                .call_expires_at_ms
                .unwrap_or_else(|| event.timestamp_ms + crate::store::INCOMING_CALL_TIMEOUT_MS),
            ts_ms: event.timestamp_ms,
            is_voice_only: event.call_type.as_deref() == Some("audio"),
        },
    );
}

fn incoming_call_screen(store: &Rc<Store>, call: crate::store::IncomingCall) -> View {
    let th = theme();
    let answer_store = store.clone();
    let answer_call = call.clone();
    let decline_store = store.clone();
    let decline_room = call.room_id.clone();
    let decline_event = call.event_id.clone();
    let call_label = if call.is_voice_only {
        crate::l10n::text("incoming_voice_call")
    } else {
        crate::l10n::text("incoming_call")
    };
    let subtitle = if call.room_name.trim().is_empty() || call.room_name == call.caller_name {
        call_label
    } else {
        format!("{call_label} • {}", call.room_name)
    };
    let button_colors =
        |container: Color, content: Color| repose_material::material3::IconButtonColors {
            container_color: container,
            content_color: content,
            disabled_container_color: container,
            disabled_content_color: content,
        };
    let card = repose_material::material3::Surface(
        repose_material::material3::SurfaceConfig {
            color: th.surface_container_high,
            tonal_elevation: Dp(6.0),
            shadow_elevation: Dp(12.0),
            shape_radius: Dp(20.0),
            modifier: Modifier::new()
                .padding_values(PaddingValues {
                    left: Dp(16.0),
                    right: Dp(16.0),
                    top: Dp(76.0),
                    bottom: Dp(76.0),
                })
                .max_width(Dp(380.0)),
            ..Default::default()
        },
        move || {
            Row(Modifier::new()
                .padding_values(PaddingValues {
                    left: Dp(14.0),
                    right: Dp(14.0),
                    top: Dp(12.0),
                    bottom: Dp(12.0),
                })
                .align_items(AlignItems::CENTER))
            .child((
                crate::components::avatar::palette_avatar(
                    store,
                    &call.caller_name,
                    call.caller_avatar_url.as_deref(),
                    Dp(48.0),
                    &call.caller_id,
                ),
                UiBox(Modifier::new().width(Dp(12.0))),
                Column(Modifier::new().weight(1.0).min_width(Dp::ZERO)).child((
                    Text(call.caller_name.clone())
                        .type_style(th.typography.title_small)
                        .font_weight(repose_core::FontWeight::SEMI_BOLD)
                        .color(th.on_surface)
                        .max_lines(1)
                        .overflow_ellipsize(),
                    Text(subtitle.clone())
                        .type_style(th.typography.body_small)
                        .color(th.primary)
                        .max_lines(1)
                        .overflow_ellipsize(),
                )),
                Row(Modifier::new().gap(Dp(8.0))).child((
                    repose_material::material3::IconButton(
                        repose_material::Icon(crate::symbols::Symbols::call_end).size(Sp(22.0)),
                        move || {
                            decline_store
                                .decline_incoming_call(decline_room.clone(), decline_event.clone())
                        },
                        repose_material::material3::IconButtonConfig {
                            colors: button_colors(th.error, th.on_error),
                            container_size: Some(repose_core::DpSize::new(Dp(44.0), Dp(44.0))),
                            shape_radius: Some(Dp(22.0)),
                            ..Default::default()
                        },
                    ),
                    repose_material::material3::IconButton(
                        repose_material::Icon(crate::symbols::Symbols::call).size(Sp(22.0)),
                        move || answer_store.answer_incoming_call(answer_call.clone()),
                        repose_material::material3::IconButtonConfig {
                            colors: button_colors(
                                Color::from_rgb(0x22, 0xC5, 0x5E),
                                Color::from_rgb(0x06, 0x21, 0x0F),
                            ),
                            container_size: Some(repose_core::DpSize::new(Dp(44.0), Dp(44.0))),
                            shape_radius: Some(Dp(22.0)),
                            ..Default::default()
                        },
                    ),
                )),
            ))
        },
    );
    UiBox(Modifier::new().fill_max_size()).child(
        UiBox(
            Modifier::new()
                .fill_max_size()
                .justify_content(JustifyContent::CENTER)
                .align_items(AlignItems::START),
        )
        .child(card),
    )
}

fn mode_allows(mode: &sages_core::FfiRoomNotificationMode, is_mention: bool) -> bool {
    match mode {
        sages_core::FfiRoomNotificationMode::AllMessages => true,
        sages_core::FfiRoomNotificationMode::MentionsAndKeywordsOnly => is_mention,
        sages_core::FfiRoomNotificationMode::Mute => false,
    }
}

fn maybe_notify(store: &Store, title: &str, body: &str, room_id: &str, thread_root: Option<&str>) {
    let settings = store.settings.get();
    if !settings.notifications_enabled || !crate::platform::notifications_granted() {
        return;
    }
    if !store.app_in_background.get()
        && !settings.notify_while_room_open
        && store.active_room.get().as_deref() == Some(room_id)
    {
        return;
    }
    let shown_body = if settings.notification_show_preview && !body.trim().is_empty() {
        body.to_string()
    } else {
        crate::l10n::text("notif_new_message")
    };
    let number = if settings.show_total_unread_badge {
        store.total_unread.get() as u32
    } else {
        0
    };
    let quiet = crate::settings::in_quiet_hours(&settings);
    store.note_notification_tag(crate::store::notification_tag(room_id, thread_root));
    crate::platform::notify_room(
        title,
        &shown_body,
        room_id,
        thread_root,
        settings.notification_vibrate && !quiet,
        settings.notification_sound && !quiet,
        number,
    );
}

fn dispatch_register_pusher(store: &Store, endpoint: &str) {
    #[cfg(target_family = "wasm")]
    {
        let Some((p256dh, auth)) = crate::platform::web_push_keys() else {
            return;
        };
        let _ = store.commands.send(Command::RegisterWebPushPusher {
            endpoint: endpoint.to_string(),
            p256dh,
            auth,
            lang: crate::l10n::tag_for(store.settings.get().language),
            profile_tag: store.active_user_id(),
        });
    }
    #[cfg(not(target_family = "wasm"))]
    let _ = store.commands.send(Command::RegisterPusher {
        endpoint: endpoint.to_string(),
        app_id: "org.mlm.sages".to_string(),
        device_name: crate::platform::device_model(),
        lang: crate::l10n::tag_for(store.settings.get().language),
        profile_tag: store.active_user_id(),
    });
}

fn session_expired_dialog(
    store: &Rc<Store>,
    account_id: &str,
    state: Rc<repose_material::material3::DialogState>,
) -> View {
    use repose_core::prelude::*;
    use repose_material::material3::{AlertDialog, ButtonConfig, TextButton};

    let user_id = store
        .accounts
        .get()
        .iter()
        .find(|account| account.id == account_id)
        .map(|account| account.user_id.clone())
        .unwrap_or_default();
    let was_active = store.active_account.get().as_deref() == Some(account_id);
    let clear = store.clone();
    let sign_in_store = store.clone();
    let sign_in_id = account_id.to_owned();
    let remove_store = store.clone();
    let remove_id = account_id.to_owned();
    let dismiss = store.clone();
    let close: Rc<dyn Fn()> = Rc::new(move || dismiss.expired_account.set(None));
    let config = crate::components::core::alert_config(close.clone());
    AlertDialog(
        state,
        Text(crate::l10n::text("session_expired_title"))
            .font_weight(repose_core::FontWeight::SEMI_BOLD),
        Text(crate::l10n::text_with("session_expired_body", &[&user_id]))
            .type_style(theme().typography.body_medium),
        TextButton(
            Modifier::new(),
            move || {
                clear.expired_account.set(None);
                let _ = sign_in_store.commands.send(Command::SignInAgain {
                    account_id: sign_in_id.clone(),
                });
                if !was_active {
                    sign_in_store.adding_account.set(true);
                    sign_in_store.push_route(Route::Connect);
                    sign_in_store.busy.set(false);
                    sign_in_store.status.set(None);
                    sign_in_store.reload_accounts();
                    sign_in_store.begin_probe();
                }
            },
            ButtonConfig::default(),
            || Text(crate::l10n::text("sign_in_again")),
        ),
        Some(Row(Modifier::new().align_items(AlignItems::CENTER)).child((
            TextButton(
                Modifier::new(),
                move || close(),
                ButtonConfig::default(),
                || Text(crate::l10n::text("cancel")),
            ),
            TextButton(
                Modifier::new(),
                move || {
                    remove_store.expired_account.set(None);
                    let _ = remove_store.commands.send(Command::RemoveAccount {
                        account_id: remove_id.clone(),
                    });
                },
                ButtonConfig::default(),
                || Text(crate::l10n::text("remove_account")),
            ),
        ))),
        config,
    )
}

fn app_lock_screen(store: &Rc<Store>) -> View {
    let th = theme();
    let episode = store.app_lock_episode.get();
    let inflight = store.credential_request.get().is_some();
    let prompted: Rc<std::cell::Cell<bool>> =
        remember_with_key(format!("app-lock:prompted:{episode}"), || {
            std::cell::Cell::new(false)
        });
    if !store.app_in_background.get() && !inflight && !prompted.replace(true) {
        store.request_credential(CredentialPurpose::Unlock);
    }
    let button_store = store.clone();
    UiBox(Modifier::new().fill_max_size().background(th.background)).child(
        Center(Modifier::new().fill_max_size()).child(
            Column(
                Modifier::new()
                    .padding(Dp(32.0))
                    .align_items(AlignItems::CENTER)
                    .gap(Dp(8.0)),
            )
            .child((
                repose_material::Icon(crate::symbols::Symbols::lock_filled)
                    .size(Sp(80.0))
                    .color(th.primary),
                Text(crate::l10n::text("sages_is_locked"))
                    .type_style(th.typography.headline_small)
                    .color(th.on_background),
                Text(crate::l10n::text("unlock_with_biometrics_or_device_pin"))
                    .type_style(th.typography.body_medium)
                    .color(th.on_surface_variant),
                UiBox(Modifier::new().height(Dp(24.0))),
                repose_material::material3::Button(
                    Modifier::new(),
                    move || button_store.request_credential(CredentialPurpose::Unlock),
                    repose_material::material3::ButtonConfig {
                        enabled: !inflight,
                        ..Default::default()
                    },
                    || Text(crate::l10n::text("unlock")),
                ),
            )),
        ),
    )
}

fn split_pane_route(store: &Store, route: &Route) -> bool {
    store.settings.get().split_panes
        && window_size_class().is_expanded_width()
        && matches!(route, Route::Rooms | Route::Room { .. })
}

#[cfg(target_os = "android")]
fn clear_splash_gate() {
    repose_platform::android::dismiss_splash();
}

#[cfg(not(target_os = "android"))]
fn clear_splash_gate() {}

fn splash_screen() -> View {
    let th = theme();
    Center(
        Modifier::new()
            .fill_max_size()
            .background(th.surface_container_low),
    )
    .child(
        Column(
            Modifier::new()
                .align_items(AlignItems::CENTER)
                .gap(Dp(24.0)),
        )
        .child((
            Text("Sages")
                .type_style(th.typography.headline_large)
                .color(th.on_surface),
            CircularProgressIndicator(None, CircularProgressIndicatorConfig::default()),
        )),
    )
}
fn screen_for_route(store: &Rc<Store>, route: &Route) -> View {
    let store = store.clone();
    if split_pane_route(&store, route) {
        use repose_ui::{Box, Row, TextStyle, ViewExt};
        let percent = store.settings.get().split_room_list_percent.clamp(15, 50) as f32;
        let pane = |w| {
            Modifier::new()
                .weight(w)
                .min_width(Dp::ZERO)
                .fill_max_height()
                .clip_to_bounds()
        };
        let list = rooms::rooms_screen(store.clone());
        let open = matches!(route, Route::Room { .. });
        let empty = crate::components::core::empty_state(
            repose_material::Icon(crate::symbols::Symbols::chat_bubble).size(Sp(64.0)),
            crate::l10n::text("select_conversation_title"),
            Some(crate::l10n::text("select_conversation_subtitle")),
            None,
        );
        let chat = open.then(|| timeline::timeline_screen(store.clone()));
        let last_chat = remember_with_key("split:detail-chat", || {
            std::cell::RefCell::new(None::<View>)
        });
        if let Some(chat) = &chat {
            *last_chat.borrow_mut() = Some(chat.clone());
        }
        let previous = last_chat.borrow().clone();
        let chat_layer = match previous {
            Some(view) => repose_ui::anim_ext::AnimatedVisibility(
                open,
                view,
                repose_ui::anim_ext::AnimatedVisibilityConfig::with_key("split:detail-chat-vis"),
            ),
            None => Box(Modifier::new()),
        };
        let empty_layer = repose_ui::anim_ext::AnimatedVisibility(
            !open,
            empty,
            repose_ui::anim_ext::AnimatedVisibilityConfig::with_key("split:detail-empty"),
        );
        let detail = ZStack(Modifier::new().fill_max_size()).child((chat_layer, empty_layer));
        return Row(Modifier::new().fill_max_size()).child((
            Box(pane(percent)).child(list),
            VerticalDivider(Default::default()),
            Box(pane(100.0 - percent)).child(detail),
        ));
    }

    match route {
        Route::Connect => connect::connect_screen(store),
        Route::Rooms => rooms::rooms_screen(store),
        Route::Room { .. } => timeline::timeline_screen(store),
        Route::QuickReactions => quick_reactions::quick_reactions_screen(store),
        Route::Bookmarks => bookmarks::bookmarks_screen(store),
        Route::Search => search::search_screen(store),
        Route::Thread { .. } => thread::thread_screen(store),
        Route::RoomInfo { room_id } => room_info::room_info_screen(store, room_id.clone()),
        Route::Wallpaper => wallpaper::wallpaper_screen(store, None),
        Route::RoomWallpaper { room_id } => {
            wallpaper::wallpaper_screen(store, Some(room_id.clone()))
        }
        Route::NotificationRules => notification_rules::notification_rules_screen(store),
        Route::MessageMenu => message_menu::message_menu_screen(store),
        Route::Security => security::security_screen(store),
        Route::Settings => settings::settings_screen(store),
        Route::About => about::about_screen(store),
        Route::DeveloperTools => developer_tools::developer_tools_screen(store),
        Route::ImagePackEditor { room_id } => {
            image_pack_editor::image_pack_editor_screen(store, room_id.clone())
        }
        Route::Discover => discover::discover_screen(store),
        Route::JoinRoom(link) => join_room::join_room_screen(store, link.clone()),
        Route::ForwardPicker { room_id, event_ids } => {
            forward_picker::forward_picker_screen(store, room_id.clone(), event_ids.clone())
        }
        Route::MediaCache => media_cache::media_cache_screen(store),
        Route::MediaGallery { room_id } => {
            media_gallery::media_gallery_screen(store, room_id.clone())
        }
        Route::Spaces => spaces::spaces_screen(store),
        Route::SpaceDetail { space_id, name } => {
            space_detail::space_detail_screen(store, space_id.clone(), name.clone())
        }
        Route::SpaceSettings { space_id } => {
            let name = store
                .spaces
                .get()
                .iter()
                .find(|s| s.room_id == *space_id)
                .map(|s| s.name.clone())
                .or_else(|| {
                    store
                        .rooms
                        .get()
                        .iter()
                        .find(|r| r.room_id == *space_id)
                        .map(|r| r.name.clone())
                })
                .unwrap_or_else(|| space_id.clone());
            space_settings::space_settings_screen(store, space_id.clone(), name)
        }
    }
}
