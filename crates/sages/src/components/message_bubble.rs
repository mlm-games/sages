use std::cell::{Cell, RefCell};
use std::rc::Rc;

use repose_core::prelude::*;
use repose_core::{FontWeight, Sp};
use repose_material::Icon;
use repose_material::material3::{
    Dialog, DialogProperties, DialogState, HorizontalDivider, IconButton, IconButtonConfig,
};
use repose_ui::scroll::{ScrollArea, remember_scroll_state};
use repose_ui::*;

use sages_core::{
    AttachmentInfo, AttachmentKind, LinkPreview, MessageEvent, ReplyPreview, ReplyPreviewKind,
    SendFailureReason, SendState,
};

use crate::components::avatar::avatar;
use crate::components::core::{
    ripple_clickable, secondary_click, silent_unread_dot, unread_badge_count,
};
use crate::components::format;
use crate::components::message::{body_text_with_chip, bubble_radii, redacted_body};
use crate::components::poll::poll_bubble;
use crate::components::reactions::reaction_chips_row;
use crate::l10n;
use crate::store::Store;
use crate::symbols::Symbols;
use crate::theme;

const SENT_SURFACE_MIX: f32 = 0.45;
const PREVIEW_PX: u32 = 512;
const STICKER_PX: u32 = 256;
const MEDIA_MAX_WIDTH: f32 = 560.0;
const MEDIA_MIN_HEIGHT: f32 = 100.0;
const MEDIA_MAX_HEIGHT: f32 = 360.0;
const FILE_MAX_WIDTH: Dp = Dp(320.0);

pub struct BubbleArgs {
    pub is_mine: bool,
    pub grouped_prev: bool,
    pub grouped_next: bool,
    pub is_pinned: bool,
    pub is_dm: bool,
    pub show_message_avatars: bool,
    pub show_username_in_dms: bool,
    pub show_reaction_avatars: bool,
    pub animate_content: bool,
    pub preview_blocked: bool,
    pub use_24_hour: bool,
    pub thread_count: Option<u32>,
    pub show_thread_count: bool,
    pub thread_unread: Option<sages_core::ThreadUnreadCount>,
    pub thread_unread_indicator: crate::settings::ThreadUnreadIndicator,
    pub on_long_press: Rc<dyn Fn()>,
    pub on_secondary_click: Rc<dyn Fn()>,
    pub on_double_click: Option<Rc<dyn Fn()>>,
    pub on_react: Rc<dyn Fn(String)>,
    pub on_open_attachment: Rc<dyn Fn()>,
    pub on_show_preview: Option<Rc<dyn Fn()>>,
    pub on_reply_preview_click: Option<Rc<dyn Fn()>>,
    pub on_open_thread: Option<Rc<dyn Fn()>>,
    pub on_sender_click: Option<Rc<dyn Fn()>>,
}

