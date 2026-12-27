use std::rc::Rc;

use repose_core::{PaddingValues, Sp, prelude::*};
use repose_material::{
    Icon,
    material3::{
        AssistChip, Checkbox, CheckboxConfig, ChipConfig, CircularWavyProgressIndicator,
        CircularWavyProgressIndicatorConfig, FilledIconButton, HorizontalDivider, IconButton,
        IconButtonColors, IconButtonConfig, ModalBottomSheet, OutlinedTextField,
        OutlinedTextFieldConfig, SheetState, Surface, SurfaceConfig, TextFieldDefaults, TopAppBar,
        TopAppBarConfig, WavyProgressIndicator, WavyProgressIndicatorConfig,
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
        composer::picker_option,
        core::{icon_button, pad_hv},
        sheets::{scroll_sheet_content, sync_sheet_request},
    },
    l10n,
    store::{AttachmentUi, Command, ForwardAttachment, Store, attachment_from_path},
    symbols::Symbols,
    theme,
};

fn add_local_attachment(
    store: &Rc<Store>,
    list: &Rc<Signal<Vec<AttachmentUi>>>,
    att: AttachmentUi,
) {
    store.request_local_thumbnail(&att);
    let mut items = list.get();
    items.push(att);
    list.set(items);
}

fn paste_clipboard_image(store: &Rc<Store>, list: &Rc<Signal<Vec<AttachmentUi>>>) {
    let Some(bytes) = crate::platform::clipboard_read_image_png() else {
        return;
    };
    if bytes.is_empty() {
        return;
    }
    let dir = crate::platform::data_dir().join("cache").join("clipboard");
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let stamp = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = dir.join(format!("paste-{stamp}.png"));
    if std::fs::write(&path, bytes).is_err() {
        return;
    }
    if let Some(attachment) = attachment_from_path(&path) {
        add_local_attachment(store, list, attachment);
    }
}

fn forward_tray(store: &Rc<Store>, list: &Rc<Signal<Vec<AttachmentUi>>>) -> View {
    let attachments = list.get();
    if attachments.is_empty() {
        return Space(Modifier::new());
    }
    let th = theme();
    let mut chips = Vec::new();
    let mut tray_height = Dp(32.0);
    for (index, att) in attachments.iter().enumerate() {
        let remove_list = list.clone();
        let remove = move || {
            let mut items = remove_list.get();
            if index < items.len() {
                items.remove(index);
                remove_list.set(items);
            }
        };
        let remove_label = Semantics::new(Role::Button).with_label(l10n::text("remove_attachment"));
        let video = att.mime.starts_with("video/");
        if !att.as_sticker && (video || att.mime.starts_with("image/")) {
            tray_height = Dp(56.0);
            let mut layers = Vec::new();
            if let Some(handle) = store.image_handle(&att.preview_key) {
                layers.push(
                    Image(Modifier::new().fill_max_size(), handle)
                        .image_fit(repose_core::ImageFit::Cover)
                        .semantics(Semantics::new(Role::Image).with_label(att.file_name.clone())),
                );
            } else if !video {
                layers.push(
                    Icon(Symbols::image)
                        .size(Sp(24.0))
                        .color(th.on_surface_variant),
                );
            }
            if video {
                layers.push(
                    Center(
                        Modifier::new()
                            .size(Dp(22.0), Dp(22.0))
                            .clip_rounded(Dp(11.0))
                            .background(th.surface.with_alpha_f32(0.75)),
                    )
                    .child(
                        Icon(Symbols::play_arrow_filled)
                            .size(Sp(14.0))
                            .color(th.on_surface),
                    ),
                );
            }
            layers.push(
                Center(
                    Modifier::new()
                        .size(Dp(20.0), Dp(20.0))
                        .offset_top(Dp(3.0))
                        .offset_right(Dp(3.0))
                        .clip_rounded(Dp(10.0))
                        .background(th.surface.with_alpha_f32(0.8))
                        .clickable()
                        .on_click(remove),
                )
                .child(Icon(Symbols::close).size(Sp(12.0)).color(th.on_surface))
                .semantics(remove_label),
            );
            chips.push(
                ZStack(
                    Modifier::new()
                        .size(Dp(56.0), Dp(56.0))
                        .flex_shrink(0.0)
                        .clip_rounded(Dp(10.0))
                        .background(th.surface_variant),
                )
                .with_children(layers),
            );
        } else {
            let mut contents = Vec::new();
            if !att.as_sticker {
                let icon = if att.mime.starts_with("audio/") {
                    Symbols::audio_file
                } else if att.mime == "application/pdf" {
                    Symbols::picture_as_pdf
                } else {
                    Symbols::attach_file
                };
                contents.push(Icon(icon).size(Sp(18.0)).color(th.on_surface_variant));
            }
            let label = if att.as_sticker {
                format!("{} {}", att.file_name, l10n::text("picker_sticker"))
            } else {
                att.file_name.clone()
            };
            contents.push(
                Box(Modifier::new().max_width(Dp(160.0))).child(
                    Text(label)
                        .type_style(th.typography.label_large)
                        .color(th.on_surface_variant)
                        .max_lines(1)
                        .overflow_ellipsize(),
                ),
            );
            contents.push(
                Center(
                    Modifier::new()
                        .size(Dp(24.0), Dp(24.0))
                        .clip_rounded(Dp(12.0))
                        .clickable()
                        .on_click(remove),
                )
                .child(
                    Icon(Symbols::close)
                        .size(Sp(18.0))
                        .color(th.on_surface_variant),
                )
                .semantics(remove_label),
            );
            chips.push(
                Row(Modifier::new()
                    .height(Dp(32.0))
                    .flex_shrink(0.0)
                    .clip_rounded(Dp(8.0))
                    .background(th.surface_container_low)
                    .padding_values(pad_hv(theme::spacing::SM, Dp::ZERO))
                    .gap(theme::spacing::SM)
                    .align_items(AlignItems::CENTER))
                .with_children(contents),
            );
        }
    }
    HorizontalScrollArea(
        Modifier::new()
            .fill_max_width()
            .height(Dp(tray_height.0 + theme::spacing::SM.0)),
        remember_with_key(
            "forward:attachments:scroll",
            repose_core::scroll::HorizontalScrollState::new,
        ),
        Row(Modifier::new()
            .padding_values(PaddingValues {
                left: theme::spacing::LG,
                right: theme::spacing::LG,
                top: theme::spacing::SM,
                bottom: Dp::ZERO,
            })
            .gap(theme::spacing::SM)
            .align_items(AlignItems::START))
        .with_children(chips),
    )
}

