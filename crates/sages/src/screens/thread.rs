use repose_core::TextAlign;
use repose_core::dnd::{DragDropModifierExt, DroppedFiles};
use repose_core::prelude::*;
use repose_material::Icon;
use repose_material::material3::{
    Button, ButtonConfig, DialogState, ExtendedFAB, FABConfig, LoadingIndicator,
    LoadingIndicatorConfig, OutlinedButton, Scaffold, ScaffoldConfig, SheetState, Surface,
    SurfaceConfig, TextButton, TopAppBar, TopAppBarConfig,
};
use repose_ui::anim_ext::{
    AnimatedVisibility, AnimatedVisibilityConfig, EnterTransition, ExitTransition,
};
use repose_ui::lazy::MeasuredLazyColumn;
use repose_ui::lazy_states::{LazyColumnConfig, LazyColumnState};
use repose_ui::*;
use sages_core::MessageEvent;
use std::{cell::RefCell, rc::Rc};

use super::timeline::message_row;
use crate::components::avatar::avatar;
use crate::components::core::icon_button;
use crate::components::sheets::sync_sheet_request;
use crate::symbols::Symbols;
use crate::{
    components::message_sheets::{
        message_action_sheet, message_info_sheet, read_receipts_sheet, report_content_dialog,
    },
    l10n,
    store::{Command, Route, Store},
};

fn load_more_key() -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    "thread:load-more".hash(&mut h);
    h.finish()
}

fn key(m: &MessageEvent) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    if m.event_id.is_empty() {
        &m.item_id
    } else {
        &m.event_id
    }
    .hash(&mut h);
    h.finish()
}

fn thread_root_card(store: Rc<Store>, event: &MessageEvent, bubble: View) -> View {
    let th = theme();
    let name = event
        .sender_display_name
        .clone()
        .unwrap_or_else(|| crate::components::format::format_display_name(&event.sender));
    let reply = event.clone();
    let is_mine = store.active_user_id().as_deref() == Some(event.sender.as_str());
    let image = crate::components::avatar::palette_avatar(
        &store,
        &name,
        event.sender_avatar_url.as_deref(),
        Dp(36.0),
        &event.sender,
    );
    Box(Modifier::new()
        .fill_max_width()
        .padding_values(crate::components::core::pad_h(Dp(12.0))))
    .child(
        Column(
            Modifier::new()
                .fill_max_width()
                .clip_rounded(Dp(16.0))
                .background(th.surface_container_low)
                .padding(Dp(12.0))
                .gap(Dp(10.0)),
        )
        .child((
            Row(Modifier::new().gap(Dp(8.0)).align_items(AlignItems::CENTER)).child((
                Box(Modifier::new()
                    .size(Dp(8.0), Dp(8.0))
                    .clip_rounded(Dp(4.0))
                    .background(th.primary)),
                Text(l10n::text("thread_started"))
                    .size(th.typography.label_small)
                    .font_weight(repose_core::FontWeight::MEDIUM)
                    .color(th.primary),
            )),
            Row(Modifier::new()
                .gap(Dp(12.0))
                .align_items(AlignItems::CENTER)
                .then(if is_mine {
                    Modifier::new()
                } else {
                    let sender_store = store.clone();
                    let sender_target = crate::components::message_sheets::RoomMemberTarget::new(
                        event.room_id.clone(),
                        event.sender.clone(),
                        event.sender_display_name.clone(),
                        event.sender_avatar_url.clone(),
                        "",
                    );
                    crate::components::core::ripple_clickable(th.on_surface).on_click(move || {
                        sender_store.select_room_member(sender_target.clone());
                    })
                }))
            .child((image, {
                let mut name_row: Vec<View> = vec![
                    Text(name.clone())
                        .size(th.typography.title_small)
                        .font_weight(repose_core::FontWeight::SEMI_BOLD)
                        .color(if is_mine { th.primary } else { th.on_surface })
                        .max_lines(1)
                        .overflow_ellipsize(),
                ];
                if let Some(role) =
                    crate::components::message_bubble::sender_role_text(&store, &event.sender)
                {
                    name_row.push(Space(Modifier::new().width(crate::theme::spacing::XS)));
                    name_row.push(
                        Text(role)
                            .size(th.typography.label_small)
                            .color(th.on_surface.with_alpha_f32(0.6))
                            .max_lines(1),
                    );
                }
                Row(Modifier::new().align_items(AlignItems::CENTER)).with_children(name_row)
            })),
            bubble,
            Box(Modifier::new().align_self(AlignSelf::END).padding_values(
                repose_core::PaddingValues {
                    right: Dp(12.0),
                    bottom: Dp(8.0),
                    ..Default::default()
                },
            ))
            .child(
                Box(crate::components::core::ripple_clickable(th.on_surface)
                    .clip_rounded(Dp(20.0))
                    .background(th.surface)
                    .padding_values(repose_core::PaddingValues {
                        left: Dp(16.0),
                        right: Dp(16.0),
                        top: Dp(6.0),
                        bottom: Dp(6.0),
                    })
                    .on_click(move || {
                        store.cancel_message_edit();
                        store.reply_to.set(Some(reply.clone()));
                    }))
                .child(
                    Row(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(4.0))).child((
                        Icon(Symbols::reply).size(Sp(16.0)).color(th.primary),
                        Text(l10n::text("reply_action"))
                            .size(th.typography.label_medium)
                            .color(th.primary),
                    )),
                ),
            ),
        )),
    )
}

