use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use repose_core::TextAlign;
use repose_core::prelude::*;
use repose_material::Icon as MaterialIcon;
use repose_material::Symbol;
use repose_material::material3::{
    Dialog, DialogProperties, DialogState, IconButton, IconButtonConfig,
};
use repose_ui::anim::animate_f32_snapping;
use repose_ui::pager::{HorizontalPager, PagerConfig, PagerState};
use repose_ui::*;
use sages_core::MessageEvent;

use crate::{
    l10n,
    store::{Command, Store},
    symbols::Symbols,
};

const ZOOM_MIN: f32 = 1.0;
const ZOOM_MAX: f32 = 5.0;
const DRAG_THRESHOLD: f32 = 0.12;

struct ZoomCell {
    scale: Signal<f32>,
    offset: Signal<Vec2>,
    dismiss: Signal<f32>,
    dragging: Signal<bool>,
    bounds: Cell<Vec2>,
    intrinsic: Cell<Vec2>,
}

impl ZoomCell {
    fn new() -> Self {
        Self {
            scale: signal(1.0),
            offset: signal(Vec2::ZERO),
            dismiss: signal(0.0),
            dragging: signal(false),
            bounds: Cell::new(Vec2 { x: 1.0, y: 1.0 }),
            intrinsic: Cell::new(Vec2::ZERO),
        }
    }

    fn zoomed(&self) -> bool {
        self.scale.get() > ZOOM_MIN * 1.01
    }

    fn fitted(&self) -> Vec2 {
        let bounds = self.bounds.get();
        let intrinsic = self.intrinsic.get();
        if intrinsic.x <= 0.0 || intrinsic.y <= 0.0 || bounds.x <= 0.0 || bounds.y <= 0.0 {
            return bounds;
        }
        let fit = (bounds.x / intrinsic.x).min(bounds.y / intrinsic.y);
        Vec2 {
            x: intrinsic.x * fit,
            y: intrinsic.y * fit,
        }
    }

    fn clamp_offset(&self) {
        let fitted = self.fitted();
        let scale = self.scale.get();
        let limit_x = ((fitted.x * scale - self.bounds.get().x) / 2.0).max(0.0);
        let limit_y = ((fitted.y * scale - self.bounds.get().y) / 2.0).max(0.0);
        let offset = self.offset.get();
        self.offset.set(Vec2 {
            x: offset.x.clamp(-limit_x, limit_x),
            y: offset.y.clamp(-limit_y, limit_y),
        });
    }

    fn set_bounds(&self, bounds: Vec2) {
        if bounds.x > 0.0 && bounds.y > 0.0 {
            self.bounds.set(bounds);
            self.clamp_offset();
        }
    }

    fn set_intrinsic(&self, intrinsic: Vec2) {
        if intrinsic.x > 0.0 && intrinsic.y > 0.0 && self.intrinsic.get() != intrinsic {
            self.intrinsic.set(intrinsic);
            self.clamp_offset();
        }
    }

    fn reset(&self) {
        self.scale.set(ZOOM_MIN);
        self.offset.set(Vec2::ZERO);
        self.dismiss.set(0.0);
    }

    fn transform(&self, centroid: Vec2, zoom_change: f32, pan_change: Vec2) {
        let current = self.scale.get();
        let next = (current * zoom_change).clamp(ZOOM_MIN, ZOOM_MAX);
        if (next - current).abs() > f32::EPSILON {
            let bounds = self.bounds.get();
            let center = Vec2 {
                x: bounds.x / 2.0,
                y: bounds.y / 2.0,
            };
            let offset = self.offset.get();
            self.offset.set(Vec2 {
                x: offset.x + (centroid.x - center.x - offset.x) * (1.0 - next / current),
                y: offset.y + (centroid.y - center.y - offset.y) * (1.0 - next / current),
            });
            self.scale.set(next);
        }
        if pan_change.x != 0.0 || pan_change.y != 0.0 {
            let offset = self.offset.get();
            self.offset.set(Vec2 {
                x: offset.x + pan_change.x,
                y: offset.y + pan_change.y,
            });
        }
        if self.scale.get() <= ZOOM_MIN * 1.01 {
            self.offset.set(Vec2::ZERO);
            self.dismiss.set(0.0);
        }
        self.clamp_offset();
    }