fn forward_attachment_sheet(
    store: Rc<Store>,
    key: &str,
    open: Rc<Signal<bool>>,
    list: Rc<Signal<Vec<AttachmentUi>>>,
) -> View {
    let th = theme();
    let state = remember_with_key(format!("forward:attach-sheet:{key}"), SheetState::modal);
    {
        let open = open.clone();
        sync_sheet_request(&state, open.get(), move || open.set(false));
    }
    let mut rows = vec![
        Text(l10n::text("picker_share"))
            .type_style(th.typography.title_medium)
            .modifier(Modifier::new().padding_values(pad_hv(Dp(16.0), Dp(8.0)))),
    ];
    if state.is_visible() && crate::platform::clipboard_has_image_png() {
        let (sheet, paste_store, paste_list) = (state.clone(), store.clone(), list.clone());
        rows.push(picker_option(
            Symbols::content_paste,
            "picker_paste",
            "picker_paste_sub",
            move || {
                sheet.dismiss();
                paste_clipboard_image(&paste_store, &paste_list);
            },
        ));
        rows.push(
            Box(Modifier::new()
                .fill_max_width()
                .padding_values(crate::components::core::pad_v(theme::spacing::SM)))
            .child(HorizontalDivider(
                repose_material::material3::DividerConfig {
                    color: th.outline_variant,
                    thickness: Dp::HAIRLINE,
                    ..Default::default()
                },
            )),
        );
    }
    let pick = |symbol,
                title: &'static str,
                detail,
                extensions: &'static [&'static str],
                as_sticker: bool| {
        let (sheet, pick_store, pick_list) = (state.clone(), store.clone(), list.clone());
        picker_option(symbol, title, detail, move || {
            sheet.dismiss();
            let (pick_store, pick_list) = (pick_store.clone(), pick_list.clone());
            crate::platform::pick_files(l10n::text(title), extensions, true, move |paths| {
                for path in paths {
                    if let Some(mut attachment) = crate::store::attachment_from_picked(&path) {
                        attachment.as_sticker = as_sticker;
                        if as_sticker
                            && path
                                .to_string_lossy()
                                .to_ascii_lowercase()
                                .ends_with(".tgs")
                        {
                            attachment.mime = "application/x-tgsticker".to_string();
                        }
                        add_local_attachment(&pick_store, &pick_list, attachment);
                    }
                }
            });
        })
    };
    const IMAGES: &[&str] = &["png", "jpeg", "jpg", "gif", "webp", "avif"];
    const STICKERS: &[&str] = &["tgs", "png", "apng", "jpg", "jpeg", "gif", "webp", "avif"];
    rows.push(pick(
        Symbols::image,
        "picker_photo",
        "picker_photo_sub",
        IMAGES,
        false,
    ));
    rows.push(pick(
        Symbols::sentiment_satisfied,
        "picker_image_sticker",
        "picker_image_sticker_sub",
        STICKERS,
        true,
    ));
    rows.push(pick(
        Symbols::video_library,
        "picker_video",
        "picker_video_sub",
        &["mp4", "webm", "mov", "mkv"],
        false,
    ));
    if cfg!(target_os = "android") {
        let (sheet, cam_store, cam_list) = (state.clone(), store.clone(), list.clone());
        rows.push(picker_option(
            Symbols::photo_camera,
            "picker_camera",
            "picker_camera_sub",
            move || {
                sheet.dismiss();
                let (cam_store, cam_list) = (cam_store.clone(), cam_list.clone());
                crate::platform::capture_photo(move |paths| {
                    for path in paths {
                        if let Some(attachment) = attachment_from_path(&path) {
                            add_local_attachment(&cam_store, &cam_list, attachment);
                        }
                    }
                });
            },
        ));
    }
    rows.push(pick(
        Symbols::description,
        "picker_file",
        "picker_file_sub",
        &[],
        false,
    ));
    let content = Column(
        Modifier::new()
            .fill_max_width()
            .padding_values(PaddingValues {
                left: Dp::ZERO,
                right: Dp::ZERO,
                top: Dp::ZERO,
                bottom: theme::spacing::XXL,
            }),
    )
    .with_children(rows);
    ModalBottomSheet(
        state.clone(),
        Modifier::new(),
        scroll_sheet_content(&state, content),
        Default::default(),
    )
}

