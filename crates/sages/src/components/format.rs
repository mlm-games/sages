use chrono::{DateTime, Local, TimeZone, Timelike, Utc};

use sages_core::MessageEvent;

use crate::l10n;

pub fn local_now() -> DateTime<Local> {
    #[cfg(target_family = "wasm")]
    {
        let utc_ms = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let utc = DateTime::<Utc>::from_timestamp_millis(utc_ms).unwrap_or_default();
        let offset_min = js_sys::Date::from(utc).get_timezone_offset() as i32;
        let shifted = utc_ms - i64::from(offset_min) * 60_000;
        let naive = DateTime::<Utc>::from_timestamp_millis(shifted)
            .unwrap_or_default()
            .naive_utc();
        match Local.from_local_datetime(&naive).single() {
            Some(local) => local,
            None => utc.with_timezone(&Local),
        }
    }
    #[cfg(not(target_family = "wasm"))]
    {
        Local::now()
    }
}

const GROUP_WINDOW_MS: u64 = 5 * 60 * 1000;

pub fn pad2(value: u32) -> String {
    format!("{value:02}")
}

fn month_abbr(month: u32) -> &'static str {
    match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        12 => "Dec",
        _ => "?",
    }
}

pub fn local_from_epoch_ms(epoch_ms: i64) -> Option<chrono::DateTime<Local>> {
    #[cfg(target_family = "wasm")]
    {
        let utc = DateTime::<Utc>::from_timestamp_millis(epoch_ms)?;
        let offset_min = js_sys::Date::from(utc).get_timezone_offset() as i32;
        let shifted = epoch_ms - i64::from(offset_min) * 60_000;
        let naive = DateTime::<Utc>::from_timestamp_millis(shifted)?.naive_utc();
        Local.from_local_datetime(&naive).single().or_else(|| {
            let utc2 = DateTime::<Utc>::from_timestamp_millis(epoch_ms)?;
            Some(utc2.with_timezone(&Local))
        })
    }
    #[cfg(not(target_family = "wasm"))]
    {
        Local.timestamp_millis_opt(epoch_ms).single()
    }
}

pub fn local_from_naive(naive: &chrono::NaiveDateTime) -> Option<chrono::DateTime<Local>> {
    #[cfg(target_family = "wasm")]
    {
        let utc_ms = naive.and_utc().timestamp_millis();
        let offset_min = js_sys::Date::from(naive.and_utc()).get_timezone_offset() as i32;
        let shifted = utc_ms - i64::from(offset_min) * 60_000;
        let shifted_naive = DateTime::<Utc>::from_timestamp_millis(shifted)?.naive_utc();
        Local
            .from_local_datetime(&shifted_naive)
            .single()
            .or_else(|| Some(naive.and_utc().with_timezone(&Local)))
    }
    #[cfg(not(target_family = "wasm"))]
    {
        Local.from_local_datetime(naive).earliest()
    }
}

fn local_datetime(epoch_ms: u64) -> chrono::DateTime<Local> {
    #[cfg(target_family = "wasm")]
    {
        let secs = (epoch_ms / 1000) as i64;
        let utc = DateTime::<Utc>::from_timestamp(secs, ((epoch_ms % 1000) * 1_000_000) as u32)
            .unwrap_or_default();
        let offset_min = js_sys::Date::from(utc).get_timezone_offset() as i32;
        let shifted = utc.timestamp_millis() - i64::from(offset_min) * 60_000;
        let naive = DateTime::<Utc>::from_timestamp_millis(shifted)
            .unwrap_or_default()
            .naive_utc();
        return Local
            .from_local_datetime(&naive)
            .single()
            .unwrap_or_else(|| utc.with_timezone(&Local));
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let secs = (epoch_ms / 1000) as i64;
        let nanos = ((epoch_ms % 1000) * 1_000_000) as u32;
        Local
            .timestamp_opt(secs, nanos)
            .single()
            .unwrap_or_else(|| Local.timestamp_opt(0, 0).single().unwrap())
    }
}

pub fn format_clock_time(hour: u32, minute: u32, use_24_hour: bool) -> String {
    if use_24_hour {
        return format!("{}:{}", pad2(hour), pad2(minute));
    }
    let hour12 = match hour {
        0 => 12,
        h if h > 12 => h - 12,
        h => h,
    };
    let marker = l10n::text(if hour < 12 { "time_am" } else { "time_pm" });
    l10n::text_with(
        "time_12h_format",
        &[&hour12.to_string(), &pad2(minute), &marker],
    )
}

pub fn format_time(epoch_ms: u64, use_24_hour: bool) -> String {
    let dt = local_datetime(epoch_ms);
    format_clock_time(dt.hour(), dt.minute(), use_24_hour)
}

