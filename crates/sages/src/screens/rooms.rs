use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use repose_core::prelude::*;
use repose_core::{FontWeight, PaddingValues};
use repose_material::Icon;
use repose_material::material3::{
    Button, ButtonConfig, DialogState, DropdownMenu, DropdownMenuConfig, DropdownMenuEntry,
    DropdownMenuItem, ExtendedFAB, FABConfig, FilterChip, MenuState, OutlinedTextField,
    OutlinedTextFieldConfig, Scaffold, ScaffoldConfig, SheetState, TopAppBar, TopAppBarColors,
    TopAppBarConfig,
};
use repose_ui::anim_ext::{
    AnimatedVisibility, AnimatedVisibilityConfig, EnterTransition, ExitTransition,
};
use repose_ui::lazy_states::{LazyColumnConfig, LazyColumnState};
use repose_ui::scroll::HorizontalScrollArea;
use repose_ui::*;

use sages_core::{ConnectionState, RoomListEntry};

use crate::components::account_switcher::account_switcher_sheet;
use crate::components::chat_sheets::{create_room_sheet, start_chat_sheet};
use crate::components::core::{
    BannerType, empty_state, list_item_divider, section_header, shimmer_list, status_banner,
    unread_badge_count,
};
use crate::components::room_list_item::{invite_list_item, room_list_item, unread_marker_count};
use crate::components::sheets::{
    confirmation_dialog, decline_invite_dialog, open_decline_invite, room_actions_sheet,
    sync_sheet_request,
};
use crate::drafts::preview_room_drafts;
use crate::l10n;
use crate::store::{Command, RoomTypeFilter, Route, Store};
use crate::symbols::Symbols;
use crate::theme;

#[derive(Clone)]
enum RoomListNode {
    Header {
        key: &'static str,
        title: String,
        count: usize,
        icon: repose_material::Symbol,
    },
    Room {
        entry: Rc<RoomListEntry>,
        low_priority: bool,
        divider: bool,
    },
    Invite {
        entry: Rc<RoomListEntry>,
        divider: bool,
    },
}

impl RoomListNode {
    fn hash_parts(parts: &[&str]) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        parts.hash(&mut hasher);
        hasher.finish()
    }

    fn key(&self) -> u64 {
        match self {
            RoomListNode::Header { key, .. } => Self::hash_parts(&["header", key]),
            RoomListNode::Room {
                entry,
                low_priority,
                ..
            } => {
                let section = if *low_priority {
                    "low"
                } else if entry.is_favourite {
                    "fav"
                } else {
                    "room"
                };
                Self::hash_parts(&[section, &entry.room_id])
            }
            RoomListNode::Invite { entry, .. } => Self::hash_parts(&["invite", &entry.room_id]),
        }
    }

    fn height(&self) -> f32 {
        match self {
            RoomListNode::Header { .. } => 40.0,
            RoomListNode::Room { divider, .. } | RoomListNode::Invite { divider, .. } => {
                76.0 + u8::from(*divider) as f32
            }
        }
    }
}

fn has_unread(entry: &RoomListEntry, include_silent: bool) -> bool {
    if entry.marked_unread {
        return true;
    }
    if include_silent {
        entry.messages > 0 || entry.notifications > 0
    } else {
        entry.notifications > 0
    }
}

struct GroupedRooms {
    favourites: Vec<RoomListEntry>,
    normal: Vec<RoomListEntry>,
    low_priority: Vec<RoomListEntry>,
    invites: Vec<RoomListEntry>,
    has_any: bool,
}

fn group_rooms(
    rooms: &[RoomListEntry],
    parent_spaces: &HashMap<String, Vec<sages_core::SpaceParentInfo>>,
    settings: &crate::settings::Settings,
    search: &str,
    unread_only: bool,
    type_filter: RoomTypeFilter,
) -> GroupedRooms {
    let query = search.trim().to_lowercase();
    let hide_space_rooms = settings.hide_space_rooms_in_room_list;
    let include_silent = settings.include_silent_unread_in_filter;

    let mut list: Vec<RoomListEntry> = rooms
        .iter()
        .filter(|r| {
            if r.is_invited {
                return true;
            }
            if r.is_space {
                return false;
            }
            if hide_space_rooms {
                return parent_spaces.get(&r.room_id).is_none_or(|p| p.is_empty());
            }
            true
        })
        .cloned()
        .collect();

    if !query.is_empty() {
        list.retain(|r| {
            r.name.to_lowercase().contains(&query) || r.room_id.to_lowercase().contains(&query)
        });
    }
    if unread_only {
        list.retain(|r| has_unread(r, include_silent));
    }
    match type_filter {
        RoomTypeFilter::All => {}
        RoomTypeFilter::Favourites => list.retain(|r| r.is_favourite),
        RoomTypeFilter::Groups => list.retain(|r| !r.is_dm),
        RoomTypeFilter::Dms => list.retain(|r| r.is_dm),
        RoomTypeFilter::Invites => list.retain(|r| r.is_invited),
        RoomTypeFilter::SendLater => list.clear(),
    }

    let filter_invites: Vec<RoomListEntry> =
        rooms.iter().filter(|r| r.is_invited).cloned().collect();

    let sort_unread = settings.sort_by_unread || (unread_only && include_silent);
    let mut favourites: Vec<RoomListEntry> =
        list.iter().filter(|r| r.is_favourite).cloned().collect();
    let mut low_priority: Vec<RoomListEntry> =
        list.iter().filter(|r| r.is_low_priority).cloned().collect();
    let mut normal: Vec<RoomListEntry> = list
        .iter()
        .filter(|r| !r.is_favourite && !r.is_low_priority && !r.is_invited)
        .cloned()
        .collect();
    if sort_unread {
        let key = |r: &RoomListEntry| r.notifications > 0 || r.marked_unread;
        favourites.sort_by(|a, b| key(b).cmp(&key(a)));
        low_priority.sort_by(|a, b| key(b).cmp(&key(a)));
        normal.sort_by(|a, b| key(b).cmp(&key(a)));
    }
    let has_any = !favourites.is_empty()
        || !normal.is_empty()
        || !low_priority.is_empty()
        || !filter_invites.is_empty();
    GroupedRooms {
        favourites,
        normal,
        low_priority,
        invites: filter_invites,
        has_any,
    }
}

