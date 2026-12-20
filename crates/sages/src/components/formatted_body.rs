use std::collections::HashSet;
use std::sync::Arc;

use ego_tree::NodeRef;
use repose_core::FontWeight;
use repose_core::prelude::*;
use repose_core::text::TextDecoration;
use scraper::{Html, Node};

use crate::theme;

const DROPPED_TAGS: &[&str] = &["head", "script", "style", "template", "svg", "math"];
const BREAK_TAGS: &[&str] = &["br"];
const BOLD_TAGS: &[&str] = &["b", "strong"];
const ITALIC_TAGS: &[&str] = &["i", "em"];
const UNDERLINE_TAGS: &[&str] = &["u", "ins"];
const STRIKE_TAGS: &[&str] = &["s", "del", "strike"];
const BLOCK_TAGS: &[&str] = &["p", "div"];
const BLOCKQUOTE_TAGS: &[&str] = &["blockquote"];
const CODE_TAGS: &[&str] = &["code", "tt"];
const PRE_TAGS: &[&str] = &["pre"];
const SUB_TAGS: &[&str] = &["sub"];
const SUP_TAGS: &[&str] = &["sup"];
const TABLE_CONTAINER_TAGS: &[&str] = &["thead", "tbody", "tfoot"];
const SPOILER_ATTR: &str = "data-mx-spoiler";
const MAX_QUOTE_DEPTH: u32 = 3;
const SCRIPT_SCALE: f32 = 0.75;
const HEADING_LINE_HEIGHT: f32 = 1.15;
const QUOTE_RAIL: &str = "▏";
const TABLE_CELL_SEPARATOR: &str = " · ";
const MONO_FAMILY: &str = "monospace";

fn heading_scale(tag: &str) -> Option<f32> {
    match tag {
        "h1" => Some(2.0),
        "h2" => Some(1.8),
        "h3" => Some(1.6),
        "h4" => Some(1.4),
        "h5" => Some(1.2),
        "h6" => Some(1.1),
        _ => None,
    }
}

fn blocked_scheme(url: &str) -> bool {
    let lower = url.trim_start().to_ascii_lowercase();
    ["javascript:", "data:", "vbscript:", "file:"]
        .iter()
        .any(|s| lower.starts_with(s))
}

fn absolute_url(url: &str) -> String {
    if url.len() >= 4 && url.as_bytes()[..4].eq_ignore_ascii_case(b"www.") {
        format!("http://{url}")
    } else {
        url.to_string()
    }
}

#[derive(Clone)]
pub struct FormatRequest<'a> {
    pub html: &'a str,
    pub link_color: Color,
    pub conceal: Option<Color>,
    pub quote_rail_color: Option<Color>,
    pub base_font_size: Option<Sp>,
    pub revealed: &'a HashSet<u32>,
    pub mention_background: Option<Color>,
    pub mention_content: Option<Color>,
    /// Builds the inline pill that replaces a user mention's label.
    pub mention_chip: Option<std::rc::Rc<dyn Fn(&str, &str) -> View>>,
}

fn bad_id_char(ch: char) -> bool {
    ch.is_whitespace() || ch == '/' || ch == '?' || ch.is_control()
}

fn looks_like_user(id: &str) -> bool {
    id.starts_with('@') && id.len() > 2 && id[1..].contains(':') && !id.chars().any(bad_id_char)
}

fn looks_like_room_or_alias(id: &str) -> bool {
    if id.len() <= 1 || id.chars().any(bad_id_char) {
        return false;
    }
    (id.starts_with('!') && !id[1..].is_empty()) || (id.starts_with('#') && id[1..].contains(':'))
}

fn segments_mention_room(args: &[String]) -> bool {
    args.is_empty()
}

/// The user id of a Matrix user mention link, if it is one.
fn mention_user_id(href: &str) -> Option<String> {
    let decoded = percent_decode(href);
    let tail = decoded
        .split("#/")
        .nth(1)
        .unwrap_or_else(|| decoded.rsplit('/').next().unwrap_or(decoded.as_str()));
    let candidate = tail.split('?').next().unwrap_or(tail).trim();
    looks_like_user(candidate).then(|| candidate.to_owned())
}

/// Plain text of a node's subtree, for a mention's alternate text.
fn node_text(node: &NodeRef<'_, Node>) -> String {
    let mut out = String::new();
    for child in node.children() {
        match child.value() {
            Node::Text(text) => out.push_str(text),
            Node::Element(_) => out.push_str(&node_text(&child)),
            _ => {}
        }
    }
    out
}