fn color_lerp(a: Color, b: Color, t: f32) -> Color {
    fn mix(x: u8, y: u8, t: f32) -> u8 {
        (x as f32 + (y as f32 - x as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    }
    Color(
        mix(a.0, b.0, t),
        mix(a.1, b.1, t),
        mix(a.2, b.2, t),
        mix(a.3, b.3, t),
    )
}

pub fn bubble_colors(th: &repose_core::Theme, is_mine: bool, redacted: bool) -> (Color, Color) {
    if redacted {
        return (
            th.surface_variant.with_alpha_f32(0.6),
            th.on_surface_variant,
        );
    }
    if is_mine {
        (
            color_lerp(th.primary_container, th.surface, SENT_SURFACE_MIX),
            th.on_primary_container,
        )
    } else {
        (th.surface_container_high, th.on_surface)
    }
}

fn mxc_handle(
    store: &Store,
    mxc: &str,
    encrypted: bool,
    px: u32,
) -> Option<repose_core::ImageHandle> {
    if encrypted {
        return None;
    }
    if let Some(handle) = store.image_handle(&format!("{mxc}@{px}")) {
        return Some(handle);
    }
    store.request_image(mxc, px);
    None
}

fn attachment_preview_mxc(att: &AttachmentInfo) -> (String, bool) {
    match (&att.thumbnail_mxc_uri, att.thumbnail_encrypted.is_some()) {
        (Some(mxc), thumbnail_encrypted) => (mxc.clone(), thumbnail_encrypted),
        (None, _) => (att.mxc_uri.clone(), att.encrypted.is_some()),
    }
}

fn reply_preview_mxc(preview: &ReplyPreview) -> Option<(String, bool)> {
    if let Some(att) = &preview.attachment {
        return Some(if att.thumbnail_mxc_uri.is_some() {
            (
                att.thumbnail_mxc_uri.clone().unwrap_or_default(),
                att.thumbnail_encrypted.is_some(),
            )
        } else {
            (att.mxc_uri.clone(), att.encrypted.is_some())
        });
    }
    if let Some(sticker) = &preview.sticker {
        return Some(if sticker.thumbnail_mxc_uri.is_some() {
            (
                sticker.thumbnail_mxc_uri.clone().unwrap_or_default(),
                sticker.thumbnail_encrypted.is_some(),
            )
        } else {
            (sticker.mxc_uri.clone(), sticker.encrypted.is_some())
        });
    }
    None
}

fn reply_preview_icon(kind: &ReplyPreviewKind) -> Option<repose_material::Symbol> {
    Some(match kind {
        ReplyPreviewKind::Image => Symbols::image,
        ReplyPreviewKind::Video => Symbols::videocam,
        ReplyPreviewKind::Audio => Symbols::audio_file,
        ReplyPreviewKind::Voice => Symbols::mic,
        ReplyPreviewKind::File => Symbols::description,
        ReplyPreviewKind::Sticker => Symbols::sentiment_satisfied,
        ReplyPreviewKind::Poll => Symbols::bar_chart,
        ReplyPreviewKind::Call | ReplyPreviewKind::VoiceCall => Symbols::call,
        ReplyPreviewKind::VideoCall => Symbols::videocam,
        ReplyPreviewKind::Location | ReplyPreviewKind::LiveLocation => Symbols::place,
        ReplyPreviewKind::Encrypted => Symbols::lock_filled,
        ReplyPreviewKind::Redacted => Symbols::delete,
        ReplyPreviewKind::Unsupported => Symbols::info,
        ReplyPreviewKind::Text => return None,
    })
}

pub(crate) fn reply_preview_visual(store: &Store, preview: &ReplyPreview) -> Option<View> {
    let th = theme();
    let image = reply_preview_mxc(preview)
        .and_then(|(mxc, encrypted)| mxc_handle(store, &mxc, encrypted, PREVIEW_PX));
    let kind = &preview.kind;
    let inner = if let Some(handle) = image {
        let fit = if *kind == ReplyPreviewKind::Sticker {
            repose_core::ImageFit::Contain
        } else {
            repose_core::ImageFit::Cover
        };
        Image(Modifier::new().fill_max_size(), handle).image_fit(fit)
    } else if let Some(icon) = reply_preview_icon(kind) {
        Box(Modifier::new()
            .fill_max_size()
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::CENTER))
        .child(Icon(icon).size(Sp(20.0)).color(th.primary))
    } else {
        return None;
    };
    Some(
        Box(Modifier::new()
            .size(Dp(40.0), Dp(40.0))
            .clip_rounded(Dp(8.0))
            .background(th.primary.with_alpha_f32(0.10)))
        .child(inner),
    )
}

fn reply_preview(
    store: &Store,
    event: &MessageEvent,
    on_click: Option<Rc<dyn Fn()>>,
    content_color: Color,
) -> Option<View> {
    let preview = event.reply_preview.as_ref()?;
    let body = event
        .reply_to_body
        .as_deref()
        .filter(|b| !b.trim().is_empty())
        .or(preview.text.as_deref())
        .filter(|b| !b.trim().is_empty());
    let sender = event
        .reply_to_sender_display_name
        .as_deref()
        .or(event.reply_to_sender.as_deref())
        .filter(|s| !s.trim().is_empty());
    if body.is_none() && sender.is_none() {
        return None;
    }
    let th = theme();
    let accent_height = if preview.kind == ReplyPreviewKind::Text {
        Dp(24.0)
    } else {
        Dp(40.0)
    };
    let mut row_children: Vec<View> = Vec::new();
    row_children.push(Box(Modifier::new()
        .width(Dp(3.0))
        .height(accent_height)
        .background(th.primary)
        .clip_rounded(Dp(2.0))));
    row_children.push(Space(Modifier::new().width(theme::spacing::SM)));
    if preview.kind != ReplyPreviewKind::Text {
        if let Some(visual) = reply_preview_visual(store, preview) {
            row_children.push(visual);
            row_children.push(Space(Modifier::new().width(theme::spacing::SM)));
        }
    }
    let mut text_children: Vec<View> = Vec::new();
    if let Some(sender) = sender {
        text_children.push(
            Text(sender)
                .type_style(th.typography.body_small)
                .font_weight(FontWeight::MEDIUM)
                .color(th.on_surface_variant)
                .single_line()
                .overflow_ellipsize(),
        );
    }
    if let Some(body) = body {
        text_children.push(
            Text(body)
                .type_style(th.typography.body_small)
                .color(th.on_surface_variant)
                .max_lines(2)
                .overflow_ellipsize(),
        );
    }
    row_children.push(
        Column(Modifier::new().weight_with_fill(1.0, false).gap(Dp(2.0)))
            .with_children(text_children),
    );

    let modifier = match on_click {
        Some(f) => ripple_clickable(content_color).on_click(move || f()),
        None => Modifier::new(),
    };
    let bubble_max = ((pane_width(store) - 24.0) * 0.9 - 24.0).max(0.0);
    Some(
        Box(Modifier::new()
            .max_width(Dp(bubble_max))
            .background(th.surface.with_alpha_f32(0.5))
            .clip_rounded(Dp(8.0))
            .padding(theme::spacing::SM))
        .child(Row(modifier.align_items(AlignItems::CENTER)).with_children(row_children)),
    )
}

pub(crate) fn sender_role_text(store: &Store, sender_id: &str) -> Option<String> {
    if !store.settings.get().show_sender_role {
        return None;
    }
    let levels = store.active_room_power_levels.get()?;
    let level = levels
        .users
        .get(sender_id)
        .copied()
        .unwrap_or(levels.users_default);
    if level >= 150 {
        Some(l10n::text("owner"))
    } else if level >= 100 {
        Some(l10n::text("admin"))
    } else if level >= 50 {
        Some(l10n::text("moderator"))
    } else {
        None
    }
}

fn sender_info_row(
    store: &Store,
    event: &MessageEvent,
    sender_name: &str,
    on_sender_click: Option<Rc<dyn Fn()>>,
    show_avatar: bool,
) -> View {
    let th = theme();
    let role = sender_role_text(store, &event.sender);
    let overflow = remember_with_key(format!("sender-name-overflow:{}", event.item_id), || {
        signal(false)
    });
    let truncated = overflow.get();
    let text = Text(sender_name.to_string())
        .type_style(th.typography.label_small)
        .font_weight(FontWeight::MEDIUM)
        .color(th.primary)
        .max_lines(1)
        .on_text_layout(move |layout| overflow.set_neq(layout.has_visual_overflow()))
        .modifier(Modifier::new().min_width(Dp::ZERO).flex_shrink(1.0))
        .overflow_ellipsize();
    let mut row_children: Vec<View> = Vec::new();
    if show_avatar {
        let image = crate::components::avatar::palette_avatar(
            store,
            sender_name,
            event.sender_avatar_url.as_deref(),
            Dp(24.0),
            &event.sender,
        );
        row_children.push(match on_sender_click.clone() {
            Some(f) => Box(ripple_clickable(th.on_surface)
                .clip_rounded(Dp(12.0))
                .on_click(move || f()))
            .child(image),
            None => image,
        });
        row_children.push(Space(Modifier::new().width(theme::spacing::SM)));
    }
    let mut label_children = vec![text];
    if let Some(role) = &role {
        label_children.push(Space(Modifier::new().width(theme::spacing::XS)));
        label_children.push(
            Text(role.clone())
                .type_style(th.typography.label_small)
                .color(th.on_surface.with_alpha_f32(0.6))
                .max_lines(1)
                .overflow_ellipsize(),
        );
    }
    let name_dialog = remember_with_key(
        format!("sender-name-dialog:{}", event.item_id),
        DialogState::new,
    );
    let can_act = truncated || on_sender_click.is_some();
    let label = if can_act {
        let mut label = ripple_clickable(th.on_surface);
        if truncated {
            let dialog = name_dialog.clone();
            label = label.on_click(move || dialog.show());
        }
        if let Some(f) = on_sender_click.clone() {
            if truncated {
                label = label.on_long_click(move || f());
            } else {
                label = label.on_click(move || f());
            }
        }
        let semantics_label = if truncated {
            l10n::text("sender_name_show_full_name")
        } else {
            l10n::text("profile")
        };
        label.semantics(Semantics::new(Role::Button).with_label(semantics_label))
    } else {
        Modifier::new()
    };
    let padding = Modifier::new().padding_values(repose_core::PaddingValues {
        left: theme::spacing::MD,
        right: theme::spacing::MD,
        top: Dp(2.0),
        bottom: Dp(2.0),
    });
    let row = if !show_avatar {
        Row(label.then(padding).align_items(AlignItems::CENTER)).with_children(label_children)
    } else {
        row_children.push(
            Row(label
                .align_items(AlignItems::CENTER)
                .min_width(Dp::ZERO)
                .flex_shrink(1.0))
            .with_children(label_children),
        );
        Row(padding.align_items(AlignItems::CENTER)).with_children(row_children)
    };
    if !truncated && !name_dialog.is_visible() {
        return row;
    }
    let dismiss_dialog = name_dialog.clone();
    let dialog = repose_material::material3::AlertDialog(
        name_dialog,
        Box(Modifier::new()),
        ScrollArea(
            Modifier::new().fill_max_width().max_height(Dp(320.0)),
            remember_scroll_state(format!("sender-name-scroll:{}", event.item_id)),
            Text(sender_name.to_string())
                .type_style(th.typography.body_large)
                .selectable(|_| {}),
        ),
        repose_material::material3::TextButton(
            Modifier::new(),
            move || dismiss_dialog.dismiss(),
            Default::default(),
            || Text(l10n::text("close")),
        ),
        None,
        repose_material::material3::AlertDialogConfig::default(),
    );
    ZStack(Modifier::new()).child((row, dialog))
}

fn failed_indicator(text: String) -> View {
    let th = theme();
    Row(Modifier::new()
        .padding_values(repose_core::PaddingValues {
            top: theme::spacing::XS,
            bottom: Dp::ZERO,
            left: Dp::ZERO,
            right: Dp::ZERO,
        })
        .align_items(AlignItems::CENTER)
        .gap(Dp(6.0)))
    .child((
        Icon(Symbols::error).size(Sp(14.0)).color(th.error),
        Text(text)
            .type_style(th.typography.label_small)
            .color(th.error),
    ))
}

fn duration_badge(ms: u64) -> View {
    let th = theme();
    Box(Modifier::new()
        .background(th.on_surface.with_alpha_f32(0.6))
        .clip_rounded(Dp(6.0))
        .padding_values(repose_core::PaddingValues {
            left: Dp(6.0),
            right: Dp(6.0),
            top: Dp(2.0),
            bottom: Dp(2.0),
        }))
    .child(
        Text(format::format_duration(ms))
            .type_style(th.typography.label_small)
            .color(th.surface),
    )
}

fn timestamp_badge(
    event: &MessageEvent,
    is_mine: bool,
    is_pinned: bool,
    use_24_hour: bool,
) -> View {
    let th = theme();
    Box(Modifier::new()
        .background(th.surface.with_alpha_f32(0.75))
        .clip_rounded(Dp(8.0))
        .padding_values(repose_core::PaddingValues {
            left: Dp(4.0),
            right: Dp(4.0),
            top: Dp(2.0),
            bottom: Dp(2.0),
        }))
    .child(time_and_status(
        event,
        th.on_surface,
        is_mine,
        is_pinned,
        use_24_hour,
    ))
}

fn media_tile(
    store: &Rc<Store>,
    event: &MessageEvent,
    att: &AttachmentInfo,
    args: &BubbleArgs,
    on_open: Rc<dyn Fn()>,
) -> View {
    let th = theme();
    let is_video = att.kind == AttachmentKind::Video;
    let aspect = match (att.width, att.height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => (w as f32 / h as f32).clamp(0.001, 10.0),
        _ => 4.0 / 3.0,
    };
    let caption = format::media_caption(event);

    let preview_blocked = args.preview_blocked;
    let handle = if preview_blocked {
        None
    } else {
        store.attachment_image(att, PREVIEW_PX, true)
    };
    let on_open = if preview_blocked {
        args.on_show_preview.clone().unwrap_or(on_open)
    } else {
        on_open
    };

    let (_, placeholder_content) = bubble_colors(&th, args.is_mine, event.is_redacted);
    let mut tile_children: Vec<View> = Vec::new();
    if let Some(handle) = handle {
        tile_children.push(
            Image(Modifier::new().fill_max_size(), handle).image_fit(repose_core::ImageFit::Cover),
        );
    } else if !preview_blocked {
        tile_children.push(
            Box(Modifier::new()
                .fill_max_size()
                .border(Dp(1.0), placeholder_content.with_alpha_f32(0.2), Dp(8.0))
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(
                Column(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(6.0))).child((
                    Icon(if is_video {
                        Symbols::videocam
                    } else {
                        Symbols::image
                    })
                    .size(Sp(24.0))
                    .color(placeholder_content.with_alpha_f32(0.7)),
                    Text(l10n::text(if is_video { "video" } else { "image" }))
                        .type_style(th.typography.body_small)
                        .color(placeholder_content),
                )),
            ),
        );
    }
    if preview_blocked {
        let reveal = args
            .on_show_preview
            .clone()
            .unwrap_or_else(|| Rc::new(|| {}));
        tile_children.push(
            Box(Modifier::new()
                .fill_max_size()
                .background(Color(0x00, 0x00, 0x00, 0x8C))
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(repose_material::material3::TextButton(
                Modifier::new(),
                move || reveal(),
                Default::default(),
                || Icon(Symbols::visibility).size(Sp(24.0)),
            )),
        );
    }

    let (_, content_color) = bubble_colors(&th, args.is_mine, event.is_redacted);
    let tile_modifier = ripple_clickable(content_color)
        .fill_max_size()
        .clip_rounded(Dp(8.0))
        .background(th.surface_variant.with_alpha_f32(0.4))
        .on_click(move || on_open())
        .on_long_click({
            let cb = args.on_long_press.clone();
            move || cb()
        });
    let tile = ZStack(tile_modifier).with_children(tile_children);

    let mut layers: Vec<View> = vec![tile];
    if let (Some(duration), true) = (att.duration_ms, is_video) {
        layers.push(
            Box(Modifier::new()
                .absolute()
                .offset_left(Dp(6.0))
                .offset_bottom(Dp(6.0)))
            .child(duration_badge(duration)),
        );
    }
    if caption.is_none() {
        layers.push(
            Box(Modifier::new()
                .absolute()
                .offset_right(Dp(4.0))
                .offset_bottom(Dp(4.0)))
            .child(timestamp_badge(
                event,
                args.is_mine,
                args.is_pinned,
                args.use_24_hour,
            )),
        );
    }

    let media = BoxWithConstraints(
        Modifier::new()
            .max_width(Dp(MEDIA_MAX_WIDTH))
            .align_self(AlignSelf::CENTER),
        move |bounds| {
            let available_width = bounds.max_width.0.min(MEDIA_MAX_WIDTH);
            let height_at_width = available_width / aspect;
            let height = height_at_width.clamp(MEDIA_MIN_HEIGHT, MEDIA_MAX_HEIGHT);
            let width = available_width.min(height * aspect);
            ZStack(Modifier::new().size(Dp(width), Dp(height))).with_children(layers.clone())
        },
    );

    match caption {
        Some(_) => Column(Modifier::new().align_items(if args.is_mine {
            AlignItems::END
        } else {
            AlignItems::START
        }))
        .child((
            media,
            Box(Modifier::new().height(Dp(4.0))),
            caption_view(&store, event, args),
        )),
        None => media,
    }
}

fn caption_view(store: &Rc<Store>, event: &MessageEvent, args: &BubbleArgs) -> View {
    let th = theme();
    let (container, content) = bubble_colors(&th, args.is_mine, event.is_redacted);
    let timestamp = time_and_status(
        event,
        content,
        args.is_mine,
        args.is_pinned,
        args.use_24_hour,
    );
    content_and_time(
        bubble_body(store, event, container, content),
        timestamp,
        inline_timestamp(
            store,
            event,
            args.use_24_hour,
            bubble_available_width(store, args),
        ),
    )
}

fn file_bubble(
    event: &MessageEvent,
    att: &AttachmentInfo,
    args: &BubbleArgs,
    on_open: Rc<dyn Fn()>,
) -> View {
    let th = theme();
    let (_, content) = bubble_colors(&th, args.is_mine, event.is_redacted);
    let accent = if args.is_mine {
        th.primary
    } else {
        th.secondary
    };

    let title = att
        .file_name
        .clone()
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| {
            let fallback = event.body.trim().to_string();
            if fallback.is_empty() {
                if att.kind == AttachmentKind::Audio {
                    l10n::text("audio")
                } else {
                    l10n::text("file")
                }
            } else {
                fallback
            }
        });
    let mut subtitle_parts: Vec<String> = Vec::new();
    if let Some(size) = att.size_bytes {
        subtitle_parts.push(format::format_bytes(size));
    }
    if let Some(mime) = att.mime.as_deref().filter(|m| !m.trim().is_empty()) {
        subtitle_parts.push(mime.to_string());
    }
    let subtitle = if subtitle_parts.is_empty() {
        None
    } else {
        Some(subtitle_parts.join(" • "))
    };

    let mut column_children = vec![
        Text(title)
            .type_style(th.typography.body_medium)
            .font_weight(FontWeight::MEDIUM)
            .color(content)
            .max_lines(1)
            .overflow_ellipsize(),
    ];
    if let Some(subtitle) = subtitle {
        column_children.push(Space(Modifier::new().height(Dp(2.0))));
        column_children.push(
            Text(subtitle)
                .type_style(th.typography.label_small)
                .color(content.with_alpha_f32(0.72))
                .max_lines(1)
                .overflow_ellipsize(),
        );
    }

    Box(ripple_clickable(content)
        .max_width(FILE_MAX_WIDTH)
        .clip_rounded(Dp(10.0))
        .background(content.with_alpha_f32(0.08))
        .border(Dp(1.0), content.with_alpha_f32(0.2), Dp(10.0))
        .on_click(move || on_open())
        .on_long_click({
            let cb = args.on_long_press.clone();
            move || cb()
        }))
    .child(
        Row(Modifier::new()
            .padding_values(repose_core::PaddingValues {
                left: Dp(12.0),
                right: Dp(12.0),
                top: Dp(10.0),
                bottom: Dp(10.0),
            })
            .align_items(AlignItems::CENTER)
            .gap(Dp(10.0)))
        .child((
            Box(Modifier::new()
                .size(Dp(32.0), Dp(32.0))
                .clip_rounded(Dp(6.0))
                .background(accent.with_alpha_f32(0.15))
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(Icon(Symbols::description).size(Sp(18.0)).color(accent)),
            Column(Modifier::new().max_width(Dp(240.0))).with_children(column_children),
        )),
    )
}

fn audio_title(event: &MessageEvent, att: &AttachmentInfo) -> String {
    if let Some(name) = att.file_name.clone().filter(|name| !name.trim().is_empty()) {
        return name;
    }
    let body = event.body.trim();
    if body.is_empty() {
        l10n::text("audio")
    } else {
        body.to_string()
    }
}

fn audio_subtitle(att: &AttachmentInfo) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(size) = att.size_bytes {
        parts.push(format::format_bytes(size));
    }
    if let Some(mime) = att.mime.as_deref().filter(|m| !m.trim().is_empty()) {
        parts.push(mime.to_string());
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" • "))
    }
}