fn chip_counts(
    rooms: &[RoomListEntry],
    parent_spaces: &HashMap<String, Vec<sages_core::SpaceParentInfo>>,
    settings: &crate::settings::Settings,
) -> (u64, u64, u64, u64, u64) {
    let include_silent = settings.include_silent_unread_in_filter;
    let include_silent_spaces = settings.include_silent_unread_in_spaces_badge;
    let exclude_low = settings.exclude_low_priority_from_unread_badge;
    let hide_space_rooms = settings.hide_space_rooms_in_room_list;
    let chip_rooms: Vec<&RoomListEntry> = rooms
        .iter()
        .filter(|r| !r.is_invited && !r.is_space)
        .filter(|r| {
            !(hide_space_rooms && parent_spaces.get(&r.room_id).is_some_and(|p| !p.is_empty()))
        })
        .filter(|r| !(exclude_low && r.is_low_priority))
        .collect();
    let has = |r: &&RoomListEntry| has_unread(r, include_silent);
    let chat = chip_rooms.iter().filter(|r| has(r)).count() as u64;
    let favourites = chip_rooms
        .iter()
        .filter(|r| r.is_favourite && has(r))
        .count() as u64;
    let groups = chip_rooms.iter().filter(|r| !r.is_dm && has(r)).count() as u64;
    let dms = chip_rooms.iter().filter(|r| r.is_dm && has(r)).count() as u64;
    let spaces = rooms
        .iter()
        .filter(|r| !r.is_invited)
        .filter(|r| parent_spaces.get(&r.room_id).is_some_and(|p| !p.is_empty()))
        .filter(|r| has_unread(r, include_silent_spaces))
        .count() as u64;
    (chat, favourites, groups, dms, spaces)
}

fn with_count(label: String, count: u64) -> String {
    with_count_when(label, count, true)
}

fn with_count_when(label: String, count: u64, show: bool) -> String {
    if !show || count == 0 {
        label
    } else {
        format!("{label} ({count})")
    }
}

fn filter_chip(label: String, selected: bool, on_click: Rc<dyn Fn()>) -> View {
    let icon: Option<View> = selected.then(|| Icon(Symbols::check).size(Sp(18.0)));
    FilterChip(
        selected,
        move || on_click(),
        Text(label),
        icon,
        None,
        repose_material::material3::ChipConfig::default(),
    )
}

fn selection_menu_item(
    symbol: repose_material::Symbol,
    label: String,
    on_click: Rc<dyn Fn()>,
) -> DropdownMenuEntry {
    DropdownMenuEntry::Item(
        DropdownMenuItem::new(label, move || on_click()).leading_icon(Icon(symbol).size(Sp(24.0))),
    )
}

fn build_nodes(grouped: &GroupedRooms) -> Vec<RoomListNode> {
    let mut nodes = Vec::new();
    fn push_rooms(
        nodes: &mut Vec<RoomListNode>,
        key: &'static str,
        title: String,
        entries: &[RoomListEntry],
        icon: repose_material::Symbol,
        low_priority: bool,
    ) {
        if entries.is_empty() {
            return;
        }
        nodes.push(RoomListNode::Header {
            key,
            title,
            count: entries.len(),
            icon,
        });
        for (index, entry) in entries.iter().enumerate() {
            nodes.push(RoomListNode::Room {
                entry: Rc::new(entry.clone()),
                low_priority,
                divider: index > 0,
            });
        }
    }
    push_rooms(
        &mut nodes,
        "favourites",
        l10n::text("favourites"),
        &grouped.favourites,
        Symbols::star,
        false,
    );
    if !grouped.favourites.is_empty() {
        push_rooms(
            &mut nodes,
            "rooms",
            l10n::text("rooms"),
            &grouped.normal,
            Symbols::chat_bubble,
            false,
        );
    } else {
        nodes.extend(
            grouped
                .normal
                .iter()
                .enumerate()
                .map(|(i, entry)| RoomListNode::Room {
                    entry: Rc::new(entry.clone()),
                    low_priority: false,
                    divider: i > 0,
                }),
        );
    }
    push_rooms(
        &mut nodes,
        "low_priority",
        l10n::text("low_priority"),
        &grouped.low_priority,
        Symbols::arrow_downward,
        true,
    );
    if !grouped.invites.is_empty() {
        nodes.push(RoomListNode::Header {
            key: "invites",
            title: l10n::text("invites"),
            count: grouped.invites.len(),
            icon: Symbols::mail,
        });
        for (index, entry) in grouped.invites.iter().enumerate() {
            nodes.push(RoomListNode::Invite {
                entry: Rc::new(entry.clone()),
                divider: index > 0,
            });
        }
    }
    nodes
}

