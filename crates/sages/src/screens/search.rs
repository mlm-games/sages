use std::sync::atomic::Ordering;
use std::{cell::RefCell, rc::Rc, time::Duration};

use repose_core::prelude::*;
use repose_core::{FontWeight, Sp};
use repose_material::Icon;
use repose_material::material3::{
    CircularProgressIndicator, CircularProgressIndicatorConfig, LinearProgressIndicator,
    LinearProgressIndicatorConfig, ListItem, ListItemConfig, ModalBottomSheet, OutlinedTextField,
    OutlinedTextFieldConfig, SearchBarInputField, SearchBarInputFieldConfig, SheetState,
    TextButton,
};
use repose_ui::lazy_states::{LazyColumnConfig, LazyColumnState};
use repose_ui::*;

use sages_core::SearchHit;

use crate::components::format;
use crate::l10n;
use crate::store::{Command, Store};
use crate::symbols::Symbols;
use crate::theme;

const MIN_QUERY: usize = 2;

fn stable_u64(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut hasher);
    hasher.finish()
}

fn submit_query(store: &Rc<Store>, query: String, append_from: Option<u32>) {
    let trimmed = query.trim().to_string();
    store.search_error.set(None);
    if append_from.is_none() {
        store.search_results.set(Vec::new());
        store.search_next_offset.set(None);
    }
    let generation = store.search_generation.fetch_add(1, Ordering::SeqCst) + 1;
    if trimmed.chars().count() < MIN_QUERY {
        store.search_results.set(Vec::new());
        store.search_loading.set(false);
        store.search_next_offset.set(None);
        return;
    }
    let scoped = store.search_scoped_room.get();
    if let Some(offset) = append_from {
        let _ = store.commands.send(Command::LoadMoreSearch {
            query: trimmed,
            room_id: scoped,
            offset,
            generation,
        });
    } else {
        let _ = store.commands.send(Command::SearchMessages {
            query: trimmed,
            room_id: scoped,
            generation,
        });
    }
    store.search_loading.set(true);
}

fn result_item(store: Rc<Store>, hit: &SearchHit, _show_room: bool) -> View {
    let th = theme();
    let sender = hit.sender.trim();
    let overline = if sender.is_empty() {
        None
    } else {
        Some(
            sender
                .strip_prefix('@')
                .unwrap_or(sender)
                .split(':')
                .next()
                .unwrap_or(sender)
                .to_string(),
        )
    };
    let supporting = if hit.timestamp_ms > 0 {
        format::format_time(hit.timestamp_ms, store.settings.get().use_24_hour_time)
    } else {
        String::new()
    };
    let supporting = (!supporting.is_empty()).then_some(supporting);

    let open_store = store.clone();
    let room_id = hit.room_id.clone();
    let event_id = hit.event_id.clone();
    let on_click: Rc<dyn Fn()> = Rc::new(move || {
        open_store.focus_room_event(&room_id, Some(event_id.clone()));
    });

    Column(Modifier::new().fill_max_width()).child((
        ListItem(
            hit.body.clone(),
            supporting,
            overline,
            Some(
                Icon(Symbols::chat_bubble)
                    .size(Sp(24.0))
                    .color(th.on_surface_variant),
            ),
            None,
            Some(on_click),
            None,
            ListItemConfig::default(),
        ),
        crate::components::core::list_item_divider(),
    ))
}

fn empty_state(icon: repose_material::Symbol, title: String, subtitle: Option<String>) -> View {
    let th = theme();
    Column(
        Modifier::new()
            .fill_max_size()
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::CENTER)
            .gap(theme::spacing::SM),
    )
    .child((
        Icon(icon)
            .size(Sp(64.0))
            .color(th.on_surface_variant.with_alpha_f32(0.6)),
        Text(title)
            .size(th.typography.title_medium)
            .color(th.on_surface_variant),
        subtitle
            .map(|text| {
                Text(text)
                    .size(th.typography.body_medium)
                    .color(th.on_surface_variant)
            })
            .unwrap_or(Box(Modifier::new())),
    ))
}