fn thread_toolbar(store: &Rc<Store>, room_name: String) -> View {
    let th = theme();
    let back = store.clone();
    let mut title_children = vec![
        Text(l10n::text("thread"))
            .size(th.typography.title_medium)
            .font_weight(repose_core::FontWeight::SEMI_BOLD),
    ];
    if !room_name.trim().is_empty() {
        title_children.push(
            Text(room_name)
                .size(th.typography.body_small)
                .color(th.on_surface_variant)
                .single_line()
                .overflow_ellipsize(),
        );
    }
    let bar = TopAppBar(
        Row(Modifier::new()
            .gap(Dp(12.0))
            .align_items(AlignItems::CENTER))
        .child((
            Box(Modifier::new()
                .size(Dp(36.0), Dp(36.0))
                .clip_rounded(Dp(18.0))
                .background(th.primary_container)
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(
                Icon(Symbols::gesture)
                    .size(Sp(20.0))
                    .color(th.on_primary_container),
            ),
            Column(Modifier::new()).with_children(title_children),
        )),
        None,
        Some(
            icon_button(Symbols::arrow_back, move || back.pop_route())
                .semantics(Semantics::new(Role::Button).with_label(l10n::text("back"))),
        ),
        vec![],
        TopAppBarConfig::default(),
    );
    Surface(
        SurfaceConfig {
            color: th.surface,
            content_color: Some(th.on_surface),
            shadow_elevation: Dp(2.0),
            shape_radius: Dp::ZERO,
            ..Default::default()
        },
        move || bar,
    )
}

fn empty_thread_view(store: Rc<Store>) -> View {
    let th = theme();
    Box(Modifier::new()
        .fill_max_size()
        .align_items(AlignItems::CENTER)
        .justify_content(JustifyContent::CENTER))
    .child(
        Column(
            Modifier::new()
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER)
                .padding(Dp(32.0)),
        )
        .child((
            Surface(
                SurfaceConfig {
                    modifier: Modifier::new().size(Dp(80.0), Dp(80.0)),
                    shape_radius: Dp(40.0),
                    color: th.surface_container_low,
                    ..Default::default()
                },
                move || {
                    Box(Modifier::new()
                        .fill_max_size()
                        .align_items(AlignItems::CENTER)
                        .justify_content(JustifyContent::CENTER))
                    .child(
                        Icon(Symbols::gesture)
                            .size(Sp(40.0))
                            .color(th.on_surface_variant),
                    )
                },
            ),
            Box(Modifier::new().height(Dp(24.0))),
            Column(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(8.0))).child((
                Text(l10n::text("thread_not_found"))
                    .size(th.typography.title_medium)
                    .color(th.on_surface)
                    .text_align(TextAlign::Center),
                Text(l10n::text("failed_to_load_thread"))
                    .size(th.typography.body_medium)
                    .color(th.on_surface_variant)
                    .text_align(TextAlign::Center),
            )),
            Box(Modifier::new().height(Dp(16.0))),
            Button(
                Modifier::new(),
                move || store.retry_thread_load(),
                ButtonConfig::default(),
                || Text(l10n::text("retry")),
            ),
        )),
    )
}