pub fn rooms_screen(store: Rc<Store>) -> View {
    let th = theme();
    let settings = store.settings.get();
    let rooms = store.rooms.get();
    let is_loading = store.rooms_loading.get();
    let search = store.room_search.get();
    let unread_only = store.unread_only.get();
    let scheduled = crate::components::scheduled::active_entries(&store);
    let type_filter = store.type_filter.get();
    let selection_mode = store.selection_mode.get();
    let selected = Rc::new(store.selected_rooms.get());
    let offline = store.offline_banner.get();
    let parent_spaces = store.parent_spaces.get();
    let drafts = preview_room_drafts(&store.room_drafts_snapshot());

    let (
        unread_chat_count,
        unread_favourites_count,
        unread_groups_count,
        unread_dms_count,
        spaces_unread_count,
    ) = chip_counts(rooms.as_slice(), parent_spaces.as_ref(), &settings);
    let hide_space_rooms = settings.hide_space_rooms_in_room_list;
    let include_silent_unread = settings.include_silent_unread_in_filter;
    let sort_by_unread = settings.sort_by_unread;
    let grouped_cache = remember_with_key("rooms:grouped", || {
        std::cell::RefCell::new(
            None::<(
                Rc<Vec<RoomListEntry>>,
                Rc<HashMap<String, Vec<sages_core::SpaceParentInfo>>>,
                String,
                bool,
                RoomTypeFilter,
                bool,
                bool,
                bool,
                Rc<GroupedRooms>,
            )>,
        )
    });
    let grouped: Rc<GroupedRooms> = {
        let mut slot = grouped_cache.borrow_mut();
        let hit = slot.as_ref().is_some_and(
            |(
                cached_rooms,
                cached_parents,
                cached_search,
                cached_unread,
                cached_type,
                cached_hide_space,
                cached_silent,
                cached_sort,
                _,
            )| {
                Rc::ptr_eq(cached_rooms, &rooms)
                    && Rc::ptr_eq(cached_parents, &parent_spaces)
                    && cached_search == &search
                    && *cached_unread == unread_only
                    && *cached_type == type_filter
                    && *cached_hide_space == hide_space_rooms
                    && *cached_silent == include_silent_unread
                    && *cached_sort == sort_by_unread
            },
        );
        if hit {
            slot.as_ref().unwrap().8.clone()
        } else {
            let built = Rc::new(group_rooms(
                rooms.as_slice(),
                parent_spaces.as_ref(),
                &settings,
                &search,
                unread_only,
                type_filter,
            ));
            *slot = Some((
                rooms.clone(),
                parent_spaces.clone(),
                search.clone(),
                unread_only,
                type_filter,
                hide_space_rooms,
                include_silent_unread,
                sort_by_unread,
                built.clone(),
            ));
            built
        }
    };
    let language = settings.language;
    let nodes: Rc<Vec<RoomListNode>> = {
        let cache = remember_with_key("rooms:nodes", || {
            std::cell::RefCell::new(
                None::<(
                    Rc<GroupedRooms>,
                    crate::settings::AppLanguage,
                    Rc<Vec<RoomListNode>>,
                )>,
            )
        });
        let mut slot = cache.borrow_mut();
        let hit = slot
            .as_ref()
            .is_some_and(|(cached_grouped, cached_language, _)| {
                Rc::ptr_eq(cached_grouped, &grouped) && *cached_language == language
            });
        if hit {
            slot.as_ref().unwrap().2.clone()
        } else {
            let built = Rc::new(build_nodes(&grouped));
            *slot = Some((grouped.clone(), language, built.clone()));
            built
        }
    };
    let has_any = if type_filter == RoomTypeFilter::SendLater {
        !scheduled.is_empty()
    } else {
        grouped.has_any
    };
    let invite_count = grouped.invites.len();
    let selectable_ids: Vec<String> = if selection_mode {
        let mut ids: Vec<String> = Vec::new();
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for entry in grouped
            .favourites
            .iter()
            .chain(grouped.normal.iter())
            .chain(grouped.low_priority.iter())
        {
            if seen.insert(entry.room_id.as_str()) {
                ids.push(entry.room_id.clone());
            }
        }
        ids
    } else {
        Vec::new()
    };

    let scroll = remember_with_key("rooms-list", LazyColumnState::new);
    let scroll_visible = scroll.visible_range_signal();

    let pagination_triggered =
        remember_with_key("rooms:pagination-triggered", || Cell::new(0usize));
    let node_count = nodes.len();
    let (_, visible_end) = scroll_visible.get();
    if node_count > 0
        && visible_end.saturating_add(60) >= node_count
        && pagination_triggered.get() != node_count
    {
        pagination_triggered.set(node_count);
        let _ = store.commands.send(Command::LoadMoreRooms);
    }

    let top_bar = if selection_mode {
        selection_top_bar(store.clone(), selected.len(), selectable_ids)
    } else {
        rooms_top_bar(
            store.clone(),
            search.clone(),
            unread_only,
            type_filter,
            unread_chat_count,
            unread_favourites_count,
            unread_groups_count,
            unread_dms_count,
            spaces_unread_count,
            invite_count,
            scheduled.len(),
            settings.show_switch_account_button,
        )
    };

    let fab_visible = {
        let first = scroll_visible.get().0;
        let unread_first = [grouped.favourites.first(), grouped.normal.first()]
            .into_iter()
            .flatten()
            .any(|room| unread_marker_count(room) > 0);
        first > 2 && unread_first && scroll.can_scroll_backward()
    };
    let fab: View = ExtendedFAB(
        Some(
            Icon(Symbols::keyboard_arrow_up)
                .size(Sp(24.0))
                .semantics(Semantics::new(Role::Image).with_label(l10n::text("scroll_to_top"))),
        ),
        l10n::text("new_activity"),
        {
            let scroll = scroll.clone();
            move || scroll.animate_scroll_to_item(0, 0.0)
        },
        FABConfig {
            container_color: th.primary_container,
            content_color: th.on_primary_container,
            ..Default::default()
        },
    );
    let fab = AnimatedVisibility(
        fab_visible,
        fab,
        AnimatedVisibilityConfig {
            key: "scroll_to_top_fab".into(),
            enter: EnterTransition::scale_in(0.0).and(EnterTransition::fade_in()),
            exit: ExitTransition::scale_out(0.0).and(ExitTransition::fade_out()),
            ..Default::default()
        },
    );

    let offline_message = offline.as_ref().and_then(|state| match state {
        ConnectionState::Disconnected => Some(l10n::text("no_connection")),
        ConnectionState::Connecting => Some(l10n::text("connecting")),
        ConnectionState::Reconnecting { .. } => Some(l10n::text("reconnecting")),
        ConnectionState::Connected | ConnectionState::Syncing => None,
    });
    let offline_banner = status_banner(offline_message, BannerType::Offline);
    let progress = super::layout::screen_progress(is_loading, "rooms_loading_indicator");
    let scaffold_store = store.clone();
    let scaffold = Scaffold(
        move |padding: PaddingValues| -> View {
            let store = scaffold_store.clone();
            let body: View = if type_filter == RoomTypeFilter::SendLater {
                crate::components::scheduled::list_view(&store, &scheduled)
            } else if is_loading && rooms.is_empty() {
                shimmer_list(8)
            } else if !has_any && offline.is_some() {
                empty_state(
                    Icon(Symbols::cloud_off)
                        .size(Sp(64.0))
                        .color(th.on_surface_variant.with_alpha_f32(0.6)),
                    offline
                        .as_ref()
                        .map(|state| match state {
                            ConnectionState::Disconnected => l10n::text("no_connection"),
                            ConnectionState::Connecting => l10n::text("connecting"),
                            ConnectionState::Reconnecting { .. } => l10n::text("reconnecting"),
                            ConnectionState::Connected | ConnectionState::Syncing => {
                                l10n::text("offline")
                            }
                        })
                        .unwrap_or_else(|| l10n::text("offline")),
                    Some(l10n::text("connect_to_internet")),
                    Some({
                        let retry_store = store.clone();
                        Button(
                            Modifier::new(),
                            move || {
                                retry_store.rooms_loading.set(true);
                                let _ = retry_store.commands.send(Command::RefreshSync);
                            },
                            ButtonConfig::default(),
                            || {
                                Row(Modifier::new()
                                    .gap(theme::spacing::SM)
                                    .align_items(AlignItems::CENTER))
                                .child((
                                    Icon(Symbols::refresh).size(Sp(18.0)),
                                    Text(l10n::text("retry")),
                                ))
                            },
                        )
                    }),
                )
            } else if !has_any
                && !rooms.is_empty()
                && settings.hide_space_rooms_in_room_list
                && search.trim().is_empty()
                && !unread_only
                && type_filter == RoomTypeFilter::All
            {
                let spaces_store = store.clone();
                empty_state(
                    Icon(Symbols::workspaces)
                        .size(Sp(64.0))
                        .color(th.on_surface_variant.with_alpha_f32(0.6)),
                    l10n::text("rooms_hidden_in_spaces"),
                    Some(l10n::text("rooms_hidden_in_spaces_subtitle")),
                    store.protocol_capabilities().is_none().then(|| {
                        Button(
                            Modifier::new(),
                            move || spaces_store.push_route(Route::Spaces),
                            ButtonConfig::default(),
                            || {
                                Row(Modifier::new()
                                    .gap(theme::spacing::SM)
                                    .align_items(AlignItems::CENTER))
                                .child((
                                    Icon(Symbols::workspaces).size(Sp(18.0)),
                                    Text(l10n::text("spaces")),
                                ))
                            },
                        )
                    }),
                )
            } else if !has_any {
                let start_chat_store = store.clone();
                empty_state(
                    Icon(Symbols::meeting_room)
                        .size(Sp(64.0))
                        .color(th.on_surface_variant.with_alpha_f32(0.6)),
                    l10n::text("no_rooms_found"),
                    Some(if search.trim().is_empty() {
                        l10n::text("join_a_room")
                    } else {
                        l10n::text_with("no_rooms_match", &[search.trim()])
                    }),
                    if search.trim().is_empty() {
                        Some(Button(
                            Modifier::new(),
                            move || start_chat_store.start_chat_open.set(true),
                            ButtonConfig::default(),
                            || {
                                Row(Modifier::new()
                                    .gap(theme::spacing::SM)
                                    .align_items(AlignItems::CENTER))
                                .child((
                                    Icon(Symbols::search).size(Sp(18.0)),
                                    Text(l10n::text("discover_rooms")),
                                ))
                            },
                        ))
                    } else {
                        None
                    },
                )
            } else {
                MeasuredLazyColumn(
                    (*nodes).clone(),
                    |node: &RoomListNode| node.key(),
                    {
                        let store = store.clone();
                        let drafts = drafts.clone();
                        let selected = selected.clone();
                        move |node: RoomListNode, _index: usize| -> View {
                            render_node(store.clone(), node, &drafts, selection_mode, &selected)
                        }
                    },
                    LazyColumnConfig {
                        state: scroll.clone(),
                        modifier: crate::components::core::mouse_drag_scroll(
                            Modifier::new().fill_max_size(),
                            scroll.clone(),
                            store.settings.get().drag_to_scroll,
                            false,
                        ),
                        content_padding: PaddingValues {
                            left: Dp::ZERO,
                            right: Dp::ZERO,
                            top: theme::spacing::SM,
                            bottom: theme::spacing::SM,
                        },
                        ..Default::default()
                    },
                )
            };
            super::layout::screen_content(
                padding,
                false,
                Column(Modifier::new().fill_max_size()).child((
                    offline_banner.clone(),
                    progress.clone(),
                    Box(Modifier::new().fill_max_width().weight(1.0)).child(body),
                )),
            )
        },
        ScaffoldConfig {
            container_color: th.surface_container,
            content_color: th.on_surface,
            top_bar: Some(top_bar),
            floating_action_button: Some(fab),
            modifier: Modifier::new().fill_max_size(),
            ..Default::default()
        },
    );

    let room_actions_state = remember_with_key("room_actions_sheet", SheetState::modal);
    let decline_state = remember_with_key("decline_invite_dialog", DialogState::new);
    let leave_dialog_state = remember_with_key("leave_rooms_confirm", DialogState::new);
    let start_chat_state = remember_with_key("start_chat_sheet", || SheetState::new(Dp(150.0)));
    let create_room_state = remember_with_key("create_room_sheet", SheetState::modal);
    let account_switcher_state = remember_with_key("account_switcher_sheet", SheetState::modal);

    sync_sheet_request(
        &room_actions_state,
        store.room_actions_sheet.get().is_some(),
        || {
            store.room_actions_sheet.set(None);
        },
    );
    if store.show_leave_confirm.get() != leave_dialog_state.is_visible() {
        if store.show_leave_confirm.get() {
            leave_dialog_state.show();
        } else {
            leave_dialog_state.dismiss();
        }
    }
    sync_sheet_request(&start_chat_state, store.start_chat_open.get(), || {
        store.start_chat_open.set(false)
    });
    sync_sheet_request(&create_room_state, store.create_room_open.get(), || {
        store.create_room_open.set(false)
    });
    sync_sheet_request(
        &account_switcher_state,
        store.account_switcher_open.get(),
        || store.account_switcher_open.set(false),
    );

    let leave_confirm = {
        let confirm_store = store.clone();
        let dismiss_store = store.clone();
        confirmation_dialog(
            leave_dialog_state,
            l10n::text("leave_rooms_confirm_title"),
            l10n::text("leave_rooms_warning"),
            l10n::text("leave"),
            true,
            Rc::new(move || {
                let ids = confirm_store.selected_rooms.get();
                confirm_store.clear_room_selection();
                if !ids.is_empty() {
                    let _ = confirm_store
                        .commands
                        .send(Command::LeaveRooms { room_ids: ids });
                }
                confirm_store.show_leave_confirm.set(false);
            }),
            Rc::new(move || dismiss_store.show_leave_confirm.set(false)),
        )
    };

    ZStack(Modifier::new().fill_max_size()).child((
        scaffold,
        room_actions_sheet(store.clone(), room_actions_state),
        decline_invite_dialog(store.clone(), decline_state),
        leave_confirm,
        start_chat_sheet(store.clone(), start_chat_state),
        create_room_sheet(store.clone(), create_room_state, None),
        account_switcher_sheet(store.clone(), account_switcher_state),
    ))
}