/// Width and height the pill reserves in the line: avatar, gap, padding
/// and a pixel of slack.
fn mention_chip_metrics(label: &str) -> (Sp, Sp) {
    let style = theme().typography.body_medium;
    let measured = repose_ui::textfield::measure_text(
        label,
        style.font_size.to_px().0,
        repose_ui::textfield::TextMeasureConfig::default(),
    )
    .content_width();
    let chrome = Dp(16.0).to_px().0 + Dp(4.0).to_px().0 + Dp(12.0).to_px().0;
    let height = style.line_height.max(Px(Dp(18.0).to_px().0).to_sp());
    (Px(measured + chrome + 1.0).to_sp(), height)
}

fn is_mention_href(href: &str) -> bool {
    let href = href.trim();
    if href == "mages://room-mention" {
        return true;
    }
    let decoded_whole = percent_decode(href);
    if looks_like_user(&decoded_whole) || looks_like_room_or_alias(&decoded_whole) {
        return true;
    }
    let lower = href.to_ascii_lowercase();
    if lower.starts_with("matrix:") {
        let body = &href["matrix:".len()..];
        let path = body.split('?').next().unwrap_or_default();
        let mut segs: Vec<String> = path
            .split('/')
            .filter(|seg| !seg.is_empty())
            .map(percent_decode)
            .collect();
        if segs.is_empty() {
            return false;
        }
        if segs.len() >= 3
            && ["u", "user", "r", "room", "roomid"].contains(&segs[1].to_ascii_lowercase().as_str())
        {
            segs.remove(0);
        }
        let qualifier = segs[0].to_ascii_lowercase();
        return match qualifier.as_str() {
            "u" | "user" => segs.get(1).is_some_and(|id| {
                looks_like_user(id) || (!id.starts_with('@') && looks_like_user(&format!("@{id}")))
            }),
            "r" | "room" | "roomid" => {
                segs.get(1).is_some_and(|id| looks_like_room_or_alias(id))
                    && segments_mention_room(&segs[2..])
            }
            _ => false,
        };
    }
    if lower.starts_with("element://") {
        let rest = &href["element://".len()..];
        let path = rest.split('?').next().unwrap_or_default();
        let segs: Vec<String> = path
            .split('/')
            .filter(|seg| !seg.is_empty())
            .map(percent_decode)
            .collect();
        if segs.len() < 2 {
            return false;
        }
        return match segs[0].to_ascii_lowercase().as_str() {
            "user" => looks_like_user(&segs[1]),
            "room" => looks_like_room_or_alias(&segs[1]) && segments_mention_room(&segs[2..]),
            _ => false,
        };
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let after_scheme = &href[href.find("://").unwrap_or(0) + 3..];
        let host = after_scheme.split('/').next().unwrap_or_default();
        let fragment = href.splitn(2, '#').nth(1).unwrap_or_default();
        let frag_path = fragment.split('?').next().unwrap_or_default();
        let frag_segs: Vec<String> = frag_path
            .trim_start_matches('/')
            .split('/')
            .filter(|seg| !seg.is_empty())
            .map(percent_decode)
            .collect();
        if host.eq_ignore_ascii_case("matrix.to") {
            if frag_segs.is_empty() {
                return false;
            }
            if frag_segs[0].starts_with('@') {
                return looks_like_user(&frag_segs[0]);
            }
            return looks_like_room_or_alias(&frag_segs[0])
                && segments_mention_room(&frag_segs[1..]);
        }
        if frag_segs.len() >= 2 && frag_segs[0].eq_ignore_ascii_case("room") {
            return looks_like_room_or_alias(&frag_segs[1])
                && segments_mention_room(&frag_segs[2..]);
        }
        if frag_segs.len() == 2 && frag_segs[0].eq_ignore_ascii_case("user") {
            return looks_like_user(&frag_segs[1]);
        }
        let path = after_scheme
            .split_once('/')
            .map(|(_, rest)| rest.split('?').next().unwrap_or_default())
            .unwrap_or_default();
        let path_segs: Vec<String> = path
            .split('/')
            .filter(|seg| !seg.is_empty())
            .map(percent_decode)
            .collect();
        if path_segs.len() >= 2 && path_segs[0].eq_ignore_ascii_case("home") {
            return looks_like_room_or_alias(&path_segs[1])
                && segments_mention_room(&path_segs[2..]);
        }
    }
    false
}

