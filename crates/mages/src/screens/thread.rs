use mages_core::MessageEvent;
use repose_core::prelude::*;
use repose_material::Icon;
use repose_material::material3::{
    DialogState, ExtendedFAB, FABConfig, SheetState, TextButton, TopAppBar, TopAppBarConfig,
};
use repose_ui::anim_ext::{
    AnimatedVisibility, AnimatedVisibilityConfig, EnterTransition, ExitTransition,
};
use repose_ui::lazy::LazyColumn;
use repose_ui::lazy_states::{LazyColumnConfig, LazyColumnState};
use repose_ui::*;
use std::{cell::RefCell, collections::HashMap, rc::Rc};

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
    let image = avatar(
        &store,
        &name,
        event.sender_avatar_url.as_deref(),
        Dp(36.0),
        th.primary_container,
        th.on_primary_container,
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
                    .color(th.primary),
            )),
            Row(Modifier::new()
                .gap(Dp(12.0))
                .align_items(AlignItems::CENTER))
            .child((
                image,
                Text(name)
                    .size(th.typography.title_small)
                    .font_weight(repose_core::FontWeight::BOLD)
                    .color(th.primary),
            )),
            bubble,
            TextButton(
                Modifier::new().align_self(AlignSelf::END),
                move || {
                    store.editing.set(None);
                    store.reply_to.set(Some(reply.clone()));
                },
                Default::default(),
                || {
                    Row(Modifier::new().gap(Dp(6.0)).align_items(AlignItems::CENTER)).child((
                        Icon(Symbols::reply).size(Sp(16.0)),
                        Text(l10n::text("reply_action")),
                    ))
                },
            ),
        )),
    )
}

fn thread_toolbar(store: &Rc<Store>, room_name: String) -> View {
    let th = theme();
    let back = store.clone();
    TopAppBar(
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
                    .size(Sp(22.0))
                    .color(th.on_primary_container),
            ),
            Column(Modifier::new()).child((
                Text(l10n::text("thread"))
                    .size(th.typography.title_medium)
                    .font_weight(repose_core::FontWeight::BOLD),
                Text(room_name)
                    .size(th.typography.body_small)
                    .color(th.on_surface_variant)
                    .single_line()
                    .overflow_ellipsize(),
            )),
        )),
        None,
        Some(icon_button(Symbols::arrow_back, move || back.pop_route())),
        vec![],
        TopAppBarConfig::default(),
    )
}

