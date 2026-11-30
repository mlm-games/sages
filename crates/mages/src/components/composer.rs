use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use repose_core::prelude::*;
use repose_core::{
    Sp,
    input::{Key, KeyEventType},
};
use repose_material::Icon;
use repose_material::material3::{
    DividerConfig, FilledIconButton, HorizontalDivider, IconButton, IconButtonConfig,
    ModalBottomSheet, OutlinedTextFieldConfig, OutlinedTextFieldState, SheetState, Surface,
    SurfaceConfig, TextFieldDefaults,
};
use repose_ui::textfield::TextFieldState;
use repose_ui::*;

use crate::components::format;
use crate::l10n;
use crate::store::{AttachmentStage, Store, attachment_from_path};
use crate::symbols::Symbols;
use crate::theme;

fn action_banner(store: Rc<Store>) -> View {
    let th = theme();
    let editing = store.editing.get();
    let replying = store.reply_to.get();
    let event = match editing.clone().or(replying.clone()) {
        Some(event) => event,
        None => return Space(Modifier::new()),
    };
    let is_editing = editing.is_some();
    let container = if is_editing {
        th.tertiary_container
    } else {
        th.surface_container_low
    };
    let content = if is_editing {
        th.on_tertiary_container
    } else {
        th.on_surface_variant
    };
    let label = if is_editing {
        if event.attachment.is_some() {
            l10n::text("editing_caption")
        } else {
            l10n::text("editing")
        }
    } else {
        let name = event
            .sender_display_name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| format::format_display_name(&event.sender));
        l10n::text_with("replying_to_named", &[&name])
    };
    let cancel_store = store.clone();
    Surface(
        SurfaceConfig {
            modifier: Modifier::new().fill_max_width(),
            color: container,
            ..Default::default()
        },
        move || {
            Row(Modifier::new()
                .fill_max_width()
                .padding_values(repose_core::PaddingValues {
                    left: theme::spacing::LG,
                    right: theme::spacing::SM,
                    top: theme::spacing::SM,
                    bottom: theme::spacing::SM,
                })
                .gap(theme::spacing::SM)
                .align_items(AlignItems::CENTER))
            .child((
                Box(Modifier::new()
                    .width(Dp(3.0))
                    .height(Dp(32.0))
                    .background(if is_editing { th.tertiary } else { th.primary })
                    .clip_rounded(Dp(2.0))),
                Icon(if is_editing {
                    Symbols::edit
                } else {
                    Symbols::reply
                })
                .size(Sp(18.0))
                .color(content),
                Column(Modifier::new().weight(1.0).gap(Dp(2.0))).child((
                    Text(label.clone())
                        .size(th.typography.label_medium)
                        .color(content)
                        .single_line()
                        .overflow_ellipsize(),
                    Text(format::display_preview_compact(&event))
                        .size(th.typography.body_small)
                        .color(content.with_alpha_f32(0.75))
                        .single_line()
                        .overflow_ellipsize(),
                )),
                IconButton(
                    Icon(Symbols::close).size(Sp(18.0)).color(content),
                    move || {
                        if is_editing {
                            cancel_store.editing.set(None);
                        } else {
                            cancel_store.reply_to.set(None);
                        }
                    },
                    IconButtonConfig::default(),
                ),
            ))
        },
    )
}

fn attachment_progress(store: Rc<Store>) -> View {
    let th = theme();
    let Some(name) = store.attachment_busy.get() else {
        return Space(Modifier::new());
    };
    let progress = store.attachment_progress.get();
    let stage = match store.attachment_stage.get() {
        AttachmentStage::Preparing => "preparing",
        AttachmentStage::Uploading => "uploading",
        AttachmentStage::Sending => "sending",
    };
    Column(
        Modifier::new()
            .fill_max_width()
            .padding_values(repose_core::PaddingValues {
                left: theme::spacing::LG,
                right: theme::spacing::LG,
                top: theme::spacing::SM,
                bottom: Dp::ZERO,
            })
            .gap(Dp(4.0)),
    )
    .child((
        Row(Modifier::new().fill_max_width().gap(Dp(8.0))).child((
            Text(name)
                .size(th.typography.body_small)
                .color(th.on_surface_variant)
                .modifier(Modifier::new().weight(1.0)),
            Text(l10n::text(stage))
                .size(th.typography.label_small)
                .color(th.on_surface_variant),
        )),
        repose_material::material3::LinearProgressIndicator(Some(progress), Default::default()),
    ))
}