fn format_voice_speed(speed: f32) -> String {
    if (speed - 1.0).abs() < f32::EPSILON {
        "1×".to_string()
    } else {
        format!("{speed}×")
    }
}

fn voice_bubble(
    store: &Rc<Store>,
    event: &MessageEvent,
    att: &AttachmentInfo,
    args: &BubbleArgs,
    title: Option<String>,
    subtitle: Option<String>,
) -> View {
    let th = theme();
    let (surface_color, content) = bubble_colors(&th, args.is_mine, event.is_redacted);
    let is_playing = store.voice_playing.get().as_deref() == Some(event.event_id.as_str());
    let duration = att.duration_ms.unwrap_or(0);
    let position = if is_playing {
        store.voice_position.get().min(duration)
    } else {
        0
    };
    let progress = if duration > 0 {
        position as f32 / duration as f32
    } else {
        0.0
    };

    let waveform = att.waveform.clone().unwrap_or_default();
    let bar_count = 40usize;
    let amps = format::waveform_bars(&waveform, bar_count);
    let progress_index = ((bar_count as f32 * progress) as usize).min(bar_count);
    let bars: Vec<View> = amps
        .into_iter()
        .enumerate()
        .map(|(i, amp)| {
            let amp = amp.clamp(0.0, 1.0);
            let alpha = if i < progress_index { 1.0 } else { 0.28 };
            Box(Modifier::new()
                .width(Dp(3.0))
                .height(Dp((4.0 + amp * 28.0).clamp(4.0, 32.0)))
                .background(content.with_alpha_f32(alpha))
                .clip_rounded(Dp(2.0)))
        })
        .collect();

    let scrub_width: Rc<Cell<f32>> =
        remember_with_key(format!("voice-scrub-width:{}", event.event_id), || {
            Cell::new(0.0)
        });
    let scrub_active: Rc<RefCell<Option<repose_core::input::PointerId>>> =
        remember_with_key(format!("voice-scrub-active:{}", event.event_id), || {
            RefCell::new(None)
        });
    let seek_at: Rc<dyn Fn(repose_core::Vec2)> = {
        let seek_store = store.clone();
        let seek_event = event.event_id.clone();
        let seek_width = scrub_width.clone();
        Rc::new(move |position: repose_core::Vec2| {
            let width = seek_width.get();
            if width <= 0.0 || duration == 0 {
                return;
            }
            // The pointer position is already local to this widget.
            let fraction = (position.x / width).clamp(0.0, 1.0);
            seek_store.seek_voice(&seek_event, (fraction * duration as f32) as u64);
        })
    };

    let toggle_store = store.clone();
    let event_id = event.event_id.clone();
    let attachment = att.clone();
    let on_toggle: Rc<dyn Fn()> = Rc::new(move || {
        toggle_store.toggle_voice(&event_id, None, Some(attachment.clone()));
    });

    let mut heading_items: Vec<View> = Vec::new();
    if let Some(title) = &title {
        heading_items.push(
            Text(title.clone())
                .type_style(th.typography.body_medium)
                .font_weight(FontWeight::MEDIUM)
                .color(content)
                .max_lines(1)
                .overflow_ellipsize(),
        );
    }
    if let Some(subtitle) = &subtitle {
        heading_items.push(
            Text(subtitle.clone())
                .type_style(th.typography.label_small)
                .color(content.with_alpha_f32(0.7))
                .max_lines(1)
                .overflow_ellipsize(),
        );
    }
    if title.is_some() || subtitle.is_some() {
        heading_items.push(Space(Modifier::new().height(Dp(4.0))));
    }

    Row(Modifier::new()
        .background(surface_color)
        .clip_rounded(Dp(18.0))
        .min_width(Dp(200.0))
        .max_width(Dp(300.0))
        .padding(theme::spacing::SM)
        .align_items(AlignItems::CENTER)
        .gap(theme::spacing::SM))
    .child((
        Box(ripple_clickable(content)
            .size(Dp(38.0), Dp(38.0))
            .clip_rounded(Dp(19.0))
            .background(th.primary)
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::CENTER)
            .on_click(move || on_toggle()))
        .child(
            Icon(if is_playing {
                Symbols::pause_filled
            } else {
                Symbols::play_arrow_filled
            })
            .size(Sp(24.0))
            .color(th.on_primary),
        ),
        Column(Modifier::new().gap(Dp(2.0))).with_children({
            let mut items = heading_items;
            items.push(
                Box(Modifier::new()
                    .height(Dp(32.0))
                    .on_size_changed({
                        let width = scrub_width.clone();
                        move |size| width.set(size.x)
                    })
                    .on_pointer_down({
                        let seek = seek_at.clone();
                        let active = scrub_active.clone();
                        move |event| {
                            if matches!(
                                event.event,
                                repose_core::input::PointerEventKind::Down(
                                    repose_core::input::PointerButton::Primary
                                )
                            ) {
                                *active.borrow_mut() = Some(event.id);
                                seek(event.position);
                                event.consume();
                            }
                        }
                    })
                    .on_pointer_move({
                        let seek = seek_at.clone();
                        let active = scrub_active.clone();
                        move |event| {
                            if active.borrow().as_ref() == Some(&event.id) {
                                seek(event.position);
                                event.consume();
                            }
                        }
                    })
                    .on_pointer_up({
                        let active = scrub_active.clone();
                        move |event| {
                            if active.borrow().as_ref() == Some(&event.id) {
                                *active.borrow_mut() = None;
                            }
                        }
                    })
                    .on_pointer_cancel({
                        let active = scrub_active.clone();
                        move |event| {
                            if active.borrow().as_ref() == Some(&event.id) {
                                *active.borrow_mut() = None;
                            }
                        }
                    }))
                .child(
                    Row(Modifier::new()
                        .align_items(AlignItems::CENTER)
                        .justify_content(JustifyContent::CENTER)
                        .gap(Dp(2.0)))
                    .with_children(bars),
                ),
            );
            items.push(
                Row(Modifier::new()
                    .fill_max_width()
                    .align_items(AlignItems::CENTER))
                .child((
                    Box(ripple_clickable(content.with_alpha_f32(0.75))
                        .clip_rounded(Dp(4.0))
                        .background(content.with_alpha_f32(0.10))
                        .padding_values(repose_core::PaddingValues {
                            left: Dp(5.0),
                            right: Dp(5.0),
                            top: Dp(1.0),
                            bottom: Dp(1.0),
                        })
                        .on_click({
                            let store = store.clone();
                            let event_id = event.event_id.clone();
                            move || store.cycle_voice_speed(&event_id)
                        }))
                    .child(
                        Text(format_voice_speed(store.voice_speed_for(&event.event_id)))
                            .type_style(th.typography.label_small)
                            .color(content.with_alpha_f32(0.75)),
                    ),
                    Box(Modifier::new().weight(1.0)),
                    Text(format::format_duration(if is_playing || position > 0 {
                        position
                    } else {
                        duration
                    }))
                    .type_style(th.typography.label_small)
                    .color(content.with_alpha_f32(0.6)),
                )),
            );
            items
        }),
    ))
}

