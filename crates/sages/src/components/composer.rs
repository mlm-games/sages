use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use web_time::Duration;

use repose_core::prelude::*;
use repose_core::{
    Sp,
    input::{Key, KeyEventType},
};
use repose_material::Icon;
use repose_material::material3::{
    Card, CardConfig, DividerConfig, FilledIconButton, HorizontalDivider, IconButton,
    IconButtonConfig, ListItem, ListItemConfig, LoadingIndicator, LoadingIndicatorConfig,
    ModalBottomSheet, OutlinedTextFieldConfig, OutlinedTextFieldState, SheetState, Surface,
    SurfaceConfig, TextFieldDefaults, WavyProgressIndicator, WavyProgressIndicatorConfig,
};
use repose_ui::anim_ext::{AnimatedVisibility, AnimatedVisibilityConfig};
use repose_ui::textfield::TextFieldState;
use repose_ui::*;

use crate::components::format;
use crate::l10n;
use crate::store::{AttachmentStage, Store, attachment_from_path};
use crate::symbols::Symbols;
use crate::theme;

fn action_banner(store: Rc<Store>) -> View {
    let th = theme();
    if let Some(entry) = store.scheduled_edit.get() {
        let cancel = store.clone();
        return Row(Modifier::new()
            .fill_max_width()
            .background(th.tertiary_container)
            .align_items(AlignItems::CENTER)
            .gap(theme::spacing::SM)
            .padding_values(super::core::pad_hv(theme::spacing::LG, Dp::ZERO)))
        .child((
            Icon(Symbols::schedule)
                .size(Sp(18.0))
                .color(th.on_tertiary_container),
            Box(Modifier::new().weight(1.0)).child(
                Text(l10n::text("editing"))
                    .type_style(th.typography.label_medium)
                    .color(th.on_tertiary_container),
            ),
            IconButton(
                Icon(Symbols::close),
                move || super::scheduled::discard(&cancel, &entry),
                Default::default(),
            )
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("cancel_edit"))),
        ));
    }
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
            .unwrap_or_else(|| event.sender.clone());
        l10n::text_with("replying_to_named", &[&name])
    };
    let cancel_store = store.clone();
    let preview_chip = event.reply_preview.as_ref().and_then(|preview| {
        let visual = if preview.kind != sages_core::ReplyPreviewKind::Text {
            crate::components::message_bubble::reply_preview_visual(&store, &event.room_id, preview)
        } else {
            None
        };
        let text = preview.text.clone().filter(|text| !text.trim().is_empty());
        if visual.is_none() && text.is_none() {
            return None;
        }
        let mut row: Vec<View> = Vec::new();
        if let Some(visual) = visual {
            row.push(visual);
            row.push(Space(Modifier::new().width(Dp(8.0))));
        }
        if let Some(text) = text {
            row.push(
                Column(Modifier::new().weight_with_fill(1.0, false)).child(
                    Text(text)
                        .type_style(th.typography.body_small)
                        .color(th.on_surface_variant)
                        .max_lines(1)
                        .overflow_ellipsize(),
                ),
            );
        }
        Some(
            Box(Modifier::new()
                .background(th.surface.with_alpha_f32(0.5))
                .clip_rounded(Dp(8.0))
                .padding(Dp(8.0)))
            .child(Row(Modifier::new().align_items(AlignItems::CENTER)).with_children(row)),
        )
    });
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
                    right: theme::spacing::LG,
                    top: theme::spacing::SM,
                    bottom: theme::spacing::SM,
                })
                .align_items(AlignItems::CENTER))
            .child((
                Box(Modifier::new()
                    .width(Dp(3.0))
                    .height(Dp(32.0))
                    .background(if is_editing { th.tertiary } else { th.primary })
                    .clip_rounded(Dp(2.0))),
                Space(Modifier::new().width(theme::spacing::MD)),
                Icon(if is_editing {
                    Symbols::edit
                } else {
                    Symbols::reply
                })
                .size(Sp(18.0))
                .color(if is_editing {
                    th.on_tertiary_container
                } else {
                    th.on_surface_variant
                }),
                Space(Modifier::new().width(theme::spacing::SM)),
                Column(Modifier::new().weight(1.0)).with_children({
                    let mut children: Vec<View> = vec![
                        Text(label.clone())
                            .type_style(th.typography.label_medium)
                            .color(content)
                            .single_line()
                            .overflow_ellipsize(),
                    ];
                    if let Some(chip) = preview_chip.clone() {
                        children.push(chip);
                    }
                    children
                }),
                IconButton(
                    Icon(Symbols::close)
                        .size(Sp(18.0))
                        .color(th.on_surface_variant),
                    move || {
                        if is_editing {
                            cancel_store.cancel_message_edit();
                        } else {
                            cancel_store.reply_to.set(None);
                        }
                    },
                    IconButtonConfig {
                        container_size: Some(repose_core::DpSize::new(Dp(32.0), Dp(32.0))),
                        ..Default::default()
                    },
                )
                .semantics(Semantics::new(Role::Button).with_label(l10n::text(
                    if is_editing {
                        "cancel_edit"
                    } else {
                        "cancel_reply"
                    },
                ))),
            ))
        },
    )
}