fn attachment_tray(store: Rc<Store>) -> View {
    let attachments = store.attachments.get();
    if attachments.is_empty() {
        return Space(Modifier::new());
    }
    let mut chips: Vec<View> = Vec::new();
    for (index, att) in attachments.iter().enumerate() {
        let remove_store = store.clone();
        chips.push(
            Box(Modifier::new().padding_values(repose_core::PaddingValues {
                left: theme::spacing::XS,
                right: Dp::ZERO,
                top: theme::spacing::XS,
                bottom: Dp::ZERO,
            }))
            .child(Surface(
                SurfaceConfig {
                    color: theme().surface_container_high,
                    shape_radius: Dp(8.0),
                    ..Default::default()
                },
                move || {
                    Row(Modifier::new()
                        .padding(theme::spacing::SM)
                        .gap(theme::spacing::XS)
                        .align_items(AlignItems::CENTER))
                    .child((
                        Icon(Symbols::attach_file)
                            .size(Sp(16.0))
                            .color(theme().on_surface_variant),
                        Text(if att.as_sticker {
                            format!("{} · {}", att.file_name, l10n::text("picker_sticker"))
                        } else {
                            att.file_name.clone()
                        })
                        .size(Sp(12.0))
                        .max_lines(1)
                        .overflow_ellipsize(),
                        IconButton(
                            Icon(Symbols::close).size(Sp(14.0)),
                            move || remove_store.remove_attachment(index),
                            IconButtonConfig::default(),
                        ),
                    ))
                },
            )),
        );
    }
    repose_ui::scroll::HorizontalScrollArea(
        Modifier::new().fill_max_width(),
        remember_with_key(
            "composer:attachments:scroll",
            repose_core::scroll::HorizontalScrollState::new,
        ),
        Row(Modifier::new()).with_children(chips),
    )
}

fn picker_option(
    symbol: repose_material::Symbol,
    title: &str,
    detail: &str,
    click: impl Fn() + 'static,
) -> View {
    let th = theme();
    let tile = Box(Modifier::new()
        .size(Dp(48.0), Dp(48.0))
        .clip_rounded(Dp(24.0))
        .background(th.primary_container)
        .align_items(AlignItems::CENTER)
        .justify_content(JustifyContent::CENTER))
    .child(Icon(symbol).size(Sp(24.0)).color(th.on_primary_container));
    Row(Modifier::new()
        .fill_max_width()
        .padding(Dp(12.0))
        .gap(Dp(16.0))
        .align_items(AlignItems::CENTER)
        .on_click(click))
    .child((
        tile,
        Column(Modifier::new().gap(Dp(2.0))).child((
            Text(l10n::text(title)).size(th.typography.body_large),
            Text(l10n::text(detail))
                .size(th.typography.body_medium)
                .color(th.on_surface_variant),
        )),
    ))
}

