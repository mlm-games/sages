use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use repose_core::prelude::*;

use sages_core::ConnectionState;
use sages_core::MessageEvent;
use sages_core::TimelineDiffKind;

use repose_core::RenderContext;
use repose_material::material3::{SnackbarDuration, show_simple_snackbar};
use repose_navigation::{
    TransitionDir,
    scene::{SceneMotion, SceneTransitionHostWithMotion},
};
use repose_ui::overlay::SnackbarController;
use repose_ui::{Box as UiBox, ViewExt, ZStack};

use crate::screens::{
    about, bookmarks, connect, developer_tools, discover, forward_picker, image_pack_editor,
    join_room, media_cache, media_gallery, message_menu, notification_rules, quick_reactions,
    room_info, rooms, search, security, settings, space_detail, space_settings, spaces, thread,
    timeline, wallpaper,
};
use crate::store::{Command, Event, QrPhase, Route, Store};

fn apply_timeline_diff(messages: &Signal<Vec<MessageEvent>>, diff: TimelineDiffKind) {
    let mut items = messages.get();
    match diff {
        TimelineDiffKind::Reset { values } => items = values,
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
    messages.set(items);
}

pub fn show_snackbar(message: String) {
    let controller = SnackbarController::ambient();
    show_simple_snackbar(
        &controller,
        message,
        None,
        None,
        SnackbarDuration::Short.to_millis(),
    );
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

pub fn root_view(store: Rc<Store>, render_cx: &RenderContext) -> View {
    store.set_render_cx(render_cx.clone());
    #[cfg(target_os = "android")]
    crate::platform::complete_picker();
    while let Ok(evt) = store.events.try_recv() {
        match evt {
            Event::CallStarted { attempt, result } => store.call_started(attempt, result),
            Event::CallEnded(attempt) => store.call_ended(attempt),
            #[cfg(target_os = "android")]
            Event::MatrixLinkReady { link, joined } => {
                if let Some(room_id) = joined {
                    store.open_room(&room_id, link.event_id);
                } else {
                    store.push_route(Route::JoinRoom(link));
                }
            }
            Event::ScheduledFinished(operation, outcome) => {
                crate::components::scheduled::complete(&store, operation, outcome);
            }
            Event::Verification(verification) => {
                store.verification.set(Some(verification));
            }
            Event::Connected { user_id, restored } => {
                store.end_call();
                log::info!("connected as {user_id} (restored={restored})");
                clear_login_flow(&store);
                store.password.set(String::new());
                store.status.set(None);
                store.adding_account.set(false);
                store.total_unread.set(0);
                store.reload_accounts();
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
                if !homeserver.is_empty() {
                    store.homeserver.set(homeserver);
                }
                store.rooms_loading.set(true);
                store.rooms.set(Vec::new());
                store.messages.set(Vec::new());
                store.active_room.set(None);
                store.parent_spaces.set(std::collections::HashMap::new());
                store.room_heroes.set(std::collections::HashMap::new());
                store.offline_banner.set(None);
                store.nav.set(vec![Route::Rooms]);
            }
            Event::SignInRequired => {
                store.end_call();
                if store.is_current_probe(0) && !store.busy.get() {
                    store.begin_probe();
                }
            }
            Event::LoginFailed(msg) => {
                clear_login_flow(&store);
                store.reload_accounts();
                store.status.set(Some(msg));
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
                let ids: Vec<String> = items.iter().map(|r| r.room_id.clone()).collect();
                store.rooms.set(items);
                store.maybe_fetch_room_meta(&ids);
            }
            Event::RoomsCached(items) => {
                if store.rooms.get().is_empty() {
                    let ids: Vec<String> = items.iter().map(|room| room.room_id.clone()).collect();
                    store.rooms.set(items);
                    store.maybe_fetch_room_meta(&ids);
                }
            }
            Event::RoomListFailed(msg) => {
                store.rooms_loading.set(false);
                show_snackbar(msg);
            }
            Event::TimelineDiff { room_id, diff } => {
                if store.active_room.get().as_deref() == Some(room_id.as_str()) {
                    let arrivals = match &diff {
                        TimelineDiffKind::Append { values } => values.as_slice(),
                        TimelineDiffKind::PushBack { value } => std::slice::from_ref(value),
                        _ => &[],
                    };
                    let fired: Vec<sages_core::MessageEvent> = match &diff {
                        TimelineDiffKind::Append { values }
                        | TimelineDiffKind::Reset { values } => values.clone(),
                        TimelineDiffKind::PushBack { value }
                        | TimelineDiffKind::PushFront { value }
                        | TimelineDiffKind::UpdateByItemId { value, .. }
                        | TimelineDiffKind::UpsertByItemId { value, .. }
                        | TimelineDiffKind::InsertNear { value, .. } => vec![value.clone()],
                        _ => Vec::new(),
                    };
                    crate::components::scheduled::forget_fired(&store, &fired);
                    crate::components::scheduled::cancel_on_new_message(&store, &room_id, arrivals);
                    let previous = store
                        .messages
                        .get()
                        .into_iter()
                        .rev()
                        .find(|message| {
                            message.event_type == sages_core::EventType::RoomPowerLevels
                        })
                        .map(|message| message.event_id);
                    store.timeline_loading.set(false);
                    apply_timeline_diff(&store.messages, diff);
                    let current = store
                        .messages
                        .get()
                        .into_iter()
                        .rev()
                        .find(|message| {
                            message.event_type == sages_core::EventType::RoomPowerLevels
                        })
                        .map(|message| message.event_id);
                    if current.is_some() && current != previous {
                        let _ = store
                            .commands
                            .send(crate::store::Command::LoadChatPermissions { room_id });
                    }
                }
            }
            Event::ThreadUnread(counts) => {
                store.thread_unread.set(counts);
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
            Event::TimelineFailed { room_id, message } => {
                if store.active_room.get().as_deref() == Some(room_id.as_str()) {
                    store.timeline_loading.set(false);
                    store.timeline_error.set(Some(message));
                }
            }
            Event::LoggedOut => {
                clear_login_flow(&store);
                store.total_unread.set(0);
                store.reload_accounts();
                store.rooms.set(Vec::new());
                store.messages.set(Vec::new());
                store.active_room.set(None);
                store.message_text.set(String::new());
                store.status.set(None);
                store.busy.set(false);
                store.rooms_loading.set(true);
                store.parent_spaces.set(std::collections::HashMap::new());
                store.room_heroes.set(std::collections::HashMap::new());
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
                store.last_read_ts.set(None);
            }
            Event::QrReady(matrix) => {
                store.qr_phase.set(QrPhase::Ready);
                store.qr_matrix.set(Some(matrix));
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
            Event::ImageLoaded { key, bytes } => {
                let handle = render_cx.image_from_encoded(bytes, true);
                store.image_loaded(key, handle);
            }
            Event::ImageFailed { key } => {
                store.finish_image(key);
            }
            Event::QrFailed(msg) => {
                clear_login_flow(&store);
                store.status.set(Some(msg));
            }
            Event::SyncStateChanged(state) => {
                let banner = connection_banner(&state);
                if banner.is_some() && store.rooms.get().is_empty() {
                    store.rooms_loading.set(false);
                }
                let target = store.clone();
                store
                    .offline_banner_debouncer
                    .call(move || target.offline_banner.set(banner));
            }
            Event::RoomActionFailed(msg) => {
                show_snackbar(msg);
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
            Event::ImagePacksChanged => {
                let _ = store
                    .commands
                    .send(Command::ListImagePacks { refresh: false });
            }
            Event::ParentSpacesReady(map) => {
                store.parent_spaces.set(map);
            }
            Event::RoomHeroesReady(map) => {
                store.room_heroes.set(map);
            }
            Event::AliasCheckResult { generation, state } => {
                if store.alias_generation_matches(generation) {
                    store.alias_check.set(state);
                }
            }
            Event::RoomCreated { room_id } => {
                store.create_room_busy.set(false);
                store.create_room_open.set(false);
                store.create_room_error.set(None);
                store
                    .alias_check
                    .set(crate::store::AliasCheckState::Unknown);
                store.open_room(&room_id, None);
            }
            Event::RoomCreateFailed(msg) => {
                store.create_room_busy.set(false);
                store.create_room_error.set(Some(msg));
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
                        show_snackbar(msg);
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
            Event::LiveLocationShares { shares, .. } => {
                store.live_location.set(shares);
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
            Event::PinFailed(msg) => show_snackbar(msg),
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
                        let _ = open::that_detached(&path);
                    }
                    #[cfg(not(target_os = "android"))]
                    AttachmentDownload::Reveal => {
                        if let Some(parent) = std::path::Path::new(&path).parent() {
                            let _ = open::that_detached(parent);
                        }
                    }
                    #[cfg(not(target_os = "android"))]
                    AttachmentDownload::Save(_) => show_snackbar(crate::l10n::text("download")),
                    #[cfg(target_os = "android")]
                    AttachmentDownload::Export(filename) => {
                        crate::platform::export_file(path.into(), filename);
                    }
                    AttachmentDownload::Share(mime) => {
                        crate::platform::share_file(std::path::Path::new(&path), &mime);
                    }
                    AttachmentDownload::OpenFile(mime) => {
                        crate::platform::open_file(std::path::Path::new(&path), &mime);
                    }
                    AttachmentDownload::PlayVoice => {
                        if store.take_voice_pending().as_deref() == Some(key.as_str()) {
                            let _ = store.commands.send(crate::store::Command::PlayVoice {
                                event_id: key,
                                path,
                            });
                        }
                    }
                }
            }
            Event::AttachmentDownloadFailed { .. } => {
                store.attachment_busy.set(None);
                show_snackbar(crate::l10n::text("download_failed"));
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
                show_snackbar(crate::l10n::text("content_reported"));
            }
            Event::ImagePacksReady(packs) => {
                store.image_packs_loading.set(false);
                store.image_packs.set(packs);
            }
            Event::ImagePacksFailed(msg) => {
                store.image_packs_loading.set(false);
                show_snackbar(msg);
            }
            Event::BookmarksReady(list) => {
                store.bookmarks_loading.set(false);
                store.bookmarks.set(list);
            }
            Event::BookmarksFailed(msg) => {
                store.bookmarks_loading.set(false);
                show_snackbar(msg);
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
                    store.search_error.set(Some(message));
                }
            }
            Event::ThreadLiveDiff {
                room_id,
                root_event_id,
                diff,
            } => {
                if store.thread_room_id.get().as_deref() == Some(room_id.as_str())
                    && store.thread_root_id.get().as_deref() == Some(root_event_id.as_str())
                {
                    apply_timeline_diff(&store.thread_live_messages, diff);
                }
            }
            Event::ThreadLoaded {
                room_id,
                root_event_id,
                messages,
                next_batch,
            } => {
                let same_thread = store.thread_room_id.get().as_deref() == Some(room_id.as_str())
                    && store.thread_root_id.get().as_deref() == Some(root_event_id.as_str());
                if same_thread {
                    store.thread_loading.set(false);
                    let mut current = store.thread_messages.get();
                    for message in messages {
                        if let Some(existing) = current
                            .iter_mut()
                            .find(|item| item.event_id == message.event_id)
                        {
                            *existing = message;
                        } else {
                            current.push(message);
                        }
                    }
                    current.sort_by_key(|message| message.timestamp_ms);
                    store.thread_messages.set(current);
                    store.thread_next_batch.set(next_batch);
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
            Event::NotificationRulesFailed(message) => {
                store.notification_rules_loading.set(false);
                show_snackbar(message);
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
                defaults[slot] = mode;
                store.notification_defaults.set(defaults);
            }
            Event::PushRuleToggled { rule_id, enabled } => {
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
                show_snackbar(message);
            }
            Event::ForwardComplete { sent, failed } => {
                let message = format!("Sent to {}, failed {}", sent.len(), failed.len());
                show_snackbar(message);
            }
            Event::JoinRoomResult {
                room_id,
                ok,
                message,
            } => {
                if ok {
                    store.open_room(&room_id, None);
                } else if let Some(message) = message {
                    show_snackbar(message);
                }
            }
            Event::MediaGalleryReady { room_id, events } => {
                if store.current_route().is_some_and(
                    |r| matches!(r, Route::MediaGallery { room_id: id } if id == room_id),
                ) {
                    store.media_gallery_loading.set(false);
                    store.media_gallery_events.set(events);
                }
            }
            Event::MediaGalleryFailed(message) => {
                store.media_gallery_loading.set(false);
                show_snackbar(message);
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
                show_snackbar(message);
            }
            Event::SpacesReady(spaces) => {
                store.spaces_loading.set(false);
                store.spaces.set(spaces);
            }
            Event::SpacesFailed(message) => {
                store.spaces_loading.set(false);
                show_snackbar(message);
            }
            Event::SpaceCreated { room_id } => {
                store.create_room_open.set(false);
                store.spaces_loading.set(true);
                let _ = store.commands.send(Command::LoadSpaces);
                store.push_route(Route::SpaceDetail {
                    space_id: room_id.clone(),
                    name: room_id,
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
                            children.extend(
                                page.children
                                    .into_iter()
                                    .filter(|child| seen.insert(child.room_id.clone())),
                            );
                        });
                    } else {
                        store.space_children.set(page.children);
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
                    show_snackbar(message);
                }
            }
            Event::WallpaperUploaded { mxc, room_id } => {
                let _ = store.commands.send(Command::SetWallpaperImage {
                    mxc_url: mxc,
                    room_id,
                });
            }
            Event::WallpaperFailed(message) => {
                store.wallpaper_loading.set(false);
                show_snackbar(message);
            }
            Event::RoomInfoReady(snapshot) => {
                if matches!(store.current_route(), Some(Route::RoomInfo { room_id } | Route::SpaceSettings { space_id: room_id }) if room_id == snapshot.room_id)
                {
                    store.room_info_loading.set(false);
                    store.room_info.set(Some(snapshot));
                }
            }
            Event::RoomInfoFailed(message) => {
                store.room_info_loading.set(false);
                show_snackbar(message);
            }
            Event::ThreadFailed(message) => {
                store.thread_loading.set(false);
                show_snackbar(message);
            }
            Event::LastReadLoaded { room_id, ts_ms } => {
                if store.active_room.get().as_deref() == Some(room_id.as_str()) {
                    store.last_read_ts.set(ts_ms);
                }
            }
            Event::AttachmentUploadProgress {
                index,
                total,
                file_name,
                sent,
                total_bytes,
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
                store.attachment_progress.set(0.0);
                store
                    .attachment_stage
                    .set(crate::store::AttachmentStage::Preparing);
                show_snackbar(message);
            }
            Event::AttachmentUploadFinished => {
                store.attachment_busy.set(None);
                store.attachment_progress.set(0.0);
                store
                    .attachment_stage
                    .set(crate::store::AttachmentStage::Preparing);
            }
        }
    }

    let nav = store.nav.get();
    let back_store = store.clone();
    let back_check_store = store.clone();
    let back_check = nav.clone();
    repose_navigation::back::set_checked(
        Some(Rc::new(move || {
            if back_store.viewer_event_id.get().is_some() {
                back_store.viewer_event_id.set(None);
                return true;
            }
            back_store.pop_route();
            true
        })),
        Some(Rc::new(move || {
            back_check.len() > 1 || back_check_store.viewer_event_id.peek().is_some()
        })),
    );
    let route = nav.last().cloned().unwrap_or(Route::Connect);
    let current = screen_for_route(&store, &route);
    let previous_depth = remember_state_with_key("mages:route-depth", || nav.len());
    let popped = nav.len() < previous_depth.replace(nav.len());
    let gesture_committed = popped && repose_core::back::take_committed();
    let split_panes = split_pane_route(&store, &route);
    let scene_key = if split_panes {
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
    let predictive = gesture.progress > 0.0
        && nav.len() > 1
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
                repose_core::back::SwipeEdge::Left => (width * 0.15 / 2.0 - margin).max(0.0) * eased,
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
                            .background(
                                Color::BLACK
                                    .with_alpha_f32(scrim_alpha * (1.0 - settle)),
                            ),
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
                repose_core::back::SwipeEdge::Left => {
                    (progress * width, -(1.0 - progress) * width)
                }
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
    match store.call.get() {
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
                },
            );
            ZStack(Modifier::new().fill_max_size()).child((base, screen))
        }
        None => match store.call_connecting.get() {
            Some(title) => {
                sages_call_repose::connecting_call_screen(title, move || store.end_call())
            }
            None => base,
        },
    }
}

fn split_pane_route(store: &Store, route: &Route) -> bool {
    store.settings.get().split_panes
        && window_size_class().is_expanded_width()
        && matches!(route, Route::Rooms | Route::Room { .. })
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
        let detail = if matches!(route, Route::Room { .. }) {
            timeline::timeline_screen(store)
        } else {
            crate::components::core::empty_state(
                repose_material::Icon(crate::symbols::Symbols::chat_bubble).size(Sp(64.0)),
                crate::l10n::text("select_conversation_title"),
                Some(crate::l10n::text("select_conversation_subtitle")),
                None,
            )
        };
        return Row(Modifier::new().fill_max_size()).child((
            Box(pane(percent)).child(list),
            Box(Modifier::new()
                .width(Dp(1.0))
                .fill_max_height()
                .background(theme().outline_variant)),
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