fn attachment_progress(store: Rc<Store>) -> View {
    let th = theme();
    let Some(busy_name) = store.attachment_busy.get() else {
        return Space(Modifier::new());
    };
    let name = if busy_name.is_empty() {
        l10n::text("uploading")
    } else {
        busy_name
    };
    let progress = store.attachment_progress.get().clamp(0.0, 1.0);
    let animated = repose_ui::anim::animate_f32_from(
        "attachment-progress",
        0.0,
        progress,
        repose_core::AnimationSpec::tween(
            Duration::from_millis(450),
            repose_core::Easing::FastOutSlowIn,
        ),
    );
    let stage = store.attachment_stage.get();
    let secondary = match stage {
        AttachmentStage::Preparing => l10n::text("preparing_upload"),
        AttachmentStage::Uploading => format!("{}%", (animated * 100.0) as i32),
        AttachmentStage::Sending => l10n::text("sending"),
    };
    let indicator_value = (stage != AttachmentStage::Preparing).then_some(animated);
    let cancel_txn = store.attachment_txn.get();
    let cancel_store = store.clone();
    let cancel = IconButton(
        Icon(Symbols::close).size(Sp(24.0)),
        move || {
            cancel_store.attachment_busy.set(None);
            cancel_store.attachment_txn.set(None);
            cancel_store.attachment_progress.set(0.0);
            cancel_store.attachments.set(Vec::new());
            if let Some((room_id, txn_id)) = &cancel_txn {
                let _ = cancel_store
                    .commands
                    .send(crate::store::Command::CancelSend {
                        room_id: room_id.clone(),
                        txn_id: txn_id.clone(),
                    });
            }
        },
        IconButtonConfig::default(),
    )
    .semantics(Semantics::new(Role::Button).with_label(l10n::text("cancel")));
    Card(
        CardConfig {
            modifier: Modifier::new()
                .fill_max_width()
                .padding_values(repose_core::PaddingValues {
                    left: theme::spacing::LG,
                    right: theme::spacing::LG,
                    top: theme::spacing::SM,
                    bottom: theme::spacing::SM,
                }),
            ..Default::default()
        },
        move || {
            Column(Modifier::new().fill_max_width()).child((
                Row(Modifier::new()
                    .fill_max_width()
                    .padding(theme::spacing::LG)
                    .align_items(AlignItems::CENTER))
                .child((
                    LoadingIndicator(
                        indicator_value,
                        LoadingIndicatorConfig {
                            diameter: Dp(40.0),
                            ..Default::default()
                        },
                    ),
                    Space(Modifier::new().width(theme::spacing::MD)),
                    Column(Modifier::new().weight(1.0)).child((
                        Text(name)
                            .type_style(th.typography.body_medium)
                            .color(th.on_surface)
                            .max_lines(1)
                            .overflow_ellipsize(),
                        Text(secondary)
                            .type_style(th.typography.body_small)
                            .color(th.on_surface_variant),
                    )),
                    cancel,
                )),
                Box(Modifier::new().fill_max_width()).child(WavyProgressIndicator(
                    indicator_value,
                    WavyProgressIndicatorConfig {
                        modifier: Modifier::new().fill_max_width(),
                        ..Default::default()
                    },
                )),
            ))
        },
    )
}

pub(crate) fn attachment_tray(store: Rc<Store>) -> View {
    let key = "composer:attachment-tray";
    let shown = remember_with_key(key, || RefCell::new(None::<View>));
    let attachments = store.attachments.get();
    if attachments.is_empty() || store.attachment_busy.get().is_some() {
        let last = shown.borrow().clone();
        return match last {
            Some(view) => AnimatedVisibility(false, view, AnimatedVisibilityConfig::with_key(key)),
            None => Space(Modifier::new()),
        };
    }
    let th = theme();
    let mut chips = Vec::new();
    let mut tray_height = Dp(32.0);
    for (index, att) in attachments.iter().enumerate() {
        let remove_store = store.clone();
        let remove = move || remove_store.remove_attachment(index);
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
                    .padding_values(super::core::pad_hv(theme::spacing::SM, Dp::ZERO))
                    .gap(theme::spacing::SM)
                    .align_items(AlignItems::CENTER))
                .with_children(contents),
            );
        }
    }
    let tray = repose_ui::scroll::HorizontalScrollArea(
        Modifier::new()
            .fill_max_width()
            .height(Dp(tray_height.0 + theme::spacing::SM.0)),
        remember_with_key(
            "composer:attachments:scroll",
            repose_core::scroll::HorizontalScrollState::new,
        ),
        Row(Modifier::new()
            .padding_values(repose_core::PaddingValues {
                left: theme::spacing::LG,
                right: theme::spacing::LG,
                top: theme::spacing::SM,
                bottom: Dp::ZERO,
            })
            .gap(theme::spacing::SM)
            .align_items(AlignItems::START))
        .with_children(chips),
    );
    *shown.borrow_mut() = Some(tray.clone());
    AnimatedVisibility(true, tray, AnimatedVisibilityConfig::with_key(key))
}

pub(crate) fn picker_option(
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
    ListItem(
        l10n::text(title),
        Some(l10n::text(detail)),
        None,
        Some(tile),
        None,
        None,
        None,
        ListItemConfig {
            modifier: Modifier::new().clickable().on_click(click),
            shape_radius: Dp::ZERO,
            ..Default::default()
        },
    )
}

fn paste_clipboard_image(store: &Store) -> bool {
    if store.editing.get().is_some() {
        return false;
    }
    let Some(bytes) = crate::platform::clipboard_read_image_png() else {
        return false;
    };
    if bytes.is_empty() {
        return false;
    }
    let dir = crate::platform::data_dir().join("cache").join("clipboard");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let stamp = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = dir.join(format!("paste-{stamp}.png"));
    if std::fs::write(&path, bytes).is_err() {
        return false;
    }
    match crate::store::attachment_from_path(&path) {
        Some(attachment) => {
            store.add_attachment(attachment);
            true
        }
        None => false,
    }
}

