use repose_core::prelude::*;
use repose_material::material3::Surface;
use repose_ui::{Box, Image, ImageExt, Text, TextStyle as _, ViewExt};

use crate::store::Store;

pub fn initials(name: &str) -> String {
    let clean = name.trim();
    if let Some(localpart) = clean.strip_prefix('@') {
        let local = localpart.split(':').next().unwrap_or(localpart);
        return local.chars().take(2).collect::<String>().to_uppercase();
    }
    let words: Vec<&str> = clean.split(' ').filter(|w| !w.is_empty()).collect();
    match words.as_slice() {
        [] => "?".to_string(),
        [single] => single.chars().take(2).collect::<String>().to_uppercase(),
        [first, second, ..] => {
            let a = first.chars().next().unwrap_or('?');
            let b = second.chars().next().unwrap_or('?');
            format!("{a}{b}").to_uppercase()
        }
    }
}

pub const AVATAR_PX: u32 = 96;

/// Round letter-avatar, falling back to the mxc image when it finishes loading.
pub fn avatar(
    store: &Store,
    name: &str,
    avatar_url: Option<&str>,
    size: Dp,
    container: Color,
    content: Color,
) -> View {
    shaped_avatar(
        store,
        name,
        avatar_url,
        size,
        Dp(size.0 / 2.0),
        container,
        content,
    )
}

pub fn shaped_avatar(
    store: &Store,
    name: &str,
    avatar_url: Option<&str>,
    size: Dp,
    clip: Dp,
    container: Color,
    content: Color,
) -> View {
    if let Some(url) = avatar_url {
        if url.starts_with("mxc://") {
            let key = format!("{url}@{AVATAR_PX}");
            if let Some(handle) = store.image_handle(&key) {
                return Image(Modifier::new().size(size, size).clip_rounded(clip), handle)
                    .image_fit(repose_core::ImageFit::Cover);
            }
            store.request_image(url, AVATAR_PX);
        }
    }

    let font_size = Sp((size.0 * 0.45).max(11.0));
    Surface(
        repose_material::material3::SurfaceConfig {
            color: container,
            content_color: content,
            shape_radius: clip,
            modifier: Modifier::new().size(size, size),
            ..Default::default()
        },
        || {
            Box(Modifier::new()
                .fill_max_size()
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(
                Text(initials(name))
                    .size(font_size)
                    .font_weight(repose_core::FontWeight::BOLD)
                    .color(content)
                    .single_line(),
            )
        },
    )
}
