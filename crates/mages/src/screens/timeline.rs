use std::rc::Rc;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

use repose_core::TextAlign;
use repose_core::prelude::*;
use repose_material::material3::{
    ExtendedFAB, FABConfig, IconButton, IconButtonConfig, TopAppBar, TopAppBarConfig,
};
use repose_ui::anim_ext::{
    AnimatedVisibility, AnimatedVisibilityConfig, EnterTransition, ExitTransition,
};
use repose_ui::lazy::LazyColumn;
use repose_ui::lazy_states::{LazyColumnConfig, LazyColumnState};
use repose_ui::*;

use mages_core::{AttachmentKind, EventType, MessageEvent};

use crate::components::message_bubble::{BubbleArgs, message_bubble, sticker_message};
use crate::components::message_sheets::{
    RoomMemberTarget, message_action_sheet, message_info_sheet, read_receipts_sheet,
    report_content_dialog, room_member_sheet, seen_by_chip,
};
use crate::components::sheets::{scroll_sheet_content, sync_sheet_request};
use crate::store::{Command, Store};
use crate::{
    components::{
        avatar::avatar,
        core::{day_divider, icon_button, unread_divider},
        format,
    },
    l10n,
    store::Route,
    symbols::Symbols,
};
use repose_material::Icon;

const GROUP_WINDOW_MS: u64 = 5 * 60 * 1000;

fn grouped_with(prev: Option<&MessageEvent>, current: &MessageEvent) -> bool {
    let Some(prev) = prev else {
        return false;
    };
    prev.sender == current.sender
        && current.timestamp_ms >= prev.timestamp_ms
        && current.timestamp_ms - prev.timestamp_ms < GROUP_WINDOW_MS
}

fn stable_u64(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut hasher);
    hasher.finish()
}

fn is_system_like(m: &MessageEvent) -> bool {
    !m.is_redacted
        && matches!(
            m.event_type,
            EventType::MembershipChange
                | EventType::ProfileChange
                | EventType::RoomName
                | EventType::RoomTopic
                | EventType::RoomAvatar
                | EventType::RoomEncryption
                | EventType::RoomPinnedEvents
                | EventType::RoomPowerLevels
                | EventType::RoomCanonicalAlias
                | EventType::OtherState
                | EventType::Unsupported
        )
}

fn sender_label(m: &MessageEvent) -> String {
    m.sender_display_name
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| crate::components::format::format_display_name(&m.sender))
}

fn system_row(m: &MessageEvent) -> View {
    let text = if m.is_redacted {
        format!(
            "{} {}",
            sender_label(m),
            crate::l10n::text("message_deleted")
        )
    } else {
        format!("{} {}", sender_label(m), m.body.trim())
    };
    Box(Modifier::new()
        .fill_max_width()
        .padding_values(repose_core::PaddingValues {
            left: Dp(16.0),
            right: Dp(16.0),
            top: Dp(4.0),
            bottom: Dp(4.0),
        }))
    .child(Text(text).size(Sp(12.0)).text_align(TextAlign::Center))
}

