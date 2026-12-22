use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use regex::Regex;
use std::sync::LazyLock;

const SPOILER_OPEN: char = '\u{1}';
const SPOILER_MID: char = '\u{2}';

static MENTION_MD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[((?:\\.|[^\]])+)]\(https://matrix\.to/#/(@[^)]+)\)").unwrap());
static EMOTE_MD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"!\[((?:\\.|[^\]\\])*)]\([^)]*\)").unwrap());
static SPOILER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\|\|([^|]{1,1000})\|\|").unwrap());
static MARKDOWN_ESCAPE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r##"\\([!\"#$%&'()*+,\-./:;<=>?@\[\\\]^_`{|}~])"##).unwrap());

#[derive(Clone)]
pub struct ComposerMarkdown {
    pub formatted_body: String,
    pub plain_body: String,
    pub has_spoilers: bool,
}

fn escape_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_attr(text: &str) -> String {
    escape_text(text).replace('"', "&quot;")
}

fn blocked_scheme(url: &str) -> bool {
    let lower = url.trim_start().to_ascii_lowercase();
    ["javascript:", "data:", "vbscript:", "file:"]
        .iter()
        .any(|s| lower.starts_with(s))
}

/// Split spoiler spans out of the source, replacing them with placeholder
/// tokens. Nesting is not supported by the token scheme, which is an
/// acceptable simplification of the old CommonMark `||spoiler||` flavour.
fn tokenize_spoilers(text: &str) -> (String, Vec<String>) {
    let mut spoilers = Vec::new();
    let out = SPOILER_RE
        .replace_all(text, |caps: &regex::Captures| {
            let index = spoilers.len();
            spoilers.push(caps[1].to_string());
            format!("{SPOILER_OPEN}{index}{SPOILER_MID}")
        })
        .into_owned();
    (out, spoilers)
}

fn restore_spoilers(html: &str, spoilers: &[String]) -> String {
    let mut out = html.to_string();
    for (index, content) in spoilers.iter().enumerate() {
        let token = format!("{SPOILER_OPEN}{index}{SPOILER_MID}");
        out = out.replace(
            &token,
            &format!("<span data-mx-spoiler>{}</span>", escape_text(content)),
        );
    }
    out
}

