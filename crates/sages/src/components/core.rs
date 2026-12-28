use std::cell::Cell;
use std::rc::Rc;
use web_time::Duration;

use repose_core::animation::{
    AnimationSpec, CubicBezier, Easing, RepeatableSpec, SpringSpec, StartOffset, reduce_motion,
};
use repose_core::prelude::*;
use repose_core::{FontWeight, TextAlign};
use repose_material::Icon;
use repose_material::material3::{
    AlertDialogConfig, BadgeConfig, CircularProgressIndicator, CircularProgressIndicatorConfig,
    Dialog, DialogProperties, DialogState, DividerConfig, HorizontalDivider, Surface,
    SurfaceConfig, TextBadge,
};
use repose_material::ripple::{RippleConfig, ripple};
use repose_ui::anim::animate_f32_from;
use repose_ui::anim_ext::{AnimatedVisibility, AnimatedVisibilityConfig};
use repose_ui::*;

use crate::symbols::Symbols;
use crate::theme;

use repose_core::PaddingValues;

pub fn dismiss_dialog(state: Rc<DialogState>) -> View {
    state.dismiss();
    Dialog(state, Modifier::new(), Default::default(), Spacer())
}

pub fn alert_config(on_dismiss: Rc<dyn Fn()>) -> AlertDialogConfig {
    AlertDialogConfig {
        properties: DialogProperties {
            on_dismiss_request: Some(on_dismiss),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn next_field(target: Rc<FocusRequester>) -> repose_core::KeyboardActions {
    repose_core::KeyboardActions {
        on_next: Some(Rc::new(move |_| target.request_focus())),
        ..Default::default()
    }
}

pub fn finish_editing() -> repose_core::KeyboardActions {
    repose_core::KeyboardActions {
        on_done: Some(Rc::new(|_| repose_core::clear_focus(false))),
        ..Default::default()
    }
}

pub(crate) fn download_overlay(download: Option<Option<f32>>, compact: bool) -> View {
    let th = theme();
    let progress = download.flatten();
    let diameter = if compact { Dp(24.0) } else { Dp(32.0) };
    let stroke = if compact { Dp(2.5) } else { Dp(3.0) };
    let mut children: Vec<View> = vec![CircularProgressIndicator(
        progress,
        CircularProgressIndicatorConfig {
            modifier: Modifier::new().size(diameter, diameter),
            stroke_width: stroke,
            color: Color::WHITE,
            ..Default::default()
        },
    )];
    if let Some(value) = progress {
        children.push(
            Text(format!("{}%", (value * 100.0).round() as i32))
                .type_style(th.typography.label_small)
                .color(Color::WHITE),
        );
    }
    Box(Modifier::new()
        .match_parent_size()
        .background(Color::BLACK.with_alpha_f32(0.55))
        .align_items(AlignItems::CENTER)
        .justify_content(JustifyContent::CENTER))
    .child(
        Column(Modifier::new().align_items(AlignItems::CENTER).gap(Dp(2.0)))
            .with_children(children),
    )
}

pub(crate) fn ripple_clickable(color: Color) -> Modifier {
    Modifier::new()
        .indication(ripple(RippleConfig {
            color: Some(color),
            ..Default::default()
        }))
        .clickable()
}

/// Row-level clickable with Compose Material3's hover state layer enabled.
pub(crate) fn row_clickable(color: Color) -> Modifier {
    Modifier::new()
        .indication(ripple(RippleConfig {
            color: Some(color),
            ..Default::default()
        }))
        .clickable()
}

pub(crate) fn secondary_click(modifier: Modifier, action: Rc<dyn Fn()>) -> Modifier {
    modifier.on_pointer_down(move |event| {
        if matches!(
            event.event,
            repose_core::input::PointerEventKind::Down(
                repose_core::input::PointerButton::Secondary
            )
        ) {
            event.consume();
            action();
        }
    })
}

/// Opt-in desktop mouse dragging for vertical lists. Touch uses the native
/// scroll path. The gesture starts after vertical movement crosses the slop.
pub fn mouse_drag_scroll(
    modifier: Modifier,
    state: Rc<LazyColumnState>,
    enabled: bool,
    reverse_layout: bool,
) -> Modifier {
    use repose_core::{PointerButton, PointerEventKind, PointerKind, Vec2};
    use std::cell::Cell;

    if !enabled {
        return modifier;
    }

    let id = Rc::as_ptr(&state) as usize;
    let press = remember_with_key(format!("list:mouse-drag:{id}"), || {
        Cell::new(None::<(Vec2, bool)>)
    });
    let slop = Dp(8.0).to_px().0;
    modifier
        .on_pointer_down({
            let press = press.clone();
            move |event| {
                if event.kind == PointerKind::Mouse
                    && matches!(event.event, PointerEventKind::Down(PointerButton::Primary))
                {
                    press.set(Some((event.window_position, false)));
                }
            }
        })
        .on_pointer_move({
            let press = press.clone();
            move |event| {
                if event.kind != PointerKind::Mouse {
                    return;
                }
                let Some((previous, dragging)) = press.get() else {
                    return;
                };
                let delta = event.window_position - previous;
                let mut dy = delta.y;
                if !dragging {
                    if delta.x.abs() >= slop && delta.x.abs() > dy.abs() {
                        press.set(None);
                        return;
                    }
                    if dy.abs() <= slop {
                        return;
                    }
                    dy -= slop.copysign(dy);
                }
                press.set(Some((event.window_position, true)));
                state.scroll_by_px(if reverse_layout { dy } else { -dy });
                event.consume();
            }
        })
        .on_pointer_up({
            let press = press.clone();
            move |event| {
                if event.kind == PointerKind::Mouse
                    && matches!(event.event, PointerEventKind::Up(PointerButton::Primary))
                {
                    press.set(None);
                }
            }
        })
        .on_pointer_cancel(move |event| {
            if event.kind == PointerKind::Mouse {
                press.set(None);
            }
        })
}

pub fn pad_h(d: Dp) -> PaddingValues {
    PaddingValues {
        left: d,
        right: d,
        top: Dp::ZERO,
        bottom: Dp::ZERO,
    }
}

pub fn pad_v(d: Dp) -> PaddingValues {
    PaddingValues {
        left: Dp::ZERO,
        right: Dp::ZERO,
        top: d,
        bottom: d,
    }
}

pub fn pad_hv(h: Dp, v: Dp) -> PaddingValues {
    PaddingValues {
        left: h,
        right: h,
        top: v,
        bottom: v,
    }
}

pub fn gap_spacer(w: Dp) -> View {
    Box(Modifier::new().width(w))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BannerType {
    Error,
    Loading,
    Offline,
}

pub fn empty_state(
    icon: View,
    title: String,
    subtitle: Option<String>,
    action: Option<View>,
) -> View {
    let th = theme();
    let mut children: Vec<View> = vec![
        Box(Modifier::new()
            .size(theme::sizes::AVATAR_LARGE, theme::sizes::AVATAR_LARGE)
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::CENTER))
        .child(icon),
        Box(Modifier::new().height(theme::spacing::LG)),
        Text(title)
            .type_style(th.typography.title_medium)
            .text_align(TextAlign::Center),
    ];
    if let Some(subtitle) = subtitle {
        children.push(Box(Modifier::new().height(theme::spacing::SM)));
        children.push(
            Text(subtitle)
                .type_style(th.typography.body_medium)
                .color(th.on_surface_variant)
                .text_align(TextAlign::Center),
        );
    }
    if let Some(action) = action {
        children.push(Box(Modifier::new().height(theme::spacing::XL)));
        children.push(action);
    }
    Box(Modifier::new()
        .fill_max_size()
        .align_items(AlignItems::CENTER)
        .justify_content(JustifyContent::CENTER))
    .child(Column(Modifier::new().align_items(AlignItems::CENTER)).with_children(children))
}

pub fn section_header(title: String, count: Option<usize>, icon: Option<View>) -> View {
    let th = theme();
    let mut children: Vec<View> = Vec::with_capacity(3 + count.is_some() as usize);
    if let Some(icon) = icon {
        children.push(icon);
    }
    children.push(
        Text(title)
            .type_style(th.typography.label_large)
            .color(th.primary)
            .font_weight(FontWeight::MEDIUM),
    );
    if let Some(count) = count {
        children.push(
            Text(format!("({count})"))
                .type_style(th.typography.label_medium)
                .color(th.on_surface_variant),
        );
    }
    Row(Modifier::new()
        .fill_max_width()
        .padding_values(pad_hv(theme::spacing::LG, theme::spacing::SM))
        .gap(Dp(8.0))
        .align_items(AlignItems::CENTER))
    .with_children(children)
}

pub fn status_banner(message: Option<String>, banner_type: BannerType) -> View {
    let th = theme();
    let (container, content) = match banner_type {
        BannerType::Error | BannerType::Offline => (th.error_container, th.on_error_container),
        BannerType::Loading => (th.secondary_container, th.on_secondary_container),
    };
    let visible = message.is_some();
    let banner_text = message.unwrap_or_default();
    let content_view = Surface(
        SurfaceConfig {
            color: container,
            shape_radius: Dp(0.0),
            modifier: Modifier::new().fill_max_width(),
            ..Default::default()
        },
        move || {
            let mut row: Vec<View> = Vec::new();
            match banner_type {
                BannerType::Loading => {
                    row.push(repose_material::material3::CircularProgressIndicator(
                        None,
                        repose_material::material3::CircularProgressIndicatorConfig {
                            modifier: Modifier::new().size(Dp(12.0), Dp(12.0)),
                            color: content,
                            stroke_width: Dp(1.6),
                            ..Default::default()
                        },
                    ))
                }
                BannerType::Error => row.push(Icon(Symbols::error).size(Sp(16.0)).color(content)),
                BannerType::Offline => {
                    row.push(Icon(Symbols::cloud_off).size(Sp(16.0)).color(content))
                }
            }
            row.push(Box(Modifier::new().width(theme::spacing::SM)));
            row.push(
                Text(banner_text.clone())
                    .type_style(th.typography.label_small)
                    .color(content)
                    .single_line(),
            );
            Row(Modifier::new()
                .padding_values(pad_hv(theme::spacing::LG, theme::spacing::SM))
                .gap(Dp(8.0))
                .align_items(AlignItems::CENTER))
            .with_children(row)
        },
    );
    AnimatedVisibility(
        visible,
        content_view,
        AnimatedVisibilityConfig::with_key("status_banner"),
    )
}

pub fn unread_badge_count(unread: u64) -> View {
    let cap = theme::limits::UNREAD_BADGE_CAP;
    TextBadge(
        if unread > cap {
            format!("{cap}+")
        } else {
            unread.to_string()
        },
        BadgeConfig::default(),
    )
}

pub fn silent_unread_dot() -> View {
    let th = theme();
    TextBadge(
        "•",
        BadgeConfig {
            container_color: th.surface_variant,
            content_color: th.on_surface_variant,
            ..Default::default()
        },
    )
}

pub fn typing_dots() -> View {
    let color = theme().primary;
    Row(Modifier::new().gap(Dp(2.0))).with_children(
        (0..3)
            .map(|i| {
                let alpha = if reduce_motion() {
                    1.0
                } else {
                    animate_f32_from(
                        format!("typing:dot:{i}"),
                        0.3,
                        1.0,
                        AnimationSpec::tween(Duration::from_millis(600), Easing::Linear).repeated(
                            RepeatableSpec::infinite()
                                .reverse()
                                .start_offset(StartOffset::Delay(Duration::from_millis(i * 100))),
                        ),
                    )
                };
                Box(Modifier::new()
                    .size(Dp(6.0), Dp(6.0))
                    .clip_rounded(Dp(3.0))
                    .background(color.with_alpha_f32(alpha)))
            })
            .collect::<Vec<_>>(),
    )
}

pub fn shimmer_list(item_count: usize) -> View {
    let alpha = if reduce_motion() {
        0.5
    } else {
        animate_f32_from(
            "shimmer_pulse",
            0.3,
            0.7,
            AnimationSpec::tween(Duration::from_millis(1000), Easing::FastOutSlowIn)
                .repeated(RepeatableSpec::infinite().reverse()),
        )
    };
    let fill = theme().on_surface.with_alpha_f32(alpha);
    Column(Modifier::new().fill_max_width()).with_children(
        (0..item_count)
            .map(|_| shimmer_list_item(fill))
            .collect::<Vec<_>>(),
    )
}

fn shimmer_list_item(fill: Color) -> View {
    Row(Modifier::new()
        .fill_max_width()
        .padding(theme::spacing::LG)
        .gap(theme::spacing::MD))
    .child((
        Box(Modifier::new()
            .size(Dp(48.0), Dp(48.0))
            .background(fill)
            .clip_rounded(Dp(12.0))),
        Column(Modifier::new().gap(theme::spacing::SM)).child((
            Box(Modifier::new()
                .width(Dp(120.0))
                .height(Dp(16.0))
                .background(fill)
                .clip_rounded(Dp(4.0))),
            Box(Modifier::new()
                .width(Dp(200.0))
                .height(Dp(12.0))
                .background(fill)
                .clip_rounded(Dp(4.0))),
        )),
    ))
}

pub fn day_divider(text: String, on_click: impl Fn() + 'static) -> View {
    let th = theme();
    Row(Modifier::new()
        .fill_max_width()
        .padding_values(pad_hv(theme::spacing::XXL, theme::spacing::LG))
        .align_items(AlignItems::CENTER)
        .gap(theme::spacing::MD))
    .child((
        Box(Modifier::new()
            .flex_grow(1.0)
            .height(Dp(1.0))
            .background(th.outline_variant)),
        Surface(
            SurfaceConfig {
                color: th.colors.surface_container_low,
                shape_radius: th.shapes.small,
                modifier: Modifier::new().clickable().on_click(on_click),
                ..Default::default()
            },
            || {
                Box(Modifier::new().padding_values(pad_hv(theme::spacing::MD, Dp(4.0)))).child(
                    Text(text)
                        .type_style(th.typography.label_small)
                        .color(th.on_surface_variant),
                )
            },
        ),
        Box(Modifier::new()
            .flex_grow(1.0)
            .height(Dp(1.0))
            .background(th.outline_variant)),
    ))
}

pub fn unread_divider() -> View {
    let th = theme();
    Row(Modifier::new()
        .fill_max_width()
        .padding_values(pad_hv(theme::spacing::XL, theme::spacing::SM))
        .gap(theme::spacing::MD)
        .align_items(AlignItems::CENTER)
        .justify_content(JustifyContent::CENTER))
    .child((
        Box(Modifier::new()
            .flex_grow(1.0)
            .height(Dp(1.0))
            .background(th.outline_variant)),
        Surface(
            SurfaceConfig {
                color: th.primary.with_alpha(20),
                shape_radius: th.shapes.small,
                ..Default::default()
            },
            || {
                Text(crate::l10n::text("unread_messages"))
                    .type_style(th.typography.label_small)
                    .color(th.primary)
                    .modifier(Modifier::new().padding_values(pad_hv(Dp(10.0), Dp(3.0))))
            },
        ),
        Box(Modifier::new()
            .flex_grow(1.0)
            .height(Dp(1.0))
            .background(th.outline_variant)),
    ))
}

/// Visual descriptor for one side of a swipe reveal.
#[derive(Clone, Copy)]
pub struct SwipeVisual {
    pub colour: Color,
    pub content: Color,
    pub icon: repose_material::Symbol,
    pub label: &'static str,
}

/// Generic horizontal swipe reveal: a colour + icon + label behind the row,
/// a 72dp commit threshold and a spring settle. `on_action` receives `true`
/// for a right swipe.
pub fn swipe_row(
    mut modifier: Modifier,
    key: &str,
    right: Option<SwipeVisual>,
    left: Option<SwipeVisual>,
    on_action: Rc<dyn Fn(bool)>,
    content: View,
    icon_only: bool,
) -> View {
    modifier = modifier.fill_max_width();
    let right_enabled = right.is_some();
    let left_enabled = left.is_some();
    if !right_enabled && !left_enabled {
        return Box(modifier).child(content);
    }
    let offset = remember_with_key(format!("{key}:offset"), || signal(0f32));
    let swipe_scope = repose_core::scope_cache::current_scope_key().unwrap_or_default();
    let threshold = Dp(72.0).to_px().0;
    let cancelling = Rc::new(Cell::new(false));
    let reveal_width = remember_with_key(format!("{key}:reveal"), || Cell::new(0.0f32));

    let haptic_armed = remember_with_key(format!("{key}:haptic"), || Cell::new(false));
    let on_drag = {
        let offset = offset.clone();
        let reveal_width = reveal_width.clone();
        let scope = swipe_scope.clone();
        let haptic_armed = haptic_armed.clone();
        move |delta: repose_core::Vec2| {
            let current = offset.get();
            let cap = (threshold * 1.2).max(reveal_width.get());
            let max = if right_enabled { cap } else { 0.0 };
            let min = if left_enabled { -cap } else { 0.0 };
            let next = (current + delta.x).clamp(min, max);
            offset.set(next);
            let armed = next.abs() >= threshold;
            if armed != haptic_armed.get() {
                haptic_armed.set(armed);
                if armed {
                    repose_core::haptics::perform(
                        repose_core::haptics::HapticFeedbackType::LongPress,
                    );
                }
            }
            repose_core::scope_cache::mark_scope_dirty(&scope);
        }
    };
    let on_end = {
        let offset = offset.clone();
        let scope = swipe_scope.clone();
        let on_action = on_action.clone();
        let cancelling = cancelling.clone();
        let haptic_armed = haptic_armed.clone();
        move |_velocity: f32| {
            haptic_armed.set(false);
            let committed = offset.get();
            let fired = (committed >= threshold && right_enabled)
                || (committed <= -threshold && left_enabled);
            offset.set(0.0);
            repose_core::scope_cache::mark_scope_dirty(&scope);
            if fired && !cancelling.get() {
                if !icon_only {
                    repose_core::haptics::perform(
                        repose_core::haptics::HapticFeedbackType::LongPress,
                    );
                }
                on_action(committed >= threshold);
            }
        }
    };

    let spec = if icon_only {
        AnimationSpec::tween(
            Duration::from_millis(180),
            Easing::Custom(CubicBezier::new(0.0, 0.0, 0.2, 1.0)),
        )
    } else {
        AnimationSpec::spring(SpringSpec::new(1.0, 1500.0))
    };
    let animated = animate_f32_from(format!("{key}:swipe"), 0.0, offset.get(), spec);
    let progress = (animated.abs() / threshold).clamp(0.0, 1.0);
    let going_right = animated > 0.0;
    let rtl = repose_core::locals::text_direction() == repose_core::locals::TextDirection::Rtl;
    let visual = if going_right { right } else { left };
    let at_start = if icon_only {
        going_right
    } else {
        going_right != rtl
    };
    let alignment = if at_start {
        JustifyContent::FLEX_START
    } else {
        JustifyContent::FLEX_END
    };
    let reveal = Modifier::new()
        .fill_max_size()
        .padding_values(pad_h(theme::spacing::LG))
        .align_items(AlignItems::CENTER)
        .justify_content(alignment);
    let behind = if let Some(visual) = visual.filter(|_| !icon_only || progress > 0.05) {
        let tint = visual.content.with_alpha_f32(progress);
        if icon_only {
            Row(reveal).child(Icon(visual.icon).size(Sp(24.0)).color(tint))
        } else {
            let icon = Icon(visual.icon).size(Sp(20.0)).color(tint);
            let label = Text(crate::l10n::text(visual.label))
                .type_style(theme().typography.label_medium)
                .color(tint)
                .single_line()
                .overflow_ellipsize();
            let content = Row(Modifier::new()
                .gap(theme::spacing::SM)
                .align_items(AlignItems::CENTER)
                .on_size_changed(move |size| reveal_width.set(size.x)))
            .child(if at_start {
                (icon, label)
            } else {
                (label, icon)
            });
            Row(reveal.background(visual.colour.with_alpha_f32(progress))).child(content)
        }
    } else {
        reveal_width.set(0.0);
        Box(Modifier::new())
    };
    let on_pointer_down = modifier.on_pointer_down.take();
    let mut modifier = modifier.clip_to_bounds().draggable_with_config(
        repose_core::gesture::DragOrientation::horizontal(),
        || {},
        on_drag,
        on_end,
    );
    let drag_down = modifier.on_pointer_down.take().unwrap();
    let drag_cancel = modifier.on_pointer_cancel.take().unwrap();
    let cancel_haptic = haptic_armed.clone();
    let modifier = modifier
        .on_pointer_down(move |event| {
            if let Some(on_pointer_down) = &on_pointer_down {
                on_pointer_down(event.clone());
            }
            if !event.is_consumed() {
                drag_down(event);
            }
        })
        .on_pointer_cancel(move |event| {
            cancel_haptic.set(false);
            cancelling.set(true);
            drag_cancel(event);
            cancelling.set(false);
        });
    // Only the foreground determines the row height. The reveal tracks its bounds.
    Box(modifier).child((
        Box(Modifier::new().absolute().inset(
            Some(Dp::ZERO),
            Some(Dp::ZERO),
            Some(Dp::ZERO),
            Some(Dp::ZERO),
        ))
        .child(behind),
        Box(Modifier::new().fill_max_width().translate(animated, 0.0)).child(content),
    ))
}

pub fn message_swipe_visual(action: crate::settings::MessageSwipeAction) -> Option<SwipeVisual> {
    use crate::settings::MessageSwipeAction;
    let (icon, label) = match action {
        MessageSwipeAction::Reply => (Symbols::reply, "reply_action"),
        MessageSwipeAction::React => (Symbols::add_reaction, "reactions"),
        MessageSwipeAction::Pin => (Symbols::push_pin, "pin"),
        MessageSwipeAction::Copy => (Symbols::content_copy, "copy"),
        MessageSwipeAction::Nothing => return None,
    };
    Some(SwipeVisual {
        colour: theme().primary,
        content: theme().primary,
        icon,
        label,
    })
}

/// Room-row swipe actions, matching Compose's `SwipeActionRow`.
pub fn swipe_action_row(
    key: &str,
    right: crate::settings::RoomSwipeAction,
    left: crate::settings::RoomSwipeAction,
    on_action: Rc<dyn Fn(crate::settings::RoomSwipeAction)>,
    content: View,
) -> View {
    use crate::settings::RoomSwipeAction;
    let visual = |action: RoomSwipeAction| match action {
        RoomSwipeAction::MarkRead => Some(SwipeVisual {
            colour: theme().primary_container,
            content: theme().on_primary_container,
            icon: Symbols::done,
            label: "mark_read",
        }),
        RoomSwipeAction::MarkUnread => Some(SwipeVisual {
            colour: theme().secondary_container,
            content: theme().on_secondary_container,
            icon: Symbols::mark_email_unread,
            label: "mark_as_unread",
        }),
        RoomSwipeAction::ToggleUnread => Some(SwipeVisual {
            colour: theme().tertiary_container,
            content: theme().on_tertiary_container,
            icon: Symbols::swap_horiz,
            label: "toggle_read_unread",
        }),
        RoomSwipeAction::Nothing => None,
    };
    let (right_action, left_action) = (right, left);
    swipe_row(
        Modifier::new(),
        key,
        visual(right),
        visual(left),
        Rc::new(move |is_right| {
            on_action(if is_right { right_action } else { left_action });
        }),
        content,
        false,
    )
}

fn swipe_action_at(
    offset: f32,
    threshold: f32,
    right_enabled: bool,
    left_enabled: bool,
    right: crate::settings::RoomSwipeAction,
    left: crate::settings::RoomSwipeAction,
) -> crate::settings::RoomSwipeAction {
    use crate::settings::RoomSwipeAction;
    if offset >= threshold && right_enabled {
        right
    } else if offset <= -threshold && left_enabled {
        left
    } else {
        RoomSwipeAction::Nothing
    }
}

pub fn list_item_divider() -> View {
    let th = theme();
    HorizontalDivider(DividerConfig {
        color: th.outline_variant,
        thickness: Dp(1.0),
        modifier: Modifier::new().padding_values(pad_h(theme::spacing::LG)),
    })
}

pub fn user_message(error: &str, fallback_key: Option<&str>) -> String {
    if error == "The invite was blocked" {
        return crate::l10n::text("invite_blocked");
    }
    if error == "The homeserver reported that an account limit was exceeded" {
        return crate::l10n::text("user_limit_exceeded");
    }
    if error.trim().is_empty() {
        return fallback_key.map(crate::l10n::text).unwrap_or_default();
    }
    error.to_owned()
}

pub fn icon_button(symbol: repose_material::Symbol, on_click: impl Fn() + 'static) -> View {
    repose_material::material3::IconButton(
        Icon(symbol).size(Sp(24.0)),
        on_click,
        repose_material::material3::IconButtonConfig::default(),
    )
}

#[cfg(test)]
mod swipe_action_tests {
    use super::*;
    use crate::settings::RoomSwipeAction as Action;

    #[test]
    fn threshold_decides_the_action() {
        assert_eq!(
            swipe_action_at(80.0, 72.0, true, true, Action::MarkRead, Action::MarkUnread),
            Action::MarkRead
        );
        assert_eq!(
            swipe_action_at(
                -80.0,
                72.0,
                true,
                true,
                Action::MarkRead,
                Action::MarkUnread
            ),
            Action::MarkUnread
        );
        assert_eq!(
            swipe_action_at(40.0, 72.0, true, true, Action::MarkRead, Action::MarkUnread),
            Action::Nothing
        );
        assert_eq!(
            swipe_action_at(
                80.0,
                72.0,
                false,
                true,
                Action::MarkRead,
                Action::MarkUnread
            ),
            Action::Nothing
        );
    }

    #[test]
    fn message_swipe_actions_have_a_reveal() {
        use crate::settings::MessageSwipeAction as MessageAction;
        assert!(message_swipe_visual(MessageAction::Reply).is_some());
        assert!(message_swipe_visual(MessageAction::React).is_some());
        assert!(message_swipe_visual(MessageAction::Pin).is_some());
        assert!(message_swipe_visual(MessageAction::Copy).is_some());
        assert!(message_swipe_visual(MessageAction::Nothing).is_none());
    }
}