fn render_node(
    store: Rc<Store>,
    node: RoomListNode,
    drafts: &HashMap<String, String>,
    selection_mode: bool,
    selected: &[String],
) -> View {
    let th = theme();
    match node {
        RoomListNode::Header {
            title, count, icon, ..
        } => section_header(
            title,
            Some(count),
            Some(Icon(icon).size(Sp(16.0)).color(th.primary)),
        ),
        RoomListNode::Room {
            entry,
            low_priority,
            divider,
        } => {
            let selected_room = selected.iter().any(|id| id == &entry.room_id);
            let room_id = entry.room_id.clone();
            let click_store = store.clone();
            let long_store = store.clone();
            let name = entry.name.clone();
            let on_click: Rc<dyn Fn()> = Rc::new(move || {
                if selection_mode {
                    click_store.toggle_room_selection(&room_id);
                } else {
                    click_store.open_room(&room_id, None);
                }
            });
            let on_long_click: Option<Rc<dyn Fn()>> =
                if selection_mode || store.protocol_capabilities().is_some() {
                    None
                } else {
                    let rid = entry.room_id.clone();
                    Some(Rc::new(move || {
                        long_store
                            .room_actions_sheet
                            .set(Some((name.clone(), rid.clone())));
                    }))
                };
            let draft = drafts.get(&entry.room_id).cloned();
            let row = room_list_item(
                &store,
                &entry,
                on_click,
                on_long_click,
                selection_mode,
                selected_room,
                draft,
            );
            let row = if low_priority {
                Box(Modifier::new().fill_max_width().alpha(0.6)).child(row)
            } else {
                row
            };
            if divider {
                Column(Modifier::new().fill_max_width()).child((list_item_divider(), row))
            } else {
                row
            }
        }
        RoomListNode::Invite { entry, divider } => {
            let nav = store.clone();
            let id = entry.room_id.clone();
            let row = invite_list_item(
                &store,
                &entry,
                Rc::new(move || {
                    nav.push_route(Route::JoinRoom(crate::matrix_links::RoomLink::room(
                        id.clone(),
                    )));
                }),
            );
            if divider {
                Column(Modifier::new().fill_max_width()).child((list_item_divider(), row))
            } else {
                row
            }
        }
    }
}

