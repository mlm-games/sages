use std::rc::Rc;

use repose_core::PaddingValues;
use repose_core::prelude::*;
use repose_core::{FontWeight, Sp};
use repose_material::Icon;
use repose_material::material3::{
    Button, ButtonConfig, IconButton, IconButtonConfig, ListItem, ListItemConfig, Scaffold,
    ScaffoldConfig, TopAppBar, TopAppBarConfig,
};
use repose_ui::*;

use crate::l10n;
use crate::store::{Command, Store};
use crate::symbols::Symbols;
use crate::theme;

pub fn forward_picker_screen(store: Rc<Store>, room_id: String, event_ids: Vec<String>) -> View {
    let th = theme();
    let rooms = store.rooms.get();
    let selected_ids = remember_with_key(format!("forward:{room_id}:{event_ids:?}"), || {
        signal(Vec::<String>::new())
    });
    let query = remember_with_key("forward:filter", || signal(String::new()));
    let filter = query.get().to_lowercase();
    let back = store.clone();
    let submit_store = store.clone();
    let submit_room = room_id.clone();
    let submit_events = event_ids.clone();

    let bar = TopAppBar(
        Text(l10n::text("forward"))
            .size(th.typography.title_large)
            .font_weight(FontWeight::SEMI_BOLD),
        Some(
            Text(l10n::text_count(
                "forward_item_count",
                event_ids.len() as u64,
            ))
            .size(th.typography.body_small)
            .color(th.on_surface_variant),
        ),
        Some(IconButton(
            Icon(Symbols::arrow_back).size(Sp(24.0)),
            move || back.pop_route(),
            IconButtonConfig::default(),
        )),
        vec![],
        TopAppBarConfig {
            modifier: Modifier::new().fill_max_width(),
            ..Default::default()
        },
    );

    let mut rows: Vec<View> = Vec::new();
    for room in rooms.iter().filter(|r| {
        !r.is_space
            && !r.is_invited
            && (r.name.to_lowercase().contains(&filter)
                || r.room_id.to_lowercase().contains(&filter))
    }) {
        let selection = selected_ids.clone();
        let rid = room.room_id.clone();
        let selected = selected_ids.get().contains(&rid);
        let name = room.name.clone();
        let on_click: Rc<dyn Fn()> = Rc::new(move || {
            let mut ids = selection.get();
            if ids.contains(&rid) {
                ids.retain(|v| v != &rid);
            } else {
                ids.push(rid.clone());
            }
            selection.set(ids);
        });
        rows.push(ListItem(
            name,
            Some(if room.is_dm {
                l10n::text("direct_message")
            } else {
                room.room_id.clone()
            }),
            None,
            Some(crate::components::avatar::avatar(
                &store,
                &room.name,
                room.avatar_url.as_deref(),
                Dp(44.0),
                th.primary_container,
                th.on_primary_container,
            )),
            Some(
                Icon(if selected {
                    Symbols::check_circle
                } else {
                    Symbols::circle
                })
                .size(Sp(22.0)),
            ),
            Some(on_click),
            None,
            ListItemConfig::default(),
        ));
    }

    let count = selected_ids.get().len();
    let submit = Button(
        Modifier::new().fill_max_width(),
        move || {
            let targets = selected_ids.get();
            if targets.is_empty() {
                return;
            }
            let _ = submit_store.commands.send(Command::ForwardEvents {
                source_room_id: submit_room.clone(),
                event_ids: submit_events.clone(),
                target_room_ids: targets,
            });
            selected_ids.set(Vec::new());
            submit_store.pop_route();
        },
        ButtonConfig {
            enabled: count > 0,
            ..Default::default()
        },
        move || {
            Text(match count {
                0 => l10n::text("select_rooms"),
                1 => l10n::text("forward_to_1_room"),
                _ => l10n::text_with("forward_to_n_rooms", &[&count.to_string()]),
            })
        },
    );

    let field = Box(Modifier::new().fill_max_width().padding(Dp(12.0)))
        .child(super::layout::field("search_rooms", &query));
    super::layout::page(
        super::layout::rows(vec![bar, field]),
        super::layout::scrolling("forward:rooms", super::layout::rows(rows)),
        Some(Box(Modifier::new().fill_max_width().padding(Dp(12.0))).child(submit)),
    )
}