fn percent_decode(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(value) = u8::from_str_radix(
                std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or_default(),
                16,
            ) {
                out.push(value);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

enum ListContext {
    Unordered,
    Ordered { next: u32 },
}

pub fn parse_formatted_body(req: &FormatRequest) -> AnnotatedString {
    let mut builder = Builder::new(req);
    let fragment = Html::parse_fragment(req.html);
    for child in fragment.root_element().children() {
        builder.walk(&child);
    }
    let annotated = builder.finish();
    let trimmed = annotated.text.trim_matches('\n');
    if trimmed.len() == annotated.text.len() {
        return annotated;
    }
    let start = annotated.text.find(trimmed).unwrap_or(0);
    let end = start + trimmed.len();
    let spans: Arc<[repose_core::text::TextSpan]> = annotated
        .spans
        .iter()
        .filter(|span| span.start >= start && span.end <= end)
        .map(|span| repose_core::text::TextSpan {
            start: span.start - start,
            end: span.end - start,
            style: span.style.clone(),
            url: span.url.clone(),
        })
        .collect();
    // Inline content moves with the trimmed text like the spans do.
    let inline_content: Arc<[repose_core::text::InlineTextSpan]> = annotated
        .inline_content
        .iter()
        .filter(|span| span.start >= start && span.end <= end)
        .map(|span| repose_core::text::InlineTextSpan {
            start: span.start - start,
            end: span.end - start,
            placeholder: span.placeholder,
            content: span.content.clone(),
        })
        .collect();
    AnnotatedString {
        text: trimmed.to_owned(),
        spans,
        inline_content,
    }
}

struct Builder<'a> {
    out: AnnotatedStringBuilder,
    len: usize,
    link_color: Color,
    conceal: Option<Color>,
    quote_rail_color: Option<Color>,
    base_font_size: Option<Sp>,
    revealed: &'a HashSet<u32>,
    mention_background: Option<Color>,
    mention_content: Option<Color>,
    mention_chip: Option<std::rc::Rc<dyn Fn(&str, &str) -> View>>,
    mention_count: u32,
    spoiler_index: u32,
    at_line_start: bool,
    pending_line_break: bool,
    quote_depth: u32,
    list_stack: Vec<ListContext>,
    in_table_cell: bool,
    in_pre: bool,
}

impl<'a> Builder<'a> {
    fn new(req: &'a FormatRequest<'a>) -> Self {
        Self {
            out: AnnotatedStringBuilder::new(),
            len: 0,
            link_color: req.link_color,
            conceal: req.conceal,
            quote_rail_color: req.quote_rail_color,
            base_font_size: req.base_font_size,
            revealed: req.revealed,
            mention_background: req.mention_background,
            mention_content: req.mention_content,
            mention_chip: req.mention_chip.clone(),
            mention_count: 0,
            spoiler_index: 0,
            at_line_start: true,
            pending_line_break: false,
            quote_depth: 0,
            list_stack: Vec::new(),
            in_table_cell: false,
            in_pre: false,
        }
    }

    fn finish(mut self) -> AnnotatedString {
        self.out.build()
    }

    fn text_len(&self) -> usize {
        self.len
    }

    fn push_raw(&mut self, text: &str) {
        self.out.push(text);
        self.len += text.len();
        self.at_line_start = text.ends_with('\n');
    }

    fn append_line_break(&mut self) {
        self.out.push("\n");
        self.len += 1;
        self.at_line_start = true;
        self.pending_line_break = false;
    }

    fn push_newline(&mut self) {
        if self.at_line_start {
            return;
        }
        self.append_line_break();
    }

    fn flush_pending_line_break(&mut self) {
        if self.pending_line_break {
            self.append_line_break();
        }
    }

    fn defer_line_break(&mut self) {
        if !self.at_line_start {
            self.pending_line_break = true;
        }
    }

    fn quote_prefix_pending(&mut self) {
        for _ in 0..self.quote_depth.min(MAX_QUOTE_DEPTH) {
            let color = self
                .quote_rail_color
                .unwrap_or(Color::from_rgba(0x88, 0x88, 0x88, 0xFF));
            let rail = format!("{QUOTE_RAIL} ");
            self.out
                .push_with_style(&rail, SpanStyle::default().color(color));
            self.len += rail.len();
        }
        self.at_line_start = false;
    }

    fn ensure_line_start(&mut self) {
        if self.at_line_start {
            self.quote_prefix_pending();
        }
    }

    fn push_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.flush_pending_line_break();
        self.ensure_line_start();
        self.push_raw(text);
    }

    fn push_styled(&mut self, text: &str, style: SpanStyle) {
        if text.is_empty() {
            return;
        }
        self.flush_pending_line_break();
        self.ensure_line_start();
        self.out.push_with_style(text, style);
        self.len += text.len();
        self.at_line_start = false;
    }

    fn walk(&mut self, node: &NodeRef<'_, Node>) {
        match node.value() {
            Node::Text(text) => {
                if self.in_table_cell {
                    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
                    self.push_text(&collapsed);
                } else if self.in_pre {
                    self.push_text(text);
                } else {
                    self.push_text(&collapse_ws(text));
                }
            }
            Node::Element(element) => {
                let tag = element.name().to_ascii_lowercase();
                if DROPPED_TAGS.contains(&tag.as_str()) {
                    return;
                }
                if BREAK_TAGS.contains(&tag.as_str()) {
                    self.append_line_break();
                    return;
                }
                if TABLE_CONTAINER_TAGS.contains(&tag.as_str()) || tag == "table" {
                    self.walk_children(node);
                    return;
                }
                if tag == "tr" {
                    self.walk_table_row(node);
                    return;
                }
                if tag == "td" || tag == "th" {
                    // Handled by walk_table_row; tolerate stray cells.
                    self.walk_children(node);
                    return;
                }
                if tag == "ul" {
                    self.list_stack.push(ListContext::Unordered);
                    self.walk_children(node);
                    self.list_stack.pop();
                    return;
                }
                if tag == "ol" {
                    self.list_stack.push(ListContext::Ordered { next: 1 });
                    self.walk_children(node);
                    self.list_stack.pop();
                    return;
                }
                if tag == "li" {
                    self.push_list_item_prefix();
                    self.walk_children(node);
                    self.push_newline();
                    return;
                }
                if BLOCKQUOTE_TAGS.contains(&tag.as_str()) {
                    self.push_newline();
                    self.quote_depth += 1;
                    self.walk_children(node);
                    self.quote_depth = self.quote_depth.saturating_sub(1);
                    self.defer_line_break();
                    return;
                }
                if PRE_TAGS.contains(&tag.as_str()) {
                    self.push_newline();
                    let was_pre = self.in_pre;
                    self.in_pre = true;
                    self.walk_mono_block(node);
                    self.in_pre = was_pre;
                    self.defer_line_break();
                    return;
                }
                if BLOCK_TAGS.contains(&tag.as_str()) || heading_scale(&tag).is_some() {
                    self.push_newline();
                    if let Some(scale) = heading_scale(&tag) {
                        self.walk_heading(node, scale);
                    } else {
                        self.walk_children(node);
                    }
                    self.defer_line_break();
                    return;
                }
                if tag == "a" {
                    self.walk_anchor(node, element);
                    return;
                }
                if tag == "img" {
                    self.walk_image(element);
                    return;
                }
                if BOLD_TAGS.contains(&tag.as_str()) {
                    self.walk_inline_styled(
                        node,
                        SpanStyle::default().font_weight(FontWeight::BOLD.0),
                    );
                    return;
                }
                if ITALIC_TAGS.contains(&tag.as_str()) {
                    self.walk_inline_styled(node, SpanStyle::default().font_style(1));
                    return;
                }
                if UNDERLINE_TAGS.contains(&tag.as_str()) {
                    self.walk_inline_styled(
                        node,
                        SpanStyle::default().text_decoration(TextDecoration::UNDERLINE),
                    );
                    return;
                }
                if STRIKE_TAGS.contains(&tag.as_str()) {
                    self.walk_inline_styled(
                        node,
                        SpanStyle::default().text_decoration(TextDecoration::STRIKETHROUGH),
                    );
                    return;
                }
                if CODE_TAGS.contains(&tag.as_str()) {
                    self.walk_inline_styled(
                        node,
                        SpanStyle::default()
                            .font_family(MONO_FAMILY)
                            .background(theme::code_background()),
                    );
                    return;
                }
                if SUB_TAGS.contains(&tag.as_str()) {
                    self.walk_inline_styled(
                        node,
                        SpanStyle::default()
                            .baseline_shift(BaselineShift::Subscript)
                            .font_size(self.scaled_base(SCRIPT_SCALE)),
                    );
                    return;
                }
                if SUP_TAGS.contains(&tag.as_str()) {
                    self.walk_inline_styled(
                        node,
                        SpanStyle::default()
                            .baseline_shift(BaselineShift::Superscript)
                            .font_size(self.scaled_base(SCRIPT_SCALE)),
                    );
                    return;
                }
                if element.attr(SPOILER_ATTR).is_some() {
                    self.walk_spoiler(node);
                    return;
                }
                self.walk_children(node);
            }
            _ => {}
        }
    }

    fn walk_children(&mut self, node: &NodeRef<'_, Node>) {
        let block_parent = matches!(
            node.value(),
            Node::Element(element) if {
                let tag = element.name().to_ascii_lowercase();
                BLOCK_TAGS.contains(&tag.as_str())
                    || BLOCKQUOTE_TAGS.contains(&tag.as_str())
                    || TABLE_CONTAINER_TAGS.contains(&tag.as_str())
                    || matches!(
                        tag.as_str(),
                        "table" | "tr" | "ul" | "ol" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
                    )
            }
        );
        for child in node.children() {
            if block_parent && !self.in_pre {
                if let Node::Text(text) = child.value() {
                    let raw: &str = text;
                    if raw.contains('\n') && raw.chars().all(char::is_whitespace) {
                        continue;
                    }
                }
            }
            self.walk(&child);
        }
    }

    fn walk_inline_styled(&mut self, node: &NodeRef<'_, Node>, style: SpanStyle) {
        let start = self.text_len();
        for child in node.children() {
            self.walk(&child);
        }
        let end = self.text_len();
        if start < end {
            self.out.add_style(start, end, style);
        }
    }

    fn walk_heading(&mut self, node: &NodeRef<'_, Node>, scale: f32) {
        let start = self.text_len();
        for child in node.children() {
            self.walk(&child);
        }
        let end = self.text_len();
        if start < end {
            let size = self.scaled_base(scale);
            self.out.add_style(
                start,
                end,
                SpanStyle::default()
                    .font_weight(FontWeight::BOLD.0)
                    .font_size(size)
                    .line_height(Sp(size.0 * HEADING_LINE_HEIGHT)),
            );
        }
    }

    fn walk_mono_block(&mut self, node: &NodeRef<'_, Node>) {
        let start = self.text_len();
        for child in node.children() {
            self.walk(&child);
        }
        let end = self.text_len();
        if start < end {
            self.out.add_style(
                start,
                end,
                SpanStyle::default()
                    .font_family(MONO_FAMILY)
                    .background(theme::code_background()),
            );
        }
    }

    fn walk_anchor(&mut self, node: &NodeRef<'_, Node>, element: &scraper::node::Element) {
        let raw = element.attr("href").unwrap_or_default().trim().to_string();
        let href = absolute_url(&raw);
        // A user mention with a chip view is drawn as one inline pill; the
        // label stays in the string as its alternate text.
        if !href.is_empty()
            && !blocked_scheme(&href)
            && self.mention_background.is_some()
            && self.mention_count < 32
            && is_mention_href(&href)
            && let Some(chip) = self.mention_chip.clone()
            && let Some(user) = mention_user_id(&href)
        {
            let label = node_text(node);
            if !label.trim().is_empty() {
                self.mention_count += 1;
                let (width, height) = mention_chip_metrics(&label);
                let placeholder = repose_core::text::Placeholder { width, height };
                self.out
                    .push_inline_content(&label, placeholder, chip(&user, &label));
                return;
            }
        }
        let start = self.text_len();
        for child in node.children() {
            self.walk(&child);
        }
        let end = self.text_len();
        if href.is_empty() || blocked_scheme(&href) || start == end {
            return;
        }
        let mention =
            self.mention_background.is_some() && self.mention_count < 32 && is_mention_href(&href);
        let style = if mention {
            self.mention_count += 1;
            SpanStyle::default()
                .background(self.mention_background.unwrap())
                .background_radius(Dp(6.0))
                .color(self.mention_content.unwrap_or(self.link_color))
        } else {
            SpanStyle::default()
                .color(self.link_color)
                .text_decoration(TextDecoration::UNDERLINE)
        };
        self.out.add_link(start, end, href.as_str(), style);
    }

    fn walk_image(&mut self, element: &scraper::node::Element) {
        let src = element.attr("src").unwrap_or_default();
        if !src.starts_with("mxc://") {
            return;
        }
        let label = element
            .attr("alt")
            .or_else(|| element.attr("title"))
            .unwrap_or_default();
        if label.is_empty() {
            self.push_text(":emote:");
        } else {
            self.push_text(label);
        }
    }

    fn walk_spoiler(&mut self, node: &NodeRef<'_, Node>) {
        let index = self.spoiler_index;
        self.spoiler_index += 1;
        let start = self.text_len();
        for child in node.children() {
            self.walk(&child);
        }
        let end = self.text_len();
        if start >= end || self.revealed.contains(&index) {
            return;
        }
        let conceal = self
            .conceal
            .unwrap_or(Color::from_rgba(0x3A, 0x3A, 0x3A, 0xFF));
        self.out.add_style(
            start,
            end,
            SpanStyle::default().background(conceal).color(conceal),
        );
    }

    fn walk_table_row(&mut self, node: &NodeRef<'_, Node>) {
        let previous = self.in_table_cell;
        self.in_table_cell = true;
        let mut cells = 0u32;
        for child in node.children() {
            let Node::Element(el) = child.value() else {
                continue;
            };
            let tag = el.name().to_ascii_lowercase();
            if tag != "td" && tag != "th" {
                continue;
            }
            if cells > 0 {
                self.push_text(TABLE_CELL_SEPARATOR);
            }
            for cell_child in child.children() {
                self.walk(&cell_child);
            }
            cells += 1;
        }
        self.in_table_cell = previous;
        if cells > 0 {
            self.push_newline();
        }
    }

    fn push_list_item_prefix(&mut self) {
        let depth = self.list_stack.len().saturating_sub(1);
        if self.at_line_start {
            self.quote_prefix_pending();
        } else {
            self.out.push("\n");
            self.len += 1;
            self.at_line_start = true;
            self.quote_prefix_pending();
        }
        for _ in 0..depth {
            self.out.push("  ");
            self.len += 2;
        }
        let prefix = match self.list_stack.last_mut() {
            Some(ListContext::Unordered) => "• ".to_string(),
            Some(ListContext::Ordered { next }) => {
                let n = *next;
                *next += 1;
                format!("{n}. ")
            }
            None => "• ".to_string(),
        };
        self.out.push(&prefix);
        self.len += prefix.len();
        self.at_line_start = false;
    }

    fn scaled_base(&self, scale: f32) -> Sp {
        match self.base_font_size {
            Some(base) => Sp(base.0 * scale),
            None => Sp(16.0 * scale),
        }
    }
}