pub(super) fn message_row(
    store: Rc<Store>,
    m: &MessageEvent,
    is_mine: bool,
    grouped_prev: bool,
    grouped_next: bool,
) -> View {
    if is_system_like(m) {
        return system_row(m);
    }
    let event_id = m.event_id.clone();
    let room_id = m.room_id.clone();

    let open_store = store.clone();
    let attachment = m.attachment.clone();
    let open_item_id = m.item_id.clone();
    let on_open_attachment: Rc<dyn Fn()> = Rc::new(move || {
        if let Some(att) = attachment.clone() {
            if att.kind == mages_core::AttachmentKind::Image {
                open_store.viewer_event_id.set(Some(open_item_id.clone()));
            } else {
                let _ = open_store.commands.send(Command::DownloadAttachment {
                    key: att.mxc_uri.clone(),
                    attachment: att,
                    destination: crate::store::AttachmentDownload::Open,
                });
            }
        }
    });

    let long_store = store.clone();
    let long_event = m.clone();
    let on_long_press: Rc<dyn Fn()> = Rc::new(move || {
        long_store.message_actions.set(Some(long_event.clone()));
    });

    let settings = store.settings.get();
    let permissions = store.chat_permissions.get();
    let can_pin = permissions.as_ref().is_some_and(|permissions| {
        permissions.pin.presentation == mages_core::ActionPresentation::Enabled
    });
    let can_react = permissions.as_ref().is_none_or(|permissions| {
        permissions.send_reaction.presentation == mages_core::ActionPresentation::Enabled
    });
    let pinned = store.pinned_ids.get().iter().any(|id| id == &event_id);
    let copy: Rc<dyn Fn()> = {
        let body = m.body.clone();
        Rc::new(move || {
            if let Ok(mut clipboard) = arboard::Clipboard::new() {
                let _ = clipboard.set_text(body.clone());
            }
        })
    };
    let reply: Rc<dyn Fn()> = {
        let store = store.clone();
        let event = m.clone();
        Rc::new(move || {
            if !event.is_redacted && !event.event_id.is_empty() {
                store.editing.set(None);
                store.reply_to.set(Some(event.clone()));
            }
        })
    };
    let pin: Rc<dyn Fn()> = {
        let store = store.clone();
        let (room_id, event_id) = (room_id.clone(), event_id.clone());
        let redacted = m.is_redacted;
        Rc::new(move || {
            if can_pin && !event_id.is_empty() && !redacted {
                let _ = store.commands.send(Command::PinEvent {
                    room_id: room_id.clone(),
                    event_id: event_id.clone(),
                    pin: !pinned,
                });
            }
        })
    };
    use crate::settings::{MediaPreviewsMode, MessageDoubleTapAction, MessageRightClickAction};
    let on_secondary_click: Rc<dyn Fn()> = match settings.message_right_click_action {
        MessageRightClickAction::Menu => on_long_press.clone(),
        MessageRightClickAction::Copy => copy.clone(),
        MessageRightClickAction::Reply => reply.clone(),
        MessageRightClickAction::Pin => pin.clone(),
        MessageRightClickAction::Nothing => Rc::new(|| {}),
    };

    let react_store = store.clone();
    let react_room = room_id.clone();
    let react_event = event_id.clone();
    let on_react: Rc<dyn Fn(String)> = Rc::new(move |key: String| {
        if !can_react || react_event.is_empty() {
            return;
        }
        let _ = react_store.commands.send(Command::React {
            room_id: react_room.clone(),
            event_id: react_event.clone(),
            key,
        });
    });

    let thread_store = store.clone();
    let thread_room = room_id.clone();
    let route_store = store.clone();
    let thread_root = m.thread_root_event_id.clone().or_else(|| {
        (m.thread_reply_count.unwrap_or(0) > 0 && !event_id.is_empty()).then(|| event_id.clone())
    });
    let on_open_thread: Option<Rc<dyn Fn()>> = match thread_root {
        Some(root) => Some(Rc::new(move || {
            route_store.open_thread(
                thread_room.clone(),
                root.clone(),
                thread_store.active_room_name.get(),
                None,
            );
        })),
        None => None,
    };

    let on_double_click = match settings.message_double_tap_action {
        MessageDoubleTapAction::React if can_react && !m.is_redacted && !event_id.is_empty() => {
            let react = on_react.clone();
            let emoji = settings.message_double_tap_reaction.clone();
            Some(Rc::new(move || react(emoji.clone())) as Rc<dyn Fn()>)
        }
        MessageDoubleTapAction::Copy => Some(copy),
        MessageDoubleTapAction::Reply => Some(reply),
        MessageDoubleTapAction::Pin => Some(pin),
        _ => None,
    };
    let is_dm = store
        .rooms
        .get()
        .iter()
        .any(|room| room.room_id == room_id && room.is_dm);
    let preview_blocked = match settings.media_previews {
        MediaPreviewsMode::On => false,
        MediaPreviewsMode::Private => !is_dm,
        MediaPreviewsMode::Off => true,
    } && !store.revealed_media.get().contains(&m.item_id);
    let on_show_preview = preview_blocked.then(|| {
        let store = store.clone();
        let item_id = m.item_id.clone();
        Rc::new(move || {
            let mut revealed = store.revealed_media.get();
            revealed.insert(item_id.clone());
            store.revealed_media.set(revealed);
        }) as Rc<dyn Fn()>
    });
    let args = BubbleArgs {
        is_mine,
        grouped_prev,
        grouped_next,
        is_pinned: pinned,
        is_dm,
        show_message_avatars: settings.show_message_avatars,
        show_username_in_dms: settings.show_username_in_dms,
        show_reaction_avatars: settings.show_reaction_avatars,
        animate_content: settings.bubble_animations && !settings.reduce_motion,
        preview_blocked,
        use_24_hour: settings.use_24_hour_time,
        thread_count: m.thread_reply_count.filter(|count| *count > 0),
        on_long_press,
        on_secondary_click,
        on_double_click,
        on_react,
        on_open_attachment,
        on_show_preview,
        on_reply_preview_click: m.reply_to_event_id.clone().map(|reply| {
            let store = store.clone();
            let room_id = room_id.clone();
            Rc::new(move || store.focus_room_event(&room_id, Some(reply.clone()))) as Rc<dyn Fn()>
        }),
        on_open_thread,
        on_sender_click: (!is_mine).then(|| {
            let store = store.clone();
            let target = RoomMemberTarget {
                room_id: room_id.clone(),
                user_id: m.sender.clone(),
                name: m.sender_display_name.clone(),
                avatar_url: m.sender_avatar_url.clone(),
            };
            Rc::new(move || store.room_member_target.set(Some(target.clone()))) as Rc<dyn Fn()>
        }),
    };

    let bubble = if m.sticker.is_some() {
        sticker_message(store.clone(), m, &args)
    } else {
        message_bubble(store.clone(), m, &args)
    };
    if store.message_selection.get() && !event_id.is_empty() {
        let selected = store.selected_messages.get().contains(&event_id);
        ZStack(Modifier::new().fill_max_width().background(if selected {
            theme().primary.with_alpha_f32(0.14)
        } else {
            Color::TRANSPARENT
        }))
        .child((
            bubble,
            Box(Modifier::new()
                .fill_max_size()
                .absolute()
                .on_click(move || store.toggle_message_selection(&event_id))),
        ))
    } else {
        bubble
    }
}