fn emote_rank(shortcode: &str, body: Option<&str>, query: &str) -> Option<(u32, usize)> {
    if shortcode == query {
        return Some((0, 0));
    }
    if shortcode.starts_with(query) {
        return Some((1, 0));
    }
    if !shortcode.contains(query) {
        let label_at = body?.to_lowercase().find(query)?;
        return Some((5, label_at));
    }
    let segment_query = query.trim_matches(['_', '-']);
    if !segment_query.is_empty() {
        let mut starts_with_at: Option<usize> = None;
        let mut start = 0;
        while start < shortcode.len() {
            let end = shortcode[start..]
                .find(['_', '-'])
                .map_or(shortcode.len(), |offset| start + offset);
            if end > start {
                let segment = &shortcode[start..end];
                if segment == segment_query {
                    return Some((2, start));
                }
                if starts_with_at.is_none() && segment.starts_with(segment_query) {
                    starts_with_at = Some(start);
                }
            }
            if end >= shortcode.len() {
                break;
            }
            start = end + 1;
        }
        if let Some(offset) = starts_with_at {
            return Some((3, offset));
        }
    }
    Some((4, shortcode.find(query)?))
}

const MENTION_OPENERS: &[char] = &['(', '[', '{', '<', '"', '“', '‘', '*'];
const MENTION_CLOSERS: &[char] = &[',', ';', '!', '?', ')', ']', '}', '>', '"', '”', '’', '*'];

fn is_mention_opener(c: char) -> bool {
    MENTION_OPENERS.contains(&c)
}

fn is_mention_closer(c: char) -> bool {
    MENTION_CLOSERS.contains(&c)
}

fn find_mention_query(text: &str, cursor: usize) -> Option<(usize, usize, String)> {
    if cursor == 0 || cursor > text.len() || !text.is_char_boundary(cursor) {
        return None;
    }
    let mut start = cursor;
    while start > 0 {
        let Some(c) = text[..start].chars().next_back() else {
            break;
        };
        if c.is_whitespace() || is_mention_opener(c) || is_mention_closer(c) {
            break;
        }
        start -= c.len_utf8();
    }
    if text[start..].chars().next() != Some('@') || start == cursor {
        return None;
    }
    if start > 0 {
        let Some(prev) = text[..start].chars().next_back() else {
            return None;
        };
        if !prev.is_whitespace() && !is_mention_opener(prev) {
            return None;
        }
    }
    let mut end = cursor;
    if text[start..cursor].chars().all(|c| c == '@') {
        while let Some(c) = text[end..].chars().next() {
            if c == '@' {
                end += c.len_utf8();
            } else {
                break;
            }
        }
    }
    while end < text.len() {
        let Some(c) = text[end..].chars().next() else {
            break;
        };
        if c.is_whitespace() || is_mention_opener(c) || is_mention_closer(c) || c == '@' {
            break;
        }
        end += c.len_utf8();
    }
    while end > cursor {
        let Some(c) = text[..end].chars().next_back() else {
            break;
        };
        if c == '.' {
            end -= c.len_utf8();
        } else {
            break;
        }
    }
    let query = text[start + 1..cursor].trim_start_matches('@');
    if query.contains('@') {
        return None;
    }
    Some((start, end, query.to_owned()))
}

fn find_slash_query(text: &str, cursor: usize) -> Option<(usize, usize, String)> {
    if !text.starts_with('/') || cursor == 0 || cursor > text.len() {
        return None;
    }
    let command_end = text.find(char::is_whitespace).unwrap_or(text.len());
    if cursor > command_end {
        return None;
    }
    let end = text[command_end..]
        .char_indices()
        .find(|(_, c)| !c.is_whitespace())
        .map(|(index, _)| command_end + index)
        .unwrap_or(text.len());
    Some((0, end, text[1..command_end].to_owned()))
}

fn is_shortcode_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_'
}

fn find_emote_query(text: &str, cursor: usize) -> Option<(usize, usize, String)> {
    if cursor == 0 || cursor > text.len() || !text.is_char_boundary(cursor) {
        return None;
    }
    let mut start = cursor;
    while start > 0 {
        let Some(c) = text[..start].chars().next_back() else {
            break;
        };
        if is_shortcode_char(c) || c == ':' {
            start -= c.len_utf8();
        } else {
            break;
        }
    }
    if text[start..].chars().next() != Some(':') || start >= cursor {
        return None;
    }
    if start > 0 {
        let Some(prev) = text[..start].chars().next_back() else {
            return None;
        };
        if !prev.is_whitespace() {
            return None;
        }
    }
    let mut end = start + 1;
    while end < text.len() {
        let Some(c) = text[end..].chars().next() else {
            break;
        };
        if is_shortcode_char(c) || c == ':' {
            end += c.len_utf8();
        } else {
            break;
        }
    }
    Some((start, end, text[start + 1..cursor].to_owned()))
}

fn mention_replacement(link: &str, next: Option<char>) -> String {
    let add_space = next.is_none()
        || next.is_some_and(|c| !c.is_whitespace() && !is_mention_closer(c) && c != '.');
    if add_space {
        format!("{link} ")
    } else {
        link.to_owned()
    }
}