fn thread_badge(count: u32, args: &BubbleArgs, on_click: Rc<dyn Fn()>) -> View {
    use crate::settings::ThreadUnreadIndicator;

    let th = theme();
    let show_count = args.show_thread_count;
    let shape = if show_count { Dp(999.0) } else { Dp(12.0) };
    let modifier = ripple_clickable(th.on_secondary_container)
        .background(th.secondary_container)
        .clip_rounded(shape)
        .on_click(move || on_click());
    let badge = if show_count {
        Box(modifier.padding_values(repose_core::PaddingValues {
            left: Dp(7.0),
            right: Dp(7.0),
            top: Dp(3.0),
            bottom: Dp(3.0),
        }))
        .child(
            Row(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(4.0))).child((
                Icon(Symbols::gesture)
                    .size(Sp(15.0))
                    .color(th.on_secondary_container),
                Text(count.to_string())
                    .type_style(th.typography.label_small)
                    .font_weight(FontWeight::BOLD)
                    .color(th.on_secondary_container),
            )),
        )
    } else {
        Box(modifier
            .size(Dp(24.0), Dp(24.0))
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::CENTER))
        .child(
            Icon(Symbols::gesture)
                .size(Sp(16.0))
                .color(th.on_secondary_container),
        )
    };
    let Some(unread) = args
        .thread_unread
        .as_ref()
        .filter(|unread| unread.messages > 0)
    else {
        return badge;
    };
    let unread_badge = match args.thread_unread_indicator {
        ThreadUnreadIndicator::Count => unread_badge_count(unread.messages),
        ThreadUnreadIndicator::Dot => silent_unread_dot(),
        ThreadUnreadIndicator::Off => return badge,
    };
    Box(Modifier::new()).child((
        badge,
        Box(Modifier::new()
            .absolute()
            .offset_right(Dp(-4.0))
            .offset_top(Dp(-4.0))
            .hidden_from_accessibility()
            .hit_passthrough())
        .child(unread_badge),
    ))
}

