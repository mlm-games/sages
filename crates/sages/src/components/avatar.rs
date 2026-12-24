use std::cell::{Cell, RefCell};
use std::rc::Rc;

use repose_core::Alignment;
use repose_core::gesture::TransformableState;
use repose_core::prelude::*;
use repose_material::Icon;
use repose_material::material3::{
    CircularProgressIndicator, CircularProgressIndicatorConfig, Surface,
};
use repose_material::ripple::{RippleConfig, ripple};
use repose_ui::anim::animate_f32_snapping;
use repose_ui::{Box, Center, Column, Image, ImageExt, Row, Text, TextStyle as _, ViewExt, ZStack};

use crate::store::Store;
use crate::symbols::Symbols;
use crate::theme;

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

/// Requested thumbnail size for an avatar shown at `size`: the physical pixel
/// size, bucketed to powers of two so the cache has a handful of keys.
pub fn avatar_px(size: Dp) -> u32 {
    let density = repose_core::locals::effective_density_scale();
    let needed = (size.0 * density).ceil().max(1.0) as u32;
    needed.clamp(48, 512).next_power_of_two().min(512)
}

const AVATAR_PALETTE: [(u32, u32); 8] = [
    (0xC6F68D, 0x213600),
    (0x8FE8C8, 0x003828),
    (0x8FE3F0, 0x00363C),
    (0xB3D1FF, 0x001E4A),
    (0xD6B8FF, 0x2A0066),
    (0xFFB3CE, 0x4A0026),
    (0xFFC894, 0x4A2600),
    (0xF2DE8A, 0x3D3200),
];