    fn double_tap_toggle(&self, tap: Vec2) {
        let scale = self.scale.get();
        let target = if scale < 1.75 {
            2.0
        } else if scale < 2.75 {
            3.0
        } else {
            ZOOM_MIN
        };
        if target <= ZOOM_MIN * 1.01 {
            self.reset();
            return;
        }
        let bounds = self.bounds.get();
        let center = Vec2 {
            x: bounds.x / 2.0,
            y: bounds.y / 2.0,
        };
        let offset = self.offset.get();
        let factor = 1.0 - target / scale;
        self.offset.set(Vec2 {
            x: offset.x + (tap.x - center.x - offset.x) * factor,
            y: offset.y + (tap.y - center.y - offset.y) * factor,
        });
        self.scale.set(target);
        self.clamp_offset();
    }

    fn step_zoom(&self, delta: f32) {
        let target = (self.scale.get() + delta).clamp(ZOOM_MIN, ZOOM_MAX);
        if target <= ZOOM_MIN * 1.01 {
            self.reset();
            return;
        }
        self.scale.set(target);
        self.clamp_offset();
    }

    fn pan_step(&self) -> Vec2 {
        let bounds = self.bounds.get();
        Vec2 {
            x: bounds.x * 0.25,
            y: bounds.y * 0.25,
        }
    }

    fn pan_by(&self, delta: Vec2) -> bool {
        if !self.zoomed() {
            return false;
        }
        let offset = self.offset.get();
        self.offset.set(Vec2 {
            x: offset.x + delta.x,
            y: offset.y + delta.y,
        });
        self.clamp_offset();
        self.offset.get() != offset
    }
}

fn is_viewable(event: &MessageEvent) -> bool {
    event
        .attachment
        .as_ref()
        .is_some_and(|attachment| attachment.kind == sages_core::AttachmentKind::Image)
        || event.sticker.is_some()
}

fn sticker_attachment(event: &MessageEvent) -> Option<sages_core::AttachmentInfo> {
    event
        .sticker
        .as_ref()
        .map(|sticker| sages_core::AttachmentInfo {
            kind: sages_core::AttachmentKind::Image,
            mxc_uri: sticker.mxc_uri.clone(),
            file_name: None,
            mime: sticker.mime.clone(),
            size_bytes: sticker.size_bytes,
            width: sticker.width,
            height: sticker.height,
            duration_ms: None,
            thumbnail_mxc_uri: sticker.thumbnail_mxc_uri.clone(),
            encrypted: None,
            thumbnail_encrypted: None,
            waveform: None,
            is_voice: None,
            blurhash: None,
        })
}

fn preview_handle(store: &Rc<Store>, event: &MessageEvent) -> Option<repose_core::ImageHandle> {
    if let Some(attachment) = event.attachment.as_ref() {
        if let Some(handle) = store.attachment_image(attachment, 2048, false) {
            return Some(handle);
        }
        if attachment.thumbnail_mxc_uri.is_some()
            && let Some(handle) = store.attachment_image(attachment, 512, true)
        {
            return Some(handle);
        }
        return None;
    }
    sticker_attachment(event).and_then(|as_attachment| {
        let full = store.attachment_image(&as_attachment, 1024, false);
        full.or_else(|| {
            as_attachment
                .thumbnail_mxc_uri
                .is_some()
                .then(|| store.attachment_image(&as_attachment, 512, true))
                .flatten()
        })
    })
}