fn time_and_status(
    event: &MessageEvent,
    text_color: Color,
    is_mine: bool,
    is_pinned: bool,
    use_24_hour: bool,
) -> View {
    let mut children: Vec<View> = Vec::new();
    if is_pinned && !is_mine {
        children.push(
            Icon(Symbols::push_pin_filled)
                .size(Sp(12.0))
                .color(text_color.with_alpha_f32(0.7)),
        );
    }
    children.push(
        Text(format::format_time(event.timestamp_ms, use_24_hour))
            .size(Sp(11.0))
            .color(text_color.with_alpha_f32(0.7)),
    );
    if is_pinned && is_mine {
        children.push(
            Icon(Symbols::push_pin_filled)
                .size(Sp(12.0))
                .color(text_color.with_alpha_f32(0.7)),
        );
    }
    if event.is_edited {
        children.push(
            Text(l10n::text("message_edited_suffix"))
                .size(Sp(11.0))
                .color(text_color.with_alpha_f32(0.6)),
        );
    }
    Row(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(4.0))).with_children(children)
}

fn pane_width(store: &Store) -> f32 {
    let window_width = repose_core::locals::get_window_container_width();
    let settings = store.settings.get();
    if settings.split_panes && repose_core::locals::window_size_class().is_expanded_width() {
        let percent = settings.split_room_list_percent.clamp(15, 50) as f32;
        window_width * (100.0 - percent) / 100.0
    } else {
        window_width
    }
}

fn thread_badge_width(args: &BubbleArgs) -> f32 {
    let Some(count) = args.thread_count.filter(|count| *count > 0) else {
        return 0.0;
    };
    if args.on_open_thread.is_none() {
        return 0.0;
    }
    if args.show_thread_count {
        let th = theme();
        let text_width = repose_ui::textfield::measure_text(
            &count.to_string(),
            th.typography.label_small.font_size.to_px().0,
            repose_ui::textfield::TextMeasureConfig {
                font_weight: FontWeight::BOLD.0,
                ..Default::default()
            },
        )
        .positions
        .last()
        .copied()
        .unwrap_or_default();
        let text_dp = repose_core::Px(text_width).to_dp().0;
        7.0 + 15.0 + 4.0 + text_dp + 7.0 + theme::spacing::XS.0
    } else {
        24.0 + theme::spacing::XS.0
    }
}

fn bubble_available_width(store: &Store, args: &BubbleArgs) -> f32 {
    let allowed = (pane_width(store) - 24.0) * 0.9;
    (allowed - thread_badge_width(args) - 24.0).max(0.0)
}

fn inline_timestamp(
    store: &Store,
    event: &MessageEvent,
    use_24_hour: bool,
    available: f32,
) -> bool {
    let body = event.body.trim_end();
    if body.is_empty() {
        return true;
    }
    let th = theme();
    let measure = |text: &str, font: Sp| {
        repose_ui::textfield::measure_text(text, font.to_px().0, Default::default())
            .positions
            .last()
            .copied()
            .unwrap_or_default()
    };
    let font_size = Sp(store.settings.get().font_size as f32);
    let widest_line = body
        .split('\n')
        .map(|line| measure(line.trim_end(), font_size))
        .fold(0.0f32, f32::max);
    let mut stamp = format::format_time(event.timestamp_ms, use_24_hour);
    if event.is_edited {
        stamp.push_str(&l10n::text("message_edited_suffix"));
    }
    let stamp_width = measure(&stamp, th.typography.label_small.font_size);
    widest_line + Dp(8.0).to_px().0 + stamp_width <= Dp(available).to_px().0
}

fn meta_row(
    event: &MessageEvent,
    color: Color,
    is_mine: bool,
    is_pinned: bool,
    use_24_hour: bool,
) -> View {
    Row(Modifier::new()
        .fill_max_width()
        .justify_content(JustifyContent::END)
        .align_items(AlignItems::CENTER)
        .gap(Dp(4.0)))
    .child(time_and_status(
        event,
        color,
        is_mine,
        is_pinned,
        use_24_hour,
    ))
}

fn content_and_time(body: View, timestamp: View, inline: bool) -> View {
    if inline {
        Row(Modifier::new().align_items(AlignItems::END).gap(Dp(8.0))).child((
            body.modifier(Modifier::new().weight(1.0).min_width(Dp::ZERO)),
            timestamp,
        ))
    } else {
        Column(Modifier::new().align_items(AlignItems::END).gap(Dp(4.0))).child((body, timestamp))
    }
}

fn bubble_interaction(args: &BubbleArgs, color: Color) -> Modifier {
    let mut m = ripple_clickable(color).on_long_click({
        let cb = args.on_long_press.clone();
        move || cb()
    });
    if let Some(dbl) = args.on_double_click.clone() {
        m = m.on_double_click(move || dbl());
    }
    secondary_click(m, args.on_secondary_click.clone())
}

fn reactions_row(
    store: &Rc<Store>,
    event: &MessageEvent,
    show_reaction_avatars: bool,
) -> Option<View> {
    reaction_chips_row(
        store.clone(),
        &event.room_id,
        &event.event_id,
        event.reactions.clone(),
        show_reaction_avatars,
    )
}

const LINK_PREVIEW_IMAGE_PX: u32 = 640;