pub fn forward_picker_screen(store: Rc<Store>, room_id: String, event_ids: Vec<String>) -> View {
    let th = theme();
    let rooms = store.rooms.get();
    let rooms_loading = store.rooms_loading.get();
    let key = format!("forward:{room_id}:{:?}", event_ids);
    let selected_ids = remember_with_key(key.clone(), || signal(Vec::<String>::new()));
    let query = remember_with_key(format!("forward:filter:{key}"), || signal(String::new()));
    let comment = remember_with_key(format!("forward:comment:{key}"), || signal(String::new()));
    let attachments = remember_with_key(format!("forward:attachments:{key}"), || {
        signal(Vec::<AttachmentUi>::new())
    });
    let attach_open = remember_with_key(format!("forward:attach-open:{key}"), || signal(false));
    let submitting = store.forward_submitting.clone();
    let is_submitting = submitting.get();
    let progress = store.forward_batch_progress.get();
    let filter = query.get().trim().to_lowercase();
    let back = store.clone();

    let bar = TopAppBar(
        Text(l10n::text("forward"))
            .type_style(th.typography.title_large)
            .font_weight(repose_core::FontWeight::SEMI_BOLD)
            .font_family(crate::theme::FONT_GOOGLE_SANS_FLEX),
        Some(
            Text(l10n::text_count(
                "forward_item_count",
                event_ids.len() as u64,
            ))
            .type_style(th.typography.body_small)
            .color(th.on_surface_variant),
        ),
        Some(IconButton(
            Icon(Symbols::arrow_back).size(Sp(24.0)),
            move || back.pop_route(),
            IconButtonConfig {
                enabled: !is_submitting,
                ..Default::default()
            },
        )),
        vec![],
        TopAppBarConfig {
            modifier: Modifier::new().fill_max_width(),
            ..Default::default()
        },
    );

    let selected: Vec<String> = selected_ids.get();
    let mut forwardable: Vec<sages_core::RoomListEntry> = rooms
        .iter()
        .filter(|room| {
            room.membership == sages_core::RoomListMembership::Joined
                && !room.is_space
                && room.room_id != room_id
        })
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
            let remove = selected_ids.clone();
            let remove_id = room.room_id.clone();
            let chip_submitting = submitting.clone();
            chips.push(AssistChip(
                move || {
                    if chip_submitting.get() {
                        return;
                    }
                    let mut ids = remove.get();
                    ids.retain(|value| value != &remove_id);
                    remove.set(ids);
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
                    remember_horizontal_scroll_state(format!("forward:selected:{key}")),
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
            let selection = selected_ids.clone();
            let rid = room.room_id.clone();
            let is_selected = selected.contains(&rid);
            let name = room.name.clone();
            let room_status = store.forward_room_statuses.get().get(&rid).cloned();
            let supporting = match &room_status {
                Some(status) => match status.stage {
                    crate::store::ForwardStage::Sending => l10n::text_with(
                        "sending_n_of_m",
                        &[
                            &status.current_message.to_string(),
                            &status.total_messages.to_string(),
                        ],
                    ),
                    crate::store::ForwardStage::Success => l10n::text("sent"),
                    crate::store::ForwardStage::PartialSuccess => l10n::text_with(
                        "sent_n_of_m",
                        &[
                            &status.successful_messages.to_string(),
                            &status.total_messages.to_string(),
                        ],
                    ),
                    crate::store::ForwardStage::Failed => status
                        .error_message
                        .clone()
                        .unwrap_or_else(|| l10n::text("failed")),
                },
                None => {
                    if room.is_dm {
                        l10n::text("direct_message")
                    } else {
                        l10n::text("room")
                    }
                }
            };
            let supporting_color = match room_status.as_ref().map(|status| status.stage) {
                Some(crate::store::ForwardStage::Failed) => th.error,
                Some(crate::store::ForwardStage::Success) => th.primary,
                Some(crate::store::ForwardStage::PartialSuccess) => th.tertiary,
                _ => th.on_surface_variant,
            };
            let trailing_icon: View = match room_status.as_ref().map(|status| status.stage) {
                Some(crate::store::ForwardStage::Sending) => CircularWavyProgressIndicator(
                    None,
                    CircularWavyProgressIndicatorConfig {
                        modifier: Modifier::new().size(Dp(22.0), Dp(22.0)),
                        ..Default::default()
                    },
                ),
                Some(crate::store::ForwardStage::Success) => Icon(Symbols::check_circle)
                    .size(Sp(24.0))
                    .color(th.primary)
                    .semantics(Semantics::new(Role::Image).with_label(l10n::text("sent"))),
                Some(crate::store::ForwardStage::PartialSuccess) => Icon(Symbols::warning)
                    .size(Sp(24.0))
                    .color(th.tertiary)
                    .semantics(
                        Semantics::new(Role::Image).with_label(l10n::text("partial_success")),
                    ),
                Some(crate::store::ForwardStage::Failed) => Icon(Symbols::error)
                    .size(Sp(24.0))
                    .color(th.error)
                    .semantics(Semantics::new(Role::Image).with_label(l10n::text("failed"))),
                _ => Box(Modifier::new()),
            };
            let row_submitting = submitting.clone();
            let toggle: Rc<dyn Fn()> = Rc::new({
                let selection = selection.clone();
                let rid = rid.clone();
                let row_submitting = row_submitting.clone();
                move || {
                    if row_submitting.get() {
                        return;
                    }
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
            let avatar_store = store.clone();
            let room_name = room.name.clone();
            let avatar_url = room.avatar_url.clone();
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
                        .clickable_ext(!row_submitting.get(), None, None, move || click()))
                    .child((
                        Checkbox(
                            is_selected,
                            move |_| checkbox_toggle(),
                            CheckboxConfig {
                                enabled: !row_submitting.get(),
                                ..Default::default()
                            },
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
                            Text(supporting.clone())
                                .type_style(th.typography.body_small)
                                .color(supporting_color),
                        )),
                        trailing_icon,
                    ))
                },
            ));
        }
        Box(Modifier::new().fill_max_width().weight(1.0)).child(ScrollArea(
            Modifier::new().fill_max_size(),
            remember_scroll_state(format!("forward:rooms:{key}")),
            Column(Modifier::new().fill_max_width().gap(Dp(2.0))).with_children(rows),
        ))
    };

    let mut search_colors = TextFieldDefaults::colors();
    search_colors.focused_container_color = th.surface_variant;
    search_colors.unfocused_container_color = th.surface_variant;
    let trailing_clear = if query.get().is_empty() {
        None
    } else {
        let clear_query = query.clone();
        Some(icon_button(Symbols::close, move || {
            clear_query.set(String::new())
        }))
    };
    let search_field = OutlinedTextField(
        Modifier::new().fill_max_width(),
        query.get(),
        {
            let query = query.clone();
            move |value| query.set(value)
        },
        OutlinedTextFieldConfig {
            placeholder: Some(l10n::text("search_rooms")),
            leading_icon: Some(Icon(Symbols::search).size(Sp(24.0))),
            trailing_icon: trailing_clear,
            single_line: true,
            shape_radius: Some(th.shapes.large),
            colors: Some(search_colors),
            enabled: !is_submitting,
            ..Default::default()
        },
    );
    let body = Column(Modifier::new().fill_max_size()).child((
        search_field,
        Space(Modifier::new().height(theme::spacing::MD)),
        list_box,
    ));

    let enabled = !is_submitting && !rooms_loading && !selected.is_empty();
    let comment_text = comment.get();
    let can_send = enabled && !event_ids.is_empty();
    let submit_store = store.clone();
    let submit_room = room_id.clone();
    let submit_events = event_ids.clone();
    let submit: Rc<dyn Fn()> = Rc::new({
        let selected_ids = selected_ids.clone();
        let comment = comment.clone();
        let attachments = attachments.clone();
        move || {
            if submitting.get() {
                return;
            }
            let targets = selected_ids.get();
            if targets.is_empty() {
                return;
            }
            if submit_events.is_empty() {
                crate::app::show_snackbar(l10n::text("no_messages_available_to_forward"));
                return;
            }
            let trimmed = comment.get().trim().to_string();
            let _ = submit_store.commands.send(Command::ForwardEvents {
                source_room_id: submit_room.clone(),
                event_ids: submit_events.clone(),
                target_room_ids: targets,
                comment: (!trimmed.is_empty()).then_some(trimmed),
                attachments: attachments
                    .get()
                    .iter()
                    .map(|att| ForwardAttachment {
                        path: att.path.clone(),
                        mime: att.mime.clone(),
                        file_name: att.file_name.clone(),
                    })
                    .collect(),
            });
            submit_store.forward_submitting.set(true);
            submit_store.forward_batch_progress.set(None);
            submit_store
                .forward_room_statuses
                .set(std::collections::HashMap::new());
        }
    });
    let send_button = FilledIconButton(
        Icon(if can_send {
            Symbols::send_filled
        } else {
            Symbols::mic
        })
        .size(Sp(24.0)),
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
    .semantics(
        Semantics::new(Role::Button).with_label(l10n::text(if can_send {
            "send"
        } else {
            "record_voice"
        })),
    );
    let attach_open_btn = attach_open.clone();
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
            move || attach_open_btn.set(true),
            IconButtonConfig::default(),
        ),
        OutlinedTextField(
            Modifier::new().weight(1.0),
            comment_text.clone(),
            {
                let comment = comment.clone();
                move |value| comment.set(value)
            },
            OutlinedTextFieldConfig {
                placeholder: Some(l10n::text("type_a_message")),
                single_line: false,
                max_lines: 5,
                center_content_vertically: true,
                shape_radius: Some(Dp(24.0)),
                colors: Some(field_colors),
                enabled: !is_submitting,
                ..Default::default()
            },
        ),
        Space(Modifier::new().width(theme::spacing::SM)),
        send_button,
    ));

    let progress_surface = progress.map_or_else(
        || Space(Modifier::new()),
        |progress| {
            let per_room = progress.total_messages.max(1);
            let total_work = (progress.total_rooms * per_room).max(1);
            let current_work =
                (progress.completed_rooms * per_room + progress.current_message).min(total_work);
            Surface(
                SurfaceConfig {
                    shadow_elevation: Dp(8.0),
                    modifier: Modifier::new().fill_max_width(),
                    ..Default::default()
                },
                move || {
                    Column(
                        Modifier::new()
                            .fill_max_width()
                            .padding(theme::spacing::MD)
                            .gap(Dp(6.0)),
                    )
                    .child((
                        Text(l10n::text_with(
                            "forwarding_room_progress",
                            &[
                                &(progress.completed_rooms + 1).to_string(),
                                &progress.total_rooms.to_string(),
                            ],
                        ))
                        .type_style(th.typography.body_medium),
                        Box(Modifier::new().fill_max_width()).child(WavyProgressIndicator(
                            Some(current_work as f32 / total_work as f32),
                            WavyProgressIndicatorConfig {
                                modifier: Modifier::new().fill_max_width(),
                                ..Default::default()
                            },
                        )),
                    ))
                },
            )
        },
    );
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
    .child((
        progress_surface,
        forward_tray(&store, &attachments),
        input_row,
    ));
    let sheet = forward_attachment_sheet(store.clone(), &key, attach_open, attachments);
    let page_view = super::layout::page(
        super::layout::rows(top),
        body,
        Some(Box(Modifier::new().fill_max_width()).child(bottom_bar)),
    );
    Box(Modifier::new().fill_max_size()).child((page_view, sheet))
}
