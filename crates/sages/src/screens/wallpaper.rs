use std::rc::Rc;

use repose_core::PaddingValues;
use repose_core::prelude::*;
use repose_core::{FontWeight, Sp};
use repose_material::Icon;
use repose_material::material3::{
    Button, ButtonConfig, IconButton, IconButtonConfig, LoadingIndicator, OutlinedButton, Scaffold,
    ScaffoldConfig, Slider, SliderConfig, TopAppBar, TopAppBarConfig,
};
use repose_ui::*;

use crate::l10n;
use crate::store::{
    Command, Store, WALLPAPER_MAX_BLUR, WALLPAPER_MAX_OPACITY, WALLPAPER_MIN_BLUR,
    WALLPAPER_MIN_OPACITY, WallpaperConfig,
};
use crate::symbols::Symbols;
use crate::theme;

fn wallpaper_preview(store: &Store, config: Option<&WallpaperConfig>, uploading: bool) -> View {
    let th = theme();
    let image = config
        .and_then(|config| config.url.as_deref())
        .and_then(|url| store.image_handle(&format!("{url}@1280")));
    if let Some(url) = config.and_then(|config| config.url.as_deref()) {
        store.request_image(url, 1280);
    }
    let content: View = match (config, image) {
        (Some(config), Some(handle)) => Image(
            Modifier::new()
                .fill_max_size()
                .alpha(config.opacity)
                .blur(Dp(config.blur)),
            handle,
        )
        .image_fit(repose_core::ImageFit::Cover),
        (Some(_), None) => Box(Modifier::new().fill_max_size()),
        (None, _) => Box(Modifier::new()
            .fill_max_size()
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::CENTER))
        .child(
            Text(l10n::text("wallpaper_none_title"))
                .type_style(th.typography.body_medium)
                .color(th.on_surface_variant),
        ),
    };
    let mut layers = vec![content];
    if uploading {
        layers.push(
            Box(Modifier::new()
                .fill_max_size()
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(LoadingIndicator(None, Default::default())),
        );
    }
    ZStack(
        Modifier::new()
            .fill_max_width()
            .max_width(Dp(340.0))
            .aspect_ratio(0.75)
            .align_self(AlignSelf::CENTER)
            .clip_rounded(Dp(16.0))
            .background(th.surface_container),
    )
    .with_children(layers)
}

fn slider_row(
    label: String,
    value: f32,
    range: (f32, f32),
    key_prefix: &str,
    on_change: Rc<dyn Fn(f32)>,
) -> View {
    let dragging = remember_with_key(format!("wallpaper-slider:{key_prefix}:{label}"), || {
        signal(value)
    });
    let is_dragging = remember_with_key(
        format!("wallpaper-slider-drag:{key_prefix}:{label}"),
        || signal(false),
    );
    let shown = if is_dragging.get() {
        dragging.get()
    } else {
        value
    };
    let drag = dragging.clone();
    let drag_state = is_dragging.clone();
    let finish_drag = dragging;
    let finish_state = is_dragging;
    Row(Modifier::new()
        .fill_max_width()
        .min_height(Dp(72.0))
        .padding_values(PaddingValues {
            left: Dp(16.0),
            right: Dp(16.0),
            top: Dp(8.0),
            bottom: Dp(8.0),
        })
        .align_items(AlignItems::CENTER))
    .child(
        Column(
            Modifier::new()
                .weight(1.0)
                .justify_content(JustifyContent::CENTER),
        )
        .child((
            Text(label).type_style(theme().typography.body_large),
            Slider(
                shown,
                range,
                None,
                move |v| {
                    drag.set(v);
                    drag_state.set(true);
                },
                SliderConfig {
                    on_value_change_finished: Some(Rc::new(move || {
                        finish_state.set(false);
                        on_change(finish_drag.get());
                    })),
                    ..Default::default()
                },
            ),
        )),
    )
}