fn composer_suggestions(
    store: &Rc<Store>,
    room: &str,
    input: &Rc<RefCell<TextFieldState>>,
    focus: &repose_core::runtime::FocusRequester,
) -> View {
    let value = input.borrow();
    let selection = value.selection_range();
    if !selection.is_empty() {
        return Box(Modifier::new());
    }
    let prefix = &value.text[..selection.start];
    let start = prefix.rfind(char::is_whitespace).map_or(0, |index| {
        index + prefix[index..].chars().next().map_or(0, char::len_utf8)
    });
    let fragment = &prefix[start..];
    let Some((marker, query)) = fragment
        .chars()
        .next()
        .map(|marker| (marker, &fragment[marker.len_utf8()..]))
    else {
        return Box(Modifier::new());
    };
    if !matches!(marker, '@' | ':')
        || query.len() > 96
        || query
            .chars()
            .any(|ch| matches!(ch, '(' | ')' | '[' | ']' | '\\' | '<' | '>'))
    {
        return Box(Modifier::new());
    }
    let normalized = query.to_lowercase();
    let range = start..selection.start;
    drop(value);
    let insert: Rc<dyn Fn(String)> = Rc::new({
        let store = store.clone();
        let input = input.clone();
        let focus = focus.clone();
        move |suggestion| {
            let mut state = input.borrow_mut();
            if range.end > state.text.len()
                || !state.text.is_char_boundary(range.start)
                || !state.text.is_char_boundary(range.end)
            {
                return;
            }
            state.selection = range.clone();
            state.insert_text_atomic(&format!("{suggestion} "));
            store.message_text.set(state.text.clone());
            focus.request_focus();
        }
    });
    let mut rows = Vec::new();
    let th = theme();
    if marker == '@' {
        let request = remember_with_key(
            format!("composer:members:{room}"),
            crate::request::Request::<Vec<mages_core::MemberSummary>>::new,
        );
        let loaded = remember_with_key(format!("composer:members-ready:{room}"), || {
            Cell::new(false)
        });
        if !loaded.replace(true) {
            let room = room.to_owned();
            request.start(
                store,
                move |core| async move { core.list_members(room).await },
            );
        }
        if let Some(Ok(members)) = request.value() {
            for member in members
                .iter()
                .filter(|member| {
                    let id = member.user_id.trim_start_matches('@').to_lowercase();
                    id.starts_with(&normalized)
                        || member
                            .display_name
                            .as_ref()
                            .is_some_and(|name| name.to_lowercase().contains(&normalized))
                })
                .take(12)
            {
                let name = member.display_name.clone().unwrap_or_else(|| {
                    crate::components::format::format_display_name(&member.user_id)
                });
                let insert = insert.clone();
                let label = format!("@{}", name.trim_start_matches('@'))
                    .replace('\\', "\\\\")
                    .replace(']', "\\]");
                let user = member.user_id.clone();
                let markdown = format!("[{label}](https://matrix.to/#/{user})");
                rows.push(repose_material::material3::ListItem(
                    name.clone(),
                    Some(user),
                    None,
                    Some(crate::components::avatar::avatar(
                        store,
                        &name,
                        member.avatar_url.as_deref(),
                        Dp(36.0),
                        th.primary_container,
                        th.on_primary_container,
                    )),
                    None,
                    Some(Rc::new(move || insert(markdown.clone()))),
                    None,
                    Default::default(),
                ));
            }
        }
    } else {
        let request = remember_with_key(
            format!("composer:emotes:{room}"),
            crate::request::Request::<Vec<mages_core::ImagePackSummary>>::new,
        );
        let loaded =
            remember_with_key(format!("composer:emotes-ready:{room}"), || Cell::new(false));
        if !loaded.replace(true) {
            let room = room.to_owned();
            request.start(store, move |core| async move {
                core.list_image_packs(room).await
            });
        }
        if let Some(Ok(packs)) = request.value() {
            for image in packs
                .iter()
                .filter(|pack| {
                    pack.usage.is_empty() || pack.usage.iter().any(|usage| usage == "emoticon")
                })
                .flat_map(|pack| &pack.images)
                .filter(|image| image.shortcode.to_lowercase().starts_with(&normalized))
                .take(16)
            {
                let source = image.thumbnail_mxc_uri.as_deref().unwrap_or(&image.mxc_url);
                let handle = store.image_handle(&format!("{source}@64"));
                store.request_image(source, 64);
                let preview = handle.map(|handle| {
                    Image(Modifier::new().size(Dp(32.0), Dp(32.0)), handle)
                        .image_fit(repose_core::ImageFit::Contain)
                });
                let insert = insert.clone();
                let label = format!(":{}:", image.shortcode);
                let markdown = format!("![{label}]({})", image.mxc_url);
                rows.push(repose_material::material3::ListItem(
                    label,
                    None,
                    None,
                    preview,
                    None,
                    Some(Rc::new(move || insert(markdown.clone()))),
                    None,
                    Default::default(),
                ));
            }
        }
        for emoji in super::emoji_picker::search(&normalized, 12) {
            let insert = insert.clone();
            rows.push(repose_material::material3::ListItem(
                emoji.name.to_owned(),
                None,
                None,
                Some(Text(emoji.glyph).size(Sp(22.0))),
                None,
                Some(Rc::new(move || insert(emoji.glyph.to_owned()))),
                None,
                Default::default(),
            ));
        }
    }
    if rows.is_empty() {
        Box(Modifier::new())
    } else {
        repose_ui::scroll::ScrollArea(
            Modifier::new().fill_max_width().max_height(Dp(180.0)),
            repose_ui::scroll::remember_scroll_state(format!(
                "composer:suggestions:{room}:{marker}"
            )),
            Column(
                Modifier::new()
                    .fill_max_width()
                    .background(th.surface_container_high),
            )
            .with_children(rows),
        )
    }
}