fn icon_button(icon: Symbol, click: impl Fn() + 'static) -> View {
    IconButton(
        MaterialIcon(icon).size(Sp(24.0)).color(Color::WHITE),
        click,
        IconButtonConfig::default(),
    )
}

fn top_chrome(event: &MessageEvent, store: Rc<Store>) -> View {
    let name = event
        .sender_display_name
        .clone()
        .unwrap_or_else(|| event.sender.clone());
    let time = crate::components::format::format_pinned_timestamp(
        event.timestamp_ms,
        store.settings.get().use_24_hour_time,
    );
    let scope = repose_core::scope_cache::current_scope_key().unwrap_or_default();
    let mut actions: Vec<View> = Vec::new();
    let media = event
        .attachment
        .clone()
        .or_else(|| sticker_attachment(event));
    if let Some(attachment) = &media {
        let mime = attachment
            .mime
            .clone()
            .unwrap_or_else(|| "application/octet-stream".to_owned());
        let share_store = store.clone();
        let share = attachment.clone();
        let share_mime = mime.clone();
        actions.push(
            icon_button(Symbols::share, move || {
                let _ = share_store.commands.send(Command::DownloadAttachment {
                    key: share.mxc_uri.clone(),
                    attachment: share.clone(),
                    destination: crate::store::AttachmentDownload::Share(share_mime.clone()),
                });
            })
            .semantics(Semantics::new(Role::Button).with_label(crate::l10n::text("share"))),
        );
        let open_store = store.clone();
        let open = attachment.clone();
        actions.push(
            icon_button(Symbols::open_in_new, move || {
                let _ = open_store.commands.send(Command::DownloadAttachment {
                    key: open.mxc_uri.clone(),
                    attachment: open.clone(),
                    destination: crate::store::AttachmentDownload::OpenFile(mime.clone()),
                });
            })
            .semantics(Semantics::new(Role::Button).with_label(crate::l10n::text("open_in"))),
        );
    }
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
            icon_button(Symbols::arrow_back, {
                let store = store.clone();
                move || store.viewer_event_id.set(None)
            })
            .semantics(Semantics::new(Role::Button).with_label(crate::l10n::text("back"))),
            Column(Modifier::new().weight(1.0)).child((
                Text(name)
                    .type_style(theme().typography.title_small)
                    .color(Color::WHITE)
                    .max_lines(1)
                    .overflow_ellipsize(),
                Text(time)
                    .type_style(theme().typography.label_small)
                    .color(Color::WHITE.with_alpha_f32(0.75))
                    .max_lines(1)
                    .overflow_ellipsize(),
            )),
            Row(Modifier::new()).with_children(actions),
        )),
    )
}

fn bottom_chrome(event: &MessageEvent, index: usize, total: usize) -> View {
    let th = theme();
    let caption = crate::components::format::media_caption(event);
    let info = Column(
        Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER)
            .gap(Dp(4.0)),
    )
    .child((
        caption
            .map(|caption| {
                Text(caption)
                    .type_style(th.typography.body_medium)
                    .color(Color::WHITE)
                    .max_lines(4)
                    .overflow_ellipsize()
                    .text_align(TextAlign::Center)
            })
            .unwrap_or_else(|| Box(Modifier::new())),
        (total > 1)
            .then(|| {
                Text(format!("{} / {}", index + 1, total))
                    .type_style(th.typography.label_small)
                    .color(Color::WHITE.with_alpha_f32(0.75))
            })
            .unwrap_or_else(|| Box(Modifier::new())),
    ));
    Box(Modifier::new().navigation_bars_padding()).child(
        Column(
            Modifier::new()
                .fill_max_width()
                .background(Color::BLACK.with_alpha_f32(0.45))
                .padding_values(repose_core::PaddingValues {
                    left: Dp(12.0),
                    right: Dp(12.0),
                    top: Dp(8.0),
                    bottom: Dp(8.0),
                })
                .gap(Dp(8.0)),
        )
        .child(info),
    )
}