fn composer_suggestions(
    store: &Rc<Store>,
    room: &str,
    input: &Rc<RefCell<TextFieldState>>,
    focus: &repose_core::runtime::FocusRequester,
    thread_root: Option<&str>,
    update: Rc<dyn Fn(String)>,
) -> (View, Option<Rc<dyn Fn()>>) {
    let in_thread = thread_root.is_some();
    let selection_state =
        remember_with_key(format!("composer:selection:{room}:{thread_root:?}"), || {
            RefCell::new(super::markdown::ComposerSelection::default())
        });
    selection_state.borrow_mut().sync(&mut input.borrow_mut());
    let value = input.borrow();
    let selection = value.selection.clone();
    let cursor = selection.start;
    if cursor > value.text.len() || !value.text.is_char_boundary(cursor) {
        return (Box(Modifier::new()), None);
    }
    let (marker, query_owned, range_start, range_end) = if selection.start == selection.end
        && let Some((start, end, query)) = find_mention_query(&value.text, cursor)
        && !selection_state.borrow().overlaps(start, end)
    {
        ('@', query, start, end)
    } else if selection.start == selection.end
        && let Some((start, end, query)) = find_emote_query(&value.text, cursor)
    {
        (':', query, start, end)
    } else if store.settings.get().enable_slash_commands
        && let Some((start, end, query)) = find_slash_query(&value.text, cursor)
    {
        ('/', query, start, end)
    } else {
        return (Box(Modifier::new()), None);
    };
    let next_char = value.text[range_end..].chars().next();
    let normalized = query_owned.to_lowercase();
    let needle = query_owned
        .trim()
        .strip_prefix('@')
        .unwrap_or_else(|| query_owned.trim())
        .trim()
        .to_lowercase();
    let mut first_insert: Option<Rc<dyn Fn()>> = None;
    let snapshot = value.text.clone();
    let composition = value.composition.clone();
    drop(value);
    let insert: Rc<dyn Fn(&str)> = Rc::new({
        let store = store.clone();
        let input = input.clone();
        let focus = focus.clone();
        let range = range_start..range_end;
        move |replacement| {
            let mut state = input.borrow_mut();
            if store.attachment_busy.get().is_some()
                || state.text != snapshot
                || state.selection != selection
                || state.composition != composition
            {
                return;
            }
            state.finish_composition();
            state.selection = range.clone();
            state.insert_text_atomic(replacement);
            if marker == '@' && matches!(next_char, Some(' ' | '\t')) {
                let pos = state.selection.end + 1;
                state.selection = pos..pos;
            }
            let text = state.text.clone();
            drop(state);
            update(text);
            focus.request_focus();
        }
    });
    let accept = |replacement: String| -> Rc<dyn Fn()> {
        let insert = insert.clone();
        Rc::new(move || insert(&replacement))
    };
    let mut rows = Vec::new();
    let th = theme();
    if marker == '/' {
        let developer_mode = store.settings.get().developer_mode;
        for suggestion in
            super::slash_commands::suggestions_for(&normalized, in_thread, developer_mode)
        {
            let command = accept(format!("{} ", suggestion.command));
            first_insert.get_or_insert_with(|| command.clone());
            rows.push(repose_material::material3::ListItem(
                suggestion.usage.to_string(),
                Some(suggestion.description.to_string()),
                None,
                Some(
                    Text(suggestion.command.to_string())
                        .type_style(th.typography.label_large)
                        .color(th.primary),
                ),
                None,
                Some(command),
                None,
                Default::default(),
            ));
        }
    } else if marker == '@' {
        if !needle.is_empty()
            && "room".starts_with(&needle)
            && store.chat_permissions.get().is_some_and(|permissions| {
                permissions.room_id == room && permissions.can_mention_room
            })
        {
            let avatar = store
                .rooms
                .get()
                .iter()
                .find(|entry| entry.room_id == room)
                .and_then(|entry| entry.avatar_url.clone());
            let room_mention = accept(mention_replacement(
                sages_core::ROOM_MENTION_LINK,
                next_char,
            ));
            if normalized == "room" {
                first_insert = Some(room_mention.clone());
            }
            rows.push(repose_material::material3::ListItem(
                l10n::text("everyone"),
                Some("@room".into()),
                None,
                Some(super::avatar::palette_avatar(
                    store,
                    "@room",
                    avatar.as_deref(),
                    Dp(40.0),
                    "@room",
                )),
                None,
                Some(room_mention),
                None,
                Default::default(),
            ));
        }
        let request = remember_with_key(
            format!("composer:members:{room}"),
            crate::request::Request::<Vec<sages_core::MemberSummary>>::new,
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
        if request.pending() {
            rows.push(repose_material::material3::ListItem(
                l10n::text("loading"),
                None,
                None,
                None,
                Some(repose_material::material3::CircularProgressIndicator(
                    None,
                    repose_material::material3::CircularProgressIndicatorConfig {
                        size: Dp(16.0),
                        ..Default::default()
                    },
                )),
                None,
                None,
                Default::default(),
            ));
        }
        if let Some(Err(error)) = request.value() {
            // A failed fetch used to leave the popup empty forever.
            let retry = request.clone();
            let retry_loaded = loaded.clone();
            let th = theme();
            rows.push(repose_material::material3::ListItem(
                l10n::text("could_not_load_members"),
                Some(error),
                None,
                Some(Icon(Symbols::error).size(Sp(24.0)).color(th.error)),
                Some(repose_material::material3::TextButton(
                    Modifier::new(),
                    move || {
                        retry.clear();
                        retry_loaded.set(false);
                    },
                    Default::default(),
                    || Text(l10n::text("retry")),
                )),
                None,
                None,
                Default::default(),
            ));
        }
        if let Some(Ok(members)) = request.value() {
            let mut ranked: Vec<&sages_core::MemberSummary> = members
                .iter()
                .filter(|member| member.membership.eq_ignore_ascii_case("join"))
                .collect();
            if needle.is_empty() {
                ranked.sort_by(|a, b| sages_core::member_display_order(a, b));
            } else {
                ranked.retain(|member| {
                    member.user_id.to_lowercase().contains(&needle)
                        || member
                            .display_name
                            .as_ref()
                            .is_some_and(|name| name.to_lowercase().contains(&needle))
                });
                let tier = |member: &sages_core::MemberSummary| {
                    let bare = member.user_id.strip_prefix('@').unwrap_or(&member.user_id);
                    if bare == query_owned.as_str() {
                        0
                    } else if member
                        .display_name
                        .as_ref()
                        .is_some_and(|name| name.trim().eq_ignore_ascii_case(&needle))
                    {
                        1
                    } else if bare.to_lowercase().starts_with(&needle)
                        || member
                            .display_name
                            .as_ref()
                            .is_some_and(|name| name.to_lowercase().starts_with(&needle))
                    {
                        2
                    } else {
                        3
                    }
                };
                ranked.sort_by(|a, b| {
                    let key = |member: &sages_core::MemberSummary| {
                        member
                            .display_name
                            .clone()
                            .unwrap_or_else(|| member.user_id.clone())
                            .to_lowercase()
                    };
                    tier(a)
                        .cmp(&tier(b))
                        .then_with(|| key(a).cmp(&key(b)))
                        .then_with(|| a.user_id.cmp(&b.user_id))
                });
            }
            for member in ranked.into_iter().take(5) {
                let name = member
                    .display_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        let local = member
                            .user_id
                            .trim_start_matches('@')
                            .split(':')
                            .next()
                            .unwrap_or_default();
                        if local.is_empty() {
                            member.user_id.clone()
                        } else {
                            local.to_owned()
                        }
                    });
                let user = member.user_id.clone();
                let markdown = super::markdown::mention_markdown(&name, &user);
                let mention = accept(mention_replacement(&markdown, next_char));
                first_insert.get_or_insert_with(|| mention.clone());
                rows.push(repose_material::material3::ListItem(
                    name.clone(),
                    Some(user),
                    None,
                    Some(crate::components::avatar::palette_avatar(
                        store,
                        &name,
                        member.avatar_url.as_deref(),
                        Dp(40.0),
                        &member.user_id,
                    )),
                    member.is_me.then(|| {
                        Box(Modifier::new()
                            .clip_rounded(Dp(999.0))
                            .background(th.primary_container)
                            .padding_values(repose_core::PaddingValues {
                                left: Dp(8.0),
                                right: Dp(8.0),
                                top: Dp(4.0),
                                bottom: Dp(4.0),
                            }))
                        .child(
                            Text(l10n::text("you"))
                                .type_style(th.typography.label_small)
                                .color(th.on_primary_container),
                        )
                    }),
                    Some(mention),
                    None,
                    Default::default(),
                ));
            }
        }
    } else {
        if let Some(Ok(packs)) = store.room_image_packs(room) {
            let emote_query = normalized.trim_matches(':');
            let mut ranked: Vec<(u32, usize, usize, usize, &sages_core::ImagePackImageEntry)> =
                Vec::new();
            let mut images: Vec<_> = packs
                .iter()
                .filter(|pack| {
                    pack.usage.is_empty() || pack.usage.iter().any(|usage| usage == "emoticon")
                })
                .flat_map(|pack| &pack.images)
                .collect();
            images.sort_by(|a, b| a.shortcode.cmp(&b.shortcode));
            let mut seen = std::collections::HashSet::new();
            for (index, image) in images.into_iter().enumerate() {
                if !seen.insert((&image.shortcode, &image.mxc_url)) {
                    continue;
                }
                if emote_query.is_empty() {
                    ranked.push((1, 0, 0, index, image));
                    continue;
                }
                let shortcode = image.shortcode.trim_matches(':').to_lowercase();
                if let Some((tier, offset)) =
                    emote_rank(&shortcode, image.body.as_deref(), emote_query)
                {
                    ranked.push((tier, offset, shortcode.len(), index, image));
                }
            }
            ranked.sort_by_key(|(tier, offset, len, index, _)| (*tier, *offset, *len, *index));
            for (_, _, _, _, image) in ranked.into_iter().take(24) {
                // The original keeps GIF/WebP animations (and TGS frames) alive.
                let source = image.mxc_url.as_str();
                let handle = store.image_handle(&Store::file_image_key(source, 64));
                store.request_image_file(source, 64);
                let preview = handle.map(|handle| {
                    Image(Modifier::new().size(Dp(32.0), Dp(32.0)), handle)
                        .image_fit(repose_core::ImageFit::Contain)
                });
                let label = format!(":{}:", image.shortcode);
                let markdown = super::markdown::emote_markdown(image);
                rows.push(repose_material::material3::ListItem(
                    label,
                    None,
                    None,
                    preview,
                    None,
                    Some(accept(format!("{markdown} "))),
                    None,
                    Default::default(),
                ));
            }
        }
        let matches = remember_with_key(format!("composer:emoji:{normalized}"), || {
            super::emoji_picker::search(&normalized)
        });
        for emoji in matches.iter() {
            rows.push(repose_material::material3::ListItem(
                emoji.name.to_owned(),
                None,
                None,
                Some(Text(emoji.glyph).size(Sp(22.0))),
                None,
                Some(accept(format!("{} ", emoji.glyph))),
                None,
                Default::default(),
            ));
        }
    }
    let key = format!("composer:suggestions:{room}:{thread_root:?}:{marker}");
    let shown = remember_with_key(format!("composer:suggestions-shown:{key}"), || {
        RefCell::new(None::<View>)
    });
    let surface = (!rows.is_empty()).then(|| {
        Surface(
            SurfaceConfig {
                color: th.surface_container_high,
                shape_radius: Dp(20.0),
                tonal_elevation: Dp(4.0),
                shadow_elevation: Dp(2.0),
                modifier: Modifier::new().fill_max_width().padding_values(
                    repose_core::PaddingValues {
                        left: theme::spacing::LG,
                        right: theme::spacing::LG,
                        top: theme::spacing::XS,
                        ..repose_core::PaddingValues::default()
                    },
                ),
                ..Default::default()
            },
            || {
                repose_ui::scroll::ScrollArea(
                    Modifier::new().fill_max_width().max_height(Dp(240.0)),
                    repose_ui::scroll::remember_scroll_state(format!(
                        "composer:suggestions:{room}:{marker}"
                    )),
                    Column(
                        Modifier::new()
                            .fill_max_width()
                            .padding_values(crate::components::core::pad_v(theme::spacing::XS)),
                    )
                    .with_children(rows),
                )
            },
        )
    });
    if let Some(surface) = &surface {
        *shown.borrow_mut() = Some(surface.clone());
    }
    let last = shown.borrow().clone();
    let popup = match last {
        Some(view) => AnimatedVisibility(
            surface.is_some(),
            view,
            AnimatedVisibilityConfig::with_key(key),
        ),
        None => Box(Modifier::new()),
    };
    (popup, first_insert)
}