fn app_bar_action(icon: repose_material::Symbol, on_click: Rc<dyn Fn()>) -> View {
    repose_material::material3::IconButton(
        Icon(icon).size(Sp(24.0)),
        move || on_click(),
        repose_material::material3::IconButtonConfig::default(),
    )
}

fn menu_entry(
    symbol: repose_material::Symbol,
    label: String,
    on_click: Rc<dyn Fn()>,
) -> DropdownMenuEntry {
    DropdownMenuEntry::Item(
        DropdownMenuItem::new(label, move || on_click()).leading_icon(Icon(symbol).size(Sp(24.0))),
    )
}

fn for_each_selected(store: &Store, mut op: impl FnMut(&Store, &str)) {
    let ids = store.selected_rooms.get();
    for id in &ids {
        op(store, id);
    }
    store.clear_room_selection();
}

fn bulk_mark_read(store: &Store) {
    for_each_selected(store, |store, id| {
        let _ = store.commands.send(Command::MarkRead {
            room_id: id.to_string(),
            thread_root: None,
            send_public_receipt: store.send_receipt_setting(id),
            account: None,
        });
    });
}

fn bulk_mark_unread(store: &Store) {
    for_each_selected(store, |store, id| {
        let _ = store.commands.send(Command::MarkUnread {
            room_id: id.to_string(),
        });
    });
}