fn render_html(source: &str) -> String {
    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES;
    let parser = Parser::new_ext(source, options);
    let mut html = String::with_capacity(source.len() + 64);
    let mut link_stack: Vec<bool> = Vec::new();
    let mut image_stack: Vec<Option<String>> = Vec::new();
    let mut image_alt = String::new();
    let mut last_paragraph_end = false;

    for event in parser {
        if image_stack.last().is_some_and(Option::is_some)
            && !matches!(event, Event::End(TagEnd::Image))
        {
            match event {
                Event::Text(text) | Event::Code(text) => image_alt.push_str(&text),
                Event::SoftBreak | Event::HardBreak => image_alt.push(' '),
                _ => {}
            }
            continue;
        }
        let is_paragraph_end = matches!(event, Event::End(TagEnd::Paragraph));
        match event {
            Event::Text(text) => html.push_str(&escape_text(&text)),
            Event::Code(text) => {
                html.push_str("<code>");
                html.push_str(&escape_text(&text));
                html.push_str("</code>");
            }
            Event::InlineMath(text) | Event::DisplayMath(text) => {
                html.push_str("<code>");
                html.push_str(&escape_text(&text));
                html.push_str("</code>");
            }
            Event::Html(raw) | Event::InlineHtml(raw) => {
                html.push_str(&escape_text(&raw));
            }
            Event::FootnoteReference(name) => {
                html.push('[');
                html.push_str(&escape_text(&name));
                html.push(']');
            }
            Event::SoftBreak | Event::HardBreak => html.push_str("<br>"),
            Event::Start(tag) => match tag {
                Tag::Paragraph => {
                    if last_paragraph_end {
                        html.push_str("<p><br></p>");
                    }
                    html.push_str("<p>");
                }
                Tag::Heading { level, .. } => {
                    let n = match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    };
                    html.push_str(&format!("<h{n}>"));
                }
                Tag::BlockQuote(_) => html.push_str("<blockquote>"),
                Tag::CodeBlock(_) => html.push_str("<pre><code>"),
                Tag::List(Some(_)) => html.push_str("<ol>"),
                Tag::List(None) => html.push_str("<ul>"),
                Tag::Item => html.push_str("<li>"),
                Tag::Emphasis => html.push_str("<i>"),
                Tag::Strong => html.push_str("<b>"),
                Tag::Strikethrough => html.push_str("<del>"),
                Tag::Link { dest_url, .. } => {
                    let url = dest_url.to_string();
                    if blocked_scheme(&url) {
                        link_stack.push(false);
                    } else {
                        link_stack.push(true);
                        html.push_str(&format!("<a href=\"{}\">", escape_attr(&url)));
                    }
                }
                Tag::Image {
                    dest_url, title, ..
                } => {
                    let url = dest_url.to_string();
                    let is_mxc = url.starts_with("mxc://");
                    image_stack.push(is_mxc.then_some(url));
                    image_alt.clear();
                    if is_mxc {
                        image_alt.push_str(title.as_ref());
                        image_alt.push('\u{0}');
                    }
                }
                Tag::Table(_) => html.push_str("<table>"),
                Tag::TableHead | Tag::TableRow => html.push_str("<tr>"),
                Tag::TableCell => html.push_str("<td>"),
                Tag::FootnoteDefinition(_) => {}
                Tag::MetadataBlock(_) => {}
                _ => {}
            },
            Event::End(end) => match end {
                TagEnd::Paragraph => {
                    html.push_str("</p>");
                    last_paragraph_end = true;
                }
                TagEnd::Heading(level) => {
                    let n = match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    };
                    html.push_str(&format!("</h{n}>"));
                }
                TagEnd::BlockQuote(_) => html.push_str("</blockquote>"),
                TagEnd::CodeBlock => html.push_str("</code></pre>"),
                TagEnd::List(true) => html.push_str("</ol>"),
                TagEnd::List(false) => html.push_str("</ul>"),
                TagEnd::Item => html.push_str("</li>"),
                TagEnd::Emphasis => html.push_str("</i>"),
                TagEnd::Strong => html.push_str("</b>"),
                TagEnd::Strikethrough => html.push_str("</del>"),
                TagEnd::Link => {
                    if link_stack.pop().unwrap_or(false) {
                        html.push_str("</a>");
                    }
                }
                TagEnd::Image => {
                    if let Some(Some(url)) = image_stack.pop() {
                        let raw = std::mem::take(&mut image_alt);
                        let (title, alt) = match raw.split_once('\u{0}') {
                            Some((title, alt)) => (title.to_owned(), alt.to_owned()),
                            None => (String::new(), raw),
                        };
                        let alt = if alt.trim().is_empty() {
                            "emote".to_owned()
                        } else {
                            alt
                        };
                        if title.trim().is_empty() {
                            html.push_str(&format!(
                                "<img src=\"{}\" alt=\"{}\" height=\"32\">",
                                escape_attr(&url),
                                escape_attr(&alt)
                            ));
                        } else {
                            html.push_str(&format!(
                                "<img data-mx-emoticon src=\"{}\" alt=\"{}\" title=\"{}\" height=\"32\">",
                                escape_attr(&url),
                                escape_attr(&alt),
                                escape_attr(title.trim())
                            ));
                        }
                    }
                }
                TagEnd::Table => html.push_str("</table>"),
                TagEnd::TableHead | TagEnd::TableRow => html.push_str("</tr>"),
                TagEnd::TableCell => html.push_str("</td>"),
                _ => {}
            },
            Event::TaskListMarker(checked) => {
                html.push_str(if checked { "☑ " } else { "☐ " });
            }
            Event::Rule => html.push_str("<hr>"),
        }
        if !is_paragraph_end {
            last_paragraph_end = false;
        }
    }
    html
}

fn plain_body(source: &str, spoilers: &[String]) -> String {
    let source = source.replace(sages_core::ROOM_MENTION_LINK, "@room");
    let mut out = MENTION_MD
        .replace_all(&source, |caps: &regex::Captures| {
            let label = &caps[1];
            if label.starts_with('@') {
                label.to_string()
            } else {
                format!("@{label}")
            }
        })
        .into_owned();
    out = EMOTE_MD
        .replace_all(&out, |caps: &regex::Captures| caps[1].to_string())
        .into_owned();
    if !spoilers.is_empty() {
        let mut replaced = String::with_capacity(out.len());
        let mut cursor = 0usize;
        for found in SPOILER_RE.captures_iter(&out) {
            let range = found.get(0).unwrap().range();
            replaced.push_str(&out[cursor..range.start]);
            replaced.push_str("[Spoiler]");
            cursor = range.end;
        }
        replaced.push_str(&out[cursor..]);
        out = replaced;
    }
    MARKDOWN_ESCAPE.replace_all(&out, "$1").into_owned()
}