fn day_label(dt: chrono::DateTime<Local>) -> String {
    let today = crate::components::format::local_now().date_naive();
    let yesterday = today.pred_opt().unwrap_or(today);
    let date = dt.date_naive();
    if date == today {
        l10n::text("today")
    } else if date == yesterday {
        l10n::text("yesterday")
    } else {
        format!(
            "{} {} {}",
            date.format("%-d"),
            month_abbr(date.format("%m").to_string().parse().unwrap_or(0)),
            date.format("%Y")
        )
    }
}

pub fn format_date(epoch_ms: u64) -> String {
    day_label(local_datetime(epoch_ms))
}

pub fn format_pinned_timestamp(epoch_ms: u64, use_24_hour: bool) -> String {
    let dt = local_datetime(epoch_ms);
    let today = crate::components::format::local_now().date_naive();
    let date = dt.date_naive();
    let time = format_clock_time(dt.hour(), dt.minute(), use_24_hour);
    if date == today {
        return time;
    }
    let day = if date == today.pred_opt().unwrap_or(today) {
        l10n::text("yesterday")
    } else {
        format!(
            "{} {} {}",
            date.format("%-d"),
            month_abbr(date.format("%m").to_string().parse().unwrap_or(0)),
            date.format("%Y")
        )
    };
    format!("{time} ({day})")
}

pub fn waveform_bars(samples: &[f32], count: usize) -> Vec<f32> {
    if samples.is_empty() {
        vec![0.2; count]
    } else if samples.len() <= count {
        let mut padded = samples.to_vec();
        padded.resize(count, 0.2);
        padded
    } else {
        let step = samples.len() as f32 / count as f32;
        (0..count)
            .map(|i| {
                let start = (i as f32 * step) as usize;
                let end = (((i + 1) as f32 * step) as usize).min(samples.len());
                if start < samples.len() {
                    let slice = &samples[start..end.max(start + 1)];
                    slice.iter().sum::<f32>() / slice.len() as f32
                } else {
                    0.2
                }
            })
            .collect()
    }
}

pub fn format_duration(ms: u64) -> String {
    let secs = (ms / 1000) as u64;
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}:{}:{}", pad2(m as u32), pad2(s as u32))
    } else {
        format!("{m}:{}", pad2(s as u32))
    }
}

pub fn month_year_label(epoch_ms: u64) -> String {
    let dt = local_datetime(epoch_ms);
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let m = MONTHS[(dt.format("%m").to_string().parse::<usize>().unwrap_or(1))
        .saturating_sub(1)
        .min(11)];
    format!("{m} {}", dt.format("%Y"))
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    if bytes < 1024 * 1024 {
        return format!("{} KB", bytes / 1024);
    }
    if bytes < 1024 * 1024 * 1024 {
        return format!("{} MB", bytes / (1024 * 1024));
    }
    format!("{} GB", bytes / (1024 * 1024 * 1024))
}

pub fn format_duration_ms(duration_ms: Option<u64>) -> Option<String> {
    let total_seconds = (duration_ms? / 1000) as u64;
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let seconds = total_seconds % 60;
    if hours > 0 {
        Some(format!(
            "{}:{}:{}",
            pad2(hours as u32),
            pad2(minutes as u32),
            pad2(seconds as u32)
        ))
    } else {
        Some(format!("{}:{}", pad2(minutes as u32), pad2(seconds as u32)))
    }
}

pub fn format_absolute_datetime(epoch_ms: u64) -> String {
    local_datetime(epoch_ms)
        .format("%Y-%m-%d %H:%M")
        .to_string()
}

pub fn format_dimensions(width: Option<u32>, height: Option<u32>) -> Option<String> {
    match (width, height) {
        (Some(w), Some(h)) => Some(format!("{w}×{h}")),
        _ => None,
    }
}

pub fn format_typing_text(users: &[String]) -> String {
    match users.len() {
        0 => String::new(),
        1 => l10n::text_with("typing_one", &[users[0].as_str()]),
        2 => l10n::text_with("typing_two", &[users[0].as_str(), users[1].as_str()]),
        n => l10n::text_with(
            "typing_many",
            &[users[0].as_str(), users[1].as_str(), &(n - 2).to_string()],
        ),
    }
}

pub fn format_timeline_date(epoch_ms: u64, today_label: &str, yesterday_label: &str) -> String {
    let dt = local_datetime(epoch_ms);
    let today = crate::components::format::local_now().date_naive();
    let yesterday = today.pred_opt().unwrap_or(today);
    let date = dt.date_naive();
    if date == today {
        today_label.to_string()
    } else if date == yesterday {
        yesterday_label.to_string()
    } else {
        format!(
            "{} {} {}",
            date.format("%-d"),
            month_abbr(date.format("%m").to_string().parse().unwrap_or(0)),
            date.format("%Y")
        )
    }
}