fn bulk_favourite(store: &Store, value: bool) {
    for_each_selected(store, |store, id| {
        let _ = store.commands.send(Command::SetRoomFavourite {
            room_id: id.to_string(),
            value,
        });
    });
}

fn bulk_low_priority(store: &Store, value: bool) {
    for_each_selected(store, |store, id| {
        let _ = store.commands.send(Command::SetRoomLowPriority {
            room_id: id.to_string(),
            value,
        });
    });
}

fn bulk_muted(store: &Store, muted: bool) {
    for_each_selected(store, |store, id| {
        let _ = store.commands.send(Command::SetRoomMuted {
            room_id: id.to_string(),
            muted,
        });
    });
}

fn selection_top_bar(store: Rc<Store>, selected_count: usize, selectable_ids: Vec<String>) -> View {
    let th = theme();
    let menu_state = remember_with_key("selection_more_menu", MenuState::new);

    let title = Text(l10n::text_with(
        "selected_count",
        &[&selected_count.to_string()],
    ))
    .type_style(th.typography.title_large)
    .font_weight(FontWeight::SEMI_BOLD)
    .max_lines(1)
    .overflow_ellipsize();

    let close_store = store.clone();
    let navigation_icon = repose_material::material3::IconButton(
        Icon(Symbols::close).size(Sp(24.0)),
        move || close_store.clear_room_selection(),
        repose_material::material3::IconButtonConfig::default(),
    );

    let mark_read_store = store.clone();
    let mut actions: Vec<View> = vec![repose_material::material3::IconButton(
        Icon(Symbols::done_all).size(Sp(24.0)),
        move || bulk_mark_read(&mark_read_store),
        repose_material::material3::IconButtonConfig::default(),
    )];

    let menu_store = store.clone();
    let select_all_ids = selectable_ids.clone();
    let leave_store = store.clone();
    let entries = vec![
        menu_entry(
            Symbols::mark_email_unread,
            l10n::text("mark_as_unread"),
            Rc::new({
                let s = store.clone();
                move || bulk_mark_unread(&s)
            }),
        ),
        menu_entry(
            Symbols::star,
            l10n::text("add_to_favorites"),
            Rc::new({
                let s = store.clone();
                move || bulk_favourite(&s, true)
            }),
        ),
        menu_entry(
            Symbols::star_filled,
            l10n::text("remove_from_favorites"),
            Rc::new({
                let s = store.clone();
                move || bulk_favourite(&s, false)
            }),
        ),
        menu_entry(
            Symbols::arrow_downward,
            l10n::text("low_priority"),
            Rc::new({
                let s = store.clone();
                move || bulk_low_priority(&s, true)
            }),
        ),
        menu_entry(
            Symbols::remove,
            l10n::text("remove_from_low_priority"),
            Rc::new({
                let s = store.clone();
                move || bulk_low_priority(&s, false)
            }),
        ),
        menu_entry(
            Symbols::notifications_off,
            l10n::text("mute"),
            Rc::new({
                let s = store.clone();
                move || bulk_muted(&s, true)
            }),
        ),
        menu_entry(
            Symbols::notifications,
            l10n::text("unmute"),
            Rc::new({
                let s = store.clone();
                move || bulk_muted(&s, false)
            }),
        ),
        menu_entry(
            Symbols::select_all,
            l10n::text("select_all"),
            Rc::new(move || {
                menu_store.selected_rooms.set(select_all_ids.clone());
            }),
        ),
        menu_entry(
            Symbols::logout,
            l10n::text("leave_rooms"),
            Rc::new(move || leave_store.show_leave_confirm.set(true)),
        ),
    ];
    actions.push(DropdownMenu(
        menu_state.clone(),
        Modifier::new(),
        repose_material::material3::IconButton(
            Icon(Symbols::more_vert).size(Sp(24.0)),
            {
                let menu = menu_state.clone();
                move || menu.open()
            },
            repose_material::material3::IconButtonConfig::default(),
        ),
        entries,
        DropdownMenuConfig::default(),
    ));

    TopAppBar(
        title,
        None,
        Some(navigation_icon),
        actions,
        TopAppBarConfig {
            modifier: Modifier::new().fill_max_width(),
            colors: TopAppBarColors {
                container_color: th.secondary_container,
                ..TopAppBarColors::default()
            },
            ..Default::default()
        },
    )
}