fn rgb(hex: u32) -> Color {
    Color::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub fn avatar_colors_for(key: &str) -> (Color, Color) {
    let mut hash: i32 = -0x7EE3623B;
    for byte in key.as_bytes() {
        hash = (hash ^ (*byte as i32)).wrapping_mul(0x01000193);
    }
    let (container, content) = AVATAR_PALETTE[((hash & i32::MAX) as usize) % AVATAR_PALETTE.len()];
    (rgb(container), rgb(content))
}

pub fn palette_avatar(
    store: &Store,
    name: &str,
    avatar_url: Option<&str>,
    size: Dp,
    key: &str,
) -> View {
    let (container, content) = avatar_colors_for(key);
    avatar(store, name, avatar_url, size, container, content)
}

pub fn editable_avatar(photo: View, size: Dp, on_edit: impl Fn() + 'static) -> View {
    let badge_size = (size * 0.32).coerce_in(Dp(20.0), Dp(40.0));
    let badge = Center(
        Modifier::new()
            .size(badge_size, badge_size)
            .clip_rounded(badge_size * 0.5)
            .background(theme().primary)
            .indication(ripple(RippleConfig::default()))
            .clickable()
            .on_click(on_edit)
            .semantics(
                Semantics::new(Role::Button).with_label(crate::l10n::text("profile_change_photo")),
            ),
    )
    .child(
        Icon(Symbols::photo_camera)
            .size((badge_size * 0.6).to_sp())
            .color(theme().on_primary),
    );
    Box(Modifier::new()
        .size(size, size)
        .content_alignment(Alignment::BottomEnd))
    .child((photo, badge))
}

#[cfg(test)]
#[test]
fn edit_badge_centers_the_camera_at_every_avatar_size() {
    with_text_scale(TextScale(1.5), || {
        for (avatar, badge) in [(128.0, 40.0), (80.0, 25.6), (48.0, 20.0)] {
            let size = Dp(avatar);
            let photo = Box(Modifier::new().size(size, size));
            let view = Column(Modifier::new()).child(editable_avatar(photo, size, || {}));
            let (scene, hits, _) = repose_ui::layout::LayoutEngine::new().layout_frame(
                &view,
                (200, 200),
                &Default::default(),
                &Default::default(),
                None,
            );
            let target = hits.iter().find(|hit| hit.on_click.is_some()).unwrap().rect;
            let (icon, font) = scene
                .nodes
                .iter()
                .find_map(|node| match node {
                    SceneNode::Text { rect, size, .. } => Some((*rect, size.0)),
                    _ => None,
                })
                .unwrap();
            eprintln!("{avatar}: badge {target:?}, icon {icon:?} font {font}");
            assert!((target.w - badge).abs() < 0.5 && (target.h - badge).abs() < 0.5);
            assert!((target.x + target.w - avatar).abs() < 0.5);
            assert!((target.y + target.h - avatar).abs() < 0.5);
            assert!((icon.x + icon.w / 2.0 - target.x - target.w / 2.0).abs() < 0.5);
            assert!((icon.y + icon.h / 2.0 - target.y - target.h / 2.0).abs() < 0.5);
            assert!((font - badge * 0.6).abs() < 0.5);
        }
    });
}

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
            let px = avatar_px(size);
            let animate_all =
                store.settings.get().animate_list_avatars && !store.settings.get().reduce_motion;
            let key = if animate_all {
                Store::file_image_key(url, px)
            } else {
                format!("{url}@{px}")
            };
            let handle = if animate_all {
                store.animated_image_handle(&key)
            } else {
                store.image_handle(&key)
            };
            if let Some(handle) = handle {
                return Image(Modifier::new().size(size, size).clip_rounded(clip), handle)
                    .image_fit(repose_core::ImageFit::Cover);
            }
            if animate_all {
                store.request_image_file(url, px);
            } else {
                store.request_image(url, px);
            }
        }
    }

    let th = theme();
    let (font_size, line_height) = if size >= theme::sizes::AVATAR_LARGE {
        (th.typography.title_large.font_size, None)
    } else if size >= theme::sizes::AVATAR_MEDIUM {
        (th.typography.title_medium.font_size, None)
    } else if size >= theme::sizes::AVATAR_SMALL {
        (th.typography.label_large.font_size, None)
    } else {
        (Sp(size.0 * 0.45), Some(Sp(size.0 * 0.55)))
    };
    Surface(
        repose_material::material3::SurfaceConfig {
            color: container,
            content_color: Some(content),
            shape_radius: clip,
            modifier: Modifier::new().size(size, size),
            ..Default::default()
        },
        || {
            Box(Modifier::new()
                .fill_max_size()
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child({
                let text = Text(initials(name))
                    .size(font_size)
                    .font_weight(repose_core::FontWeight::BOLD)
                    .color(content)
                    .single_line();
                match line_height {
                    Some(height) => text.line_height(height),
                    None => text,
                }
            })
        },
    )
}