/// Parse composer text into the outgoing message pair. Returns `None` when
/// there is nothing to send.
pub fn parse_composer_markdown(text: &str) -> Option<ComposerMarkdown> {
    if text.trim().is_empty() {
        return None;
    }
    let (tokenized, spoilers) = tokenize_spoilers(text);
    let html = render_html(&tokenized);
    let formatted_body = restore_spoilers(&html, &spoilers);
    let plain = plain_body(text, &spoilers);
    if formatted_body.is_empty() || plain.trim().is_empty() {
        return None;
    }
    Some(ComposerMarkdown {
        formatted_body,
        plain_body: plain,
        has_spoilers: !spoilers.is_empty(),
    })
}

pub struct RichText {
    pub plain: String,
    pub html: Option<String>,
}

pub fn rich_text_from_markdown(text: &str) -> RichText {
    let plain = text.trim().to_owned();
    let Some(parsed) = parse_composer_markdown(&plain) else {
        return RichText { plain, html: None };
    };
    let html = (!parsed.has_spoilers).then_some(parsed.formatted_body);
    RichText {
        plain: parsed.plain_body.trim().to_owned(),
        html,
    }
}

/// Render a plain (unformatted) message body as display HTML. Used when the
/// event carries no `formatted_body`.
pub fn plain_body_to_html(text: &str) -> String {
    let (tokenized, spoilers) = tokenize_spoilers(text);
    restore_spoilers(&render_html(&tokenized), &spoilers)
}

pub(crate) fn mention_link_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut ranges: Vec<(usize, usize)> = MENTION_MD
        .find_iter(text)
        .map(|found| (found.start(), found.end()))
        .collect();
    for (start, _) in text.match_indices(sages_core::ROOM_MENTION_LINK) {
        ranges.push((start, start + sages_core::ROOM_MENTION_LINK.len()));
    }
    ranges
}

pub fn edit_draft(event: &sages_core::MessageEvent) -> String {
    let draft = if event.attachment.is_some() {
        super::format::media_caption(event).unwrap_or_default()
    } else {
        event.body.clone()
    };
    if !event.mentions_room {
        return draft;
    }
    let mut result = draft.clone();
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_' || ch == '@';
    for (start, _) in draft
        .match_indices("@room")
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        let end = start + "@room".len();
        if !draft[..start].chars().next_back().is_some_and(is_word)
            && !draft[end..].chars().next().is_some_and(is_word)
        {
            result.replace_range(start..end, sages_core::ROOM_MENTION_LINK);
        }
    }
    result
}

#[derive(Debug)]
pub struct RoomMentionDisplay;

#[derive(Clone, Debug)]
struct RoomMentionOffsets(Vec<(usize, usize)>);

impl repose_core::text::VisualTransformation for RoomMentionDisplay {
    fn filter(
        &self,
        source: &repose_core::text::AnnotatedString,
    ) -> repose_core::text::TransformedText {
        use sages_core::ROOM_MENTION_LINK;
        let mut display = String::new();
        let mut offsets = Vec::new();
        let mut cursor = 0;
        for (start, _) in source.text.match_indices(ROOM_MENTION_LINK) {
            display.push_str(&source.text[cursor..start]);
            offsets.push((start, display.len()));
            display.push_str("@room");
            cursor = start + ROOM_MENTION_LINK.len();
        }
        if offsets.is_empty() {
            return repose_core::text::TransformedText::new(
                source.clone(),
                std::boxed::Box::new(repose_core::text::IdentityOffsetMapping),
            );
        }
        display.push_str(&source.text[cursor..]);
        repose_core::text::TransformedText::new(
            display.into(),
            std::boxed::Box::new(RoomMentionOffsets(offsets)),
        )
    }
}

impl repose_core::text::OffsetMapping for RoomMentionOffsets {
    fn original_to_transformed(&self, offset: usize) -> usize {
        let hidden = sages_core::ROOM_MENTION_LINK.len() - "@room".len();
        let mut shift = 0;
        for &(original, display) in &self.0 {
            if offset < original {
                break;
            }
            if offset < original + sages_core::ROOM_MENTION_LINK.len() {
                return display + offset.saturating_sub(original + 1).min("@room".len());
            }
            shift += hidden;
        }
        offset - shift
    }

    fn transformed_to_original(&self, offset: usize) -> usize {
        let hidden = sages_core::ROOM_MENTION_LINK.len() - "@room".len();
        let mut shift = 0;
        for &(original, display) in &self.0 {
            if offset <= display {
                break;
            }
            if offset < display + "@room".len() {
                return original + 1 + offset - display;
            }
            shift += hidden;
        }
        offset + shift
    }

    fn clone_box(&self) -> std::boxed::Box<dyn repose_core::text::OffsetMapping> {
        std::boxed::Box::new(self.clone())
    }
}
