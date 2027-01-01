use std::rc::Rc;

use repose_core::{PaddingValues, Sp, prelude::*};
use repose_material::{
    Icon,
    material3::{
        AssistChip, Checkbox, CheckboxConfig, ChipConfig, CircularWavyProgressIndicator,
        CircularWavyProgressIndicatorConfig, FilledIconButton, IconButton, IconButtonColors,
        IconButtonConfig, OutlinedTextField, OutlinedTextFieldConfig, Surface, SurfaceConfig,
        TextFieldDefaults, TopAppBar, TopAppBarConfig,
    },
};
use repose_ui::{
    scroll::{
        HorizontalScrollArea, ScrollArea, remember_horizontal_scroll_state, remember_scroll_state,
    },
    *,
};

use crate::{
    components::{
        composer::{attachment_sheet, attachment_sheet_state, attachment_tray},
        core::{icon_button, pad_hv},
    },
    l10n,
    store::{Command, Store},
    symbols::Symbols,
    theme,
};

pub fn share_receiver_screen(store: Rc<Store>) -> View {
    let th = theme();
    let rooms = store.rooms.get();
    let rooms_loading = store.rooms_loading.get();
    let selected = store.share_selected_ids.get();
    let query = store.share_query.get();
    let text = store.share_text.get();
    let attachments = store.attachments.get();
    let filter = query.trim().to_lowercase();
    let attach_state = attachment_sheet_state("share", None);

    let bar = TopAppBar(
        Text(l10n::text("share"))
            .type_style(th.typography.title_large)
            .font_weight(repose_core::FontWeight::SEMI_BOLD)
            .font_family(crate::theme::FONT_GOOGLE_SANS_FLEX),
        None,
        Some({
            let close_store = store.clone();
            icon_button(Symbols::close, move || {
                close_store.clear_share();
                close_store.pop_route();
            })
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("close")))
        }),
        vec![],
        TopAppBarConfig {
            modifier: Modifier::new().fill_max_width(),
            ..Default::default()
        },
    );

    let mut forwardable: Vec<sages_core::RoomListEntry> = rooms
        .iter()
        .filter(|room| room.membership == sages_core::RoomListMembership::Joined && !room.is_space)
        .cloned()
        .collect();
    forwardable.sort_by(|a, b| b.last_ts.cmp(&a.last_ts));
    let filtered: Vec<&sages_core::RoomListEntry> = forwardable
        .iter()
        .filter(|room| filter.is_empty() || room.name.to_lowercase().contains(&filter))
        .collect();

    let mut top: Vec<View> = vec![bar];
    let selected_rooms: Vec<&sages_core::RoomListEntry> = forwardable
        .iter()
        .filter(|room| selected.contains(&room.room_id))
        .collect();
    if !selected_rooms.is_empty() {
        let mut chips: Vec<View> = Vec::new();
        for room in &selected_rooms {
            let selection = store.share_selected_ids.clone();
            let remove_id = room.room_id.clone();
            chips.push(AssistChip(
                move || {
                    let mut ids = selection.get();
                    ids.retain(|value| value != &remove_id);
                    selection.set(ids);
                },
                Text(room.name.clone()).single_line().overflow_ellipsize(),
                None,
                Some(Icon(Symbols::close).size(Sp(24.0))),
                ChipConfig::default(),
            ));
        }
        top.push(
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding_values(PaddingValues {
                        bottom: theme::spacing::XS,
                        ..Default::default()
                    }),
            )
            .child((
                Text(l10n::text("selected_rooms"))
                    .type_style(th.typography.label_large)
                    .modifier(Modifier::new().padding_values(PaddingValues {
                        left: theme::spacing::MD,
                        right: theme::spacing::MD,
                        top: theme::spacing::XS,
                        bottom: theme::spacing::XS,
                    })),
                HorizontalScrollArea(
                    Modifier::new().fill_max_width(),
                    remember_horizontal_scroll_state("share:selected"),
                    Row(Modifier::new().gap(Dp(8.0)).padding_values(PaddingValues {
                        left: theme::spacing::MD,
                        right: theme::spacing::MD,
                        ..Default::default()
                    }))
                    .with_children(chips),
                ),
            )),
        );
    }

    let list_box: View = if rooms_loading {
        Box(Modifier::new().fill_max_width().weight(1.0)).child(
            Center(Modifier::new().fill_max_size()).child(CircularWavyProgressIndicator(
                None,
                CircularWavyProgressIndicatorConfig::default(),
            )),
        )
    } else if filtered.is_empty() {
        let message = if filter.is_empty() {
            l10n::text("no_rooms_available")
        } else {
            l10n::text("no_rooms_found")
        };
        Box(Modifier::new().fill_max_width().weight(1.0)).child(
            Center(Modifier::new().fill_max_size()).child(
                Column(Modifier::new().align_items(AlignItems::CENTER)).child((
                    Icon(Symbols::search_off)
                        .size(Sp(48.0))
                        .color(th.on_surface_variant),
                    Space(Modifier::new().height(Dp(8.0))),
                    Text(message).color(th.on_surface_variant),
                )),
            ),
        )
    } else {
        let mut rows: Vec<View> = Vec::new();
        for room in &filtered {
            let selection = store.share_selected_ids.clone();
            let rid = room.room_id.clone();
            let is_selected = selected.contains(&rid);
            let name = room.name.clone();
            let avatar_store = store.clone();
            let room_name = room.name.clone();
            let avatar_url = room.avatar_url.clone();
            let subtitle = if room.is_dm {
                l10n::text("direct_message")
            } else {
                l10n::text("room")
            };
            let toggle: Rc<dyn Fn()> = Rc::new({
                let selection = selection.clone();
                let rid = rid.clone();
                move || {
                    let mut ids = selection.get();
                    if ids.contains(&rid) {
                        ids.retain(|value| value != &rid);
                    } else {
                        ids.push(rid.clone());
                    }
                    selection.set(ids);
                }
            });
            let checkbox_toggle = toggle.clone();
            let row_color = if is_selected {
                th.secondary_container
            } else {
                repose_core::Color::TRANSPARENT
            };
            rows.push(Surface(
                SurfaceConfig {
                    color: row_color,
                    modifier: Modifier::new().fill_max_width(),
                    ..Default::default()
                },
                move || {
                    let click = toggle.clone();
                    Row(Modifier::new()
                        .fill_max_width()
                        .padding_values(pad_hv(theme::spacing::MD, theme::spacing::SM))
                        .align_items(AlignItems::CENTER)
                        .clickable_ext(true, None, None, move || click()))
                    .child((
                        Checkbox(
                            is_selected,
                            move |_| checkbox_toggle(),
                            CheckboxConfig::default(),
                        ),
                        crate::components::avatar::avatar(
                            &avatar_store,
                            &room_name,
                            avatar_url.as_deref(),
                            Dp(40.0),
                            th.primary_container,
                            th.on_primary_container,
                        ),
                        Space(Modifier::new().width(theme::spacing::MD)),
                        Column(Modifier::new().weight(1.0)).child((
                            Text(name.clone())
                                .type_style(th.typography.body_large)
                                .font_weight(repose_core::FontWeight::MEDIUM)
                                .max_lines(1)
                                .overflow_ellipsize(),
                            Text(subtitle.clone())
                                .type_style(th.typography.body_small)
                                .color(th.on_surface_variant),
                        )),
                    ))
                },
            ));
        }
        Box(Modifier::new().fill_max_width().weight(1.0)).child(ScrollArea(
            Modifier::new().fill_max_size(),
            remember_scroll_state("share:rooms"),
            Column(Modifier::new().fill_max_width().gap(Dp(2.0))).with_children(rows),
        ))
    };

    let mut search_colors = TextFieldDefaults::colors();
    search_colors.focused_container_color = th.surface_variant;
    search_colors.unfocused_container_color = th.surface_variant;
    let trailing_clear = if query.is_empty() {
        None
    } else {
        let clear_query = store.share_query.clone();
        Some(icon_button(Symbols::close, move || {
            clear_query.set(String::new())
        }))
    };
    let search_field = OutlinedTextField(
        Modifier::new().fill_max_width(),
        query.clone(),
        {
            let share_query = store.share_query.clone();
            move |value| share_query.set(value)
        },
        OutlinedTextFieldConfig {
            placeholder: Some(l10n::text("search_rooms")),
            leading_icon: Some(Icon(Symbols::search).size(Sp(24.0))),
            trailing_icon: trailing_clear,
            single_line: true,
            shape_radius: Some(th.shapes.large),
            colors: Some(search_colors),
            ..Default::default()
        },
    );
    let body = Column(Modifier::new().fill_max_size()).child((
        search_field,
        Space(Modifier::new().height(theme::spacing::MD)),
        list_box,
    ));

    let can_send = !selected.is_empty() && (!text.trim().is_empty() || !attachments.is_empty());
    let submit_store = store.clone();
    let submit: Rc<dyn Fn()> = Rc::new(move || {
        let targets = submit_store.share_selected_ids.get();
        if targets.is_empty() {
            return;
        }
        let body = submit_store.share_text.get().trim().to_owned();
        let (body, formatted_body) = crate::components::markdown::parse_composer_markdown(&body)
            .map(|parsed| (parsed.plain_body, Some(parsed.formatted_body)))
            .unwrap_or_else(|| (body.clone(), None));
        let items = submit_store.attachments.get();
        if body.is_empty() && items.is_empty() {
            return;
        }
        for room_id in targets {
            if items.is_empty() {
                let _ = submit_store.commands.send(Command::SendMarkdownMessage {
                    room_id,
                    body: body.clone(),
                    formatted_body: formatted_body.clone(),
                });
            } else {
                let _ = submit_store.commands.send(Command::SendAttachments {
                    revision: submit_store.thread_revision.get(),
                    account: submit_store.active_account.get(),
                    room_id,
                    thread_root: None,
                    items: items.clone(),
                    caption: (!body.is_empty()).then(|| body.clone()),
                    formatted_caption: formatted_body.clone(),
                    reply_to_event_id: None,
                });
            }
        }
        submit_store.clear_share();
        submit_store.pop_route();
    });
    let send_button = FilledIconButton(
        Icon(Symbols::send_filled).size(Sp(24.0)),
        {
            let submit = submit.clone();
            move || submit()
        },
        IconButtonConfig {
            enabled: can_send,
            colors: IconButtonColors {
                container_color: th.primary,
                content_color: repose_core::Color::TRANSPARENT,
                disabled_container_color: repose_core::Color::TRANSPARENT,
                disabled_content_color: repose_core::Color::TRANSPARENT,
            },
            ..Default::default()
        },
    )
    .semantics(Semantics::new(Role::Button).with_label(l10n::text("send")));

    let attach_on_click = attach_state.clone();
    let mut field_colors = TextFieldDefaults::colors();
    field_colors.focused_container_color = th.surface;
    field_colors.unfocused_container_color = th.surface;
    field_colors.unfocused_indicator_color = th.outline.with_alpha_f32(0.5);
    let input_row = Row(Modifier::new()
        .fill_max_width()
        .padding(Dp(8.0))
        .align_items(AlignItems::CENTER))
    .child((
        IconButton(
            Icon(Symbols::attach_file).color(th.on_surface_variant),
            move || attach_on_click.show(),
            IconButtonConfig::default(),
        ),
        OutlinedTextField(
            Modifier::new().weight(1.0),
            text.clone(),
            {
                let share_text = store.share_text.clone();
                move |value| share_text.set(value)
            },
            OutlinedTextFieldConfig {
                placeholder: Some(l10n::text("type_a_message")),
                single_line: false,
                max_lines: 5,
                center_content_vertically: true,
                shape_radius: Some(Dp(24.0)),
                colors: Some(field_colors),
                ..Default::default()
            },
        ),
        Space(Modifier::new().width(theme::spacing::SM)),
        send_button,
    ));

    let insets = repose_core::locals::window_insets();
    let bottom_inset = Px(insets.bottom.max(insets.ime_bottom)).to_dp();
    let bottom_bar = Column(
        Modifier::new()
            .fill_max_width()
            .background(th.background)
            .padding_values(PaddingValues {
                bottom: bottom_inset,
                ..Default::default()
            }),
    )
    .child((attachment_tray(store.clone()), input_row));
    let page_view = super::layout::page(
        super::layout::rows(top),
        body,
        Some(Box(Modifier::new().fill_max_width()).child(bottom_bar)),
    );
    Box(Modifier::new().fill_max_size()).child((
        page_view,
        attachment_sheet(store.clone(), None, attach_state.clone()),
    ))
}
