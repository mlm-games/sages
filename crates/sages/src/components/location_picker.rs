use std::cell::{Cell, RefCell};
use std::rc::Rc;

use mln_rs::mln_engine::camera::GesturePhase;
use repose_core::gesture::TransformableState;
use repose_core::input::{PointerButton, PointerEventKind, PointerId};
use repose_core::prelude::*;
use repose_material::material3::*;
use repose_material::Icon;
use repose_ui::*;

use super::map_host::{MapHost, is_dark_surface};
use crate::components::scheduled;
use crate::request::Request;
use crate::store::Store;
use crate::symbols::Symbols;
use crate::l10n;

const DEFAULT_ZOOM: f64 = 14.0;
const FOCUS_ZOOM: f64 = 14.0;

struct GestureState {
    pointers: Vec<(PointerId, Vec2)>,
    pan_started: bool,
}

pub fn location_picker(store: Rc<Store>, room_id: &str) -> View {
    let th = theme();
    let host: Rc<RefCell<Option<MapHost>>> =
        remember_with_key("location-picker:host", || RefCell::new(None::<MapHost>));
    let host_error: Rc<RefCell<Option<String>>> =
        remember_with_key("location-picker:error", || RefCell::new(None::<String>));
    let size_cell: Rc<Cell<(f32, f32)>> =
        remember_with_key("location-picker:size", || Cell::new((0.0, 0.0)));
    let origin_cell: Rc<Cell<Vec2>> =
        remember_with_key("location-picker:origin", || Cell::new(Vec2::ZERO));
    let scale_cell: Rc<Cell<f32>> =
        remember_with_key("location-picker:scale", || Cell::new(1.0));
    let scale = repose_core::locals::density().scale;
    if scale > 0.0 {
        scale_cell.set(scale);
    }
    let gesture: Rc<RefCell<GestureState>> = remember_with_key("location-picker:gesture", || {
        RefCell::new(GestureState {
            pointers: Vec::new(),
            pan_started: false,
        })
    });
    let last_center_seq: Rc<Cell<u64>> =
        remember_with_key("location-picker:center-seq", || Cell::new(0));
    let pending_schedule: Rc<Signal<Option<String>>> =
        remember_with_key("location-picker:pending", || signal(None::<String>));
    let schedule_state: Rc<SheetState> =
        remember_with_key("location-picker:schedule-sheet", || SheetState::new(Dp(460.0)));
    let capability: Rc<Request<bool>> =
        remember_with_key("location-picker:capability", Request::<bool>::new);
    if scheduled::capability_sheet_result(&capability, &schedule_state, true) == Some(false) {
        pending_schedule.set(None);
    }
    let sheet_was_visible: Rc<Cell<bool>> =
        remember_with_key("location-picker:sheet-visible", || Cell::new(false));

    let was_open: Rc<Cell<bool>> =
        remember_with_key("location-picker:was-open", || Cell::new(false));
    let open = store.location_picker_open.get();
    if was_open.get() && !open {
        *host.borrow_mut() = None;
        *host_error.borrow_mut() = None;
        *gesture.borrow_mut() = GestureState {
            pointers: Vec::new(),
            pan_started: false,
        };
        pending_schedule.set(None);
    }
    was_open.set(open);
    if !open {
        return Box(Modifier::new());
    }
    let sheet_visible = schedule_state.is_visible();
    if sheet_was_visible.get() && !sheet_visible {
        pending_schedule.set(None);
    }
    sheet_was_visible.set(sheet_visible);

    let dark = is_dark_surface(&th);
    let (size_w, size_h) = size_cell.get();
    let logical_w = size_w.round().max(0.0) as u32;
    let logical_h = size_h.round().max(0.0) as u32;
    if logical_w > 0 && logical_h > 0 {
        if host.borrow().is_none()
            && host_error.borrow().is_none()
            && let Some(rc) = store.render_context()
        {
            match MapHost::new(
                &rc,
                logical_w,
                logical_h,
                scale_cell.get().max(0.01),
                dark,
                store.picker_initial.peek(),
                DEFAULT_ZOOM,
                &[],
            ) {
                Ok(created) => {
                    last_center_seq.set(store.picker_center_seq.peek());
                    *host.borrow_mut() = Some(created);
                }
                Err(error) => *host_error.borrow_mut() = Some(error),
            }
        }
        if let Some(created) = host.borrow_mut().as_mut() {
            if created.logical_w != logical_w
                || created.logical_h != logical_h
                || (created.pixel_ratio - scale_cell.get()).abs() > f32::EPSILON
            {
                created.resize(logical_w, logical_h, scale_cell.get().max(0.01));
            }
            if created.dark != dark {
                created.set_dark(dark);
            }
            created.pump();
        }
        let seq = store.picker_center_seq.get();
        if seq != last_center_seq.get() {
            if let (Some((lat, lon)), Some(created)) =
                (store.picker_initial.peek(), host.borrow().as_ref())
            {
                created.jump_to(lat, lon, FOCUS_ZOOM, true);
                last_center_seq.set(seq);
            }
        }
    }

    let sending = store.location_picker_sending.get();
    let centering = store.picker_centering.get();
    let transforms: Rc<TransformableState> = {
        let host = host.clone();
        let origin = origin_cell.clone();
        let scale = scale_cell.clone();
        remember_with_key("location-picker:transform", move || {
            TransformableState::new(move |zoom_change, pan_or_center, rotation| {
                let binding = host.borrow();
                let Some(created) = binding.as_ref() else {
                    return;
                };
                let scale = scale.get().max(0.01) as f64;
                if (zoom_change - 1.0).abs() > f32::EPSILON {
                    let cx = pan_or_center.x as f64 / scale - origin.get().x as f64;
                    let cy = pan_or_center.y as f64 / scale - origin.get().y as f64;
                    created.apply_pinch(zoom_change as f64, cx, cy, 0.0, 0.0);
                } else if rotation.abs() <= f32::EPSILON {
                    created.apply_pan(
                        pan_or_center.x as f64 / scale,
                        pan_or_center.y as f64 / scale,
                        GesturePhase::Update,
                    );
                }
            })
        })
    };

    let handle = host.borrow().as_ref().map(|created| created.handle);
    let error = host_error.borrow().clone();
    let host_error_text = host
        .borrow()
        .as_ref()
        .and_then(|created| created.error.clone())
        .or(error);
    let map_content = if host_error_text.is_some() {
        Center(Modifier::new().fill_max_size()).child(
            Text(l10n::text("could_not_get_location"))
                .size(th.typography.body_medium)
                .color(th.error)
                .text_align(repose_core::TextAlign::Center),
        )
    } else if let Some(handle) = handle {
        Image(Modifier::new().fill_max_size(), handle)
            .image_fit(repose_core::ImageFit::Contain)
    } else {
        Center(Modifier::new().fill_max_size()).child(CircularProgressIndicator(
            None,
            CircularProgressIndicatorConfig {
                modifier: Modifier::new().size(Dp(32.0), Dp(32.0)),
                color: th.primary,
                ..Default::default()
            },
        ))
    };

    let pin_offset = -Dp(24.0).to_px().0;
    let pin = Column(
        Modifier::new()
            .fill_max_size()
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::CENTER),
    )
    .child(
        Box(Modifier::new()
            .size(Dp(48.0), Dp(48.0))
            .translate(0.0, pin_offset))
        .child(
            Icon(Symbols::location_on)
                .size(Sp(48.0))
                .color(th.primary),
        ),
    );

    let close_store = store.clone();
    let center_store = store.clone();
    let top_buttons = Row(
        Modifier::new()
            .fill_max_width()
            .padding(Dp(16.0))
            .justify_content(JustifyContent::END)
            .gap(Dp(8.0)),
    )
    .child((
        FilledIconButton(
            if centering {
                CircularProgressIndicator(
                    None,
                    CircularProgressIndicatorConfig {
                        modifier: Modifier::new().size(Dp(20.0), Dp(20.0)),
                        stroke_width: Dp(2.0),
                        ..Default::default()
                    },
                )
            } else {
                Icon(Symbols::my_location).size(Sp(24.0))
            },
            move || {
                if !center_store.picker_centering.get() {
                    center_store.center_picker_on_me();
                }
            },
            IconButtonConfig { enabled: !centering, ..Default::default() },
        ),
        FilledIconButton(
            Icon(Symbols::close).size(Sp(24.0)),
            move || {
                close_store.location_picker_open.set(false);
                close_store.picker_initial.set(None);
            },
            IconButtonConfig::default(),
        ),
    ));

    let send_center = {
        let host = host.clone();
        let store = store.clone();
        let room = room_id.to_owned();
        move || {
            if store.location_picker_sending.get() {
                return;
            }
            let Some((lat, lon)) = host.borrow().as_ref().map(|created| created.center())
            else {
                return;
            };
            store.send_picked_location(room.clone(), lat, lon);
        }
    };
    let pick_for_schedule = {
        let host = host.clone();
        let store = store.clone();
        let capability = capability.clone();
        let pending = pending_schedule.clone();
        move || {
            if store.location_picker_sending.get() {
                return;
            }
            let Some((lat, lon)) = host.borrow().as_ref().map(|created| created.center())
            else {
                return;
            };
            pending.set(Some(format!("geo:{lat},{lon}")));
            if !capability.pending() {
                capability.start(&store, |core| async move {
                    core.supports_delayed_events().await
                });
            }
        }
    };
    let send_content = if sending {
        Row(Modifier::new()
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::CENTER)
            .gap(Dp(8.0)))
        .child((
            CircularProgressIndicator(
                None,
                CircularProgressIndicatorConfig {
                    modifier: Modifier::new().size(Dp(20.0), Dp(20.0)),
                    stroke_width: Dp(2.0),
                    color: th.on_primary,
                    ..Default::default()
                },
            ),
            Text(l10n::text("sending"))
                .size(th.typography.body_large)
                .color(th.on_primary),
        ))
    } else {
        Row(Modifier::new()
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::CENTER)
            .gap(Dp(8.0)))
        .child((
            Icon(Symbols::location_on).size(Sp(24.0)).color(th.on_primary),
            Text(l10n::text("map_send_location"))
                .size(th.typography.body_large)
                .color(th.on_primary),
        ))
    };
    let send_button = Column(
        Modifier::new()
            .fill_max_size()
            .padding(Dp(24.0))
            .justify_content(JustifyContent::END),
    )
    .child(
        Box(Modifier::new()
            .fill_max_width()
            .height(Dp(52.0))
            .clip_rounded(th.shapes.medium)
            .background(th.primary)
            .clickable()
            .on_click(send_center)
            .on_long_click(pick_for_schedule)
            .semantics(
                Semantics::new(Role::Button)
                    .with_label(l10n::text("map_send_location")),
            ))
        .child(
            Center(Modifier::new().fill_max_size()).child(send_content),
        ),
    );

    let down_gesture = gesture.clone();
    let move_host = host.clone();
    let move_gesture = gesture.clone();
    let move_scale = scale_cell.clone();
    let up_gesture = gesture.clone();
    let cancel_gesture = gesture.clone();
    let dbl_host = host.clone();
    let map_box = Box(Modifier::new()
        .fill_max_size()
        .background(th.surface_container)
        .on_size_changed({
            let cell = size_cell.clone();
            move |size| {
                let next = (size.x, size.y);
                if cell.get() != next {
                    cell.set(next);
                    repose_core::request_frame();
                }
            }
        })
        .on_globally_positioned({
            let origin = origin_cell.clone();
            move |rect| {
                origin.set(Vec2 {
                    x: rect.x,
                    y: rect.y,
                });
            }
        })
        .on_pointer_down(move |event| {
            if !matches!(
                event.event,
                PointerEventKind::Down(PointerButton::Primary)
            ) {
                return;
            }
            let mut state = down_gesture.borrow_mut();
            if !state.pointers.iter().any(|(id, _)| *id == event.id) {
                state.pointers.push((event.id, event.position));
            }
        })
        .on_pointer_move(move |event| {
            let scale = move_scale.get().max(0.01) as f64;
            let mut state = move_gesture.borrow_mut();
            let Some(entry) = state
                .pointers
                .iter_mut()
                .find(|(id, _)| *id == event.id)
            else {
                return;
            };
            let previous = entry.1;
            entry.1 = event.position;
            let delta = Vec2 {
                x: event.position.x - previous.x,
                y: event.position.y - previous.y,
            };
            if state.pointers.len() == 1 {
                if delta.x == 0.0 && delta.y == 0.0 {
                    return;
                }
                let phase = if state.pan_started {
                    GesturePhase::Update
                } else {
                    GesturePhase::Begin
                };
                state.pan_started = true;
                drop(state);
                if let Some(created) = move_host.borrow().as_ref() {
                    created.apply_pan(delta.x as f64 / scale, delta.y as f64 / scale, phase);
                }
                event.consume();
            }
        })
        .on_pointer_up(move |event| {
            let mut state = up_gesture.borrow_mut();
            state.pointers.retain(|(id, _)| *id != event.id);
            state.pan_started = false;
        })
        .on_pointer_cancel(move |event| {
            let mut state = cancel_gesture.borrow_mut();
            state.pointers.retain(|(id, _)| *id != event.id);
            state.pan_started = false;
        })
        .on_double_click(move || {
            if let Some(created) = dbl_host.borrow().as_ref() {
                let (lat, lon) = created.center();
                created.jump_to(lat, lon, created.zoom() + 1.0, true);
            }
        })
        .transformable(&transforms, true, true))
    .child(
        ZStack(Modifier::new().fill_max_size().clip_to_bounds()).child((
            map_content,
            pin,
            top_buttons,
            send_button,
        )),
    );

    let insets = repose_core::locals::window_insets();
    let padded = Box(Modifier::new()
        .fill_max_size()
        .background(th.background)
        .padding_values(repose_core::PaddingValues {
            left: Px(insets.left).to_dp(),
            right: Px(insets.right).to_dp(),
            top: Px(insets.top).to_dp(),
            bottom: Px(insets.bottom).to_dp(),
        }))
    .child(map_box);

    let schedule_overlay = if let Some(geo_uri) = pending_schedule.get() {
        let pending = pending_schedule.clone();
        scheduled::location_schedule_overlay(
            &store,
            room_id,
            schedule_state.clone(),
            geo_uri,
            Rc::new(move || pending.set(None)),
        )
    } else {
        Box(Modifier::new())
    };
    ZStack(Modifier::new().fill_max_size()).child((padded, schedule_overlay))
}
