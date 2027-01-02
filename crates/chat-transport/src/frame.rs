pub fn take_line(buffer: &mut String) -> Option<String> {
    let end = buffer.find('\n')?;
    let mut line: String = buffer.drain(..=end).collect();
    while line.ends_with(['\r', '\n']) {
        line.pop();
    }
    Some(line)
}

pub fn take_element(buffer: &mut String) -> Option<String> {
    loop {
        let trimmed = buffer.trim_start();
        if trimmed.is_empty() {
            return None;
        }
        let offset = buffer.len() - trimmed.len();
        if trimmed.starts_with("<?") {
            let end = trimmed.find("?>")? + 2 + offset;
            buffer.drain(..end);
            continue;
        }
        if trimmed.starts_with("<!--") {
            let end = trimmed.find("-->")? + 3 + offset;
            buffer.drain(..end);
            continue;
        }
        if trimmed.starts_with("<stream:stream")
            || trimmed.starts_with("</stream:stream")
            || trimmed.starts_with("<open")
            || trimmed.starts_with("<close")
        {
            let end = trimmed.find('>')? + 1 + offset;
            buffer.drain(..end);
            continue;
        }
        let end = top_level_end(buffer, offset)?;
        return Some(buffer.drain(..end).collect());
    }
}

fn top_level_end(buffer: &str, start: usize) -> Option<usize> {
    let bytes = buffer.as_bytes();
    let mut index = start;
    let mut depth = 0usize;
    let mut quote = 0u8;
    while index < bytes.len() {
        let ch = bytes[index];
        if quote != 0 {
            if ch == quote {
                quote = 0;
            }
            index += 1;
            continue;
        }
        if ch == b'"' || ch == b'\'' {
            quote = ch;
            index += 1;
            continue;
        }
        if bytes[index..].starts_with(b"</") {
            depth = depth.saturating_sub(1);
            let end = buffer[index..].find('>')? + index + 1;
            if depth == 0 {
                return Some(end);
            }
            index = end;
            continue;
        }
        if ch == b'<' {
            if bytes[index..].starts_with(b"<?") {
                index = buffer[index..].find("?>")? + index + 2;
                continue;
            }
            if bytes[index..].starts_with(b"<!--") {
                index = buffer[index..].find("-->")? + index + 3;
                continue;
            }
            let end = buffer[index..].find('>')? + index;
            let tag = &buffer[index..=end];
            if !tag.trim_end().ends_with("/>") {
                depth += 1;
            }
            if depth == 0 {
                return Some(end + 1);
            }
            index = end + 1;
            continue;
        }
        index += 1;
    }
    None
}