pub fn wallpaper_screen(store: Rc<Store>, room_id: Option<String>) -> View {
    let th = theme();
    let global = store.wallpaper.get();
    let rooms = store.room_wallpapers.get();
    let override_config = room_id.as_ref().and_then(|id| rooms.get(id)).cloned();
    let config = override_config.clone().or_else(|| global.clone());
    let inherits_global = room_id.is_some() && override_config.is_none();
    let back = store.clone();

    let bar = TopAppBar(
        Text(l10n::text("setting_chat_wallpaper"))
            .type_style(th.typography.title_large)
            .font_weight(FontWeight::SEMI_BOLD),
        None,
        Some(IconButton(
            Icon(Symbols::arrow_back).size(Sp(24.0)),
            move || back.pop_route(),
            IconButtonConfig::default(),
        )),
        vec![],
        TopAppBarConfig {
            modifier: Modifier::new().fill_max_width(),
            ..Default::default()
        },
    );

    let mut children: Vec<View> = Vec::new();

    let uploading = store.wallpaper_uploading.get();
    children.push(wallpaper_preview(&store, config.as_ref(), uploading));

    if config.is_none() {
        children.push(
            Text(l10n::text("wallpaper_none_subtitle"))
                .type_style(th.typography.body_small)
                .color(th.on_surface_variant),
        );
    }
    if inherits_global && config.is_some() {
        children.push(
            Text(l10n::text("wallpaper_using_global"))
                .type_style(th.typography.body_small)
                .color(th.on_surface_variant),
        );
    }

    let choose_store = store.clone();
    let choose_room = room_id.clone();
    let choose_label = if config.is_some() {
        l10n::text("wallpaper_change_image")
    } else {
        l10n::text("wallpaper_choose_image")
    };
    children.push(Button(
        Modifier::new().fill_max_width(),
        move || {
            let (store, room) = (choose_store.clone(), choose_room.clone());
            crate::platform::pick_file(
                "Images".into(),
                &["png", "jpg", "jpeg", "gif", "webp", "bmp"],
                move |path| {
                    let mime = match path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_ascii_lowercase())
                        .as_deref()
                    {
                        Some("png") => "image/png",
                        Some("jpg") | Some("jpeg") => "image/jpeg",
                        Some("gif") => "image/gif",
                        Some("webp") => "image/webp",
                        _ => "image/png",
                    };
                    let _ = store.commands.send(Command::UploadWallpaperImage {
                        path: path.to_string_lossy().into_owned(),
                        mime: mime.into(),
                        room_id: room,
                    });
                },
            );
        },
        ButtonConfig {
            enabled: !uploading,
            ..Default::default()
        },
        move || Text(choose_label.clone()),
    ));

    if let Some(config) = config.clone() {
        let opacity_store = store.clone();
        let opacity_room = room_id.clone();
        children.push(slider_row(
            l10n::text("wallpaper_opacity"),
            config.opacity,
            (WALLPAPER_MIN_OPACITY, WALLPAPER_MAX_OPACITY),
            &room_id.clone().unwrap_or_default(),
            Rc::new(move |opacity| {
                let _ = opacity_store.commands.send(Command::SetWallpaperOpacity {
                    opacity,
                    room_id: opacity_room.clone(),
                });
            }),
        ));
        let blur_store = store.clone();
        let blur_room = room_id.clone();
        children.push(slider_row(
            l10n::text("wallpaper_blur"),
            config.blur,
            (WALLPAPER_MIN_BLUR, WALLPAPER_MAX_BLUR),
            &room_id.clone().unwrap_or_default(),
            Rc::new(move |blur| {
                let _ = blur_store.commands.send(Command::SetWallpaperBlur {
                    blur,
                    room_id: blur_room.clone(),
                });
            }),
        ));
    }

    if room_id.is_some() && config.is_some() {
        let none_store = store.clone();
        let none_room = room_id.clone().unwrap();
        children.push(OutlinedButton(
            Modifier::new().fill_max_width(),
            move || {
                let _ = none_store.commands.send(Command::DisableWallpaperForRoom {
                    room_id: none_room.clone(),
                });
            },
            ButtonConfig::default(),
            || Text(l10n::text("wallpaper_room_none")),
        ));
    }
    if room_id.is_some() && override_config.is_some() {
        let reset_store = store.clone();
        let reset_room = room_id.clone().unwrap();
        children.push(OutlinedButton(
            Modifier::new().fill_max_width(),
            move || {
                let _ = reset_store.commands.send(Command::RemoveWallpaper {
                    room_id: Some(reset_room.clone()),
                });
            },
            ButtonConfig::default(),
            || Text(l10n::text("wallpaper_reset_to_global")),
        ));
    }
    if room_id.is_none() && config.is_some() {
        let remove_store = store.clone();
        children.push(OutlinedButton(
            Modifier::new().fill_max_width(),
            move || {
                let _ = remove_store
                    .commands
                    .send(Command::RemoveWallpaper { room_id: None });
            },
            ButtonConfig {
                content_color: Some(theme().error),
                ..Default::default()
            },
            || {
                Row(Modifier::new()
                    .gap(theme::spacing::SM)
                    .align_items(AlignItems::CENTER))
                .child((
                    Icon(Symbols::delete).size(Sp(24.0)),
                    Text(l10n::text("wallpaper_remove")),
                ))
            },
        ));
    }

    super::layout::page(
        bar,
        super::layout::scrolling(
            "wallpaper:controls",
            Column(
                Modifier::new()
                    .fill_max_width()
                    .padding(theme::spacing::LG)
                    .gap(theme::spacing::MD),
            )
            .with_children(children),
        ),
        None,
    )
}
