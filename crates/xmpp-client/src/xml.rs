pub fn wrap_frame(frame: &str) -> Option<String> {
    let trimmed = frame.trim();
    if trimmed.is_empty()
        || !trimmed.starts_with('<')
        || trimmed.starts_with("<?")
        || trimmed.starts_with("<!--")
        || trimmed.starts_with("<open")
        || trimmed.starts_with("<close")
        || trimmed.starts_with("<stream:stream")
        || trimmed.starts_with("</stream:stream")
    {
        return None;
    }
    Some(format!(
        "<x:root xmlns='jabber:client' xmlns:stream='http://etherx.jabber.org/streams' xmlns:x='urn:xmpp:wrapper'>{trimmed}</x:root>"
    ))
}

pub fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}