pub fn thread_screen(store: Rc<Store>) -> View {
    crate::components::location_map::pump_timeline_location_maps();
    let messages = store.thread_snapshot();
    let root_id = store.thread_root_id.get();
    let room_id = store.thread_room_id.get();
    let has_more = store.thread_next_batch.get().is_some();
    let preview_mode = store.settings.get().link_previews;
    let thread_profile = store.room_profile_for(room_id.as_deref().unwrap_or_default());
    let room_encrypted = thread_profile
        .as_ref()
        .map(|profile| profile.is_encrypted)
        .unwrap_or(false);
    let thread_is_dm = thread_profile
        .as_ref()
        .map(|profile| profile.is_dm)
        .unwrap_or(false);
    let title = match store.current_route() {
        Some(Route::Thread { room_name, .. }) => room_name,
        _ => l10n::text("thread"),
    };
    let focused = match store.current_route() {
        Some(Route::Thread {
            focused_event_id, ..
        }) => focused_event_id,
        _ => None,
    };
    let me = store.active_user_id();
    let items_cache = remember_with_key(format!("thread:items:{root_id:?}"), || {
        RefCell::new(
            None::<(
                Rc<Vec<MessageEvent>>,
                bool,
                crate::settings::LinkPreviewsMode,
                bool,
                Rc<Vec<Option<Rc<MessageEvent>>>>,
            )>,
        )
    });
    let items: Rc<Vec<Option<Rc<MessageEvent>>>> = {
        let mut slot = items_cache.borrow_mut();
        let stale = match &*slot {
            Some((cached_source, cached_has_more, cached_mode, cached_encrypted, _)) => {
                !Rc::ptr_eq(cached_source, &messages)
                    || *cached_has_more != has_more
                    || *cached_mode != preview_mode
                    || *cached_encrypted != room_encrypted
            }
            None => true,
        };
        if stale {
            for event in messages.iter() {
                store.ensure_link_preview(event, room_encrypted);
            }
            let mut next: Vec<Option<Rc<MessageEvent>>> = messages
                .iter()
                .cloned()
                .map(|message| Some(Rc::new(message)))
                .collect();
            next.sort_by_key(|message| match message {
                Some(m) => (Some(&m.event_id) != root_id.as_ref(), m.timestamp_ms),
                None => (true, u64::MAX),
            });
            next.reverse();
            if has_more {
                next.push(None);
            }
            *slot = Some((
                messages.clone(),
                has_more,
                preview_mode,
                room_encrypted,
                Rc::new(next),
            ));
        }
        slot.as_ref().unwrap().4.clone()
    };
    let list = remember_with_key(format!("thread:list:{root_id:?}"), LazyColumnState::new);
    let first_item = list.first_visible_item();
    let near_bottom = first_item.is_none_or(|(index, offset)| {
        if index == 0 {
            offset >= -Dp(8.0).to_px().0.round()
        } else {
            index <= 3
        }
    });
    let focus_index = focused.as_ref().and_then(|id| {
        items
            .iter()
            .position(|m| m.as_ref().is_some_and(|e| &e.event_id == id))
    });
    let applied = remember_with_key(format!("thread:focus:{root_id:?}"), || RefCell::new(None));
    let loading = store.thread_loading.get();
    let (_first_visible, last_visible) = list.visible_range_signal().get();
    if !loading
        && has_more
        && focused.is_some()
        && focus_index.is_none()
        && let (Some(room), Some(root)) = (room_id.clone(), root_id.clone())
    {
        let from = store.thread_next_batch.get();
        let requested = remember_with_key(format!("thread:page:{root}"), || RefCell::new(None));
        if *requested.borrow() != from {
            *requested.borrow_mut() = from.clone();
            store.thread_loading.set(true);
            let _ = store.commands.send(Command::LoadMoreThread {
                room_id: room,
                root_event_id: root,
                from,
            });
        }
    }
    let read = remember_with_key(format!("thread:read:{root_id:?}"), || {
        RefCell::new(String::new())
    });
    if let (Some(room), Some(root), Some(Some(latest))) =
        (room_id.as_ref(), root_id.as_ref(), items.first())
        && store.settings.get().auto_mark_read_trigger
            == crate::settings::AutoMarkReadTrigger::WhileOpen
        && near_bottom
        && focused.is_none()
        && &latest.event_id != root
        && !latest.event_id.is_empty()
        && *read.borrow() != latest.event_id
    {
        let _ = store.commands.send(Command::MarkThreadReadAt {
            room_id: room.clone(),
            root_event_id: root.clone(),
            event_id: latest.event_id.clone(),
            send_public_receipt: store.send_receipt_setting(room),
        });
        *read.borrow_mut() = latest.event_id.clone();
    }
    let grouped_items = items.clone();
    let root_for_rows = root_id.clone();
    let render = store.clone();
    let thread = MeasuredLazyColumn(
        (*items).clone(),
        |item: &Option<Rc<MessageEvent>>| match item {
            Some(m) => key(m),
            None => load_more_key(),
        },
        move |item: Option<Rc<MessageEvent>>, index: usize| {
            let Some(m) = item else {
                let load_store = render.clone();
                let is_loading = load_store.thread_loading.get();
                return Box(Modifier::new()
                    .fill_max_width()
                    .padding(Dp(16.0))
                    .align_items(AlignItems::CENTER)
                    .justify_content(JustifyContent::CENTER))
                .child(OutlinedButton(
                    Modifier::new(),
                    move || {
                        if load_store.thread_loading.get() {
                            return;
                        }
                        let (Some(room), Some(root)) = (
                            load_store.thread_room_id.get(),
                            load_store.thread_root_id.get(),
                        ) else {
                            return;
                        };
                        load_store.thread_loading.set(true);
                        let _ = load_store.commands.send(Command::LoadMoreThread {
                            room_id: room,
                            root_event_id: root,
                            from: load_store.thread_next_batch.get(),
                        });
                    },
                    ButtonConfig {
                        enabled: !is_loading,
                        ..Default::default()
                    },
                    move || {
                        if is_loading {
                            Row(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(8.0))).child(
                                (
                                    LoadingIndicator(
                                        None,
                                        LoadingIndicatorConfig {
                                            modifier: Modifier::new().size(Dp(16.0), Dp(16.0)),
                                            ..Default::default()
                                        },
                                    ),
                                    Text(l10n::text("loading")),
                                ),
                            )
                        } else {
                            Text(l10n::text("load_earlier_messages"))
                        }
                    },
                ));
            };
            let mine = me.as_deref() == Some(m.sender.as_str());
            let same_day = |a: u64, b: u64| {
                crate::components::format::local_from_epoch_ms(a as i64).map(|d| d.date_naive())
                    == crate::components::format::local_from_epoch_ms(b as i64)
                        .map(|d| d.date_naive())
            };
            let prev = grouped_items.get(index + 1).and_then(|o| o.as_ref());
            let grouped_prev = prev.is_some_and(|p| {
                p.sender == m.sender
                    && m.timestamp_ms >= p.timestamp_ms
                    && m.timestamp_ms - p.timestamp_ms < 300_000
                    && same_day(p.timestamp_ms, m.timestamp_ms)
            });
            let next = if index > 0 {
                grouped_items.get(index - 1).and_then(|o| o.as_ref())
            } else {
                None
            };
            let grouped_next = next.is_some_and(|n| {
                n.sender == m.sender
                    && n.timestamp_ms >= m.timestamp_ms
                    && n.timestamp_ms - m.timestamp_ms < 300_000
                    && same_day(m.timestamp_ms, n.timestamp_ms)
            });
            let bubble = message_row(
                render.clone(),
                &m,
                mine,
                grouped_prev,
                grouped_next,
                thread_is_dm,
                None,
                None,
            );
            if root_for_rows.as_ref() == Some(&m.event_id) {
                thread_root_card(render.clone(), &m, bubble)
            } else {
                bubble
            }
        },
        LazyColumnConfig {
            state: list.clone(),
            modifier: crate::components::core::mouse_drag_scroll(
                Modifier::new().fill_max_size(),
                list.clone(),
                store.settings.get().drag_to_scroll,
                true,
            ),
            reverse_layout: true,
            content_padding: repose_core::PaddingValues {
                bottom: Dp(20.0),
                ..crate::components::core::pad_v(Dp(8.0))
            },
            ..Default::default()
        },
    );
    if let Some(index) = focus_index
        && last_visible > 0
        && *applied.borrow() != focused
    {
        list.scroll_to_item(index, 0.0);
        *applied.borrow_mut() = focused;
    }
    let thread_error = store.thread_error.get();
    let thread = if messages.is_empty() && thread_error.is_some() {
        empty_thread_view(store.clone())
    } else if messages.is_empty() {
        Column(
            Modifier::new()
                .fill_max_size()
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER)
                .gap(Dp(16.0)),
        )
        .child((
            LoadingIndicator(None, Default::default()),
            Text(l10n::text("loading_thread"))
                .size(theme().typography.body_medium)
                .color(theme().on_surface_variant),
        ))
    } else {
        thread
    };
    let actions = remember_with_key("thread:actions", || SheetState::new(Dp(320.0)));
    let receipts = remember_with_key("thread:receipts", || {
        SheetState::new(Dp(320.0)).with_partial_expansion()
    });
    let report = remember_with_key("thread:report", DialogState::new);
    sync_sheet_request(&actions, store.message_actions.get().is_some(), || {
        store.message_actions.set(None)
    });
    sync_sheet_request(&receipts, store.read_receipts.get().is_some(), || {
        store.read_receipts.set(None)
    });
    let stickers = remember_with_key("thread:stickers", || {
        SheetState::new(Dp(360.0)).with_partial_expansion()
    });
    sync_sheet_request(&stickers, store.sticker_picker_open.get(), || {
        store.sticker_picker_open.set(false)
    });
    if store.report_target.get().is_some() {
        report.show()
    } else {
        report.dismiss()
    }
    let room = room_id.clone().unwrap_or_default();
    let (bar, composer, selection_dialog) = if store.message_selection.get() {
        super::timeline::selected_message_bars(&store, &room, &messages, false)
    } else {
        (
            thread_toolbar(&store, title),
            Box(Modifier::new()
                .fill_max_width()
                .drop_target::<DroppedFiles>({
                    let drop_store = store.clone();
                    move |_event, files| {
                        if let Some(file) = files.files.first()
                            && let Some(path) = &file.path
                            && let Some(att) = crate::store::attachment_from_path(path)
                        {
                            drop_store.add_attachment(att);
                        }
                        true
                    }
                }))
            .child(crate::components::composer::composer(
                store.clone(),
                room,
                root_id.clone(),
            )),
            Box(Modifier::new()),
        )
    };
    let fab_theme = theme();
    let fab_list = list.clone();
    let fab = ExtendedFAB(
        Some(
            Icon(Symbols::keyboard_arrow_down)
                .size(Sp(24.0))
                .semantics(Semantics::new(Role::Image).with_label(l10n::text("scroll_to_bottom"))),
        ),
        l10n::text("latest"),
        move || fab_list.animate_scroll_to_item(0, 0.0),
        FABConfig {
            container_color: fab_theme.primary_container,
            content_color: fab_theme.on_primary_container,
            ..Default::default()
        },
    );
    let fab = AnimatedVisibility(
        !near_bottom
            && items
                .iter()
                .filter_map(|event| event.as_ref())
                .filter(|event| Some(&event.event_id) != root_id.as_ref())
                .count()
                > 5,
        fab,
        AnimatedVisibilityConfig {
            key: "thread:scroll-fab".into(),
            enter: EnterTransition::fade_in(),
            exit: ExitTransition::fade_out(),
            ..Default::default()
        },
    );
    let thread_banner = thread_error.map(|error| {
        let th = theme();
        Box(Modifier::new()
            .fill_max_width()
            .background(th.error_container))
        .child(
            Row(Modifier::new()
                .fill_max_width()
                .align_items(AlignItems::CENTER)
                .gap(Dp(8.0))
                .padding_values(crate::components::core::pad_hv(Dp(16.0), Dp(8.0))))
            .child((
                Icon(Symbols::error)
                    .size(Sp(16.0))
                    .color(th.on_error_container),
                Text(error)
                    .size(th.typography.label_small)
                    .color(th.on_error_container),
            )),
        )
    });
    let column = Scaffold(
        move |padding| {
            let mut children: Vec<View> = Vec::new();
            if let Some(banner) = &thread_banner {
                children.push(banner.clone());
            }
            children.push(Box(Modifier::new().fill_max_width().weight(1.0)).child(thread.clone()));
            Box(Modifier::new()
                .fill_max_size()
                .padding_values(padding)
                .clip_to_bounds())
            .child(Column(Modifier::new().fill_max_size()).with_children(children))
        },
        ScaffoldConfig {
            content_insets_sides: repose_material::material3::WindowInsetsSides::TOP,
            top_bar: Some(bar),
            bottom_bar: Some(composer),
            floating_action_button: Some(fab),
            ..Default::default()
        },
    );
    ZStack(Modifier::new().fill_max_size()).with_children(vec![
        column,
        selection_dialog,
        message_action_sheet(store.clone(), actions),
        crate::components::message_sheets::room_member_sheet(store.clone()),
        message_info_sheet(store.clone()),
        read_receipts_sheet(store.clone(), receipts),
        report_content_dialog(store.clone(), report),
        crate::components::image_viewer::image_viewer(
            store.clone(),
            if store.viewer_event_id.get().is_some() {
                messages.clone()
            } else {
                Rc::new(Vec::new())
            },
        ),
        crate::components::sticker_picker::sticker_picker(
            store.clone(),
            stickers,
            room_id.clone().unwrap_or_default(),
            root_id.clone(),
        ),
        crate::components::location_map::location_viewer(
            store.clone(),
            &room_id.clone().unwrap_or_default(),
        ),
        crate::components::message_bubble::full_message_overlay(store.clone()),
        crate::components::avatar::avatar_viewer_overlay(store.clone()),
        crate::components::composer::attachment_sheet(
            store,
            root_id.clone(),
            crate::components::composer::attachment_sheet_state(
                &room_id.unwrap_or_default(),
                root_id.as_deref(),
            ),
        ),
    ])
}