pub(super) fn selected_message_bars(
    store: &Rc<Store>,
    room: &str,
    messages: &[MessageEvent],
) -> (View, View, View) {
    use repose_material::material3::{
        AlertDialog, AlertDialogConfig, ButtonConfig, ButtonDefaults, DialogState, TextButton,
    };
    let th = theme();
    let selected = store.selected_messages.get();
    let clear = store.clone();
    let select_all = store.clone();
    let ids = messages
        .iter()
        .filter(|message| !message.event_id.is_empty() && !is_system_like(message))
        .map(|message| message.event_id.clone())
        .collect::<Vec<_>>();
    let top = TopAppBar(
        Text(l10n::text_count("n_selected", selected.len() as u64)),
        None,
        Some(icon_button(Symbols::close, move || {
            clear.clear_message_selection()
        })),
        vec![icon_button(Symbols::select_all, move || {
            select_all.selected_messages.set(ids.clone())
        })],
        TopAppBarConfig::default(),
    );
    let picked = messages
        .iter()
        .filter(|message| selected.contains(&message.event_id))
        .collect::<Vec<_>>();
    let text = picked
        .iter()
        .map(|message| message.body.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let attachments = picked
        .iter()
        .filter_map(|message| message.attachment.clone())
        .collect::<Vec<_>>();
    let sharer = store.clone();
    let forward_store = store.clone();
    let forward_room = room.to_owned();
    let forward_ids = picked
        .iter()
        .filter(|message| format::is_forwardable(message) && !message.is_redacted)
        .map(|message| message.event_id.clone())
        .collect::<Vec<_>>();
    let can_forward = !forward_ids.is_empty();
    let delete_state = remember_with_key("room:delete-selection", DialogState::new);
    let me = store.active_user_id();
    let can_moderate = store
        .chat_permissions
        .get()
        .as_ref()
        .is_some_and(|permissions| {
            permissions.redact_others.presentation == mages_core::ActionPresentation::Enabled
        });
    let delete_ids = picked
        .iter()
        .filter(|message| {
            !message.is_redacted && (can_moderate || me.as_deref() == Some(message.sender.as_str()))
        })
        .map(|message| message.event_id.clone())
        .collect::<Vec<_>>();
    let text_icon_button = |icon, label: String, click: Rc<dyn Fn()>| {
        TextButton(
            Modifier::new(),
            move || click(),
            ButtonConfig {
                content_padding: Some(ButtonDefaults::TEXT_BUTTON_ICON_CONTENT_PADDING),
                ..Default::default()
            },
            move || {
                Row(Modifier::new()
                    .gap(ButtonDefaults::ICON_SPACING)
                    .align_items(AlignItems::CENTER))
                .child((Icon(icon).size(Sp(18.0)), Text(label).single_line()))
            },
        )
    };
    let mut actions = vec![text_icon_button(
        Symbols::share,
        l10n::text("share"),
        Rc::new(move || {
            if attachments.is_empty() {
                if let Ok(mut clipboard) = arboard::Clipboard::new() {
                    let _ = clipboard.set_text(text.clone());
                    crate::app::show_snackbar(l10n::text("copied_to_clipboard"));
                }
            } else {
                for attachment in &attachments {
                    let _ = sharer.commands.send(Command::DownloadAttachment {
                        key: attachment.mxc_uri.clone(),
                        attachment: attachment.clone(),
                        destination: crate::store::AttachmentDownload::Reveal,
                    });
                }
            }
        }),
    )];
    if can_forward {
        actions.push(text_icon_button(
            Symbols::forward,
            l10n::text("forward"),
            Rc::new(move || {
                forward_store.push_route(Route::ForwardPicker {
                    room_id: forward_room.clone(),
                    event_ids: forward_ids.clone(),
                })
            }),
        ));
    }
    if !delete_ids.is_empty() {
        let open = delete_state.clone();
        actions.push(text_icon_button(
            Symbols::delete,
            l10n::text("delete"),
            Rc::new(move || open.show()),
        ));
    }
    let bottom = Row(Modifier::new()
        .fill_max_width()
        .gap(Dp(16.0))
        .padding(Dp(8.0))
        .background(th.surface_container_low)
        .justify_content(JustifyContent::CENTER))
    .with_children(actions);
    let delete_store = store.clone();
    let delete_room = room.to_owned();
    let dialog = AlertDialog(
        delete_state.clone(),
        Text(l10n::text("delete")),
        Text(l10n::text("delete_messages_confirmation")),
        TextButton(
            Modifier::new(),
            {
                let state = delete_state.clone();
                move || {
                    for id in &delete_ids {
                        let _ = delete_store.commands.send(Command::RedactEvent {
                            room_id: delete_room.clone(),
                            event_id: id.clone(),
                        });
                    }
                    state.dismiss();
                    delete_store.clear_message_selection();
                }
            },
            Default::default(),
            || Text(l10n::text("delete")),
        ),
        Some(TextButton(
            Modifier::new(),
            move || delete_state.dismiss(),
            Default::default(),
            || Text(l10n::text("cancel")),
        )),
        AlertDialogConfig::default(),
    );
    (top, bottom, dialog)
}

fn room_date_picker(store: &Rc<Store>, room_id: &str, opened: Rc<Signal<Option<u64>>>) -> View {
    use chrono::{Datelike, Local, TimeZone};
    use repose_material::material3::{
        DatePicker, DatePickerConfig, DatePickerState, Dialog, DialogProperties, DialogState,
    };

    let dialog = remember_with_key("timeline:date-dialog", DialogState::new);
    let request = remember_with_key(
        format!("timeline:date-request:{room_id}"),
        crate::request::Request::<Option<String>>::new,
    );
    if let Some(result) = request.take() {
        match result {
            Ok(event) => {
                if let Some(event) = event.as_ref() {
                    store.focus_room_event(room_id, Some(event.clone()));
                } else {
                    crate::app::show_snackbar(l10n::text("jump_to_date_no_messages"));
                }
            }
            Err(error) => crate::app::show_snackbar(error),
        }
    }
    let Some(epoch) = opened.get() else {
        dialog.dismiss();
        return Dialog(
            dialog,
            Modifier::new(),
            Default::default(),
            Box(Modifier::new()),
        );
    };
    dialog.show();
    let day = Local
        .timestamp_millis_opt(epoch as i64)
        .single()
        .map(|time| time.date_naive())
        .unwrap_or_else(|| Local::now().date_naive());
    let picker = remember_with_key(format!("timeline:date-picker:{epoch}"), || {
        DatePickerState::new(day.year(), day.month(), day.day())
    });
    let close: Rc<dyn Fn()> = Rc::new(move || opened.set(None));
    let confirm: Rc<dyn Fn(i32, u32, u32)> = Rc::new({
        let store = store.clone();
        let room_id = room_id.to_owned();
        let close = close.clone();
        move |year, month, day| {
            close();
            let Some(date) = Local.with_ymd_and_hms(year, month, day, 0, 0, 0).earliest() else {
                return;
            };
            let timestamp = date.timestamp_millis();
            let room_id = room_id.clone();
            if let Some(event) = store.messages.get().iter().find(|event| {
                !event.event_id.is_empty()
                    && Local
                        .timestamp_millis_opt(event.timestamp_ms as i64)
                        .single()
                        .is_some_and(|time| time.date_naive() == date.date_naive())
            }) {
                store.focus_room_event(&room_id, Some(event.event_id.clone()));
            } else {
                request.start(&store, move |client| async move {
                    client.event_at_timestamp(room_id, timestamp, false).await
                });
            }
        }
    });
    let content = DatePicker(
        picker,
        confirm,
        close.clone(),
        DatePickerConfig {
            confirm_label: l10n::text("jump_to_date"),
            dismiss_label: l10n::text("cancel"),
            ..Default::default()
        },
    );
    Dialog(
        dialog,
        Modifier::new(),
        DialogProperties {
            on_dismiss_request: Some(close),
            ..Default::default()
        },
        content,
    )
}

pub fn timeline_screen(store: Rc<Store>) -> View {
    let title = store.active_room_name.get();
    let mut messages = store.messages.get();
    let room_id = store.active_room.get().unwrap_or_default();
    let target = match store.current_route() {
        Some(Route::Room { event_id, .. }) => event_id,
        _ => None,
    };
    let context_target = target
        .as_ref()
        .filter(|id| !messages.iter().any(|message| &message.event_id == *id));
    let has_context = context_target.is_some();
    if let Some(id) = context_target {
        let context = remember_with_key(
            format!("timeline:context:{room_id}:{id}"),
            crate::request::Request::<Vec<MessageEvent>>::new,
        );
        let started = remember_with_key(format!("timeline:context-request:{room_id}:{id}"), || {
            Cell::new(false)
        });
        if !started.replace(true) {
            let (room, id) = (room_id.clone(), id.clone());
            context.start(&store, move |client| async move {
                client.room_events_around(room, id).await
            });
        }
        if let Some(result) = context.value() {
            match result {
                Ok(events) => messages = events.as_ref().clone(),
                Err(_) => {
                    if let Some(Err(error)) = context.take() {
                        crate::app::show_snackbar(error);
                    }
                }
            }
        }
    }
    let back = store.clone();

    let actions_state = remember_with_key("message_actions_sheet", || {
        repose_material::material3::SheetState::new(Dp(320.0))
    });
    let receipts_state = remember_with_key("read_receipts_sheet", || {
        repose_material::material3::SheetState::new(Dp(320.0))
    });
    let report_state = remember_with_key("report_content_dialog", {
        repose_material::material3::DialogState::new
    });
    let viewer_state = remember_with_key("image_viewer_dialog", {
        repose_material::material3::DialogState::new
    });
    let sticker_state = remember_with_key("sticker_picker_sheet", || {
        repose_material::material3::SheetState::new(Dp(360.0))
    });

    sync_sheet_request(&sticker_state, store.sticker_picker_open.get(), || {
        store.sticker_picker_open.set(false);
    });

    if store.viewer_event_id.get().is_some() != viewer_state.is_visible() {
        if store.viewer_event_id.get().is_some() {
            viewer_state.show();
        } else {
            viewer_state.dismiss();
        }
    }

    sync_sheet_request(
        &actions_state,
        store.message_actions.get().is_some(),
        || {
            store.message_actions.set(None);
        },
    );
    sync_sheet_request(&receipts_state, store.read_receipts.get().is_some(), || {
        store.read_receipts.set(None);
    });
    if store.report_target.get().is_some() != report_state.is_visible() {
        if store.report_target.get().is_some() {
            report_state.show();
        } else {
            report_state.dismiss();
        }
    }

    let me = store.active_user_id();
    let last_read = store.last_read_ts.get();
    let latest_outgoing = messages
        .iter()
        .rev()
        .find(|message| {
            me.as_deref() == Some(message.sender.as_str())
                && !is_system_like(message)
                && !message.is_redacted
        })
        .map(|message| message.item_id.clone());
    let receipt_id = messages
        .iter()
        .find(|message| Some(&message.item_id) == latest_outgoing.as_ref())
        .map(|message| message.event_id.clone())
        .filter(|id| !id.is_empty());
    let receipts = remember_with_key(
        format!("timeline:latest-receipts:{room_id}"),
        crate::request::Request::<Vec<mages_core::SeenByEntry>>::new,
    );
    let loaded_receipt = remember_with_key(format!("timeline:receipt-id:{room_id}"), || {
        RefCell::new(None)
    });
    if let Some(id) = receipt_id.clone()
        && loaded_receipt.borrow().as_ref() != Some(&id)
    {
        *loaded_receipt.borrow_mut() = Some(id.clone());
        let room = room_id.clone();
        receipts.start(&store, move |client| async move {
            client.seen_by_for_event(room, id, 20).await
        });
    }
    let receipt_entries = receipts.value().and_then(Result::ok).unwrap_or_default();
    let mut grouping: Vec<_> = messages
        .iter()
        .enumerate()
        .map(|(index, m)| {
            let grouped_prev = index
                .checked_sub(1)
                .and_then(|prev| messages.get(prev))
                .is_some_and(|prev| grouped_with(Some(prev), m));
            let grouped_next = messages
                .get(index + 1)
                .is_some_and(|next| grouped_with(Some(m), next));
            let prev = index.checked_sub(1).map(|i| &messages[i]);
            let date = format::format_date(m.timestamp_ms);
            let day = prev.is_none_or(|p| format::format_date(p.timestamp_ms) != date);
            let unread = last_read
                .is_some_and(|t| m.timestamp_ms > t && prev.is_some_and(|p| p.timestamp_ms <= t));
            (
                me.as_deref() == Some(m.sender.as_str()),
                grouped_prev && !day,
                grouped_next,
                day,
                unread,
            )
        })
        .collect();
    grouping.reverse();
    messages.reverse();
    let message_count = messages.len();
    let date_open = remember_with_key(format!("timeline:date-open:{room_id}"), || signal(None));
    let date_for_rows = date_open.clone();
    let date_dialog = room_date_picker(&store, &room_id, date_open.clone());
    let newest_event_id = messages
        .iter()
        .find(|message| !message.event_id.is_empty())
        .map(|message| message.event_id.clone());
    let render_store = store.clone();
    let copy_messages = messages.clone();
    let viewer_events = messages.iter().rev().cloned().collect();
    let list = remember_with_key(format!("timeline:list:{room_id}"), LazyColumnState::new);
    let list_visible = list.visible_range_signal();
    let heights = remember_with_key(
        format!("timeline:heights:{room_id}"),
        RefCell::<HashMap<u64, f32>>::default,
    );
    let sizes = heights.clone();
    let page = remember_with_key(
        format!("timeline:page:{room_id}"),
        crate::request::Request::<bool>::new,
    );
    let history_end = remember_with_key(format!("timeline:history-end:{room_id}"), || {
        Cell::new(false)
    });
    let previous_page = remember_with_key(format!("timeline:page-tail:{room_id}"), || {
        RefCell::new(None)
    });
    if let Some(result) = page.take() {
        match result {
            Ok(reached_start) => history_end.set(*reached_start),
            Err(error) => crate::app::show_snackbar(error),
        }
    }
    let (first_visible, last_visible) = list.visible_range_signal().get();
    let visible_date = message_count
        .checked_sub(first_visible + 1)
        .and_then(|index| messages.get(index))
        .map(|message| message.timestamp_ms);
    let unread = last_read.and_then(|last_read| {
        messages
            .iter()
            .rposition(|message| message.timestamp_ms > last_read)
    });
    let last_marked = remember_with_key(format!("timeline:last-marked:{room_id}"), || {
        RefCell::new(None)
    });
    if !has_context
        && target.is_none()
        && last_visible == message_count
        && store.settings.get().auto_mark_read_trigger
            == crate::settings::AutoMarkReadTrigger::WhileOpen
        && let Some(event_id) = newest_event_id
        && last_marked.borrow().as_ref() != Some(&event_id)
    {
        *last_marked.borrow_mut() = Some(event_id);
        store.mark_room_read(&room_id);
    }
    if store.settings.get().auto_back_pagination
        && !has_context
        && !room_id.is_empty()
        && !history_end.get()
        && !page.pending()
        && last_visible > 0
        && first_visible <= 3
        && let Some(oldest) = messages.last()
        && previous_page.borrow().as_ref() != Some(&oldest.item_id)
    {
        *previous_page.borrow_mut() = Some(oldest.item_id.clone());
        let room_id = room_id.clone();
        page.start(&store, move |client| async move {
            client.paginate_backwards(room_id, 20).await
        });
    }
    let info = store.clone();
    let info_id = room_id.clone();
    let search = store.clone();
    let search_id = room_id.clone();
    let room = store.rooms.get().into_iter().find(|r| r.room_id == room_id);
    let is_dm = room.as_ref().is_some_and(|room| room.is_dm);
    let image = avatar(
        &store,
        &title,
        room.as_ref().and_then(|r| r.avatar_url.as_deref()),
        Dp(40.0),
        theme().primary_container,
        theme().on_primary_container,
    );
    let info_title = store.clone();
    let title_id = room_id.clone();
    let mut labels = vec![
        Text(title)
            .size(theme().typography.title_medium)
            .single_line()
            .overflow_ellipsize(),
    ];
    let typing = store.typing_users.get();
    if !typing.is_empty() {
        labels.push(
            Text(format::format_typing_text(&typing))
                .size(theme().typography.body_small)
                .color(theme().primary),
        );
    }
    let focus_index = target
        .as_ref()
        .and_then(|id| messages.iter().position(|m| &m.event_id == id));
    let oldest_item_id = messages
        .last()
        .map(|message| message.item_id.clone())
        .unwrap_or_default();
    let timeline = LazyColumn(
        messages,
        move |m: &MessageEvent| {
            sizes
                .borrow()
                .get(&stable_u64(&m.item_id))
                .copied()
                .unwrap_or(76.0)
        },
        |m: &MessageEvent| stable_u64(&m.item_id),
        move |m: MessageEvent, index: usize| {
            let (mine, prev, next, day, unread) = grouping[index];
            let mut nodes = Vec::new();
            if day {
                let epoch = m.timestamp_ms;
                let date = date_for_rows.clone();
                nodes.push(day_divider(
                    format::format_timeline_date(
                        epoch,
                        &l10n::text("today"),
                        &l10n::text("yesterday"),
                    ),
                    move || date.set(Some(epoch)),
                ));
            }
            if unread {
                nodes.push(unread_divider());
            }
            nodes.push(message_row(render_store.clone(), &m, mine, prev, next));
            use mages_core::SendState;
            let sending = |state| matches!(state, Some(SendState::Sending | SendState::Retrying));
            let status = if sending(m.edit_send_state) {
                Some(l10n::text("saving_edit"))
            } else if sending(m.redaction_send_state) {
                Some(l10n::text("deleting"))
            } else if sending(m.send_state) {
                Some(l10n::text("sending"))
            } else if m.send_state == Some(SendState::Enqueued) {
                Some(l10n::text("queued"))
            } else if matches!(m.send_state, None | Some(SendState::Sent))
                && latest_outgoing.as_ref() == Some(&m.item_id)
            {
                if receipt_id.as_ref() == Some(&m.event_id) && !receipt_entries.is_empty() {
                    if is_dm {
                        Some(l10n::text_with(
                            "seen",
                            &[&format::format_time(m.timestamp_ms, false)],
                        ))
                    } else {
                        let store = render_store.clone();
                        let event_id = m.event_id.clone();
                        let entries = receipt_entries.as_ref().clone();
                        nodes.push(
                            Box(Modifier::new()
                                .align_self(AlignSelf::END)
                                .margin_horizontal(Dp(12.0)))
                            .child(seen_by_chip(
                                store.clone(),
                                entries.clone(),
                                Rc::new(move || {
                                    store.read_receipts.set(Some(crate::store::ReadReceiptsUi {
                                        event_id: event_id.clone(),
                                        entries: entries.clone(),
                                    }));
                                }),
                            )),
                        );
                        None
                    }
                } else {
                    Some(l10n::text("delivered"))
                }
            } else {
                None
            };
            if let Some(status) = status {
                let th = theme();
                nodes.push(
                    Box(Modifier::new()
                        .align_self(AlignSelf::END)
                        .margin_horizontal(Dp(12.0))
                        .margin_vertical(Dp(2.0))
                        .clip_rounded(Dp(12.0))
                        .background(th.surface_container)
                        .padding_values(crate::components::core::pad_hv(Dp(8.0), Dp(3.0))))
                    .child(
                        Text(status)
                            .size(th.typography.label_small)
                            .color(th.on_surface_variant),
                    ),
                );
            }
            let key = stable_u64(&m.item_id);
            let measured = heights.clone();
            Column(
                Modifier::new()
                    .fill_max_width()
                    .flex_shrink(0.0)
                    .align_self(AlignSelf::START)
                    .on_size_changed(move |size| {
                        if size.y > 0.0 && measured.borrow_mut().insert(key, size.y) != Some(size.y)
                        {
                            repose_core::request_frame();
                        }
                    }),
            )
            .with_children(nodes)
        },
        LazyColumnConfig {
            state: list.clone(),
            modifier: Modifier::new().fill_max_size(),
            reverse_layout: true,
            content_padding: crate::components::core::pad_v(Dp(8.0)),
            ..Default::default()
        },
    );
    if let Some(index) = focus_index
        && last_visible > 0
    {
        let applied = remember_with_key(format!("timeline:focus:{room_id}"), || RefCell::new(None));
        if *applied.borrow() != target {
            list.scroll_to_item(index, 0.0);
            *applied.borrow_mut() = target.clone();
        }
    }
    let opened_unread = remember_with_key(format!("timeline:opened-unread:{room_id}"), || {
        Cell::new(false)
    });
    if let Some(index) = unread
        && target.is_none()
        && last_visible > 0
        && store.settings.get().open_at_unread
        && !opened_unread.replace(true)
    {
        list.scroll_to_item(index, 0.0);
    }
    let mut layers = Vec::new();
    let wallpaper = store
        .room_wallpapers
        .get()
        .get(&room_id)
        .cloned()
        .or_else(|| store.wallpaper.get());
    if let Some(config) = wallpaper
        && let Some(url) = &config.url
    {
        store.request_image(url, 1280);
        if let Some(image) = store.image_handle(&format!("{url}@1280")) {
            layers.push(
                Image(
                    Modifier::new()
                        .fill_max_size()
                        .alpha(config.opacity)
                        .blur(Dp(config.blur)),
                    image,
                )
                .image_fit(repose_core::ImageFit::Cover),
            );
        }
    }
    layers.push(timeline);
    let fab_theme = theme();
    let fab_list = list.clone();
    let fab = ExtendedFAB(
        Some(Icon(Symbols::keyboard_arrow_down).size(Sp(24.0))),
        l10n::text("jump_to_bottom"),
        move || fab_list.animate_scroll_to_item(0, -Dp(8.0).to_px().0),
        FABConfig {
            container_color: fab_theme.primary_container,
            content_color: fab_theme.on_primary_container,
            ..Default::default()
        },
    );
    layers.push(
        Column(
            Modifier::new()
                .fill_max_size()
                .padding_values(repose_core::PaddingValues {
                    left: Dp::ZERO,
                    right: crate::theme::spacing::LG,
                    top: Dp::ZERO,
                    bottom: crate::theme::spacing::LG,
                })
                .align_items(AlignItems::END)
                .justify_content(JustifyContent::FLEX_END),
        )
        .child(AnimatedVisibility(
            list_visible.get().0 > 3,
            fab,
            AnimatedVisibilityConfig {
                key: "timeline:scroll-fab".into(),
                enter: EnterTransition::scale_in(0.6),
                exit: ExitTransition::scale_out(0.6),
                ..Default::default()
            },
        )),
    );
    if message_count == 0 {
        let th = theme();
        let state = if let Some(error) = store.timeline_error.get() {
            let retry = store.clone();
            let room = room_id.clone();
            Column(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                Text(error).color(th.error),
                repose_material::material3::TextButton(
                    Modifier::new(),
                    move || retry.reload_room_timeline(&room),
                    Default::default(),
                    || Text(l10n::text("retry")),
                ),
            ))
        } else if store.timeline_loading.get() || has_context {
            Column(
                Modifier::new()
                    .gap(Dp(12.0))
                    .align_items(AlignItems::CENTER),
            )
            .child((
                repose_material::material3::CircularProgressIndicator(None, Default::default()),
                Text(l10n::text("loading")).color(th.on_surface_variant),
            ))
        } else {
            Text(l10n::text("no_messages_yet")).color(th.on_surface_variant)
        };
        layers.push(
            Box(Modifier::new()
                .fill_max_size()
                .absolute()
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(state),
        );
    }
    if has_context || last_visible > 0 && last_visible < message_count.saturating_sub(1) {
        let view_live = store.clone();
        let room = room_id.clone();
        let latest_list = list.clone();
        let mut actions = Vec::new();
        if !has_context && let Some(index) = unread {
            let list = list.clone();
            actions.push(icon_button(Symbols::mark_chat_unread, move || {
                list.animate_scroll_to_item(index, 0.0)
            }));
        }
        actions.push(repose_material::material3::Button(
            Modifier::new(),
            move || {
                view_live.focus_room_event(&room, None);
                latest_list.scroll_to_item(0, -Dp(8.0).to_px().0);
            },
            Default::default(),
            || Text(l10n::text("jump_to_bottom")),
        ));
        layers.push(
            Column(
                Modifier::new()
                    .absolute()
                    .offset_right(Dp(16.0))
                    .offset_bottom(Dp(16.0))
                    .gap(Dp(8.0))
                    .align_items(AlignItems::END),
            )
            .with_children(actions),
        );
        if store.settings.get().floating_date
            && let Some(epoch) = visible_date
        {
            layers.push(
                Row(Modifier::new()
                    .fill_max_width()
                    .absolute()
                    .offset_top(Dp(8.0))
                    .justify_content(JustifyContent::CENTER))
                .child(repose_material::material3::TextButton(
                    Modifier::new(),
                    move || date_open.set(Some(epoch)),
                    Default::default(),
                    move || {
                        Text(format::format_timeline_date(
                            epoch,
                            &l10n::text("today"),
                            &l10n::text("yesterday"),
                        ))
                    },
                )),
            );
        }
    }
    let pins = store.pinned_ids.get();
    let mut header = vec![TopAppBar(
        Row(Modifier::new()
            .fill_max_width()
            .gap(Dp(12.0))
            .align_items(AlignItems::CENTER)
            .on_click(move || {
                info_title.push_route(Route::RoomInfo {
                    room_id: title_id.clone(),
                })
            }))
        .child((
            image,
            Column(Modifier::new().weight(1.0)).with_children(labels),
        )),
        None,
        Some(icon_button(Symbols::arrow_back, move || back.pop_route())),
        vec![
            icon_button(Symbols::info, move || {
                info.push_route(Route::RoomInfo {
                    room_id: info_id.clone(),
                })
            }),
            icon_button(Symbols::search, move || {
                search.open_room_search(search_id.clone())
            }),
        ],
        TopAppBarConfig::default(),
    )];
    if !oldest_item_id.is_empty() {
        if history_end.get() {
            header.push(
                Box(Modifier::new().fill_max_width().padding(Dp(8.0))).child(
                    Text(l10n::text("beginning_of_conversation"))
                        .size(theme().typography.label_small)
                        .color(theme().on_surface_variant),
                ),
            );
        } else {
            let p_page = page.clone();
            let p_store = store.clone();
            let p_room = room_id.clone();
            let p_prev = previous_page.clone();
            let p_end = history_end.clone();
            let oldest = oldest_item_id.clone();
            let p_page_label = p_page.clone();
            header.push(
                Box(Modifier::new().fill_max_width().padding(Dp(4.0))).child(
                    repose_material::material3::TextButton(
                        Modifier::new(),
                        move || {
                            if p_page.pending()
                                || p_end.get()
                                || p_prev.borrow().as_ref() == Some(&oldest)
                            {
                                return;
                            }
                            *p_prev.borrow_mut() = Some(oldest.clone());
                            let room = p_room.clone();
                            p_page.start(&p_store, move |client| async move {
                                client.paginate_backwards(room, 20).await
                            });
                        },
                        Default::default(),
                        move || {
                            Text(if p_page_label.pending() {
                                l10n::text("loading")
                            } else {
                                l10n::text("load_earlier_messages")
                            })
                        },
                    ),
                ),
            );
        }
    }
    let can_unpin = store
        .chat_permissions
        .get()
        .as_ref()
        .is_some_and(|permissions| {
            permissions.pin.presentation == mages_core::ActionPresentation::Enabled
        });
    let pin_index = remember_with_key(format!("timeline:pin-index:{room_id}"), || {
        signal(None::<usize>)
    });
    let active_pin = pin_index
        .get()
        .unwrap_or_else(|| pins.len().saturating_sub(1))
        .min(pins.len().saturating_sub(1));
    let pin_state = remember_with_key("room:pins", || {
        repose_material::material3::SheetState::new(Dp(280.0))
    });
    sync_sheet_request(&pin_state, store.pinned_open.get(), || {
        store.pinned_open.set(false)
    });
    let details = store.pinned_details.get();
    let th = theme();
    if let Some(id) = pins.get(active_pin) {
        let id = id.clone();
        let pinned = details.get(&id).and_then(Option::as_ref);
        let jump = store.clone();
        let room = room_id.clone();
        let show_all = store.clone();
        let indicators = Column(Modifier::new().gap(Dp(2.0))).with_children(
            (pins.len().saturating_sub(3)..pins.len())
                .map(|index| {
                    let select = pin_index.clone();
                    Box(Modifier::new()
                        .width(Dp(6.0))
                        .height(Dp(if index == active_pin { 18.0 } else { 8.0 }))
                        .on_click(move || select.set(Some(index))))
                    .child(Box(Modifier::new()
                        .width(Dp(2.0))
                        .fill_max_height()
                        .clip_rounded(Dp(1.0))
                        .background(if index == active_pin {
                            th.primary
                        } else {
                            th.outline_variant
                        })))
                })
                .collect(),
        );
        header.push(
            Row(Modifier::new()
                .fill_max_width()
                .background(th.surface_container_low)
                .padding_values(crate::components::core::pad_h(Dp(16.0)))
                .gap(Dp(8.0))
                .align_items(AlignItems::CENTER))
            .child((
                indicators,
                Icon(Symbols::push_pin).size(Sp(18.0)).color(th.primary),
                Column(
                    Modifier::new()
                        .weight(1.0)
                        .padding_values(crate::components::core::pad_v(Dp(8.0)))
                        .on_click(move || jump.focus_room_event(&room, Some(id.clone()))),
                )
                .child((
                    (pins.len() > 1)
                        .then(|| {
                            Text(format!("{}/{}", active_pin + 1, pins.len()))
                                .size(th.typography.label_small)
                                .color(th.primary)
                        })
                        .unwrap_or_else(|| Box(Modifier::new())),
                    Text(
                        pinned
                            .map(sender_label)
                            .unwrap_or_else(|| l10n::text("pinned_message")),
                    )
                    .size(th.typography.label_small)
                    .color(th.primary)
                    .single_line()
                    .overflow_ellipsize(),
                    Text(
                        pinned
                            .map(format::display_preview_compact)
                            .unwrap_or_default(),
                    )
                    .size(th.typography.body_small)
                    .single_line()
                    .overflow_ellipsize(),
                )),
                repose_material::material3::TextButton(
                    Modifier::new(),
                    move || show_all.pinned_open.set(true),
                    Default::default(),
                    || Text(l10n::text("view_all")),
                ),
            )),
        );
    }
    let mut pin_rows = vec![
        Row(Modifier::new()
            .fill_max_width()
            .gap(Dp(8.0))
            .align_items(AlignItems::CENTER))
        .child((
            Icon(Symbols::push_pin).color(th.primary),
            Text(l10n::text("pinned_messages"))
                .size(th.typography.title_medium)
                .modifier(Modifier::new().weight(1.0)),
            Text(pins.len().to_string())
                .size(th.typography.label_medium)
                .color(th.on_surface_variant),
        )),
    ];
    if store.pinned_open.get() {
        for id in pins.iter().rev() {
            let id = id.clone();
            let event = details.get(&id).and_then(Option::as_ref);
            let jump = store.clone();
            let room = room_id.clone();
            let jump_id = id.clone();
            let forward = store.clone();
            let forward_room = room_id.clone();
            let unpin = store.clone();
            let unpin_room = room_id.clone();
            let unpin_id = id.clone();
            let unpin_action = can_unpin
                .then(|| {
                    icon_button(Symbols::close, move || {
                        let _ = unpin.commands.send(Command::PinEvent {
                            room_id: unpin_room.clone(),
                            event_id: unpin_id.clone(),
                            pin: false,
                        });
                    })
                })
                .unwrap_or_else(|| Box(Modifier::new()));
            pin_rows.push(
                Row(Modifier::new()
                    .fill_max_width()
                    .clip_rounded(Dp(12.0))
                    .background(th.surface_container_low)
                    .padding(Dp(8.0))
                    .gap(Dp(8.0))
                    .align_items(AlignItems::CENTER))
                .child((
                    Icon(Symbols::push_pin).size(Sp(18.0)).color(th.primary),
                    Column(Modifier::new().weight(1.0).on_click(move || {
                        jump.pinned_open.set(false);
                        jump.focus_room_event(&room, Some(jump_id.clone()));
                    }))
                    .with_children({
                        let mut rows: Vec<View> = Vec::new();
                        rows.push(
                            Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER))
                                .child((
                                    Text(
                                        event
                                            .map(sender_label)
                                            .unwrap_or_else(|| l10n::text("pinned_message")),
                                    )
                                    .size(th.typography.label_medium)
                                    .color(th.primary)
                                    .single_line()
                                    .overflow_ellipsize()
                                    .modifier(Modifier::new().weight(1.0)),
                                    event
                                        .map(|ev| {
                                            Text(format::format_pinned_timestamp(
                                                ev.timestamp_ms,
                                                false,
                                            ))
                                            .size(th.typography.label_small)
                                            .color(th.on_surface_variant)
                                        })
                                        .unwrap_or_else(|| Box(Modifier::new())),
                                )),
                        );
                        rows.push(
                            Text(
                                event
                                    .map(format::display_preview_compact)
                                    .unwrap_or_else(|| {
                                        l10n::text("tap_to_jump_to_the_message_in_the_timeline")
                                    }),
                            )
                            .size(th.typography.body_medium)
                            .max_lines(2)
                            .overflow_ellipsize(),
                        );
                        if let Some(ev) = event
                            && !ev.reactions.is_empty()
                        {
                            if let Some(chips) = crate::components::reactions::reaction_chips_row(
                                store.clone(),
                                &room_id,
                                &ev.event_id,
                                ev.reactions.iter().take(6).cloned().collect(),
                                store.settings.get().show_reaction_avatars,
                            ) {
                                rows.push(chips);
                            }
                        }
                        rows
                    }),
                    icon_button(Symbols::forward, move || {
                        forward.pinned_open.set(false);
                        forward.push_route(Route::ForwardPicker {
                            room_id: forward_room.clone(),
                            event_ids: vec![id.clone()],
                        });
                    }),
                    unpin_action,
                )),
            );
        }
    }
    if pins.is_empty() {
        pin_rows.push(
            Box(Modifier::new().fill_max_width().padding(Dp(24.0))).child(
                Text(l10n::text("no_pinned_messages"))
                    .size(th.typography.body_medium)
                    .color(th.on_surface_variant),
            ),
        );
    }
    let pins_content = scroll_sheet_content(
        &pin_state,
        Column(
            Modifier::new()
                .fill_max_width()
                .padding(Dp(16.0))
                .gap(Dp(8.0)),
        )
        .with_children(pin_rows),
    );
    let pins_sheet = repose_material::material3::ModalBottomSheet(
        pin_state,
        Modifier::new(),
        pins_content,
        Default::default(),
    );

    if store.offline_banner.get().is_some() {
        header.push(
            Box(Modifier::new()
                .fill_max_width()
                .background(th.error_container)
                .padding(Dp(8.0)))
            .child(Text(l10n::text("offline_queued")).color(th.on_error_container)),
        );
    }

    let (composer, selection_dialog) = if store.message_selection.get() {
        let (top, bottom, dialog) = selected_message_bars(&store, &room_id, &copy_messages);
        header = vec![top];
        (bottom, dialog)
    } else {
        (
            crate::components::composer::composer(store.clone(), room_id, None),
            Box(Modifier::new()),
        )
    };
    let column = Column(Modifier::new().fill_max_size()).child((
        super::layout::rows(header),
        ZStack(
            Modifier::new()
                .fill_max_width()
                .weight(1.0)
                .min_height(Dp::ZERO)
                .clip_to_bounds(),
        )
        .with_children(layers),
        composer,
    ));

    ZStack(Modifier::new().fill_max_size()).with_children(vec![
        column,
        selection_dialog,
        message_action_sheet(store.clone(), actions_state),
        message_info_sheet(store.clone()),
        room_member_sheet(store.clone()),
        pins_sheet,
        date_dialog,
        super::search::room_search_sheet(
            store.clone(),
            &store.active_room.get().unwrap_or_default(),
        ),
        crate::components::poll::poll_editor_sheet(
            store.clone(),
            &store.active_room.get().unwrap_or_default(),
        ),
        read_receipts_sheet(store.clone(), receipts_state),
        report_content_dialog(store.clone(), report_state),
        crate::components::image_viewer::image_viewer(store.clone(), viewer_state, viewer_events),
        crate::components::sticker_picker::sticker_picker(
            store.clone(),
            sticker_state,
            store.active_room.get().unwrap_or_default(),
            None,
        ),
    ])
}