pub fn attachment_sheet_state(room_id: &str, thread_root: Option<&str>) -> Rc<SheetState> {
    remember_with_key(
        format!("composer:attachments:{room_id}:{}", thread_root.unwrap_or_default()),
        || SheetState::new(Dp(180.0)).with_partial_expansion(),
    )
}

pub fn attachment_sheet(
    store: Rc<Store>,
    thread_root: Option<String>,
    attach_state: Rc<SheetState>,
) -> View {
    let th = theme();
    let mut attachment_actions = vec![
        Text(l10n::text("picker_share"))
            .size(th.typography.title_medium)
            .modifier(Modifier::new().padding_values(super::core::pad_hv(Dp(16.0), Dp(8.0)))),
    ];
    let attachment_option =
        |symbol, title: &'static str, detail, extensions: &'static [&'static str], as_sticker| {
            let (store, sheet) = (store.clone(), attach_state.clone());
            picker_option(symbol, title, detail, move || {
                sheet.dismiss();
                let mut dialog = rfd::FileDialog::new();
                if !extensions.is_empty() {
                    dialog = dialog.add_filter(l10n::text(title), extensions);
                }
                if let Some(paths) = dialog.pick_files() {
                    for path in paths {
                        if let Some(mut attachment) = attachment_from_path(&path) {
                            attachment.as_sticker = as_sticker;
                            store.add_attachment(attachment);
                        }
                    }
                }
            })
        };
    const IMAGES: &[&str] = &["png", "jpeg", "jpg", "gif", "webp", "avif"];
    attachment_actions.push(attachment_option(
        Symbols::image,
        "picker_photo",
        "picker_photo_sub",
        IMAGES,
        false,
    ));
    attachment_actions.push(picker_option(
        Symbols::collections_bookmark,
        "picker_stickers",
        "picker_sticker_pack_sub",
        {
            let (store, sheet) = (store.clone(), attach_state.clone());
            move || {
                sheet.dismiss();
                store.sticker_picker_open.set(true);
            }
        },
    ));
    attachment_actions.push(attachment_option(
        Symbols::sentiment_satisfied,
        "picker_image_sticker",
        "picker_sticker_sub",
        IMAGES,
        true,
    ));
    attachment_actions.push(attachment_option(
        Symbols::video_library,
        "picker_video",
        "picker_video_sub",
        &["mp4", "webm", "mov", "mkv"],
        false,
    ));
    attachment_actions.push(attachment_option(
        Symbols::description,
        "file",
        "picker_document_sub",
        &[],
        false,
    ));
    if thread_root.is_none() {
        let (store, sheet) = (store.clone(), attach_state.clone());
        attachment_actions.push(
            Box(Modifier::new()
                .fill_max_width()
                .padding_values(super::core::pad_v(theme::spacing::SM)))
            .child(HorizontalDivider(DividerConfig {
                color: th.outline_variant,
                thickness: Dp::HAIRLINE,
                ..Default::default()
            })),
        );
        attachment_actions.push(
            Text(l10n::text("picker_interactive"))
                .size(th.typography.label_medium)
                .color(th.on_surface_variant)
                .modifier(Modifier::new().padding_values(super::core::pad_hv(Dp(16.0), Dp(8.0)))),
        );
        attachment_actions.push(picker_option(
            Symbols::bar_chart,
            "picker_poll",
            "picker_poll_sub",
            move || {
                sheet.dismiss();
                store.poll_editor.set(Some(super::poll::PollEditor::Create));
            },
        ));
    }
    let sheet_content = Column(
        Modifier::new()
            .fill_max_width()
            .padding_values(super::core::pad_v(Dp(32.0))),
    )
    .with_children(attachment_actions);
ModalBottomSheet(
        attach_state.clone(),
        Modifier::new(),
        super::sheets::scroll_sheet_content(&attach_state, sheet_content),
        Default::default(),
    )
}