pub fn avatar_viewer_overlay(store: Rc<Store>) -> View {
    let viewer = store.avatar_viewer.get();
    let th = theme();
    let scale: Rc<Cell<f32>> = remember_with_key("avatar-viewer:scale", || Cell::new(1.0));
    let offset: Rc<Cell<Vec2>> =
        remember_with_key("avatar-viewer:offset", || Cell::new(Vec2::ZERO));
    let bounds: Rc<Cell<Vec2>> = remember_with_key("avatar-viewer:bounds", || {
        Cell::new(Vec2 { x: 1.0, y: 1.0 })
    });
    let dismiss: Rc<Cell<f32>> = remember_with_key("avatar-viewer:dismiss", || Cell::new(0.0));
    let dragging: Rc<Cell<bool>> = remember_with_key("avatar-viewer:dragging", || Cell::new(false));
    let chrome: Rc<Signal<bool>> = remember_with_key("avatar-viewer:chrome", || signal(true));
    let was_open: Rc<Cell<bool>> = remember_with_key("avatar-viewer:was-open", || Cell::new(false));
    let reset_viewer = || {
        scale.set(1.0);
        offset.set(Vec2::ZERO);
        dismiss.set(0.0);
        chrome.set(true);
    };
    let Some((url, name)) = viewer else {
        if was_open.replace(false) {
            reset_viewer();
        }
        return Box(Modifier::new());
    };
    if !was_open.replace(true) {
        reset_viewer();
    }
    let scope = repose_core::scope_cache::current_scope_key().unwrap_or_default();
    let transforms = {
        let scale = scale.clone();
        let offset = offset.clone();
        let bounds = bounds.clone();
        let scope = scope.clone();
        remember_with_key("avatar-viewer:transform", move || {
            TransformableState::new(move |zoom_change, pan_or_center, _rotation| {
                if (zoom_change - 1.0).abs() > f32::EPSILON {
                    let current = scale.get();
                    let next = (current * zoom_change).clamp(1.0, 5.0);
                    if (next - current).abs() > f32::EPSILON {
                        let b = bounds.get();
                        let center = Vec2 {
                            x: b.x / 2.0,
                            y: b.y / 2.0,
                        };
                        let o = offset.get();
                        offset.set(Vec2 {
                            x: o.x + (pan_or_center.x - center.x - o.x) * (1.0 - next / current),
                            y: o.y + (pan_or_center.y - center.y - o.y) * (1.0 - next / current),
                        });
                        scale.set(next);
                    }
                } else if scale.get() > 1.01 {
                    offset.set(offset.get() + pan_or_center);
                }
                repose_core::scope_cache::mark_scope_dirty(&scope);
            })
        })
    };
    let spec = AnimationSpec::spring(SpringSpec::new(1.0, 1500.0));
    let anim_scale = animate_f32_snapping(
        "avatar-viewer:scale",
        scale.get(),
        dragging.get(),
        spec.clone(),
    );
    let anim_x = animate_f32_snapping(
        "avatar-viewer:offx",
        offset.get().x,
        dragging.get(),
        spec.clone(),
    );
    let anim_y = animate_f32_snapping(
        "avatar-viewer:offy",
        offset.get().y,
        dragging.get(),
        spec.clone(),
    );
    let anim_dismiss =
        animate_f32_snapping("avatar-viewer:dismiss", dismiss.get(), dragging.get(), spec);
    let viewer_key = Store::file_image_key(&url, 512);
    let handle = store.animated_image_handle(&viewer_key).or_else(|| {
        store.request_image_file(&url, 512);
        None
    });
    let content: View = if let Some(handle) = handle {
        Image(Modifier::new().fill_max_size(), handle).image_fit(repose_core::ImageFit::Contain)
    } else {
        Center(Modifier::new().fill_max_size()).child(CircularProgressIndicator(
            None,
            CircularProgressIndicatorConfig {
                modifier: Modifier::new().size(Dp(32.0), Dp(32.0)),
                color: Color::WHITE,
                ..Default::default()
            },
        ))
    };
    let drag: Rc<RefCell<Option<(repose_core::PointerId, Vec2, Vec2)>>> =
        remember_with_key("avatar-viewer:drag", || RefCell::new(None));
    let close_store = store.clone();
    let chrome_toggle = chrome.clone();
    let bounds_down = bounds.clone();
    let drag_down = drag.clone();
    let scope_down = scope.clone();
    let dbl_store = store.clone();
    let dbl_scale = scale.clone();
    let dbl_offset = offset.clone();
    let dbl_scope = scope.clone();
    let drag_move = drag.clone();
    let move_scale = scale.clone();
    let move_dismiss = dismiss.clone();
    let move_dragging = dragging.clone();
    let move_scope = scope.clone();
    let drag_up = drag.clone();
    let up_scale = scale.clone();
    let up_dismiss = dismiss.clone();
    let up_dragging = dragging.clone();
    let up_bounds = bounds.clone();
    let up_store = store.clone();
    let up_scope = scope.clone();
    let cancel_dragging = dragging.clone();
    let cancel_dismiss = dismiss.clone();
    let slop = Dp(8.0).to_px().0;
    let image_box = Box(Modifier::new()
        .fill_max_size()
        .scale(anim_scale)
        .translate(anim_x, anim_y)
        .transformable(&transforms, true, true))
    .child(content);
    let fraction = (anim_dismiss.abs() / bounds.get().y.max(1.0)).clamp(0.0, 1.0);
    let visual = Box(Modifier::new()
        .fill_max_size()
        .scale(1.0 - fraction * 0.2)
        .translate(0.0, anim_dismiss))
    .child(image_box);
    let close_chrome_store = store.clone();
    let chrome_bar: View = repose_ui::anim_ext::AnimatedVisibility(
        chrome.get(),
        Box(Modifier::new().status_bars_padding()).child(
            Row(Modifier::new()
                .fill_max_width()
                .background(Color::BLACK.with_alpha_f32(0.45))
                .padding_values(repose_core::PaddingValues {
                    left: Dp(4.0),
                    right: Dp(4.0),
                    top: Dp(4.0),
                    bottom: Dp(4.0),
                })
                .align_items(AlignItems::CENTER))
            .child((
                crate::components::core::icon_button(Symbols::arrow_back, move || {
                    close_chrome_store.avatar_viewer.set(None)
                }),
                Text(name.clone())
                    .type_style(th.typography.title_small)
                    .color(Color::WHITE)
                    .max_lines(1)
                    .overflow_ellipsize(),
            )),
        ),
        repose_ui::anim_ext::AnimatedVisibilityConfig {
            key: "avatar-viewer:chrome-bar".into(),
            enter: repose_ui::anim_ext::fadeIn(AnimationSpec::tween(
                web_time::Duration::from_millis(300),
                repose_core::animation::Easing::FastOutSlowIn,
            )),
            exit: repose_ui::anim_ext::fadeOut(AnimationSpec::tween(
                web_time::Duration::from_millis(300),
                repose_core::animation::Easing::FastOutSlowIn,
            )),
            ..Default::default()
        },
    );
    ZStack(
        Modifier::new()
            .fill_max_size()
            .background(Color::BLACK)
            .on_size_changed(move |size| bounds_down.set(size))
            .on_click(move || chrome_toggle.set(!chrome_toggle.get()))
            .on_double_click(move || {
                if dbl_scale.get() > 1.01 {
                    dbl_scale.set(1.0);
                    dbl_offset.set(Vec2::ZERO);
                } else {
                    dbl_scale.set(2.5);
                }
                let _ = &dbl_store;
                repose_core::scope_cache::mark_scope_dirty(&dbl_scope);
            })
            .on_pointer_down(move |event| {
                if matches!(
                    event.event,
                    repose_core::PointerEventKind::Down(repose_core::PointerButton::Primary)
                ) {
                    *drag_down.borrow_mut() = Some((event.id, event.position, event.position));
                }
                let _ = &scope_down;
            })
            .on_pointer_move(move |event| {
                let mut state = drag_move.borrow_mut();
                let Some((id, start, last)) = state.as_mut() else {
                    return;
                };
                if *id != event.id {
                    return;
                }
                let total = event.position - *start;
                *last = event.position;
                if move_scale.get() <= 1.01
                    && (total.x.abs() >= slop || total.y.abs() >= slop)
                    && total.y.abs() > total.x.abs()
                {
                    move_dragging.set(true);
                    move_dismiss.set(total.y - slop.copysign(total.y));
                    repose_core::scope_cache::mark_scope_dirty(&move_scope);
                }
            })
            .on_pointer_up(move |event| {
                let was_dragging = up_dragging.replace(false);
                let session = drag_up.borrow_mut().take();
                if was_dragging && session.is_some() {
                    if up_scale.get() <= 1.01 && up_dismiss.get().abs() > up_bounds.get().y * 0.12 {
                        up_store.avatar_viewer.set(None);
                        return;
                    }
                    up_dismiss.set(0.0);
                }
                repose_core::scope_cache::mark_scope_dirty(&up_scope);
            })
            .on_pointer_cancel(move |event| {
                let _ = event;
                cancel_dragging.set(false);
                cancel_dismiss.set(0.0);
            }),
    )
    .child((
        visual,
        Column(Modifier::new().fill_max_size()).child(chrome_bar),
    ))
}