fn link_preview_card(store: &Store, preview: &LinkPreview, image_blocked: bool) -> View {
    let th = theme();
    let url = preview.url.clone();
    let mut texts: Vec<View> = Vec::new();
    if let Some(site) = &preview.site_name {
        texts.push(
            Text(site.clone())
                .type_style(th.typography.label_small)
                .color(th.primary)
                .max_lines(1)
                .overflow_ellipsize(),
        );
    }
    if let Some(title) = &preview.title {
        texts.push(
            Text(title.clone())
                .type_style(th.typography.title_small)
                .font_weight(FontWeight::MEDIUM)
                .color(th.on_surface)
                .max_lines(2)
                .overflow_ellipsize(),
        );
    }
    if let Some(description) = &preview.description {
        texts.push(Box(Modifier::new().height(theme::spacing::XS)));
        texts.push(
            Text(description.clone())
                .type_style(th.typography.body_small)
                .color(th.on_surface.with_alpha_f32(0.7))
                .max_lines(3)
                .overflow_ellipsize(),
        );
    }
    let mut children: Vec<View> = vec![Column(Modifier::new().weight(1.0)).with_children(texts)];
    if !image_blocked && let Some(mxc) = &preview.image_mxc_uri {
        let key = format!("{mxc}@{LINK_PREVIEW_IMAGE_PX}");
        let handle = store.image_handle(&key).or_else(|| {
            store.request_image(mxc, LINK_PREVIEW_IMAGE_PX);
            None
        });
        if let Some(handle) = handle {
            children.push(Space(Modifier::new().width(theme::spacing::SM)));
            children.push(
                Box(Modifier::new()
                    .size(Dp(56.0), Dp(56.0))
                    .clip_rounded(theme::spacing::SM))
                .child(
                    Image(Modifier::new().fill_max_size(), handle)
                        .image_fit(repose_core::ImageFit::Cover),
                ),
            );
        }
    }
    Row(Modifier::new()
        .fill_max_width()
        .clip_rounded(theme::spacing::SM)
        .background(th.surface.with_alpha_f32(0.7))
        .padding(theme::spacing::SM)
        .align_items(AlignItems::CENTER)
        .on_click(move || {
            let _ = crate::platform::open_url(&url);
        }))
    .with_children(children)
}

fn display_event(event: &MessageEvent) -> std::borrow::Cow<'_, MessageEvent> {
    if event.event_type != sages_core::EventType::Emote || event.is_redacted {
        return std::borrow::Cow::Borrowed(event);
    }
    let raw_name = event
        .sender_display_name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&event.sender);
    let name = format::format_display_name(raw_name);
    let mut display = event.clone();
    display.body = format!("* {name} {}", event.body);
    let name = super::slash_commands::escape_html(&name);
    display.formatted_body = Some(match &event.formatted_body {
        Some(html) => format!("* {name} {html}"),
        None => format!(
            "<i>* {name} {}</i>",
            super::slash_commands::escape_html(&event.body)
        ),
    });
    std::borrow::Cow::Owned(display)
}

/// Inline pill for a user mention: avatar plus label on a tinted rounded box.
fn mention_chip_factory(
    store: &Rc<Store>,
    room_id: Option<String>,
    background: Color,
    content: Color,
) -> Rc<dyn Fn(&str, &str) -> View> {
    let store = store.clone();
    Rc::new(move |user: &str, label: &str| {
        let name = format::format_display_name(user);
        let avatar_url = crate::components::reactions::avatar_url_for_user(&store, user);
        let avatar = crate::components::avatar::palette_avatar(
            &store,
            &name,
            avatar_url.as_deref(),
            Dp(16.0),
            user,
        );
        let mut pill = Modifier::new().clip_rounded(Dp(6.0)).background(background);
        if let Some(click_room) = room_id.clone() {
            let click_store = store.clone();
            let click_user = user.to_owned();
            pill = pill
                .then(ripple_clickable(content.with_alpha_f32(0.2)))
                .on_click(move || {
                    click_store.select_room_member(
                        crate::components::message_sheets::RoomMemberTarget::new(
                            click_room.clone(),
                            click_user.clone(),
                            Some(name.clone()),
                            None,
                            String::new(),
                        ),
                    );
                });
        }
        Row(pill
            .padding_values(repose_core::PaddingValues {
                left: Dp(6.0),
                right: Dp(6.0),
                top: Dp(1.0),
                bottom: Dp(1.0),
            })
            .gap(Dp(4.0))
            .align_items(AlignItems::CENTER))
        .child((
            avatar,
            Text(label.to_owned())
                .type_style(theme().typography.body_medium)
                .color(content)
                .single_line(),
        ))
    })
}

fn bubble_body(store: &Rc<Store>, event: &MessageEvent, container: Color, content: Color) -> View {
    let event = display_event(event);
    let font_size = store.settings.get().font_size;
    let chip = mention_chip_factory(
        store,
        Some(event.room_id.clone()),
        content.with_alpha_f32(0.15),
        content,
    );
    let mut body = body_text_with_chip(&event, container, content, font_size, Some(chip));
    if event.event_type == sages_core::EventType::Emote && !event.is_redacted {
        body = body.font_style(repose_core::FontStyle::Italic);
    }
    if event.body.encode_utf16().take(1201).count() <= 1200 && event.body.matches('\n').count() < 16
    {
        return body;
    }
    let open_store = store.clone();
    let event_id = event.event_id.clone();
    Column(Modifier::new()).child((
        body.max_lines(12).overflow_ellipsize(),
        Box(Modifier::new().padding_values(repose_core::PaddingValues {
            top: theme::spacing::XS,
            ..Default::default()
        }))
        .child(
            Text(l10n::text("show_more"))
                .type_style(theme().typography.label_large)
                .color(content)
                .modifier(
                    ripple_clickable(content)
                        .clip_rounded(Dp(4.0))
                        .padding_values(super::core::pad_hv(Dp(2.0), Dp(14.0)))
                        .on_click(move || {
                            open_store.expanded_message_id.set(Some(event_id.clone()));
                        }),
                ),
        ),
    ))
}

pub fn full_message_overlay(store: Rc<Store>) -> View {
    let th = theme();
    let state = remember_with_key("full-message-dialog", DialogState::new);
    let Some(event_id) = store.expanded_message_id.get() else {
        return super::core::dismiss_dialog(state);
    };
    let event = store
        .messages
        .get()
        .iter()
        .chain(store.thread_messages.get().iter())
        .find(|event| event.event_id == event_id)
        .cloned();
    let Some(event) = event else {
        store.expanded_message_id.set(None);
        return super::core::dismiss_dialog(state);
    };
    let event = display_event(&event);
    state.show();
    let close_store = store.clone();
    let dismiss_store = store.clone();
    let chip = mention_chip_factory(
        &store,
        None,
        th.on_surface.with_alpha_f32(0.15),
        th.on_surface,
    );
    let body = body_text_with_chip(
        &event,
        th.surface,
        th.on_surface,
        store.settings.get().font_size,
        Some(chip),
    )
    .selectable(|_| {});
    let insets = repose_core::locals::window_insets();
    Dialog(
        state,
        Modifier::new().fill_max_size(),
        DialogProperties {
            use_platform_default_width: false,
            use_platform_insets: false,
            dismiss_on_click_outside: false,
            on_dismiss_request: Some(Rc::new(move || dismiss_store.expanded_message_id.set(None))),
            ..Default::default()
        },
        Box(Modifier::new()
            .fill_max_size()
            .background(th.surface)
            .padding_values(repose_core::PaddingValues {
                left: Px(insets.left).to_dp(),
                right: Px(insets.right).to_dp(),
                top: Px(insets.top).to_dp(),
                bottom: Px(insets.bottom.max(insets.ime_bottom)).to_dp(),
            }))
        .child(
            Column(Modifier::new().fill_max_size()).child((
                Row(Modifier::new()
                    .fill_max_width()
                    .padding_values(repose_core::PaddingValues {
                        left: theme::spacing::SM,
                        right: theme::spacing::SM,
                        top: theme::spacing::XS,
                        bottom: theme::spacing::XS,
                    })
                    .align_items(AlignItems::CENTER))
                .child((
                    Box(Modifier::new()
                        .weight(1.0)
                        .padding_values(crate::components::core::pad_h(theme::spacing::SM)))
                    .child(
                        Text(l10n::text("message"))
                            .type_style(th.typography.title_medium)
                            .color(th.on_surface),
                    ),
                    IconButton(
                        Icon(Symbols::close).size(Sp(24.0)),
                        move || close_store.expanded_message_id.set(None),
                        IconButtonConfig {
                            modifier: Modifier::new().semantics(
                                Semantics::new(Role::Button).with_label(l10n::text("close")),
                            ),
                            ..Default::default()
                        },
                    ),
                )),
                HorizontalDivider(Default::default()),
                ScrollArea(
                    Modifier::new().fill_max_width().weight(1.0),
                    remember_scroll_state(format!("full-message:{event_id}")),
                    Box(Modifier::new().fill_max_width().padding(theme::spacing::MD)).child(body),
                ),
            )),
        ),
    )
}

