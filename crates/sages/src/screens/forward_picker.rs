use std::rc::Rc;

use repose_core::{FontWeight, PaddingValues, Sp, prelude::*};
use repose_material::{
    Icon,
    material3::{
        AssistChip, Button, ButtonConfig, Checkbox, CheckboxConfig, ChipConfig,
        CircularWavyProgressIndicator, CircularWavyProgressIndicatorConfig, IconButton,
        IconButtonConfig, OutlinedTextField, OutlinedTextFieldConfig, Surface, SurfaceConfig,
        TextFieldDefaults, TopAppBar, TopAppBarConfig,
    },
};
use repose_ui::{scroll::HorizontalScrollArea, scroll::remember_horizontal_scroll_state, *};

use crate::{
    components::core::pad_hv,
    l10n,
    store::{Command, Store},
    symbols::Symbols,
    theme,
};

pub fn forward_picker_screen(store: Rc<Store>, room_id: String, event_ids: Vec<String>) -> View {
    let th = theme();
    let rooms = store.rooms.get();
    let selected_ids = remember_with_key(format!("forward:{room_id}:{event_ids:?}"), || {
        signal(Vec::<String>::new())
    });
    let submitting = remember_with_key("forward:submitting", || signal(false));
    let progress = store.forward_progress.get();
    let is_submitting = submitting.get();
    if is_submitting
        && !selected_ids
            .get()
            .iter()
            .any(|id| progress.get(id).is_some_and(|entry| entry.stage == 1))
    {
        submitting.set(false);
    }
    let query = remember_with_key("forward:filter", || signal(String::new()));
    let filter = query.get().trim().to_lowercase();
    let back = store.clone();
    let submit_store = store.clone();
    let submit_room = room_id.clone();
    let submit_events = event_ids.clone();

    let bar = TopAppBar(
        Text(l10n::text("forward"))
            .size(th.typography.title_large)
            .font_weight(repose_core::FontWeight::SEMI_BOLD)
            .font_family(crate::theme::FONT_GOOGLE_SANS_FLEX),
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

    let selected: Vec<String> = selected_ids.get();
    let mut top: Vec<View> = vec![bar];
    if !selected.is_empty() {
        let mut chips: Vec<View> = Vec::new();
        for rid in &selected {
            let name = rooms
                .iter()
                .find(|room| &room.room_id == rid)
                .map(|room| room.name.clone())
                .unwrap_or_else(|| rid.clone());
            let remove = selected_ids.clone();
            let remove_id = rid.clone();
            chips.push(AssistChip(
                move || {
                    let mut ids = remove.get();
                    ids.retain(|value| value != &remove_id);
                    remove.set(ids);
                },
                Text(name).single_line(),
                None,
                Some(Icon(Symbols::close).size(Sp(18.0))),
                ChipConfig::default(),
            ));
        }
        top.push(
            Column(Modifier::new().fill_max_width()).child((
                Text(l10n::text("selected_rooms"))
                    .size(th.typography.label_large)
                    .modifier(Modifier::new().padding_values(PaddingValues {
                        left: Dp(16.0),
                        right: Dp(16.0),
                        top: Dp(4.0),
                        bottom: Dp(4.0),
                    })),
                HorizontalScrollArea(
                    Modifier::new().fill_max_width(),
                    remember_horizontal_scroll_state("forward:selected"),
                    Row(Modifier::new()
                        .gap(Dp(8.0))
                        .padding_values(pad_hv(Dp(16.0), Dp(4.0))))
                    .with_children(chips),
                ),
            )),
        );
    }
    top.push(
        Box(Modifier::new().fill_max_width().padding(Dp(12.0))).child({
            let mut colors = TextFieldDefaults::colors();
            colors.unfocused_container_color = th.surface_container_high;
            colors.focused_container_color = th.surface_container_high;
            OutlinedTextField(
                Modifier::new().fill_max_width(),
                query.get(),
                {
                    let query = query.clone();
                    move |value| query.set(value)
                },
                OutlinedTextFieldConfig {
                    label: Some(l10n::text("search_rooms")),
                    single_line: true,
                    colors: Some(colors),
                    ..Default::default()
                },
            )
        }),
    );

    let filtered: Vec<_> = rooms
        .iter()
        .filter(|room| {
            !room.is_space
                && !room.is_invited
                && (room.name.to_lowercase().contains(&filter)
                    || room.room_id.to_lowercase().contains(&filter))
        })
        .collect();
    let mut rows: Vec<View> = Vec::new();
    if filtered.is_empty() {
        let message = if !filter.is_empty() {
            l10n::text("no_rooms_found")
        } else {
            l10n::text("no_rooms_available")
        };
        rows.push(
            Box(Modifier::new().fill_max_width().weight(1.0)).child(
                Column(
                    Modifier::new()
                        .fill_max_size()
                        .align_items(AlignItems::CENTER)
                        .justify_content(JustifyContent::CENTER)
                        .gap(Dp(8.0)),
                )
                .child((
                    Icon(Symbols::search_off)
                        .size(Sp(48.0))
                        .color(th.on_surface_variant),
                    Text(message).color(th.on_surface_variant),
                )),
            ),
        );
    }
    for room in filtered {
        let selection = selected_ids.clone();
        let rid = room.room_id.clone();
        let is_selected = selected.contains(&rid);
        let name = room.name.clone();
        let status = progress.get(&rid).copied();
        let (supporting, supporting_color) = match status {
            Some(entry) if entry.stage == 1 => (
                Some(crate::l10n::text_with(
                    "sending_n_of_m",
                    &[&entry.current.to_string(), &entry.total.to_string()],
                )),
                th.on_surface_variant,
            ),
            Some(entry) if entry.stage == 2 => (Some(crate::l10n::text("sent")), th.primary),
            Some(entry) if entry.stage == 3 => (
                Some(crate::l10n::text_with(
                    "sent_n_of_m",
                    &[&entry.successful.to_string(), &entry.total.to_string()],
                )),
                th.tertiary,
            ),
            Some(_) => (
                Some(crate::l10n::text("some_messages_could_not_be_forwarded")),
                th.error,
            ),
            None if room.is_dm => (
                Some(crate::l10n::text("direct_message")),
                th.on_surface_variant,
            ),
            None => (None, th.on_surface_variant),
        };
        let trailing: View = match status {
            Some(entry) if entry.stage == 1 => CircularWavyProgressIndicator(
                None,
                CircularWavyProgressIndicatorConfig {
                    size: Dp(22.0),
                    ..Default::default()
                },
            ),
            Some(entry) if entry.stage == 2 => {
                Icon(Symbols::check_circle).size(Sp(24.0)).color(th.primary)
            }
            Some(entry) if entry.stage == 3 => {
                Icon(Symbols::warning).size(Sp(24.0)).color(th.tertiary)
            }
            Some(_) => Icon(Symbols::error).size(Sp(24.0)).color(th.error),
            None => Box(Modifier::new()),
        };
        let on_click: Rc<dyn Fn()> = Rc::new(move || {
            let mut ids = selection.get();
            if ids.contains(&rid) {
                ids.retain(|value| value != &rid);
            } else {
                ids.push(rid.clone());
            }
            selection.set(ids);
        });
        let checkbox_click = on_click.clone();
        let avatar_store = store.clone();
        let room_name = room.name.clone();
        let avatar_url = room.avatar_url.clone();
        rows.push(Surface(
            SurfaceConfig {
                color: if is_selected {
                    th.secondary_container
                } else {
                    th.surface
                },
                modifier: Modifier::new().fill_max_width(),
                ..Default::default()
            },
            move || {
                let click = checkbox_click.clone();
                Row(Modifier::new()
                    .fill_max_width()
                    .padding_values(pad_hv(Dp(16.0), Dp(8.0)))
                    .gap(Dp(12.0))
                    .align_items(AlignItems::CENTER))
                .child((
                    Checkbox(
                        is_selected,
                        move |_| click(),
                        CheckboxConfig {
                            enabled: !is_submitting,
                            ..Default::default()
                        },
                    ),
                    crate::components::avatar::avatar(
                        &avatar_store,
                        &room_name,
                        avatar_url.as_deref(),
                        Dp(48.0),
                        th.primary_container,
                        th.on_primary_container,
                    ),
                    Column(Modifier::new().weight(1.0)).child({
                        let mut lines = vec![
                            Text(name.clone())
                                .size(th.typography.body_large)
                                .font_weight(FontWeight::MEDIUM)
                                .single_line()
                                .overflow_ellipsize(),
                        ];
                        if let Some(supporting) = supporting {
                            lines.push(
                                Text(supporting)
                                    .size(th.typography.body_small)
                                    .color(supporting_color),
                            );
                        }
                        lines
                    }),
                    trailing,
                ))
            },
        ));
    }

    let count = selected.len();
    let submit_retry = store.clone();
    let submit = Button(
        Modifier::new().fill_max_width(),
        move || {
            let targets = selected_ids.get();
            if targets.is_empty() || submitting.get() {
                return;
            }
            submitting.set(true);
            let _ = submit_retry.commands.send(Command::ForwardEvents {
                source_room_id: submit_room.clone(),
                event_ids: submit_events.clone(),
                target_room_ids: targets,
            });
        },
        ButtonConfig {
            enabled: count > 0 && !is_submitting,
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
    let action_bar = Surface(
        SurfaceConfig {
            color: th.surface,
            shadow_elevation: Dp(8.0),
            modifier: Modifier::new().fill_max_width(),
            ..Default::default()
        },
        move || Column(Modifier::new().fill_max_width().padding(Dp(16.0))).child(submit),
    );

    super::layout::page(
        super::layout::rows(top),
        super::layout::scrolling(
            "forward:rooms",
            Column(Modifier::new().fill_max_width()).with_children(rows),
        ),
        Some(Box(Modifier::new().fill_max_width()).child(action_bar)),
    )
}