fn collapse_ws(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_space = false;
    for ch in text.chars() {
        let is_ws = matches!(ch, ' ' | '\t' | '\u{000B}' | '\u{000C}' | '\r' | '\n');
        if is_ws {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(ch);
            last_space = false;
        }
    }
    out
}

#[cfg(test)]
mod mention_tests {
    use super::*;

    fn request(chip: bool) -> FormatRequest<'static> {
        FormatRequest {
            html: "",
            link_color: Color::from_rgb(0, 0, 255),
            conceal: None,
            quote_rail_color: None,
            base_font_size: None,
            revealed: Box::leak(Box::new(HashSet::new())),
            mention_background: Some(Color::from_rgb(0, 0, 0)),
            mention_content: Some(Color::from_rgb(255, 255, 255)),
            mention_chip: chip.then(|| {
                std::rc::Rc::new(|_user: &str, _label: &str| {
                    repose_core::View::new(0, repose_core::ViewKind::Box)
                }) as std::rc::Rc<dyn Fn(&str, &str) -> View>
            }),
        }
    }

    #[test]
    fn a_user_mention_becomes_inline_content() {
        let mut req = request(true);
        req.html = r#"<a href="https://matrix.to/#/@alice:example.org">Alice</a>"#;
        let annotated = parse_formatted_body(&req);
        assert_eq!(annotated.text, "Alice");
        assert_eq!(annotated.inline_content.len(), 1);
        assert_eq!(annotated.inline_content[0].start, 0);
        assert_eq!(annotated.inline_content[0].end, "Alice".len());
    }

    #[test]
    fn without_a_chip_a_mention_stays_styled_text() {
        let mut req = request(false);
        req.html = r#"<a href="https://matrix.to/#/@alice:example.org">Alice</a>"#;
        let annotated = parse_formatted_body(&req);
        assert_eq!(annotated.text, "Alice");
        assert!(annotated.inline_content.is_empty());
        assert!(!annotated.spans.is_empty());
    }

    #[test]
    fn a_room_mention_is_not_a_user_chip() {
        let mut req = request(true);
        req.html = r#"<a href="https://matrix.to/#/#room:example.org">#room</a>"#;
        let annotated = parse_formatted_body(&req);
        assert!(annotated.inline_content.is_empty());
    }
}