pub fn thread_screen(store: Rc<Store>) -> View {
    let messages = store.thread_snapshot();
    let root_id = store.thread_root_id.get();
    let room_id = store.thread_room_id.get();
    let has_more = store.thread_next_batch.get().is_some();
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
    let mut items = messages.clone();
    items.sort_by_key(|message| {
        (
            Some(&message.event_id) != root_id.as_ref(),
            message.timestamp_ms,
        )
    });
    items.reverse();
    let list = remember_with_key(format!("thread:list:{root_id:?}"), LazyColumnState::new);
    let list_visible = list.visible_range_signal();
    let heights = remember_with_key(
        format!("thread:heights:{root_id:?}"),
        RefCell::<HashMap<u64, f32>>::default,
    );
    let focus_index = focused
        .as_ref()
        .and_then(|id| items.iter().position(|m| &m.event_id == id));
    let applied = remember_with_key(format!("thread:focus:{root_id:?}"), || RefCell::new(None));
    let loading = store.thread_loading.get();
    let (first_visible, last_visible) = list.visible_range_signal().get();
    if !loading
        && has_more
        && (focused.is_some() && focus_index.is_none() || first_visible <= 2)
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
    if let (Some(room), Some(root), Some(latest)) =
        (room_id.as_ref(), root_id.as_ref(), items.first())
        && store.settings.get().auto_mark_read_trigger
            == crate::settings::AutoMarkReadTrigger::WhileOpen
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
    let sizes = heights.clone();
    let render = store.clone();
    let root_height_key = root_for_rows.clone();
    let thread = LazyColumn(
        items.clone(),
        move |m: &MessageEvent| {
            if root_height_key.as_ref() == Some(&m.event_id) {
                240.0 + if m.attachment.is_some() { 180.0 } else { 0.0 }
            } else {
                sizes.borrow().get(&key(m)).copied().unwrap_or(80.0)
            }
        },
        key,
        move |m: MessageEvent, index: usize| {
            let mine = me.as_deref() == Some(m.sender.as_str());
            let prev = grouped_items.get(index + 1);
            let grouped_prev = prev.is_some_and(|p| {
                p.sender == m.sender
                    && m.timestamp_ms >= p.timestamp_ms
                    && m.timestamp_ms - p.timestamp_ms < 300_000
            });
            let h = heights.clone();
            let k = key(&m);
            let bubble = message_row(render.clone(), &m, mine, grouped_prev, false);
            let content = if root_for_rows.as_ref() == Some(&m.event_id) {
                thread_root_card(render.clone(), &m, bubble)
            } else {
                bubble
            };
            Column(
                Modifier::new()
                    .fill_max_width()
                    .flex_shrink(0.0)
                    .on_size_changed(move |size| {
                        if size.y > 0.0 && h.borrow_mut().insert(k, size.y) != Some(size.y) {
                            repose_core::request_frame();
                        }
                    }),
            )
            .child(content)
        },
        LazyColumnConfig {
            state: list.clone(),
            modifier: Modifier::new().fill_max_size(),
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
    let thread = if items.is_empty() {
        Column(
            Modifier::new()
                .fill_max_size()
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER)
                .gap(Dp(16.0)),
        )
        .child((
            super::layout::loading(),
            Text(l10n::text("loading_thread"))
                .size(theme().typography.body_medium)
                .color(theme().on_surface_variant),
        ))
    } else {
        thread
    };
    let viewer = remember_with_key("thread:viewer", DialogState::new);
    if store.viewer_event_id.get().is_some() {
        viewer.show();
    } else {
        viewer.dismiss();
    }
    let actions = remember_with_key("thread:actions", || SheetState::new(Dp(320.0)));
    let receipts = remember_with_key("thread:receipts", || SheetState::new(Dp(320.0)));
    let report = remember_with_key("thread:report", DialogState::new);
    sync_sheet_request(&actions, store.message_actions.get().is_some(), || {
        store.message_actions.set(None)
    });
    sync_sheet_request(&receipts, store.read_receipts.get().is_some(), || {
        store.read_receipts.set(None)
    });
    let stickers = remember_with_key("thread:stickers", || SheetState::new(Dp(360.0)));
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
        super::timeline::selected_message_bars(&store, &room, &messages)
    } else {
        (
            thread_toolbar(&store, title),
            crate::components::composer::composer(store.clone(), room, root_id.clone()),
            Box(Modifier::new()),
        )
    };
    let column = Column(Modifier::new().fill_max_size()).child((
        bar,
        ZStack(
            Modifier::new()
                .fill_max_width()
                .weight(1.0)
                .min_height(Dp::ZERO)
                .clip_to_bounds(),
        )
        .child(thread),
        composer,
    ));
    let fab_theme = theme();
    let fab_list = list.clone();
    let fab = ExtendedFAB(
        Some(Icon(Symbols::keyboard_arrow_down).size(Sp(24.0))),
        l10n::text("latest"),
        move || fab_list.animate_scroll_to_item(0, -Dp(8.0).to_px().0),
        FABConfig {
            container_color: fab_theme.primary_container,
            content_color: fab_theme.on_primary_container,
            ..Default::default()
        },
    );
    let fab_overlay = Column(
        Modifier::new()
            .absolute()
            .offset_right(Dp(16.0))
            .offset_bottom(Dp(16.0))
            .align_items(AlignItems::END),
    )
    .child(AnimatedVisibility(
        list_visible.get().1 < items.len() && items.len() > 5,
        fab,
        AnimatedVisibilityConfig {
            key: "thread:scroll-fab".into(),
            enter: EnterTransition::FadeIn,
            exit: ExitTransition::FadeOut,
            ..Default::default()
        },
    ));
    ZStack(Modifier::new().fill_max_size()).with_children(vec![
        column,
        fab_overlay,
        selection_dialog,
        message_action_sheet(store.clone(), actions),
        crate::components::message_sheets::room_member_sheet(store.clone()),
        message_info_sheet(store.clone()),
        read_receipts_sheet(store.clone(), receipts),
        report_content_dialog(store.clone(), report),
        crate::components::image_viewer::image_viewer(store.clone(), viewer, messages),
        crate::components::sticker_picker::sticker_picker(
            store.clone(),
            stickers,
            room_id.clone().unwrap_or_default(),
            root_id.clone(),
        ),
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