pub fn message_bubble(store: Rc<Store>, event: &MessageEvent, args: &BubbleArgs) -> View {
    let th = theme();
    let is_mine = args.is_mine;
    let is_redacted = event.is_redacted;
    let is_emote = event.event_type == sages_core::EventType::Emote && !is_redacted;
    let (container, content) = if is_emote {
        (repose_core::Color::TRANSPARENT, th.on_surface_variant)
    } else {
        bubble_colors(&th, is_mine, is_redacted)
    };
    let horizontal_alignment = if is_emote || !is_mine {
        AlignItems::START
    } else {
        AlignItems::END
    };

    let sender_name = event
        .sender_display_name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format::format_display_name(&event.sender));
    if !is_redacted && event.live_location.is_some() {
        return crate::components::location_map::location_item(
            store.clone(),
            event,
            args,
            &sender_name,
        );
    }
    let show_sender_info = !is_emote
        && !is_mine
        && (if args.is_dm {
            args.show_username_in_dms && !args.grouped_prev
        } else {
            !args.grouped_prev
        });
    let show_sender_avatar =
        show_sender_info && args.show_message_avatars && !event.sender.trim().is_empty();

    let thread_badge_view = args
        .thread_count
        .filter(|count| *count > 0)
        .zip(args.on_open_thread.clone())
        .map(|(count, on_click)| thread_badge(count, args, on_click));

    let link_preview = store
        .link_previews
        .get()
        .get(&event.event_id)
        .cloned()
        .flatten();
    let any_send_failed = is_mine
        && (event.send_state == Some(SendState::Failed)
            || event.edit_send_state == Some(SendState::Failed)
            || event.redaction_send_state == Some(SendState::Failed));
    let has_standalone_body = event.attachment.is_none()
        && event.poll_data.is_none()
        && link_preview.is_none()
        && !is_redacted
        && !event.body.trim().is_empty()
        && !any_send_failed;

    let mut column_children: Vec<View> = Vec::new();
    if show_sender_info {
        column_children.push(sender_info_row(
            &store,
            event,
            &sender_name,
            args.on_sender_click.clone(),
            show_sender_avatar,
        ));
    }

    let reply = reply_preview(&store, event, args.on_reply_preview_click.clone(), content);

    let mut bubble_children: Vec<View> = Vec::new();
    if let Some(reply) = reply {
        bubble_children.push(reply);
        bubble_children.push(Space(Modifier::new().height(Dp(8.0))));
    }

    let open_attachment: Rc<dyn Fn()> = args.on_open_attachment.clone();
    match &event.attachment {
        Some(att) if att.kind == AttachmentKind::Image || att.kind == AttachmentKind::Video => {
            let tile = media_tile(&store, event, att, args, open_attachment.clone());
            bubble_children.push(tile);
        }
        Some(att) if att.kind == AttachmentKind::Audio => {
            let is_voice = att.is_voice == Some(true);
            let (title, subtitle) = if is_voice {
                (None, None)
            } else {
                (Some(audio_title(event, att)), audio_subtitle(att))
            };
            bubble_children.push(voice_bubble(&store, event, att, args, title, subtitle));
            match format::media_caption(event) {
                Some(_) => {
                    bubble_children.push(Space(Modifier::new().height(theme::spacing::XS)));
                    bubble_children.push(caption_view(&store, event, args));
                }
                None => {
                    bubble_children.push(Space(Modifier::new().height(theme::spacing::XS)));
                    bubble_children.push(meta_row(
                        event,
                        content,
                        is_mine,
                        args.is_pinned,
                        args.use_24_hour,
                    ));
                }
            }
        }
        Some(att) => {
            bubble_children.push(file_bubble(event, att, args, open_attachment.clone()));
            match format::media_caption(event) {
                Some(_) => {
                    bubble_children.push(Space(Modifier::new().height(theme::spacing::XS)));
                    bubble_children.push(caption_view(&store, event, args));
                }
                None => {
                    bubble_children.push(Space(Modifier::new().height(theme::spacing::XS)));
                    bubble_children.push(meta_row(
                        event,
                        content,
                        is_mine,
                        args.is_pinned,
                        args.use_24_hour,
                    ));
                }
            }
        }
        None => {}
    }

    if let Some(poll) = &event.poll_data {
        bubble_children.push(poll_bubble(store.clone(), event, poll, is_mine));
        bubble_children.push(Space(Modifier::new().height(theme::spacing::XS)));
        bubble_children.push(meta_row(
            event,
            content,
            is_mine,
            args.is_pinned,
            args.use_24_hour,
        ));
    } else if is_redacted {
        bubble_children.push(content_and_time(
            redacted_body(content.with_alpha_f32(0.6)),
            time_and_status(event, content, is_mine, args.is_pinned, args.use_24_hour),
            true,
        ));
    } else if has_standalone_body {
        bubble_children.push(content_and_time(
            bubble_body(&store, event, container, content),
            time_and_status(event, content, is_mine, args.is_pinned, args.use_24_hour),
            inline_timestamp(
                &store,
                event,
                args.use_24_hour,
                bubble_available_width(&store, args),
            ),
        ));
    } else if event.attachment.is_none()
        && event.poll_data.is_none()
        && !event.body.trim().is_empty()
    {
        bubble_children.push(content_and_time(
            bubble_body(&store, event, container, content),
            time_and_status(event, content, is_mine, args.is_pinned, args.use_24_hour),
            inline_timestamp(
                &store,
                event,
                args.use_24_hour,
                bubble_available_width(&store, args),
            ),
        ));
    } else if event.attachment.is_none() && event.poll_data.is_none() {
        bubble_children.push(meta_row(
            event,
            content,
            is_mine,
            args.is_pinned,
            args.use_24_hour,
        ));
    }

    if let Some(preview) = link_preview {
        bubble_children.push(Space(Modifier::new().height(theme::spacing::XS)));
        bubble_children.push(link_preview_card(&store, &preview, args.preview_blocked));
    }

    if is_mine {
        if event.send_state == Some(SendState::Failed) {
            let text = match event.send_failure {
                Some(SendFailureReason::TooLarge) => l10n::text("message_too_long_short"),
                _ => l10n::text("failed_to_send_check_your_internet"),
            };
            bubble_children.push(failed_indicator(text));
        } else if event.edit_send_state == Some(SendState::Failed) {
            bubble_children.push(failed_indicator(l10n::text("failed_to_save_edit")));
        } else if event.redaction_send_state == Some(SendState::Failed) {
            bubble_children.push(failed_indicator(l10n::text("failed_to_delete_message")));
        }
    }

    let bubble_alignment = if event.reply_preview.is_some() {
        AlignItems::START
    } else {
        horizontal_alignment
    };
    let badge_width = thread_badge_width(args);
    let bubble = Box(Modifier::new()
        .min_width(Dp::ZERO)
        .then(if badge_width > 0.0 {
            Modifier::new().max_width(Dp(
                ((pane_width(&store) - 24.0) * 0.9 - badge_width).max(0.0)
            ))
        } else {
            Modifier::new()
        })
        .background(container)
        .clip_rounded_radii(bubble_radii(is_mine, args.grouped_prev, args.grouped_next))
        .padding(theme::spacing::MD)
        .then(if args.animate_content {
            Modifier::new().animate_content_size(repose_core::AnimationSpec::fast())
        } else {
            Modifier::new()
        })
        .then(bubble_interaction(args, content)))
    .child(
        Column(Modifier::new().align_items(bubble_alignment).gap(Dp(0.0)))
            .with_children(bubble_children),
    );

    let bubble_row_children: Vec<View> = {
        let mut v: Vec<View> = Vec::new();
        if is_mine {
            if let Some(badge) = thread_badge_view {
                v.push(badge);
                v.push(Space(Modifier::new().width(theme::spacing::XS)));
            }
            v.push(bubble);
        } else {
            v.push(bubble);
            if let Some(badge) = thread_badge_view {
                v.push(Space(Modifier::new().width(theme::spacing::XS)));
                v.push(badge);
            }
        }
        v
    };
    column_children.push(
        Row(Modifier::new()
            .max_width_frac(0.9)
            .min_width(Dp::ZERO)
            .align_items(AlignItems::CENTER)
            .justify_content(if is_mine {
                JustifyContent::END
            } else {
                JustifyContent::START
            }))
        .with_children(bubble_row_children),
    );

    if let Some(reactions) = reactions_row(&store, event, args.show_reaction_avatars) {
        column_children.push(
            Box(Modifier::new()
                .padding_values(crate::components::core::pad_h(theme::spacing::XS))
                .translate(0.0, Dp(-10.0).to_px().0)
                .align_self(if is_mine {
                    AlignSelf::END
                } else {
                    AlignSelf::START
                }))
            .child(reactions),
        );
    }

    Column(
        Modifier::new()
            .fill_max_width()
            .align_items(horizontal_alignment)
            .padding_values(repose_core::PaddingValues {
                left: theme::spacing::MD,
                right: theme::spacing::MD,
                top: if args.grouped_prev { Dp(1.0) } else { Dp(3.0) },
                bottom: if args.grouped_prev { Dp(1.0) } else { Dp(3.0) },
            }),
    )
    .with_children(column_children)
}

