use repose_core::Sp;
use repose_core::prelude::*;
use repose_material::Icon;
use repose_ui::*;

use sages_core::MessageEvent;

use crate::components::formatted_body::{FormatRequest, parse_formatted_body};
use crate::components::markdown::plain_body_to_html;
use crate::l10n;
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
            repose_core::input::PointerEventKind::Down(
                repose_core::input::PointerButton::Secondary
            )
        ) {
            f();
        }
    })
}

static EMPTY_REVEALED: std::sync::LazyLock<std::collections::HashSet<u32>> =
    std::sync::LazyLock::new(std::collections::HashSet::new);

pub fn body_request<'a>(html: &'a str, container: Color, content: Color) -> FormatRequest<'a> {
    FormatRequest {
        html,
        link_color: link_color_on(container),
        conceal: Some(container),
        quote_rail_color: None,
        base_font_size: None,
        revealed: &EMPTY_REVEALED,
        mention_background: Some(content.with_alpha_f32(0.15)),
        mention_content: Some(content),
        mention_chip: None,
    }
}

pub fn message_annotated(
    event: &MessageEvent,
    container: Color,
    content: Color,
) -> AnnotatedString {
    message_annotated_with_chip(event, container, content, None)
}

/// [`message_annotated`], with an inline chip for user mentions.
pub fn message_annotated_with_chip(
    event: &MessageEvent,
    container: Color,
    content: Color,
    chip: Option<std::rc::Rc<dyn Fn(&str, &str) -> View>>,
) -> AnnotatedString {
    match &event.formatted_body {
        Some(html) if !html.trim().is_empty() => {
            let mut request = body_request(html, container, content);
            request.mention_chip = chip;
            parse_formatted_body(&request)
        }
        _ => {
            let html = plain_body_to_html(event.body.trim_end());
            let mut request = body_request(&html, container, content);
            request.mention_chip = chip;
            parse_formatted_body(&request)
        }
    }
}

pub fn body_text(event: &MessageEvent, container: Color, content: Color, font_size: f64) -> View {
    body_text_with_chip(event, container, content, font_size, None)
}

/// [`body_text`], rendering user mentions as inline pills when `chip` is set.
pub fn body_text_with_chip(
    event: &MessageEvent,
    container: Color,
    content: Color,
    font_size: f64,
    chip: Option<std::rc::Rc<dyn Fn(&str, &str) -> View>>,
) -> View {
    let annotated = message_annotated_with_chip(event, container, content, chip);
    let body = event.body.trim_end();
    let text = if event.formatted_body.is_none()
        && annotated.spans.is_empty()
        && annotated.inline_content.is_empty()
        && annotated.text.trim() == body.trim()
    {
        Text(body.to_owned())
    } else {
        AnnotatedText(annotated)
    };
    text.type_style(repose_core::locals::theme().typography.body_medium)
        .color(content)
        .size(Sp(font_size as f32))
}

pub fn redacted_body(content: Color) -> View {
    Row(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(4.0))).child((
        Icon(Symbols::delete).size(Sp(14.0)).color(content),
        Text(l10n::text("message_deleted"))
            .type_style(theme().typography.body_medium)
            .font_style(repose_core::FontStyle::Italic)
            .color(content),
    ))
}

pub fn bubble_radii(is_mine: bool, grouped_prev: bool, grouped_next: bool) -> [Dp; 4] {
    let small = Dp(4.0);
    let big = Dp(16.0);
    let tl = if !is_mine && grouped_prev { small } else { big };
    let tr = if is_mine && grouped_prev { small } else { big };
    let br = if is_mine && grouped_next { small } else { big };
    let bl = if !is_mine && grouped_next { small } else { big };
    [tl, tr, br, bl]
}