pub fn composer(store: Rc<Store>, room_id: String, thread_root: Option<String>) -> View {
    let th = theme();
    if let Some(permissions) = store.chat_permissions.get()
        && permissions.send_message.presentation != mages_core::ActionPresentation::Enabled
    {
        return Box(Modifier::new()
            .fill_max_width()
            .background(th.surface_container_low)
            .padding(Dp(16.0)))
        .child(
            Text(
                permissions
                    .send_message
                    .reason
                    .unwrap_or_else(|| l10n::text("send_failed")),
            )
            .color(th.on_surface_variant),
        );
    }
    let text = store.message_text.get();
    let upload_busy = store.attachment_busy.get();
    let recorder = super::voice_recorder::remember_recorder(&room_id, thread_root.as_deref());
    if let Some(view) = recorder.bar(&store) {
        return view;
    }
    let preview = recorder.preview(&store, &room_id, thread_root.as_deref());
    let can_record = text.trim().is_empty()
        && store.attachments.get().is_empty()
        && store.editing.get().is_none()
        && upload_busy.is_none();

    let input = remember_with_key(format!("composer:input:{room_id}:{thread_root:?}"), || {
        RefCell::new(TextFieldState::new())
    });
    if input.borrow().text != text {
        let mut state = input.borrow_mut();
        state.text = text.clone();
        state.selection = text.len()..text.len();
        state.composition = None;
    }
    let focus = remember_with_key(
        format!("composer:focus:{room_id}:{thread_root:?}"),
        repose_core::runtime::FocusRequester::new,
    );
    let focused = remember_with_key(
        format!("composer:focused:{room_id}:{thread_root:?}"),
        || Cell::new(false),
    );
    let suggestions = composer_suggestions(&store, &room_id, &input, &focus);

    let text_store = store.clone();
    let attachments = store.attachments.get();
    let editing_caption = store
        .editing
        .get()
        .is_some_and(|event| event.attachment.is_some());
    let can_send = upload_busy.is_none()
        && (!text.trim().is_empty() || !attachments.is_empty() || editing_caption);
    let settings = store.settings.get();
    let enter_sends = settings.enter_sends_message;
    let edit_latest = settings.edit_latest_with_up_arrow
        && text.is_empty()
        && attachments.is_empty()
        && store.editing.get().is_none();
    let edit_store = store.clone();
    let edit_in_thread = thread_root.is_some();
    let last_typing = remember_with_key(format!("composer:typing:{room_id}"), || {
        Cell::new(None::<Instant>)
    });
    let send_typing = {
        let (store, room) = (store.clone(), room_id.clone());
        move |typing: bool| {
            let prior = last_typing.get();
            if typing
                && (!store.send_typing_setting(&room)
                    || prior.is_some_and(|last| last.elapsed() < Duration::from_secs(3)))
            {
                return;
            }
            if !typing && prior.is_none() {
                return;
            }
            last_typing.set(typing.then(Instant::now));
            let _ = store.commands.send(crate::store::Command::SetTyping {
                room_id: room.clone(),
                typing,
            });
        }
    };
    let attach_state = attachment_sheet_state(&room_id, thread_root.as_deref());
    let attach = IconButton(
        Icon(Symbols::attach_file)
            .size(Sp(22.0))
            .color(th.on_surface_variant),
        move || attach_state.show(),
        IconButtonConfig::default(),
    );
    let submit: Rc<dyn Fn()> = Rc::new({
        let (store, room, thread) = (store.clone(), room_id.clone(), thread_root.clone());
        let send_typing = send_typing.clone();
        move || {
            if !can_send {
                return;
            }
            send_typing(false);
            match &thread {
                Some(root) => store.send_thread_composer(&room, root),
                None => store.send_composer(&room),
            }
        }
    });
    let send = {
        let submit = submit.clone();
        FilledIconButton(
            Icon(Symbols::send).size(Sp(24.0)),
            move || submit(),
            IconButtonConfig {
                enabled: can_send,
                ..Default::default()
            },
        )
    };
    let shortcut = move |event: repose_core::input::KeyEvent| {
        if event.event_type != KeyEventType::Down {
            return false;
        }
        if edit_latest && event.key == Key::ArrowUp {
            let messages = if edit_in_thread {
                edit_store.thread_snapshot()
            } else {
                edit_store.messages.get()
            };
            let me = edit_store.active_user_id();
            if let Some(candidate) = messages.into_iter().rev().find(|message| {
                me.as_deref() == Some(message.sender.as_str())
                    && !message.is_redacted
                    && !message.event_id.is_empty()
                    && message.utd.is_none()
                    && message.poll_data.is_none()
                    && message.sticker.is_none()
                    && message.event_type == mages_core::EventType::Message
            }) {
                edit_store.reply_to.set(None);
                edit_store
                    .message_text
                    .set(if candidate.attachment.is_some() {
                        format::media_caption(&candidate).unwrap_or_default()
                    } else {
                        candidate.body.clone()
                    });
                edit_store.editing.set(Some(candidate));
                return true;
            }
        }
        let enter = matches!(event.key, Key::Enter | Key::NumpadEnter);
        if !enter {
            return false;
        }
        let modified =
            event.is_shift_pressed() || event.is_ctrl_pressed() || event.is_meta_pressed();
        if enter_sends {
            if modified {
                return false;
            }
        } else if !modified {
            return false;
        }
        submit();
        true
    };
    let placeholder = if upload_busy.is_some() {
        "uploading"
    } else if store.offline_banner.get().is_some() {
        "offline_messages_queued"
    } else if store.editing.get().is_some() {
        "edit_message"
    } else if store.reply_to.get().is_some() {
        "type_reply"
    } else {
        "type_a_message"
    };
    let mut colors = TextFieldDefaults::colors();
    colors.focused_container_color = th.surface;
    colors.unfocused_container_color = th.surface;
    colors.unfocused_indicator_color = th.outline.with_alpha_f32(0.5);
    let lines = if focused.get() {
        settings.composer_max_lines
    } else {
        settings.composer_max_lines_unfocused
    };
    let field = OutlinedTextFieldState(
        Modifier::new()
            .max_height(Dp((32.0 + lines.max(1) as f32 * 24.0).max(56.0)))
            .focus_requester(focus.as_ref().clone())
            .weight(1.0)
            .min_width(Dp::ZERO)
            .on_preview_key_event(shortcut),
        input,
        move |value| {
            send_typing(!value.trim().is_empty());
            text_store.message_text.set(value);
        },
        OutlinedTextFieldConfig {
            placeholder: Some(l10n::text(placeholder)),
            single_line: false,
            shape_radius: Some(Dp(24.0)),
            focus_tracker: Some(focused),
            colors: Some(colors),
            ..Default::default()
        },
    );
    let composer = Column(
        Modifier::new()
            .fill_max_width()
            .background(th.surface_container_low),
    )
    .child((
        action_banner(store.clone()),
        attachment_progress(store.clone()),
        attachment_tray(store.clone()),
        suggestions,
        Row(Modifier::new()
            .fill_max_width()
            .padding(Dp(8.0))
            .gap(Dp(8.0))
            .align_items(AlignItems::CENTER))
        .child((
            attach,
            field,
            if can_record {
                recorder.mic_button()
            } else {
                send
            },
        )),
    ));
    if let Some(preview) = preview {
        Box(Modifier::new().fill_max_width()).child((composer, preview))
    } else {
        composer
    }
}