pub fn readable_enum_name(raw: &str) -> String {
    if raw.trim().is_empty() {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len() + 4);
    let mut prev_lower = false;
    for ch in raw.chars() {
        if ch == '_' {
            out.push(' ');
            prev_lower = false;
            continue;
        }
        if prev_lower && ch.is_ascii_uppercase() {
            out.push(' ');
        }
        out.push(ch.to_ascii_lowercase());
        prev_lower = ch.is_ascii_lowercase() || ch.is_ascii_digit();
    }
    let mut chars = out.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => out,
    }
}

pub fn is_same_message_group(first: &MessageEvent, second: &MessageEvent) -> bool {
    let delta = second.timestamp_ms.saturating_sub(first.timestamp_ms);
    if first.sender != second.sender
        || second.timestamp_ms < first.timestamp_ms
        || delta >= GROUP_WINDOW_MS
    {
        return false;
    }
    local_datetime(first.timestamp_ms).date_naive()
        == local_datetime(second.timestamp_ms).date_naive()
}

pub fn format_display_name(mxid: &str) -> String {
    let local = mxid
        .strip_prefix('@')
        .unwrap_or(mxid)
        .split(':')
        .next()
        .unwrap_or(mxid);
    let mut chars = local.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => local.to_string(),
    }
}

pub fn is_media_caption(event: &MessageEvent) -> bool {
    let Some(info) = &event.attachment else {
        return false;
    };
    let body = event.body.trim();
    if body.is_empty() {
        return false;
    }
    info.file_name
        .as_deref()
        .map(str::trim)
        .is_none_or(|name| body != name)
}

pub fn media_caption(event: &MessageEvent) -> Option<String> {
    is_media_caption(event).then(|| event.body.trim().to_string())
}

pub fn is_forwardable(event: &MessageEvent) -> bool {
    matches!(
        event.event_type,
        sages_core::EventType::Message
            | sages_core::EventType::Emote
            | sages_core::EventType::Sticker
            | sages_core::EventType::Location
    )
}

pub fn can_cancel_send(event: &MessageEvent) -> bool {
    event.event_id.is_empty() && event.txn_id.as_deref().is_some_and(|t| !t.is_empty())
}

pub fn is_editable_by(event: &MessageEvent, my_user_id: Option<&str>) -> bool {
    let Some(me) = my_user_id else {
        return false;
    };
    if event.sender != me
        || event.is_redacted
        || event.send_state == Some(sages_core::SendState::Failed)
        || event.event_id.is_empty()
        || event.sticker.is_some()
        || matches!(
            event.event_type,
            sages_core::EventType::Location | sages_core::EventType::LiveLocation
        )
    {
        return false;
    }
    if event.event_type == sages_core::EventType::Poll {
        return event.poll_data.as_ref().is_some_and(|p| !p.is_ended);
    }
    true
}

pub fn display_preview(event: &MessageEvent) -> String {
    if event.is_redacted {
        return l10n::text("message_deleted");
    }
    if event.utd.is_some() {
        return l10n::text("unable_to_decrypt_this_message");
    }
    if let Some(caption) = media_caption(event) {
        return caption;
    }
    if event.event_type == sages_core::EventType::CallInvite {
        return l10n::text("call");
    }
    if event.event_type == sages_core::EventType::CallNotification {
        let body = &event.body;
        if body.to_ascii_lowercase().contains("video") {
            return l10n::text("video_call");
        }
        if body.to_ascii_lowercase().contains("audio")
            || body.to_ascii_lowercase().contains("voice")
        {
            return l10n::text("voice_call");
        }
        return l10n::text("call");
    }
    if event.sticker.is_some() {
        return l10n::text("picker_sticker");
    }
    if let Some(poll) = &event.poll_data {
        return poll.question.clone();
    }
    let Some(att) = &event.attachment else {
        return event.body.clone();
    };
    match att.kind {
        sages_core::AttachmentKind::Image => l10n::text("image"),
        sages_core::AttachmentKind::Video => l10n::text("video"),
        sages_core::AttachmentKind::Audio => {
            if att.is_voice == Some(true) {
                l10n::text("voice_message")
            } else {
                att.file_name
                    .clone()
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| l10n::text("audio"))
            }
        }
        sages_core::AttachmentKind::File => att
            .file_name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| l10n::text("file")),
    }
}

pub fn display_preview_compact(event: &MessageEvent) -> String {
    display_preview(event)
        .replace(['\n', '\r'], " ")
        .trim()
        .to_string()
}