pub fn sticker_message(store: Rc<Store>, event: &MessageEvent, args: &BubbleArgs) -> View {
    let th = theme();
    let is_mine = args.is_mine;
    let horizontal_alignment = if is_mine {
        AlignItems::END
    } else {
        AlignItems::START
    };

    let sender_name = event
        .sender_display_name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format::format_display_name(&event.sender));
    let show_sender_info = !is_mine && !args.grouped_prev && !event.sender.trim().is_empty();

    let mut column_children: Vec<View> = Vec::new();
    if show_sender_info {
        let mut label_children: Vec<View> = vec![
            Text(sender_name.clone())
                .type_style(th.typography.label_small)
                .font_weight(FontWeight::MEDIUM)
                .color(th.primary)
                .max_lines(1)
                .overflow_ellipsize(),
        ];
        if let Some(role) = sender_role_text(&store, &event.sender) {
            label_children.push(Space(Modifier::new().width(theme::spacing::XS)));
            label_children.push(
                Text(role)
                    .type_style(th.typography.label_small)
                    .color(th.on_surface.with_alpha_f32(0.6))
                    .max_lines(1)
                    .overflow_ellipsize(),
            );
        }
        let label =
            Row(Modifier::new().align_items(AlignItems::CENTER)).with_children(label_children);
        let modifier = Modifier::new()
            .padding_values(repose_core::PaddingValues {
                left: Dp::ZERO,
                right: Dp::ZERO,
                top: Dp::ZERO,
                bottom: Dp(2.0),
            })
            .then(match args.on_sender_click.clone() {
                Some(f) => ripple_clickable(th.on_surface).on_click(move || f()),
                None => Modifier::new(),
            });
        column_children.push(Row(modifier).child(label));
    }

    if let Some(reply) = reply_preview(
        &store,
        event,
        args.on_reply_preview_click.clone(),
        th.on_surface,
    ) {
        column_children.push(reply);
        column_children.push(Space(Modifier::new().height(Dp(4.0))));
    }

    let sticker = event.sticker.clone().unwrap_or(sages_core::StickerInfo {
        mxc_uri: String::new(),
        mime: None,
        size_bytes: None,
        width: None,
        height: None,
        thumbnail_mxc_uri: None,
        encrypted: None,
        thumbnail_encrypted: None,
        is_animated: None,
        blurhash: None,
    });
    let aspect = match (sticker.width, sticker.height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => w as f32 / h as f32,
        _ => 1.0,
    };
    let avail_w = (pane_width(&store) - 84.0).max(0.0);
    let mut tile_w = avail_w.min(200.0);
    let mut tile_h = if aspect > 0.0 {
        tile_w / aspect
    } else {
        tile_w
    };
    let window_h = repose_core::locals::get_window_container_height();
    if tile_h > window_h && window_h > 0.0 {
        tile_h = window_h;
        tile_w = tile_h * aspect;
    }
    let sticker_handle = mxc_handle(
        &store,
        sticker
            .thumbnail_mxc_uri
            .as_deref()
            .unwrap_or(&sticker.mxc_uri),
        if sticker.thumbnail_mxc_uri.is_some() {
            sticker.thumbnail_encrypted.is_some()
        } else {
            sticker.encrypted.is_some()
        },
        STICKER_PX,
    );

    let preview_blocked = args.preview_blocked && sticker_handle.is_none();
    let open = if preview_blocked {
        args.on_show_preview
            .clone()
            .unwrap_or_else(|| args.on_open_attachment.clone())
    } else {
        args.on_open_attachment.clone()
    };
    let sticker_box = Box(bubble_interaction(args, th.on_surface)
        .width(Dp(tile_w))
        .height(Dp(tile_h))
        .on_click(move || open()))
    .child(match sticker_handle {
        Some(handle) => {
            Image(Modifier::new().fill_max_size(), handle).image_fit(repose_core::ImageFit::Contain)
        }
        None => Box(Modifier::new()
            .size(Dp(avail_w.min(200.0)), Dp(avail_w.min(200.0)))
            .background(th.surface_variant.with_alpha_f32(0.3))
            .clip_rounded(Dp(8.0))
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::CENTER))
        .child(
            Icon(if preview_blocked {
                Symbols::visibility
            } else {
                Symbols::sentiment_satisfied
            })
            .size(Sp(48.0))
            .color(th.on_surface_variant.with_alpha_f32(0.5)),
        ),
    });

    let mut layers = vec![sticker_box];
    layers.push(
        Box(Modifier::new()
            .absolute()
            .offset_right(Dp(2.0))
            .offset_bottom(Dp(2.0)))
        .child(
            Box(Modifier::new()
                .background(th.surface.with_alpha_f32(0.75))
                .clip_rounded(Dp(8.0))
                .padding_values(repose_core::PaddingValues {
                    left: Dp(4.0),
                    right: Dp(4.0),
                    top: Dp(2.0),
                    bottom: Dp(2.0),
                }))
            .child(time_and_status(
                event,
                th.on_surface,
                is_mine,
                args.is_pinned,
                args.use_24_hour,
            )),
        ),
    );
    column_children
        .push(ZStack(Modifier::new().width(Dp(tile_w)).height(Dp(tile_h))).with_children(layers));

    if let Some(reactions) = reactions_row(&store, event, args.show_reaction_avatars) {
        column_children.push(
            Box(Modifier::new()
                .padding_values(crate::components::core::pad_h(theme::spacing::XS))
                .translate(0.0, Dp(-10.0).to_px().0))
            .child(reactions),
        );
    }

    Column(
        Modifier::new()
            .fill_max_width()
            .align_items(horizontal_alignment)
            .padding_values(repose_core::PaddingValues {
                left: if is_mine {
                    Dp(72.0)
                } else {
                    theme::spacing::MD
                },
                right: if is_mine {
                    theme::spacing::MD
                } else {
                    Dp(72.0)
                },
                top: if args.grouped_prev {
                    Dp(2.0)
                } else {
                    theme::spacing::SM
                },
                bottom: Dp(2.0),
            }),
    )
    .with_children(column_children)
}