fn image_page(
    store: Rc<Store>,
    event: MessageEvent,
    zoom: Rc<ZoomCell>,
    chrome: Rc<Signal<bool>>,
) -> View {
    let handle = preview_handle(&store, &event);
    if let Some(handle) = handle {
        if let Some((width, height)) = repose_core::image_intrinsic_size(handle) {
            zoom.set_intrinsic(Vec2 {
                x: width as f32,
                y: height as f32,
            });
        }
    }
    let image = handle.map(|handle| {
        Image(Modifier::new().fill_max_size(), handle).image_fit(repose_core::ImageFit::Contain)
    });
    let loading = Text(l10n::text("loading"))
        .type_style(theme().typography.body_medium)
        .color(Color::WHITE.with_alpha_f32(0.75));
    let downloads = store.attachment_downloads.get();
    let media_mxc = event
        .attachment
        .as_ref()
        .map(|attachment| attachment.mxc_uri.clone())
        .or_else(|| sticker_attachment(&event).map(|attachment| attachment.mxc_uri));
    let download = media_mxc.and_then(|mxc| downloads.get(&mxc).copied());
    let mut stack_children: Vec<View> =
        vec![image.unwrap_or_else(|| Center(Modifier::new().fill_max_size()).child(loading))];
    if download.is_some() {
        stack_children.push(crate::components::core::download_overlay(download, false));
    }
    let stack = ZStack(Modifier::new().fill_max_size().background(Color::BLACK))
        .with_children(stack_children);
    let scope = repose_core::scope_cache::current_scope_key().unwrap_or_default();
    let transforms = {
        let zoom = zoom.clone();
        let scope = scope.clone();
        remember_with_key(format!("viewer:transform:{}", event.item_id), move || {
            let zoom = zoom.clone();
            let scope = scope.clone();
            repose_core::gesture::TransformableState::new(
                move |zoom_change, pan_or_center, _rotation| {
                    if (zoom_change - 1.0).abs() > f32::EPSILON {
                        zoom.transform(pan_or_center, zoom_change, Vec2::ZERO);
                    } else if zoom.zoomed() {
                        zoom.transform(Vec2::ZERO, 1.0, pan_or_center);
                    } else {
                        return;
                    }
                    repose_core::scope_cache::mark_scope_dirty(&scope);
                },
            )
        })
    };
    let visual = {
        let zoom = zoom.clone();
        let transforms = transforms.clone();
        let item_id = event.item_id.clone();
        move || {
            let spec = AnimationSpec::spring(SpringSpec::new(1.0, 1500.0));
            let dragging = zoom.dragging.get();
            let dismiss = animate_f32_snapping(
                format!("viewer:dismiss:{item_id}"),
                zoom.dismiss.get(),
                dragging,
                spec.clone(),
            );
            let scale = animate_f32_snapping(
                format!("viewer:scale:{item_id}"),
                zoom.scale.get(),
                dragging,
                spec.clone(),
            );
            let offset = zoom.offset.get();
            let offset_x = animate_f32_snapping(
                format!("viewer:offx:{item_id}"),
                offset.x,
                dragging,
                spec.clone(),
            );
            let offset_y =
                animate_f32_snapping(format!("viewer:offy:{item_id}"), offset.y, dragging, spec);
            let bounds_y = zoom.bounds.get().y.max(1.0);
            let fraction = (dismiss.abs() / bounds_y).clamp(0.0, 1.0);
            let dismiss_scale = 1.0 - fraction * 0.2;
            Box(Modifier::new()
                .fill_max_size()
                .scale(dismiss_scale)
                .translate(0.0, dismiss))
            .child(
                Box(Modifier::new()
                    .fill_max_size()
                    .scale(scale)
                    .translate(offset_x, offset_y)
                    .transformable(&transforms, true, true))
                .child(stack.clone()),
            )
        }
    };
    // Pager owns horizontal moves. This page claims vertical-dominant
    // drags (dismiss) and any drag while zoomed (pan).
    struct DragSession {
        id: repose_core::PointerId,
        start: Vec2,
        last: Vec2,
        claimed: bool,
        rejected: bool,
    }
    let drag_state = remember_with_key(format!("viewer:drag:{}", event.item_id), || {
        RefCell::new(None::<DragSession>)
    });
    let pressed = remember_with_key(format!("viewer:pressed:{}", event.item_id), || {
        Cell::new(false)
    });
    let last_tap = remember_with_key(format!("viewer:tap:{}", event.item_id), || {
        Cell::new(Vec2::ZERO)
    });
    let slop = Dp(8.0).to_px().0;
    let finish_drag = {
        let zoom = zoom.clone();
        let store = store.clone();
        let scope = scope.clone();
        let drag_state = drag_state.clone();
        move |dismiss_ok: bool| {
            let was_claimed = drag_state.borrow().as_ref().is_some_and(|s| s.claimed);
            *drag_state.borrow_mut() = None;
            zoom.dragging.set(false);
            if !zoom.zoomed() {
                if was_claimed
                    && dismiss_ok
                    && zoom.dismiss.get().abs() > zoom.bounds.get().y * DRAG_THRESHOLD
                {
                    store.viewer_event_id.set(None);
                    return;
                }
                zoom.dismiss.set(0.0);
            }
            repose_core::scope_cache::mark_scope_dirty(&scope);
        }
    };
    ZStack(Modifier::new().fill_max_size().on_size_changed({
        let zoom = zoom.clone();
        move |size: Vec2| {
            zoom.set_bounds(Vec2 {
                x: size.x,
                y: size.y,
            })
        }
    }))
    .child((
        visual(),
        Box(Modifier::new()
            .fill_max_size()
            .on_pointer_down({
                let drag_state = drag_state.clone();
                let pressed = pressed.clone();
                move |ev| {
                    if !matches!(
                        ev.event,
                        repose_core::PointerEventKind::Down(repose_core::PointerButton::Primary)
                    ) {
                        return;
                    }
                    pressed.set(true);
                    *drag_state.borrow_mut() = Some(DragSession {
                        id: ev.id,
                        start: ev.position,
                        last: ev.position,
                        claimed: false,
                        rejected: false,
                    });
                }
            })
            .on_pointer_move({
                let drag_state = drag_state.clone();
                let zoom = zoom.clone();
                let scope = scope.clone();
                move |ev| {
                    let mut state = drag_state.borrow_mut();
                    let Some(session) = state.as_mut() else {
                        return;
                    };
                    if session.id != ev.id {
                        return;
                    }
                    let total = Vec2 {
                        x: ev.position.x - session.start.x,
                        y: ev.position.y - session.start.y,
                    };
                    let delta = Vec2 {
                        x: ev.position.x - session.last.x,
                        y: ev.position.y - session.last.y,
                    };
                    session.last = ev.position;
                    if session.rejected {
                        return;
                    }
                    if !session.claimed {
                        let past_slop = total.x.abs() >= slop || total.y.abs() >= slop;
                        if !past_slop {
                            return;
                        }
                        if zoom.zoomed() || total.y.abs() > total.x.abs() {
                            session.claimed = true;
                            zoom.dragging.set(true);
                            if !zoom.zoomed() {
                                zoom.dismiss.set(total.y - slop.copysign(total.y));
                            }
                        } else {
                            session.rejected = true;
                            return;
                        }
                    } else if zoom.zoomed() {
                        let offset = zoom.offset.get();
                        zoom.offset.set(Vec2 {
                            x: offset.x + delta.x,
                            y: offset.y + delta.y,
                        });
                        zoom.clamp_offset();
                    } else {
                        zoom.dismiss.set(zoom.dismiss.get() + delta.y);
                    }
                    drop(state);
                    ev.consume();
                    repose_core::scope_cache::mark_scope_dirty(&scope);
                }
            })
            .on_pointer_up({
                let finish_drag = finish_drag.clone();
                let last_tap = last_tap.clone();
                move |ev| {
                    last_tap.set(ev.position);
                    finish_drag(true);
                }
            })
            .on_pointer_cancel({
                let finish_drag = finish_drag.clone();
                move |_ev| finish_drag(false)
            })
            .on_double_click({
                let zoom = zoom.clone();
                let scope = scope.clone();
                let last_tap = last_tap.clone();
                move || {
                    zoom.double_tap_toggle(last_tap.get());
                    repose_core::scope_cache::mark_scope_dirty(&scope);
                }
            })
            .clickable()
            .on_click({
                let chrome = chrome.clone();
                let pressed = pressed.clone();
                move || {
                    if pressed.take() {
                        chrome.set(!chrome.get());
                    }
                }
            })),
    ))
}

