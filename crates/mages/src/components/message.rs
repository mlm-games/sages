use std::rc::Rc;

use repose_core::prelude::*;
use repose_core::{FontWeight, PaddingValues, Sp};
use repose_material::Icon;
use repose_material::material3::{Surface, SurfaceConfig};
use repose_ui::*;

use mages_core::{
    AttachmentInfo, AttachmentKind, MessageEvent, PollKind, ReplyPreview, ReplyPreviewKind,
    SendFailureReason, SendState, StickerInfo,
};

use crate::components::avatar::avatar;
use crate::components::format;
use crate::components::formatted_body::{parse_formatted_body, FormatRequest};
use crate::components::markdown::plain_body_to_html;
use crate::l10n;
use crate::store::{Command, Store};
use crate::symbols::Symbols;
use crate::theme;

const LINK_ON_LIGHT: Color = Color(0x0B, 0x57, 0xD0, 0xFF);
const LINK_ON_DARK: Color = Color(0x8A, 0xB4, 0xF8, 0xFF);

pub fn link_color_on(background: Color) -> Color {
    if background.relative_luminance() > 0.24 {
        LINK_ON_LIGHT
    } else {
        LINK_ON_DARK
    }
}

pub fn secondary_click_modifier(f: impl Fn() + 'static) -> Modifier {
    Modifier::new().on_pointer_down(move |event| {
        if matches!(
            event.event,
            repose_core::input::PointerEventKind::Down(repose_core::input::PointerButton::Secondary)
        ) {
            f();
        }
    })
}

static EMPTY_REVEALED: std::sync::LazyLock<std::collections::HashSet<u32>> =
    std::sync::LazyLock::new(std::collections::HashSet::new);

fn body_request<'a>(html: &'a str, container: Color) -> FormatRequest<'a> {
    FormatRequest {
        html,
        link_color: link_color_on(container),
        conceal: Some(container),
        quote_rail_color: None,
        base_font_size: None,
        revealed: &EMPTY_REVEALED,
    }
}

fn message_annotated(event: &MessageEvent, container: Color) -> AnnotatedString {
    match &event.formatted_body {
        Some(html) => parse_formatted_body(&body_request(html, container)),
        None => {
            let html = plain_body_to_html(&event.body);
            parse_formatted_body(&body_request(&html, container))
        }
    }
}

/// Append the trailing time/edited/pinned spans to a body annotated string.
pub fn with_suffix(
    annotated: AnnotatedString,
    event: &MessageEvent,
    is_mine: bool,
    is_pinned: bool,
    content: Color,
    use_24_hour: bool,
) -> AnnotatedString {
    let mut text = annotated.text;
    let mut spans = annotated.spans.to_vec();
    let mut offset = text.len();

    let mut push_span = |spans: &mut Vec<repose_core::TextSpan>, text: &mut String, s: &str, style: repose_core::SpanStyle| {
        let start = offset;
        let end = start + s.len();
        spans.push(repose_core::TextSpan {
            start,
            end,
            style,
            url: None,
        });
        text.push_str(s);
        offset = end;
    };

    let base = Sp(11.0);
    let faint = content.with_alpha_f32(0.7);
    let fainter = content.with_alpha_f32(0.6);
    let symbols = SpanStyle::default()
        .font_family("Material Symbols Outlined")
        .font_size(Sp(12.0))
        .color(faint);

    if is_pinned && !is_mine {
        push_span(&mut spans, &mut text, "  ", SpanStyle::default().font_size(base));
        push_span(&mut spans, &mut text, Symbols::push_pin.codepoint.to_string().as_str(), symbols.clone());
    }
    push_span(&mut spans, &mut text, "  ", SpanStyle::default().font_size(base));
    push_span(
        &mut spans,
        &mut text,
        &format::format_time(event.timestamp_ms, use_24_hour),
        SpanStyle::default().font_size(base).color(faint),
    );
    if is_pinned && is_mine {
        push_span(&mut spans, &mut text, " ", SpanStyle::default().font_size(base));
        push_span(&mut spans, &mut text, Symbols::push_pin.codepoint.to_string().as_str(), symbols);
    }
    if event.is_edited {
        push_span(&mut spans, &mut text, " ", SpanStyle::default().font_size(base));
        push_span(
            &mut spans,
            &mut text,
            &l10n::text("message_edited_suffix"),
            SpanStyle::default().font_size(base).color(fainter),
        );
    }
    AnnotatedString {
        text,
        spans: spans.into(),
    }
}

/// The full body text of a message, with the trailing timestamp inlined.
pub fn body_text(
    event: &MessageEvent,
    container: Color,
    content: Color,
    is_mine: bool,
    is_pinned: bool,
    use_24_hour: bool,
    max_lines: Option<usize>,
) -> View {
    let annotated = message_annotated(event, container);
    let annotated = with_suffix(annotated, event, is_mine, is_pinned, content, use_24_hour);
    let view = AnnotatedText(annotated).color(content);
    match max_lines {
        Some(n) => view.max_lines(n).overflow_ellipsize(),
        None => view,
    }
}

pub fn redacted_body(event: &MessageEvent, content: Color) -> View {
    Row(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(6.0))).child((
        Icon(Symbols::block).size(Sp(14.0)).color(content),
        Text(l10n::text("message_deleted")).size(Sp(14.0)).color(content),
    ))
}

fn bubble_radii(is_mine: bool, grouped_prev: bool, grouped_next: bool) -> [Dp; 4] {
    let small = Dp(4.0);
    let big = Dp(16.0);
    let tl = if !is_mine && grouped_prev { small } else { big };
    let tr = if is_mine && grouped_prev { small } else { big };
    let br = if is_mine && grouped_next { small } else { big };
    let bl = if !is_mine && grouped_next { small } else { big };
    [tl, tr, br, bl]
}