pub fn attachment_sheet_state(room_id: &str, thread_root: Option<&str>) -> Rc<SheetState> {
    remember_with_key(
        format!(
            "composer:attachments:{room_id}:{}",
            thread_root.unwrap_or_default()
        ),
        SheetState::modal,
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
            .type_style(th.typography.title_medium)
            .modifier(Modifier::new().padding_values(super::core::pad_hv(Dp(16.0), Dp(8.0)))),
    ];
    if attach_state.is_visible()
        && store.editing.get().is_none()
        && crate::platform::clipboard_has_image_png()
    {
        let (paste_store, paste_sheet) = (store.clone(), attach_state.clone());
        attachment_actions.push(picker_option(
            Symbols::content_paste,
            "picker_paste",
            "picker_paste_sub",
            move || {
                paste_sheet.dismiss();
                paste_clipboard_image(&paste_store);
            },
        ));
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
    }
    let attachment_option =
        |symbol, title: &'static str, detail, extensions: &'static [&'static str], as_sticker| {
            let (store, sheet) = (store.clone(), attach_state.clone());
            picker_option(symbol, title, detail, move || {
                sheet.dismiss();
                let store = store.clone();
                let room_revision = store.room_revision.get();
                let thread_revision = store.thread_revision.get();
                let account = store.active_account.get();
                crate::platform::pick_files(l10n::text(title), extensions, true, move |paths| {
                    if room_revision != store.room_revision.get()
                        || thread_revision != store.thread_revision.get()
                        || account != store.active_account.get()
                    {
                        return;
                    }
                    for path in paths {
                        if let Some(mut attachment) = crate::store::attachment_from_picked(&path) {
                            attachment.as_sticker = as_sticker;
                            store.add_attachment(attachment);
                        }
                    }
                });
            })
        };
    const IMAGES: &[&str] = &["png", "jpeg", "jpg", "gif", "webp", "avif"];
    const STICKERS: &[&str] = &["tgs", "png", "apng", "jpg", "jpeg", "gif", "webp", "avif"];
    attachment_actions.push(attachment_option(
        Symbols::image,
        "picker_photo",
        "picker_photo_sub",
        IMAGES,
        false,
    ));
    if thread_root.is_none() && store.protocol_capabilities().is_none() {
        attachment_actions.push(picker_option(
            Symbols::collections_bookmark,
            "picker_stickers",
            "picker_stickers_sub",
            {
                let (store, sheet) = (store.clone(), attach_state.clone());
                move || {
                    sheet.dismiss();
                    if let Some(room) = store.active_room.get() {
                        store.reload_image_packs(&room);
                    }
                    store.sticker_picker_open.set(true);
                }
            },
        ));
        attachment_actions.push(attachment_option(
            Symbols::sentiment_satisfied,
            "picker_image_sticker",
            "picker_image_sticker_sub",
            STICKERS,
            true,
        ));
    }
    attachment_actions.push(attachment_option(
        Symbols::video_library,
        "picker_video",
        "picker_video_sub",
        &["mp4", "webm", "mov", "mkv"],
        false,
    ));
    if cfg!(target_os = "android") {
        attachment_actions.push(picker_option(
            Symbols::photo_camera,
            "picker_camera",
            "picker_camera_sub",
            {
                let (store, sheet) = (store.clone(), attach_state.clone());
                move || {
                    sheet.dismiss();
                    let store = store.clone();
                    crate::platform::capture_photo(move |paths| {
                        for path in paths {
                            if let Some(attachment) = attachment_from_path(&path) {
                                store.add_attachment(attachment);
                            }
                        }
                    });
                }
            },
        ));
    }
    attachment_actions.push(attachment_option(
        Symbols::description,
        "picker_file",
        "picker_file_sub",
        &[],
        false,
    ));
    if thread_root.is_none() && store.protocol_capabilities().is_none() {
        let (poll_store, poll_sheet) = (store.clone(), attach_state.clone());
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
                .type_style(th.typography.label_medium)
                .color(th.on_surface_variant)
                .modifier(Modifier::new().padding_values(super::core::pad_hv(Dp(16.0), Dp(8.0)))),
        );
        attachment_actions.push(picker_option(
            Symbols::bar_chart,
            "picker_poll",
            "picker_poll_sub",
            move || {
                poll_sheet.dismiss();
                poll_store
                    .poll_editor
                    .set(Some(super::poll::PollEditor::Create));
            },
        ));
        attachment_actions.push(picker_option(
            Symbols::place,
            "picker_location",
            "picker_location_sub",
            {
                let (store, sheet) = (store.clone(), attach_state.clone());
                move || {
                    sheet.dismiss();
                    store.open_location_picker();
                }
            },
        ));
        attachment_actions.push(picker_option(
            Symbols::timeline,
            "picker_live_location",
            "picker_live_location_sub",
            {
                let (store, sheet) = (store.clone(), attach_state.clone());
                move || {
                    sheet.dismiss();
                    store.live_location_sheet_open.set(true);
                }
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
    use super::scheduled;

    let th = theme();
    let insets = repose_core::locals::window_insets();
    let bottom_inset = Px(insets.bottom.max(insets.ime_bottom)).to_dp();
    if let Some(permissions) = store.chat_permissions.get()
        && permissions.send_message.presentation != sages_core::ActionPresentation::Enabled
    {
        return Box(Modifier::new()
            .fill_max_width()
            .background(th.surface_container_low)
            .padding_values(repose_core::PaddingValues {
                left: Dp(16.0),
                right: Dp(16.0),
                top: Dp(16.0),
                bottom: Dp(16.0) + bottom_inset,
            }))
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
    let editing_scheduled = thread_root.is_none() && scheduled::editing(&store, &room_id);
    let scheduling = thread_root.is_none() && scheduled::pending(&store, &room_id);
    let upload_busy = store.attachment_busy.get();
    let recorder = super::voice_recorder::remember_recorder(
        store.active_account.get(),
        &room_id,
        thread_root.as_deref(),
    );
    recorder.set_commands(store.commands.clone());
    recorder.maybe_retry_after_permission(store.record_audio_permission_seq.get());
    let recording_bar = recorder.bar();
    let preview = recorder.preview(&store, &room_id, thread_root.as_deref());
    if let Some(view) = recording_bar {
        return view;
    }
    let can_record = text.trim().is_empty()
        && store.attachments.get().is_empty()
        && store.editing.get().is_none()
        && !editing_scheduled
        && !scheduling
        && upload_busy.is_none()
        && store.protocol_capabilities().is_none();

    let input = remember_with_key(format!("composer:input:{room_id}:{thread_root:?}"), || {
        RefCell::new(TextFieldState::new())
    });
    if input.borrow().text != text {
        input
            .borrow_mut()
            .apply_controlled_value_and_selection(&text, Some(text.len()..text.len()));
    }
    let focus = remember_with_key(
        format!("composer:focus:{room_id}:{thread_root:?}"),
        repose_core::runtime::FocusRequester::new,
    );
    let focused = remember_with_key(
        format!("composer:focused:{room_id}:{thread_root:?}"),
        || Cell::new(false),
    );
    let text_store = store.clone();
    let attachments = store.attachments.get();
    let editing_caption = store
        .editing
        .get()
        .is_some_and(|event| event.attachment.is_some());
    let can_send = upload_busy.is_none()
        && !scheduling
        && (!text.trim().is_empty()
            || !editing_scheduled && (!attachments.is_empty() || editing_caption));
    let settings = store.settings.get();
    let enter_sends = settings.enter_sends_message;
    let edit_latest = settings.edit_latest_with_up_arrow
        && text.is_empty()
        && attachments.is_empty()
        && upload_busy.is_none()
        && !editing_scheduled
        && store.editing.get().is_none()
        && store.reply_to.get().is_none();
    let edit_store = store.clone();
    let edit_in_thread = thread_root.is_some();
    let send_typing = {
        let (store, room) = (store.clone(), room_id.clone());
        move |typing: bool| {
            let protocol = store.active_account.get().is_some_and(|account| {
                store.protocol_for_account(&account) != sages_protocol::ProtocolKind::Matrix
            });
            if protocol {
                if !store.sdk_capabilities.get().typing {
                    return;
                }
                if !typing || store.send_typing_setting(&room) {
                    let _ = store.commands.send(crate::store::Command::SdkSetTyping {
                        chat_id: room.clone(),
                        typing,
                    });
                }
                return;
            }
            if !typing || store.send_typing_setting(&room) {
                let _ = store.commands.send(crate::store::Command::SetTyping {
                    room_id: room.clone(),
                    typing,
                });
            }
        }
    };
    let attach_state = attachment_sheet_state(&room_id, thread_root.as_deref());
    let attach = IconButton(
        Icon(Symbols::attach_file).color(th.on_surface_variant),
        move || attach_state.show(),
        IconButtonConfig {
            enabled: !editing_scheduled && !scheduling,
            ..Default::default()
        },
    );
    let submit: Rc<dyn Fn()> = Rc::new({
        let (store, room, thread) = (store.clone(), room_id.clone(), thread_root.clone());
        let send_typing = send_typing.clone();
        move || {
            if !can_send {
                return;
            }
            send_typing(false);
            if editing_scheduled {
                scheduled::confirm_edit(&store, &room);
                return;
            }
            match &thread {
                Some(root) => store.send_thread_composer(&room, root),
                None => store.send_composer(&room),
            }
        }
    });
    let can_schedule =
        thread_root.is_none() && can_send && !editing_scheduled && store.editing.get().is_none();
    let (open_schedule, schedule_button, schedule_overlay) =
        scheduled::composer_controls(&store, &room_id, can_schedule);
    let send = if can_schedule {
        let submit = submit.clone();
        Center(Modifier::new().size(Dp(48.0), Dp(48.0))).child(
            Center(
                Modifier::new()
                    .indication(repose_material::ripple::ripple(
                        repose_material::ripple::RippleConfig {
                            color: Some(th.on_primary),
                            ..Default::default()
                        },
                    ))
                    .clickable()
                    .size(Dp(40.0), Dp(40.0))
                    .clip_rounded(Dp(20.0))
                    .background(th.primary)
                    .on_click(move || submit())
                    .on_long_click(move || open_schedule()),
            )
            .child(
                Icon(Symbols::send_filled)
                    .size(Sp(24.0))
                    .color(th.on_primary),
            )
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("send"))),
        )
    } else {
        let submit = submit.clone();
        FilledIconButton(
            Icon(if editing_scheduled || store.editing.get().is_some() {
                Symbols::check
            } else {
                Symbols::send_filled
            })
            .size(Sp(24.0)),
            move || submit(),
            IconButtonConfig {
                enabled: can_send,
                ..Default::default()
            },
        )
    };
    let draft_room = match &thread_root {
        Some(root) => crate::store::thread_draft_key(&room_id, root),
        None => room_id.clone(),
    };
    let update: Rc<dyn Fn(String)> = Rc::new(move |value| {
        send_typing(!value.trim().is_empty());
        if text_store.editing.get().is_none() && text_store.scheduled_edit.get().is_none() {
            text_store.save_room_draft(&draft_room, &value);
        }
        text_store.message_text.set(value);
    });
    let (suggestions, shortcut_first) = composer_suggestions(
        &store,
        &room_id,
        &input,
        &focus,
        thread_root.as_deref(),
        update.clone(),
    );
    let shortcut_input = input.clone();
    let shortcut_update = update.clone();
    let submit_ime = submit.clone();
    let shortcut = move |event: repose_core::input::KeyEvent| {
        if event.event_type != KeyEventType::Down {
            return false;
        }
        if matches!(event.key, Key::Character('v' | 'V'))
            && (event.is_ctrl_pressed() || event.is_meta_pressed())
            && paste_clipboard_image(&edit_store)
        {
            return true;
        }
        let modified =
            event.is_shift_pressed() || event.is_ctrl_pressed() || event.is_meta_pressed();
        let alt = event.is_alt_pressed();
        if edit_latest && event.key == Key::ArrowUp && !modified && !alt {
            let messages = if edit_in_thread {
                edit_store.thread_snapshot()
            } else {
                edit_store.messages.get()
            };
            let me = edit_store.active_user_id();
            if let Some(candidate) = messages
                .iter()
                .rev()
                .find(|message| {
                    format::is_editable_by(message, me.as_deref())
                        && (!edit_in_thread
                            || (message.attachment.is_none() && message.poll_data.is_none()))
                })
                .cloned()
            {
                if candidate.poll_data.is_some() {
                    edit_store
                        .poll_editor
                        .set(Some(super::poll::PollEditor::Edit(candidate)));
                } else {
                    edit_store.begin_message_edit(candidate);
                }
                return true;
            }
        }
        let enter = matches!(event.key, Key::Enter | Key::NumpadEnter);
        if !enter
            || edit_store.attachment_busy.get().is_some()
            || shortcut_input.borrow().composition.is_some()
        {
            return false;
        }
        if !modified
            && !alt
            && let Some(accept) = &shortcut_first
        {
            accept();
            return true;
        }
        if enter_sends && modified {
            let mut state = shortcut_input.borrow_mut();
            state.insert_text_atomic("\n");
            let text = state.text.clone();
            drop(state);
            shortcut_update(text);
        } else if enter_sends || modified || alt {
            submit();
        } else {
            return false;
        }
        true
    };
    let placeholder = if upload_busy.is_some() {
        "uploading"
    } else if store.offline_banner.get().is_some() {
        "offline_messages_queued"
    } else if store
        .editing
        .get()
        .as_ref()
        .is_some_and(|event| event.attachment.is_some())
    {
        "edit_caption"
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
            .focus_requester(focus.as_ref().clone())
            .weight(1.0)
            .min_width(Dp::ZERO)
            .on_preview_key_event(shortcut),
        input,
        move |value| update(value),
        OutlinedTextFieldConfig {
            placeholder: Some(l10n::text(placeholder)),
            keyboard_options: repose_core::KeyboardOptions {
                capitalization: repose_core::KeyboardCapitalization::Sentences,
                ime_action: if enter_sends && upload_busy.is_none() {
                    repose_core::ImeAction::Send
                } else {
                    repose_core::ImeAction::Default
                },
                ..repose_core::KeyboardOptions::DEFAULT
            },
            keyboard_actions: Some(repose_core::KeyboardActions {
                on_send: Some(Rc::new(move |_| submit_ime())),
                ..Default::default()
            }),
            single_line: false,
            max_lines: lines.max(1) as usize,
            center_content_vertically: true,
            shape_radius: Some(Dp(24.0)),
            focus_tracker: Some(focused),
            colors: Some(colors),
            visual_transformation: Some(remember_with_key("composer:display", || {
                super::markdown::ComposerDisplay
            })),
            ..Default::default()
        },
    );
    let show_attach = store
        .protocol_capabilities()
        .is_none_or(|caps| caps.media_upload);
    let mut controls = Vec::new();
    if upload_busy.is_none() && show_attach {
        controls.push(attach);
    }
    controls.push(field);
    controls.push(Box(Modifier::new().width(Dp(8.0))));
    if let Some(button) = schedule_button {
        controls.push(button);
    }
    controls.push(if upload_busy.is_some() {
        Center(Modifier::new().size(Dp(48.0), Dp(48.0))).child(
            repose_material::material3::CircularWavyProgressIndicator(
                None,
                repose_material::material3::CircularWavyProgressIndicatorConfig {
                    size: Dp(24.0),
                    color: th.on_primary,
                    ..Default::default()
                },
            ),
        )
    } else if can_record {
        recorder.mic_button()
    } else {
        send
    });
    let composer = Column(
        Modifier::new()
            .fill_max_width()
            .background(if thread_root.is_none() {
                th.surface_container
            } else {
                th.surface_container_low
            })
            .padding_values(repose_core::PaddingValues {
                left: Dp::ZERO,
                right: Dp::ZERO,
                top: Dp::ZERO,
                bottom: bottom_inset,
            }),
    )
    .child((
        action_banner(store.clone()),
        attachment_progress(store.clone()),
        attachment_tray(store.clone()),
        suggestions,
        Row(Modifier::new()
            .fill_max_width()
            .padding(Dp(8.0))
            .align_items(AlignItems::CENTER))
        .with_children(controls),
    ));
    let mut layers = vec![composer, schedule_overlay];
    if let Some(preview) = preview {
        layers.push(preview);
    }
    Box(Modifier::new().fill_max_width()).with_children(layers)
}