pub fn image_viewer(store: Rc<Store>, events: Rc<Vec<MessageEvent>>) -> View {
    let synced = remember_with_key("viewer:synced", || RefCell::new(None::<(String, usize)>));
    let open = store.viewer_event_id.get();
    if open.is_none() {
        synced.borrow_mut().take();
        return Box(Modifier::new());
    }
    let viewable: Rc<Vec<usize>> = Rc::new(
        events
            .iter()
            .enumerate()
            .filter(|(_, e)| is_viewable(e))
            .map(|(index, _)| index)
            .collect(),
    );
    let total = viewable.len();
    let index = open
        .as_ref()
        .and_then(|id| {
            viewable
                .iter()
                .position(|&source| &events[source].item_id == id)
        })
        .unwrap_or(0);
    let pager = remember_with_key("viewer:pager", || PagerState::new(total.max(1)));
    pager.set_page_count(total);
    let chrome = remember_with_key("viewer:chrome", || signal(true));
    if let Some(id) = &open {
        let target = (id.clone(), index);
        if synced.borrow().as_ref() != Some(&target) {
            pager.scroll_to_page(index);
            chrome.set(true);
            *synced.borrow_mut() = Some(target);
        }
    }
    let displayed = if total == 0 {
        0
    } else {
        pager.current_page().min(total - 1)
    };
    let Some(event) = viewable
        .get(displayed)
        .and_then(|&source| events.get(source))
        .cloned()
    else {
        store.viewer_event_id.set(None);
        return Box(Modifier::new());
    };
    let zooms = remember_with_key("viewer:zooms", || {
        RefCell::new(HashMap::<String, Rc<ZoomCell>>::new())
    });
    let zoom_for = {
        let zooms = zooms.clone();
        move |item_id: &str| -> Rc<ZoomCell> {
            let mut map = zooms.borrow_mut();
            map.entry(item_id.to_owned())
                .or_insert_with(|| Rc::new(ZoomCell::new()))
                .clone()
        }
    };
    let page = {
        let store = store.clone();
        let events = events.clone();
        let viewable = viewable.clone();
        let chrome = chrome.clone();
        let zoom_for = zoom_for.clone();
        move |page: usize| {
            let Some(entry) = viewable
                .get(page)
                .and_then(|&source| events.get(source))
                .cloned()
            else {
                return Box(Modifier::new().fill_max_size());
            };
            let zoom = zoom_for(&entry.item_id);
            image_page(store.clone(), entry, zoom, chrome.clone())
        }
    };
    let current_zoom = zoom_for(&event.item_id);
    let focus = remember_with_key("viewer:focus", repose_core::runtime::FocusRequester::new);
    let focus_once = remember_with_key("viewer:focus-once", || RefCell::new(None::<String>));
    if let Some(id) = &open {
        if focus_once.borrow().as_ref() != Some(id) {
            if focus.try_request_focus() {
                *focus_once.borrow_mut() = Some(id.clone());
            } else {
                repose_core::request_frame();
            }
        }
    } else {
        focus_once.borrow_mut().take();
    }
    let scope = repose_core::scope_cache::current_scope_key().unwrap_or_default();
    let key_store = store.clone();
    let key_pager = pager.clone();
    let key_zoom = current_zoom.clone();
    let key_scope = scope.clone();
    let key_handler = move |event: repose_core::input::KeyEvent| -> bool {
        use repose_core::input::{Key, KeyEventType};
        if event.event_type != KeyEventType::Down {
            return false;
        }
        if event.key == Key::Escape {
            key_store.viewer_event_id.set(None);
            return true;
        }
        if event.is_ctrl_pressed() || event.is_meta_pressed() || event.is_alt_pressed() {
            return false;
        }
        let step = key_zoom.pan_step();
        let consumed = match event.key {
            Key::Character('+' | '=') | Key::Numpad('+') => {
                key_zoom.step_zoom(0.25);
                true
            }
            Key::Character('-') | Key::Numpad('-') => {
                key_zoom.step_zoom(-0.25);
                true
            }
            Key::Enter | Key::NumpadEnter => {
                key_zoom.double_tap_toggle(Vec2 {
                    x: key_zoom.bounds.get().x / 2.0,
                    y: key_zoom.bounds.get().y / 2.0,
                });
                true
            }
            Key::ArrowLeft => {
                if !key_zoom.pan_by(Vec2 { x: step.x, y: 0.0 }) {
                    key_pager.scroll_to_page(displayed.saturating_sub(1));
                }
                true
            }
            Key::ArrowRight => {
                if !key_zoom.pan_by(Vec2 { x: -step.x, y: 0.0 }) {
                    key_pager.scroll_to_page((displayed + 1).min(total.saturating_sub(1)));
                }
                true
            }
            Key::ArrowUp => key_zoom.pan_by(Vec2 { x: 0.0, y: step.y }),
            Key::ArrowDown => key_zoom.pan_by(Vec2 { x: 0.0, y: -step.y }),
            _ => false,
        };
        if consumed {
            repose_core::scope_cache::mark_scope_dirty(&key_scope);
        }
        consumed
    };
    let chrome_spec = AnimationSpec::tween(
        web_time::Duration::from_millis(300),
        repose_core::animation::Easing::FastOutSlowIn,
    );
    ZStack(
        Modifier::new()
            .fill_max_size()
            .background(Color::BLACK)
            .focusable(true)
            .focus_requester(focus.as_ref().clone())
            .on_preview_key_event(key_handler),
    )
    .child((
        HorizontalPager(
            "viewer",
            pager.clone(),
            page,
            PagerConfig {
                modifier: Modifier::new().fill_max_size(),
                beyond_viewport_page_count: 1,
                user_scroll_enabled: !current_zoom.zoomed(),
                ..Default::default()
            },
        ),
        Box(Modifier::new()
            .fill_max_width()
            .align_self(AlignSelf::START))
        .child(repose_ui::anim_ext::AnimatedVisibility(
            chrome.get(),
            top_chrome(&event, store.clone()),
            repose_ui::anim_ext::AnimatedVisibilityConfig {
                key: "viewer:top-chrome".into(),
                enter: repose_ui::anim_ext::fadeIn(chrome_spec.clone()),
                exit: repose_ui::anim_ext::fadeOut(chrome_spec),
                ..Default::default()
            },
        )),
        Box(Modifier::new()
            .fill_max_width()
            .absolute()
            .offset_bottom(Dp::ZERO))
        .child(repose_ui::anim_ext::AnimatedVisibility(
            chrome.get(),
            bottom_chrome(&event, displayed, total),
            repose_ui::anim_ext::AnimatedVisibilityConfig {
                key: "viewer:bottom-chrome".into(),
                enter: repose_ui::anim_ext::fadeIn(chrome_spec.clone()),
                exit: repose_ui::anim_ext::fadeOut(chrome_spec),
                ..Default::default()
            },
        )),
    ))
}