fn rooms_top_bar(
    store: Rc<Store>,
    search: String,
    unread_only: bool,
    type_filter: RoomTypeFilter,
    unread_chat_count: u64,
    unread_favourites_count: u64,
    unread_groups_count: u64,
    unread_dms_count: u64,
    spaces_unread_count: u64,
    invite_count: usize,
    scheduled_count: usize,
    show_switch_account: bool,
) -> View {
    let th = theme();
    let mut title = Text(l10n::text("rooms"))
        .type_style(th.typography.title_large)
        .font_weight(FontWeight::SEMI_BOLD)
        .max_lines(1)
        .overflow_ellipsize();
    let total_unread = if store.settings.get().show_total_unread_badge {
        store.total_unread.get()
    } else {
        0
    };
    if total_unread > 0 {
        title = Row(Modifier::new().gap(Dp(6.0)).align_items(AlignItems::CENTER))
            .child((title, unread_badge_count(total_unread)));
    }

    let protocol = store.protocol_capabilities().is_some();
    let mut actions: Vec<View> = Vec::new();

    if !protocol {
        let spaces_icon = app_bar_action(
            Symbols::workspaces,
            Rc::new({
                let s = store.clone();
                move || s.push_route(Route::Spaces)
            }),
        );
        if spaces_unread_count > 0 {
            actions.push(
                ZStack(Modifier::new().size(Dp(48.0), Dp(48.0))).child((
                    spaces_icon,
                    Box(Modifier::new().absolute().inset(
                        Some(Dp(26.0)),
                        Some(Dp(2.0)),
                        None,
                        None,
                    ))
                    .child(unread_badge_count(spaces_unread_count)),
                )),
            );
        } else {
            actions.push(spaces_icon);
        }

        actions.push(app_bar_action(
            Symbols::settings,
            Rc::new({
                let s = store.clone();
                move || s.push_route(Route::Security)
            }),
        ));
        actions.push(app_bar_action(
            Symbols::add,
            Rc::new({
                let s = store.clone();
                move || s.start_chat_open.set(true)
            }),
        ));
    }
    actions.push(app_bar_action(
        Symbols::search,
        Rc::new({
            let s = store.clone();
            move || s.open_search(None)
        }),
    ));
    if show_switch_account {
        actions.push(app_bar_action(
            Symbols::switch_account,
            Rc::new({
                let s = store.clone();
                move || s.account_switcher_open.set(true)
            }),
        ));
    }

    let app_bar = TopAppBar(
        title,
        None,
        None,
        actions,
        TopAppBarConfig {
            modifier: Modifier::new().fill_max_width(),
            colors: super::layout::screen_app_bar_colors(),
            ..Default::default()
        },
    );

    let search_field = OutlinedTextField(
        Modifier::new().fill_max_width(),
        search.clone(),
        {
            let s = store.clone();
            move |v: String| s.room_search.set(v)
        },
        OutlinedTextFieldConfig {
            placeholder: Some(l10n::text("search_rooms")),
            center_placeholder_when_empty: false,
            center_content_vertically: true,
            shape_radius: Some(th.shapes.large),
            single_line: true,
            leading_icon: Some(Icon(Symbols::search).size(Sp(24.0))),
            trailing_icon: (!search.is_empty()).then(|| {
                let clear = store.clone();
                repose_material::material3::IconButton(
                    Icon(Symbols::close).size(Sp(24.0)),
                    move || clear.room_search.set(String::new()),
                    repose_material::material3::IconButtonConfig::default(),
                )
            }),
            ..Default::default()
        },
    );

    let include_unread_only = unread_only;
    let groups_selected = type_filter == RoomTypeFilter::Groups;
    let dms_selected = type_filter == RoomTypeFilter::Dms;
    let invites_selected = type_filter == RoomTypeFilter::Invites;
    let favourites_selected = type_filter == RoomTypeFilter::Favourites;
    let set_filter = Rc::new({
        let s = store.clone();
        move |target: RoomTypeFilter| {
            let current = s.type_filter.get();
            s.type_filter.set(if current == target {
                RoomTypeFilter::All
            } else {
                target
            });
        }
    });

    let mut filters = vec![
        filter_chip(
            with_count(l10n::text("unread_only"), unread_chat_count),
            include_unread_only,
            Rc::new({
                let s = store.clone();
                move || s.unread_only.set(!s.unread_only.get())
            }),
        ),
        filter_chip(
            with_count_when(
                l10n::text("groups"),
                unread_groups_count,
                include_unread_only,
            ),
            groups_selected,
            {
                let f = set_filter.clone();
                Rc::new(move || f(RoomTypeFilter::Groups))
            },
        ),
        filter_chip(
            with_count_when(l10n::text("dms"), unread_dms_count, include_unread_only),
            dms_selected,
            {
                let f = set_filter.clone();
                Rc::new(move || f(RoomTypeFilter::Dms))
            },
        ),
        filter_chip(
            if invite_count > 0 {
                format!("{} ({})", l10n::text("invites"), invite_count)
            } else {
                l10n::text("invites")
            },
            invites_selected,
            {
                let f = set_filter.clone();
                Rc::new(move || f(RoomTypeFilter::Invites))
            },
        ),
        filter_chip(
            with_count_when(
                l10n::text("favourites"),
                unread_favourites_count,
                include_unread_only,
            ),
            favourites_selected,
            {
                let f = set_filter.clone();
                Rc::new(move || f(RoomTypeFilter::Favourites))
            },
        ),
    ];
    if scheduled_count > 0 {
        filters.push(FilterChip(
            type_filter == RoomTypeFilter::SendLater,
            move || set_filter(RoomTypeFilter::SendLater),
            Text(with_count(l10n::text("send_later"), scheduled_count as u64)),
            Some(Icon(Symbols::schedule).size(Sp(18.0))),
            None,
            Default::default(),
        ));
    }
    let scroll = HorizontalScrollArea(
        Modifier::new().fill_max_width(),
        remember_with_key(
            "rooms_filter_scroll",
            repose_core::scroll::HorizontalScrollState::new,
        ),
        Row(Modifier::new()
            .padding_values(crate::components::core::pad_hv(
                theme::spacing::LG,
                theme::spacing::XS,
            ))
            .gap(theme::spacing::SM))
        .with_children(filters),
    );

    let field =
        Box(Modifier::new()
            .fill_max_width()
            .padding_values(crate::components::core::pad_hv(
                theme::spacing::LG,
                theme::spacing::SM,
            )))
        .child(search_field);
    Column(Modifier::new().fill_max_width()).child((app_bar, field, scroll))
}