pub fn room_search_sheet(store: Rc<Store>, room: &str) -> View {
    let state = remember_with_key(format!("room-search:{room}"), || {
        SheetState::new(Dp(380.0)).with_partial_expansion()
    });
    let open =
        store.room_search_open.get() && store.search_scoped_room.get().as_deref() == Some(room);
    crate::components::sheets::sync_sheet_request(&state, open, || {
        store.room_search_open.set(false);
        store.clear_search();
    });
    if !open {
        return ModalBottomSheet(
            state,
            Modifier::new(),
            Box(Modifier::new()),
            Default::default(),
        );
    }
    let query = store.search_query.get();
    let debounced = repose_core::debounce::debounced_signal_with_key(
        format!("room-search-query:{room}"),
        store.search_query.clone(),
        Duration::from_millis(300),
    )
    .get();
    let previous = remember_with_key(format!("room-search-submitted:{room}"), || {
        RefCell::new(String::new())
    });
    if debounced == query && *previous.borrow() != debounced {
        *previous.borrow_mut() = debounced.clone();
        submit_query(&store, debounced, None);
    }
    let th = theme();
    let change = store.clone();
    let submit = store.clone();
    let submit_previous = previous.clone();
    let clear = store.clone();
    let focus = remember_with_key(
        format!("room-search-focus:{room}"),
        repose_core::runtime::FocusRequester::new,
    );
    repose_core::timer::scoped_delay(Duration::from_millis(250), {
        let focus = focus.clone();
        move || focus.request_focus()
    });
    let field = OutlinedTextField(
        Modifier::new()
            .fill_max_width()
            .focus_requester(focus.as_ref().clone())
            .padding_values(crate::components::core::pad_h(Dp(16.0))),
        query.clone(),
        move |text| {
            if text.trim().chars().count() < MIN_QUERY {
                change.clear_search();
            }
            change.set_search_query(text);
        },
        OutlinedTextFieldConfig {
            placeholder: Some(l10n::text("search_in_this_room")),
            leading_icon: Some(Icon(Symbols::search)),
            shape_radius: Some(Dp(16.0)),
            trailing_icon: (!query.is_empty()).then(|| {
                crate::components::core::icon_button(Symbols::close, move || clear.clear_search())
            }),
            on_submit: Some(Rc::new(move |query| {
                *submit_previous.borrow_mut() = query.clone();
                submit_query(&submit, query, None);
            })),
            ..Default::default()
        },
    );
    let hits = store.search_results.get();
    let loading = store.search_loading.get();
    let mut body = Vec::new();
    if hits.is_empty() {
        let status = if let Some(error) = store.search_error.get() {
            Text(error).color(th.error)
        } else if loading {
            CircularProgressIndicator(None, Default::default())
        } else if query.trim().chars().count() >= MIN_QUERY && *previous.borrow() == query {
            Text(l10n::text("search_no_results_found")).color(th.on_surface_variant)
        } else {
            Text(l10n::text("search_min_chars")).color(th.on_surface_variant)
        };
        body.push(
            Box(Modifier::new()
                .fill_max_width()
                .height(Dp(200.0))
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(status),
        );
    } else {
        body.push(
            Text(l10n::text_with(
                "search_results_count",
                &[&hits.len().to_string()],
            ))
            .size(th.typography.label_medium)
            .color(th.on_surface_variant)
            .modifier(Modifier::new().padding_values(crate::components::core::pad_h(Dp(16.0)))),
        );
        for hit in hits {
            let result_store = store.clone();
            let overline = format::format_display_name(&hit.sender);
            let timestamp = (hit.timestamp_ms > 0).then(|| {
                format::format_time(hit.timestamp_ms, store.settings.get().use_24_hour_time)
            });
            body.push(ListItem(
                hit.body,
                timestamp,
                Some(overline),
                None,
                None,
                Some(Rc::new(move || {
                    result_store.room_search_open.set(false);
                    result_store.focus_room_event(&hit.room_id, Some(hit.event_id.clone()));
                })),
                None,
                ListItemConfig::default(),
            ));
        }
        if let Some(offset) = store.search_next_offset.get() {
            let next = store.clone();
            body.push(TextButton(
                Modifier::new().fill_max_width(),
                move || {
                    if !next.search_loading.get() {
                        submit_query(&next, query.clone(), Some(offset));
                    }
                },
                Default::default(),
                || Text(l10n::text("search_load_more")),
            ));
        }
    }
    let max_height = repose_core::locals::get_window_container_height() * 0.9;
    let results = repose_ui::scroll::ScrollArea(
        Modifier::new()
            .fill_max_width()
            .max_height(Dp((max_height - 128.0).max(0.0))),
        repose_ui::scroll::remember_scroll_state(state.key("results")),
        Column(Modifier::new().fill_max_width()).with_children(body),
    );
    let content = Column(
        Modifier::new()
            .fill_max_width()
            .min_height(Dp((max_height - 48.0).max(0.0)))
            .gap(Dp(8.0)),
    )
    .child((field, results));
    ModalBottomSheet(state, Modifier::new(), content, Default::default())
}

pub fn search_screen(store: Rc<Store>) -> View {
    let query = store.search_query.get();
    let results = store.search_results.get();
    let loading = store.search_loading.get();
    let error = store.search_error.get();
    let scoped = store.search_scoped_room.get();
    let show_room = scoped.is_none();
    let long_enough = query.trim().chars().count() >= MIN_QUERY;

    let back = store.clone();
    let change = store.clone();
    let submit = store.clone();

    let leading = if show_room {
        crate::components::core::icon_button(Symbols::arrow_back, move || back.pop_route())
    } else {
        Icon(Symbols::search).size(Sp(24.0))
    };
    let mut trailing = Vec::new();
    if !query.is_empty() {
        let store = store.clone();
        trailing.push(crate::components::core::icon_button(
            Symbols::close,
            move || {
                store.set_search_query(String::new());
                submit_query(&store, String::new(), None);
            },
        ));
    }
    if loading {
        trailing.push(CircularProgressIndicator(
            None,
            CircularProgressIndicatorConfig {
                modifier: Modifier::new().size(Dp(20.0), Dp(20.0)),
                ..Default::default()
            },
        ));
    }
    let bar = Box(Modifier::new()
        .fill_max_width()
        .padding_values(crate::components::core::pad_hv(Dp(16.0), Dp(8.0))))
    .child(SearchBarInputField(
        l10n::text("search_messages_placeholder"),
        query.clone(),
        Rc::new(move |value| {
            change.set_search_query(value.clone());
            submit_query(&change, value, None);
        }),
        false,
        SearchBarInputFieldConfig {
            leading_icon: Some(leading),
            trailing_icon: (!trailing.is_empty()).then(|| {
                Row(Modifier::new().align_items(AlignItems::CENTER)).with_children(trailing)
            }),
            on_search: Some(Rc::new(move |value| {
                submit.record_search(&value);
                submit_query(&submit, value, None);
            })),
            ..Default::default()
        },
    ));
    let prompt = || {
        crate::components::core::empty_state(
            Icon(Symbols::search)
                .size(Sp(64.0))
                .color(theme().on_surface_variant.with_alpha_f32(0.6)),
            l10n::text(if show_room {
                "search_all_messages"
            } else {
                "search_this_room"
            }),
            Some(l10n::text("search_min_chars")),
            None,
        )
    };

    let body: View = if !long_enough && show_room {
        let nav = store.clone();
        let mut items = vec![
            super::layout::action_row(
                l10n::text("bookmarks"),
                None,
                Symbols::bookmark,
                move || nav.push_route(crate::store::Route::Bookmarks),
            ),
            crate::components::core::list_item_divider(),
        ];
        let history = store.search_history.get();
        if !history.is_empty() {
            let clear = store.clone();
            items.push(
                Row(Modifier::new()
                    .fill_max_width()
                    .padding_values(crate::components::core::pad_hv(Dp(16.0), Dp(8.0)))
                    .align_items(AlignItems::CENTER)
                    .justify_content(JustifyContent::SPACE_BETWEEN))
                .child((
                    Text(l10n::text("recent_searches")).size(theme().typography.title_small),
                    repose_material::material3::TextButton(
                        Modifier::new(),
                        move || clear.clear_search_history(),
                        Default::default(),
                        || Text(l10n::text("clear")),
                    ),
                )),
            );
            for term in history {
                let apply = store.clone();
                let remove = store.clone();
                let copy = term.clone();
                items.push(ListItem(
                    term.clone(),
                    None,
                    None,
                    Some(Icon(Symbols::history)),
                    Some(crate::components::core::icon_button(
                        Symbols::close,
                        move || remove.remove_search_history(&copy),
                    )),
                    Some(Rc::new(move || {
                        apply.set_search_query(term.clone());
                        submit_query(&apply, term.clone(), None);
                    })),
                    None,
                    ListItemConfig::default(),
                ));
            }
            super::layout::scrolling("search:history", super::layout::rows(items))
        } else {
            items.push(Box(Modifier::new().weight(1.0).fill_max_width()).child(prompt()));
            Column(Modifier::new().fill_max_size()).with_children(items)
        }
    } else if !long_enough {
        prompt()
    } else if let Some(message) = error {
        empty_state(Symbols::error, l10n::text("search_error"), Some(message))
    } else if results.is_empty() {
        if loading {
            empty_state(Symbols::search, l10n::text("search"), None)
        } else {
            empty_state(
                Symbols::search_off,
                l10n::text("search_no_results"),
                Some(l10n::text_with("search_no_messages_for", &[query.trim()])),
            )
        }
    } else {
        let list = remember_with_key("search-results", LazyColumnState::new);
        let end = list.visible_range_signal().get().1;
        if !loading
            && end >= results.len()
            && let Some(offset) = store.search_next_offset.get()
        {
            submit_query(&store, query.clone(), Some(offset));
        }
        MeasuredLazyColumn(
            results.clone(),
            |hit: &SearchHit| stable_u64(&format!("{}_{}", hit.room_id, hit.event_id)),
            {
                let store = store.clone();
                move |hit: SearchHit, _index: usize| result_item(store.clone(), &hit, show_room)
            },
            LazyColumnConfig {
                state: list,
                modifier: Modifier::new().fill_max_size(),
                ..Default::default()
            },
        )
    };

    let title = match scoped.clone() {
        Some(room_id) => {
            let name = store
                .rooms
                .get()
                .iter()
                .find(|room| room.room_id == room_id)
                .map(|room| room.name.clone())
                .unwrap_or(room_id);
            l10n::text_with("search_in_room", &[&name])
        }
        None => l10n::text("search"),
    };

    let mut top = Vec::new();
    if scoped.is_some() {
        top.push(super::layout::toolbar(&store, title, vec![]));
    }
    top.push(bar);
    top.push(repose_ui::anim_ext::AnimatedVisibility(
        loading,
        LinearProgressIndicator(None, LinearProgressIndicatorConfig::default()),
        repose_ui::anim_ext::AnimatedVisibilityConfig::with_key("search:progress"),
    ));
    super::layout::page(super::layout::rows(top), body, None)
}
