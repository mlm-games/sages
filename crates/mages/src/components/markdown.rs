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

    for event in parser {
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
                Tag::Paragraph => html.push_str("<p>"),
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
                Tag::Image { dest_url, .. } => {
                    let url = dest_url.to_string();
                    if url.starts_with("mxc://") {
                        html.push_str(&format!(
                            "<img src=\"{}\" alt=\"emote\" height=\"32\">",
                            escape_attr(&url)
                        ));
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
                TagEnd::Paragraph => html.push_str("</p>"),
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
                TagEnd::Image => {}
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
    }
    html
}

fn plain_body(source: &str, spoilers: &[String]) -> String {
    let mut out = MENTION_MD
        .replace_all(source, |caps: &regex::Captures| {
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

/// Render a plain (unformatted) message body as display HTML. Used when the
/// event carries no `formatted_body`.
pub fn plain_body_to_html(text: &str) -> String {
    let (tokenized, spoilers) = tokenize_spoilers(text);
    restore_spoilers(&render_html(&tokenized), &spoilers)
}
