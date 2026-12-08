use std::cell::{Cell, RefCell};
use std::rc::Rc;

use repose_core::gesture::TransformableState;
use repose_core::prelude::*;
use repose_core::{FontWeight, PaddingValues};
use repose_material::material3::*;
use repose_material::Icon;
use repose_ui::*;
use sages_core::{EventType, MessageEvent};

use super::avatar::avatar;
use super::core::ripple_clickable;
use super::format;
use super::map_host::{
    MapGestureState, MapHost, color_hex, is_dark_surface, map_gesture_handlers,
    new_map_transformable, pins_feature_collection,
};
use super::message_bubble::BubbleArgs;
use super::sheets::{scroll_sheet_content, sync_sheet_request};
use super::reactions::reaction_chips_row;
use crate::l10n;
use crate::store::{LocationViewer, Store};
use crate::symbols::Symbols;
use crate::theme;

const VIEWER_ZOOM: f64 = 14.0;
const USER_COLORS: [&str; 10] = [
    "#6750A4", "#2196F3", "#4CAF50", "#FF9800", "#E91E63", "#00BCD4", "#9C27B0", "#FF5722",
    "#607D8B", "#795548",
];

pub fn parse_geo_uri(geo_uri: &str) -> Option<(f64, f64)> {
    let cleaned = geo_uri
        .strip_prefix("geo:")
        .unwrap_or(geo_uri)
        .split('?')
        .next()
        .unwrap_or_default()
        .split(';')
        .next()
        .unwrap_or_default();
    let mut parts = cleaned.split(',');
    let lat: f64 = parts.next()?.trim().parse().ok()?;
    let lon: f64 = parts.next()?.trim().parse().ok()?;
    if parts.next().is_some() || !lat.is_finite() || !lon.is_finite() {
        return None;
    }
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return None;
    }
    Some((lat, lon))
}

fn placeholder_map(th: &Theme) -> View {
    Box(Modifier::new()
        .fill_max_size()
        .background(th.primary_container.with_alpha_f32(0.3)))
    .child(
        Center(Modifier::new().fill_max_size()).child(
            Icon(Symbols::location_on)
                .size(Sp(40.0))
                .color(th.primary),
        ),
    )
}

thread_local! {
    static LOCATION_MAP_HOSTS: RefCell<std::collections::HashMap<
        String,
        std::rc::Weak<RefCell<Option<MapHost>>>,
    >> = RefCell::new(std::collections::HashMap::new());
    static LOCATION_MAP_FAILED: RefCell<std::collections::HashSet<String>> =
        RefCell::new(std::collections::HashSet::new());
}

fn location_map_host(event_id: &str) -> Rc<RefCell<Option<MapHost>>> {
    LOCATION_MAP_HOSTS.with(|hosts| {
        let mut hosts = hosts.borrow_mut();
        hosts.retain(|_, cell| cell.upgrade().is_some());
        if let Some(cell) = hosts.get(event_id).and_then(|cell| cell.upgrade()) {
            return cell;
        }
        let cell = Rc::new(RefCell::new(None::<MapHost>));
        hosts.insert(event_id.to_string(), Rc::downgrade(&cell));
        cell
    })
}

pub fn pump_timeline_location_maps() {
    let cells: Vec<Rc<RefCell<Option<MapHost>>>> = LOCATION_MAP_HOSTS.with(|hosts| {
        hosts
            .borrow()
            .values()
            .filter_map(|cell| cell.upgrade())
            .collect()
    });
    for cell in cells {
        if let Some(created) = cell.borrow_mut().as_mut() {
            created.pump();
        }
    }
}

pub fn timeline_location_map(
    store: Rc<Store>,
    event_id: &str,
    lat: f64,
    lon: f64,
) -> View {
    let th = theme();
    let host = location_map_host(event_id);
    let failed_before = LOCATION_MAP_FAILED.with(|failed| failed.borrow().contains(event_id));
    let scale = repose_core::locals::density().scale;
    let dark = is_dark_surface(&th);
    let event_id_owned = event_id.to_string();
    BoxWithConstraints(Modifier::new().fill_max_size(), move |bounds| {
        let logical_w = bounds.max_width.0.round().max(0.0) as u32;
        let logical_h = bounds.max_height.0.round().max(0.0) as u32;
        if logical_w > 0 && logical_h > 0 && !failed_before {
            if host.borrow().is_none()
                && let Some(rc) = store.render_context()
            {
                let pins: Vec<(f64, f64, String)> = Vec::new();
                match MapHost::new(
                    &rc,
                    logical_w,
                    logical_h,
                    scale.max(0.01),
                    dark,
                    Some((lat, lon)),
                    VIEWER_ZOOM,
                    &pins,
                ) {
                    Ok(created) => *host.borrow_mut() = Some(created),
                    Err(error) => {
                        log::error!("location map host creation failed: {error}");
                        LOCATION_MAP_FAILED
                            .with(|failed| failed.borrow_mut().insert(event_id_owned.clone()));
                    }
                }
            }
            if let Some(created) = host.borrow_mut().as_mut() {
                if created.logical_w != logical_w
                    || created.logical_h != logical_h
                    || (created.pixel_ratio - scale).abs() > f32::EPSILON
                {
                    created.resize(logical_w, logical_h, scale.max(0.01));
                }
                if created.dark != dark {
                    created.set_dark(dark);
                }
                created.pump();
                if let Some(error) = &created.error {
                    log::error!("location map host error: {error}");
                    LOCATION_MAP_FAILED
                        .with(|failed| failed.borrow_mut().insert(event_id_owned.clone()));
                }
            }
        }
        let handle = host.borrow().as_ref().map(|created| created.handle);
        let failed = failed_before
            || host
                .borrow()
                .as_ref()
                .is_some_and(|created| created.error.is_some());
        if failed {
            placeholder_map(&th)
        } else if let Some(handle) = handle {
            Box(Modifier::new().fill_max_size()).child(
                ZStack(Modifier::new().fill_max_size().clip_to_bounds()).child((
                    Image(Modifier::new().fill_max_size(), handle)
                        .image_fit(repose_core::ImageFit::Cover),
                    Center(Modifier::new().fill_max_size()).child(
                        Box(Modifier::new()
                            .size(Dp(16.0), Dp(16.0))
                            .clip_rounded(Dp(8.0))
                            .background(th.primary)
                            .border(Dp(2.0), Color::WHITE, Dp(8.0))),
                    ),
                )),
            )
        } else {
            placeholder_map(&th)
        }
    })
}

pub fn location_item(
    store: Rc<Store>,
    event: &MessageEvent,
    args: &BubbleArgs,
    sender_name: &str,
) -> View {
    let th = theme();
    let live_info = event.live_location.as_ref().expect("location event");
    let is_live = event.event_type == EventType::LiveLocation || live_info.is_live;
    let coords = parse_geo_uri(&live_info.geo_uri);
    let own_active_share = is_live
        && live_info.is_live
        && store.active_user_id().as_deref() == Some(event.sender.as_str())
        && store
            .live_sharing_rooms
            .get()
            .iter()
            .any(|room| room == &event.room_id);

    let mut header_children: Vec<View> = vec![
        avatar(
            &store,
            sender_name,
            event.sender_avatar_url.as_deref(),
            Dp(24.0),
            th.primary_container,
            th.on_primary_container,
        ),
        Space(Modifier::new().width(theme::spacing::SM)),
        Column(Modifier::new().weight(1.0).gap(Dp(0.0))).child((
            Text(sender_name.to_string())
                .size(th.typography.label_medium)
                .font_weight(FontWeight::MEDIUM)
                .max_lines(1)
                .overflow_ellipsize(),
            Text(l10n::text(if is_live {
                "timeline_shared_live_location"
            } else {
                "timeline_shared_location"
            }))
            .size(th.typography.label_small)
            .color(th.outline),
        )),
        Text(format::format_time(event.timestamp_ms, args.use_24_hour))
            .size(th.typography.label_small)
            .color(th.outline),
    ];
    if own_active_share {
        let stop_store = store.clone();
        let stop_room = event.room_id.clone();
        header_children.push(Space(Modifier::new().width(theme::spacing::SM)));
        header_children.push(
            IconButton(
                Icon(Symbols::close).size(Sp(18.0)),
                move || stop_store.stop_live_location(stop_room.clone()),
                IconButtonConfig {
                    colors: IconButtonColors {
                        container_color: th.error_container,
                        content_color: th.on_error_container,
                        disabled_container_color: th.error_container,
                        disabled_content_color: th.on_error_container,
                    },
                    modifier: Modifier::new().size(Dp(32.0), Dp(32.0)),
                    ..Default::default()
                },
            )
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("stop_sharing"))),
        );
    }
    let header = Row(Modifier::new()
        .fill_max_width()
        .padding_values(PaddingValues {
            left: theme::spacing::MD,
            right: theme::spacing::MD,
            top: theme::spacing::SM + Dp(4.0),
            bottom: theme::spacing::SM,
        })
        .align_items(AlignItems::CENTER)
        .gap(Dp(0.0)))
    .with_children(header_children);

    let map_area = match coords {
        Some((lat, lon)) => {
            let mut stack_children: Vec<View> =
                vec![timeline_location_map(store.clone(), &event.event_id, lat, lon)];
            if is_live {
                stack_children.push(
                    Column(Modifier::new()
                        .fill_max_size()
                        .padding(Dp(8.0))
                        .align_items(AlignItems::END))
                    .child(
                        Box(Modifier::new()
                            .clip_rounded(Dp(4.0))
                            .background(th.error)
                            .padding_values(PaddingValues {
                                left: Dp(6.0),
                                right: Dp(6.0),
                                top: Dp(2.0),
                                bottom: Dp(2.0),
                            }))
                        .child(
                            Text(l10n::text("live"))
                                .size(th.typography.label_small)
                                .font_weight(FontWeight::BOLD)
                                .color(th.on_error),
                        ),
                    ),
                );
            }
            Box(Modifier::new()
                .fill_max_width()
                .height(Dp(152.0))
                .clip_rounded(Dp(12.0)))
            .child(
                ZStack(Modifier::new().fill_max_size().clip_to_bounds())
                    .with_children(stack_children),
            )
        }
        None => Box(Modifier::new()
            .fill_max_width()
            .height(Dp(152.0))
            .clip_rounded(Dp(12.0)))
        .child(placeholder_map(&th)),
    };

    let content = Box(Modifier::new()
        .fill_max_width()
        .padding_values(PaddingValues {
            left: theme::spacing::MD,
            right: theme::spacing::MD,
            top: theme::spacing::XS,
            bottom: theme::spacing::XS,
        }))
    .child(
        Box(ripple_clickable(th.on_surface).fill_max_width()
            .on_click({
                let store = store.clone();
                let event_id = event.event_id.clone();
                let room_id = event.room_id.clone();
                let is_live = live_info.is_live;
                move || {
                    if store.message_selection.get() {
                        store.toggle_message_selection(&event_id);
                        return;
                    }
                    let Some((lat, lon)) = store
                        .messages
                        .get()
                        .iter()
                        .find(|message| message.event_id == event_id)
                        .and_then(|message| message.live_location.clone())
                        .and_then(|info| parse_geo_uri(&info.geo_uri))
                    else {
                        return;
                    };
                    store.location_viewer.set(Some(if is_live {
                        LocationViewer::Live {
                            room_id: room_id.clone(),
                            lat,
                            lon,
                        }
                    } else {
                        LocationViewer::Static { lat, lon }
                    }));
                }
            })
            .on_long_click({
                let cb = args.on_long_press.clone();
                move || cb()
            })
            .semantics(
                Semantics::new(Role::Button)
                    .with_label(l10n::text("timeline_shared_location")),
            ))
        .child(
            Column(
                Modifier::new()
                    .fill_max_width()
                    .background(th.surface_container_highest.with_alpha_f32(0.6))
                    .clip_rounded(Dp(12.0)),
            )
            .child((header, map_area)),
        ),
    );

    let mut children: Vec<View> = vec![content];
    if let Some(reactions) = reaction_chips_row(
        store.clone(),
        &event.room_id,
        &event.event_id,
        event.reactions.clone(),
        args.show_reaction_avatars,
    ) {
        children.push(
            Box(Modifier::new()
                .padding_values(crate::components::core::pad_h(theme::spacing::XS))
                .translate(0.0, Dp(-10.0).to_px().0)
                .align_self(AlignSelf::START))
            .child(reactions),
        );
    }
    Column(Modifier::new().fill_max_width()).with_children(children)
}

fn parse_hex_color(text: &str) -> Color {
    let hex = text.strip_prefix('#').unwrap_or(text);
    let channel = |start: usize| u8::from_str_radix(hex.get(start..start + 2).unwrap_or("00"), 16).unwrap_or(0);
    Color(channel(0), channel(2), channel(4), 255)
}

fn fit_live_camera(
    pins: &[(f64, f64, String)],
    logical_w: u32,
    logical_h: u32,
) -> Option<((f64, f64), f64)> {
    if pins.len() < 2 {
        return None;
    }
    let mut min_lat = f64::MAX;
    let mut max_lat = f64::MIN;
    let mut min_lon = f64::MAX;
    let mut max_lon = f64::MIN;
    for (lat, lon, _) in pins {
        min_lat = min_lat.min(*lat);
        max_lat = max_lat.max(*lat);
        min_lon = min_lon.min(*lon);
        max_lon = max_lon.max(*lon);
    }
    let span_lon = max_lon - min_lon;
    if !(0.0..=180.0).contains(&span_lon) {
        return None;
    }
    let avail_w = (logical_w as f64 - 96.0).max(1.0);
    let avail_h = (logical_h as f64 - 232.0).max(1.0);
    let zoom_x = if span_lon > 0.0 {
        (360.0 * avail_w / (256.0 * span_lon)).log2()
    } else {
        f64::MAX
    };
    let mercator = |lat: f64| {
        let radians = lat.to_radians();
        (1.0 - (radians.tan() + 1.0 / radians.cos()).ln() / std::f64::consts::PI) / 2.0
    };
    let span_y = (mercator(min_lat) - mercator(max_lat)).abs();
    let zoom_y = if span_y > 0.0 {
        (avail_h / (256.0 * span_y)).log2()
    } else {
        f64::MAX
    };
    let zoom = zoom_x.min(zoom_y).clamp(2.0, VIEWER_ZOOM);
    Some((((min_lat + max_lat) / 2.0, (min_lon + max_lon) / 2.0), zoom))
}

pub fn location_viewer(store: Rc<Store>, room_id: &str) -> View {
    let th = theme();
    let viewer = store.location_viewer.get();
    let host: Rc<RefCell<Option<MapHost>>> =
        remember_with_key("location-viewer:host", || RefCell::new(None::<MapHost>));
    let host_error: Rc<RefCell<Option<String>>> =
        remember_with_key("location-viewer:error", || RefCell::new(None::<String>));
    let size_cell: Rc<Cell<(f32, f32)>> =
        remember_with_key("location-viewer:size", || Cell::new((0.0, 0.0)));
    let origin_cell: Rc<Cell<Vec2>> =
        remember_with_key("location-viewer:origin", || Cell::new(Vec2::ZERO));
    let scale_cell: Rc<Cell<f32>> =
        remember_with_key("location-viewer:scale", || Cell::new(1.0));
    let scale = repose_core::locals::density().scale;
    if scale > 0.0 {
        scale_cell.set(scale);
    }
    let gesture: Rc<RefCell<MapGestureState>> = remember_with_key(
        "location-viewer:gesture",
        || RefCell::new(MapGestureState::new()),
    );
    let applied_pins: Rc<RefCell<String>> =
        remember_with_key("location-viewer:pins", || RefCell::new(String::new()));
    let was_open: Rc<Cell<bool>> =
        remember_with_key("location-viewer:was-open", || Cell::new(false));
    let last_center_seq: Rc<Cell<u64>> =
        remember_with_key("location-viewer:center-seq", || Cell::new(0));
    let follow_bounds: Rc<Cell<bool>> =
        remember_with_key("location-viewer:follow", || Cell::new(false));
    let bounds_fitted: Rc<Cell<bool>> =
        remember_with_key("location-viewer:bounds-fitted", || Cell::new(false));
    let selected_user: Rc<RefCell<Option<String>>> =
        remember_with_key("location-viewer:selected", || RefCell::new(None));
    let open = viewer.is_some();
    let was_open_prev = was_open.get();
    if was_open_prev && !open {
        *host.borrow_mut() = None;
        *host_error.borrow_mut() = None;
        gesture.borrow_mut().reset();
        applied_pins.borrow_mut().clear();
        follow_bounds.set(false);
        bounds_fitted.set(false);
        *selected_user.borrow_mut() = None;
    }
    was_open.set(open);
    if open && !was_open_prev {
        last_center_seq.set(store.picker_center_seq.peek());
        follow_bounds.set(matches!(viewer, Some(LocationViewer::Live { .. })));
        bounds_fitted.set(false);
        *selected_user.borrow_mut() = None;
    }
    let Some(viewer) = viewer else {
        return Box(Modifier::new());
    };

    let (initial, is_live_view) = match &viewer {
        LocationViewer::Static { lat, lon } => ((*lat, *lon), false),
        LocationViewer::Live { lat, lon, .. } => ((*lat, *lon), true),
    };
    let mut live_entries: Vec<(String, f64, f64, String)> = Vec::new();
    let pins: Vec<(f64, f64, String)> = match &viewer {
        LocationViewer::Static { lat, lon } => {
            vec![(*lat, *lon, color_hex(th.primary))]
        }
        LocationViewer::Live { .. } => {
            let shares: Vec<(String, f64, f64, String)> = store
                .live_location
                .get()
                .iter()
                .filter(|share| share.is_live)
                .filter_map(|share| {
                    parse_geo_uri(&share.geo_uri).map(|(lat, lon)| (share.user_id.clone(), lat, lon))
                })
                .enumerate()
                .map(|(index, (user_id, lat, lon))| {
                    (
                        user_id,
                        lat,
                        lon,
                        USER_COLORS[index % USER_COLORS.len()].to_string(),
                    )
                })
                .collect();
            if shares.is_empty() {
                vec![(initial.0, initial.1, color_hex(th.primary))]
            } else {
                live_entries = shares.clone();
                shares
                    .into_iter()
                    .map(|(_, lat, lon, color)| (lat, lon, color))
                    .collect()
            }
        }
    };

    let sheet_state =
        remember_with_key("location-viewer:sheet", || SheetState::new(Dp(340.0)));
    let sheet_open: Rc<Cell<bool>> =
        remember_with_key("location-viewer:sheet-open", || Cell::new(false));
    sync_sheet_request(&sheet_state, sheet_open.get(), || sheet_open.set(false));
    let sheet_own_active =
        is_live_view && store.live_sharing_rooms.get().iter().any(|room| room == room_id);

    let dark = is_dark_surface(&th);
    let (size_w, size_h) = size_cell.get();
    let logical_w = size_w.round().max(0.0) as u32;
    let logical_h = size_h.round().max(0.0) as u32;
    let (initial_center, initial_zoom) = if is_live_view {
        fit_live_camera(&pins, logical_w.max(1), logical_h.max(1))
            .unwrap_or((initial, VIEWER_ZOOM))
    } else {
        (initial, VIEWER_ZOOM)
    };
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
                Some(initial_center),
                initial_zoom,
                &pins,
            ) {
                Ok(created) => *host.borrow_mut() = Some(created),
                Err(error) => {
                    log::error!("location map host creation failed: {error}");
                    *host_error.borrow_mut() = Some(error);
                }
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
            let pins_json = pins_feature_collection(&pins);
            if *applied_pins.borrow() != pins_json {
                created.set_pins(&pins);
                *applied_pins.borrow_mut() = pins_json;
            }
            created.pump();
            if is_live_view && follow_bounds.get() && !bounds_fitted.get() {
                if let Some((center, zoom)) = fit_live_camera(&pins, logical_w, logical_h) {
                    created.jump_to(center.0, center.1, zoom, true);
                    bounds_fitted.set(true);
                }
            }
        }
        let seq = store.picker_center_seq.get();
        if seq != last_center_seq.get() {
            last_center_seq.set(seq);
            if let (Some((lat, lon)), Some(created)) =
                (store.picker_initial.peek(), host.borrow().as_ref())
            {
                created.jump_to(lat, lon, VIEWER_ZOOM, true);
            }
        }
    }

    let transforms: Rc<TransformableState> = {
        let host = host.clone();
        let origin = origin_cell.clone();
        let scale = scale_cell.clone();
        remember_with_key("location-viewer:transform", move || {
            new_map_transformable(host, origin, scale)
        })
    };
    let handlers = map_gesture_handlers(host.clone(), gesture.clone(), scale_cell.clone());
    let dbl_host = host.clone();

    let handle = host.borrow().as_ref().map(|created| created.handle);
    let failed = host_error.borrow().is_some()
        || host
            .borrow()
            .as_ref()
            .is_some_and(|created| created.error.is_some());
    let map_content = if failed {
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

    let close_store = store.clone();
    let center_store = store.clone();
    let viewer_centering = store.picker_centering.get();
    let top_buttons = Row(
        Modifier::new()
            .fill_max_width()
            .padding(Dp(16.0))
            .justify_content(JustifyContent::END)
            .gap(Dp(8.0)),
    )
    .child((
        FilledIconButton(
            if viewer_centering {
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
            IconButtonConfig {
                enabled: !viewer_centering,
                ..Default::default()
            },
        ),
        FilledIconButton(
            Icon(Symbols::close).size(Sp(24.0)),
            move || close_store.location_viewer.set(None),
            IconButtonConfig::default(),
        ),
    ));

    let tap_down: Rc<RefCell<Option<(repose_core::input::PointerId, Vec2)>>> =
        remember_with_key("location-viewer:tap-down", || RefCell::new(None));
    let tap_entries: Rc<Vec<(String, f64, f64, String)>> = Rc::new(live_entries.clone());
    let (inner_down, inner_move, inner_up, inner_cancel) =
        (handlers.down, handlers.move_, handlers.up, handlers.cancel);
    let down_tap = tap_down.clone();
    let down_follow = follow_bounds.clone();
    let down_handler: Rc<dyn Fn(repose_core::input::PointerEvent)> =
        Rc::new(move |event| {
            if matches!(
                event.event,
                repose_core::input::PointerEventKind::Down(
                    repose_core::input::PointerButton::Primary
                )
            ) {
                let mut tap = down_tap.borrow_mut();
                if tap.is_some() {
                    *tap = None;
                    down_follow.set(false);
                } else {
                    *tap = Some((event.id, event.position));
                }
            }
            inner_down(event);
        });
    let move_tap = tap_down.clone();
    let move_follow = follow_bounds.clone();
    let move_scale = scale_cell.clone();
    let move_handler: Rc<dyn Fn(repose_core::input::PointerEvent)> =
        Rc::new(move |event| {
            if let Some((id, start)) = *move_tap.borrow() {
                if id == event.id {
                    let dx = event.position.x - start.x;
                    let dy = event.position.y - start.y;
                    let slop = 12.0 * move_scale.get().max(0.01);
                    if dx * dx + dy * dy > slop * slop {
                        move_follow.set(false);
                    }
                }
            }
            inner_move(event);
        });
    let up_tap = tap_down.clone();
    let up_host = host.clone();
    let up_origin = origin_cell.clone();
    let up_scale = scale_cell.clone();
    let up_selected = selected_user.clone();
    let up_follow = follow_bounds.clone();
    let up_entries = tap_entries.clone();
    let up_handler: Rc<dyn Fn(repose_core::input::PointerEvent)> = Rc::new(move |event| {
        let tap_position = event.position;
        let mut is_tap = false;
        {
            let mut tap = up_tap.borrow_mut();
            if let Some((id, start)) = tap.as_ref() {
                if *id == event.id {
                    let dx = tap_position.x - start.x;
                    let dy = tap_position.y - start.y;
                    let slop = 12.0 * up_scale.get().max(0.01);
                    is_tap = dx * dx + dy * dy <= slop * slop;
                }
            }
            if tap.as_ref().is_some_and(|(id, _)| *id == event.id) {
                *tap = None;
            }
        }
        inner_up(event);
        if is_tap {
            let scale_f = up_scale.get().max(0.01) as f64;
            let origin = up_origin.get();
            let local_x = (tap_position.x - origin.x) as f64 / scale_f;
            let local_y = (tap_position.y - origin.y) as f64 / scale_f;
            let binding = up_host.borrow();
            if let Some(created) = binding.as_ref() {
                let mut best: Option<(f64, String, f64, f64)> = None;
                for (user_id, lat, lon, _) in up_entries.iter() {
                    if let Some((px, py)) = created.project(*lat, *lon) {
                        let dx = px - local_x;
                        let dy = py - local_y;
                        let dist_sq = dx * dx + dy * dy;
                        if best.as_ref().is_none_or(|(bd, _, _, _)| dist_sq < *bd) {
                            best = Some((dist_sq, user_id.clone(), *lat, *lon));
                        }
                    }
                }
                if let Some((dist_sq, user_id, lat, lon)) = best {
                    if dist_sq <= 24.0 * 24.0 {
                        *up_selected.borrow_mut() = Some(user_id);
                        up_follow.set(false);
                        created.jump_to(lat, lon, VIEWER_ZOOM, true);
                    }
                }
            }
        }
    });
    let cancel_tap = tap_down.clone();
    let cancel_handler: Rc<dyn Fn(repose_core::input::PointerEvent)> =
        Rc::new(move |event| {
            if cancel_tap
                .borrow()
                .as_ref()
                .is_some_and(|(id, _)| *id == event.id)
            {
                *cancel_tap.borrow_mut() = None;
            }
            inner_cancel(event);
        });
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
        .on_pointer_down(move |event| (down_handler)(event))
        .on_pointer_move(move |event| (move_handler)(event))
        .on_pointer_up(move |event| (up_handler)(event))
        .on_pointer_cancel(move |event| (cancel_handler)(event))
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
            top_buttons,
        )),
    );

    let insets = repose_core::locals::window_insets();
    let padded = Box(Modifier::new()
        .fill_max_size()
        .background(th.background)
        .padding_values(PaddingValues {
            left: Px(insets.left).to_dp(),
            right: Px(insets.right).to_dp(),
            top: Px(insets.top).to_dp(),
            bottom: Px(insets.bottom).to_dp(),
        }))
    .child(map_box);

    let mut overlay_children: Vec<View> = vec![padded];
    if !is_live_view {
        let copy_store = store.clone();
        overlay_children.push(
            Column(
                Modifier::new()
                    .fill_max_size()
                    .padding(Dp(24.0))
                    .justify_content(JustifyContent::END)
                    .align_items(AlignItems::CENTER),
            )
            .child(
                Box(ripple_clickable(th.on_primary_container)
                    .size(Dp(56.0), Dp(56.0))
                    .clip_rounded(Dp(16.0))
                    .background(th.primary_container)
                    .on_click(move || {
                        let _ = clipawl::blocking::write(&format!("{}, {}", initial.0, initial.1));
                        crate::app::show_snackbar(l10n::text("map_coordinates_copied"));
                        let _ = &copy_store;
                    })
                    .semantics(
                        Semantics::new(Role::Button)
                            .with_label(l10n::text("map_copy_coordinates")),
                    ))
                .child(
                    Center(Modifier::new().fill_max_size()).child(
                        Icon(Symbols::content_copy)
                            .size(Sp(24.0))
                            .color(th.on_primary_container),
                    ),
                ),
            ),
        );
    } else {
        let own_active = store
            .live_sharing_rooms
            .get()
            .iter()
            .any(|room| room == room_id);
        if !live_entries.is_empty() {
            let fab_open = sheet_open.clone();
            let mut fab_children: Vec<View> = Vec::new();
            if !follow_bounds.get() {
                if let Some((fit_center, fit_zoom)) =
                    fit_live_camera(&pins, logical_w.max(1), logical_h.max(1))
                {
                    let fit_host = host.clone();
                    let fit_follow = follow_bounds.clone();
                    let fit_fitted = bounds_fitted.clone();
                    fab_children.push(
                        Box(ripple_clickable(th.on_secondary_container)
                            .size(Dp(56.0), Dp(56.0))
                            .clip_rounded(Dp(16.0))
                            .background(th.secondary_container)
                            .on_click(move || {
                                if let Some(created) = fit_host.borrow().as_ref() {
                                    created.jump_to(fit_center.0, fit_center.1, fit_zoom, true);
                                }
                                fit_follow.set(true);
                                fit_fitted.set(true);
                            })
                            .semantics(
                                Semantics::new(Role::Button)
                                    .with_label(l10n::text("map_fit_all")),
                            ))
                        .child(
                            Center(Modifier::new().fill_max_size()).child(
                                Icon(Symbols::fullscreen)
                                    .size(Sp(24.0))
                                    .color(th.on_secondary_container),
                            ),
                        ),
                    );
                }
            }
            fab_children.push(
                Box(ripple_clickable(th.on_primary_container)
                    .size(Dp(56.0), Dp(56.0))
                    .clip_rounded(Dp(16.0))
                    .background(th.primary_container)
                    .on_click(move || fab_open.set(true))
                    .semantics(
                        Semantics::new(Role::Button).with_label(l10n::text("map_view_all")),
                    ))
                .child(
                    Center(Modifier::new().fill_max_size()).child(
                        Icon(Symbols::list)
                            .size(Sp(24.0))
                            .color(th.on_primary_container),
                    ),
                ),
            );
            overlay_children.push(
                Column(Modifier::new()
                    .fill_max_size()
                    .padding_values(PaddingValues {
                        left: Dp(16.0),
                        right: Dp(16.0),
                        top: Dp(16.0),
                        bottom: Dp(96.0),
                    })
                    .gap(Dp(8.0))
                    .align_items(AlignItems::END)
                    .justify_content(JustifyContent::CENTER))
                .with_children(fab_children),
            );
        }
        if own_active {
            let stop_store = store.clone();
            let stop_room = room_id.to_owned();
            overlay_children.push(
                Column(
                    Modifier::new()
                        .fill_max_size()
                        .padding(Dp(24.0))
                        .justify_content(JustifyContent::END)
                        .align_items(AlignItems::CENTER),
                )
                .child(
                    Button(
                        Modifier::new(),
                        move || stop_store.stop_live_location(stop_room.clone()),
                        ButtonConfig {
                            colors: Some(ButtonColors {
                                container_color: th.error,
                                content_color: th.on_error,
                                disabled_container_color: th.error,
                                disabled_content_color: th.on_error,
                            }),
                            ..Default::default()
                        },
                        || {
                            Row(Modifier::new()
                                .align_items(AlignItems::CENTER)
                                .gap(theme::spacing::SM))
                            .child((
                                Icon(Symbols::close).size(Sp(24.0)),
                                Text(l10n::text("live_location_stop_sharing")),
                            ))
                        },
                    ),
                ),
            );
        }
    }

    let sheet_content = if live_entries.is_empty() {
        Box(Modifier::new())
    } else {
        let mut rows: Vec<View> = vec![
            Text(l10n::text("live_locations_title"))
                .size(th.typography.title_large)
                .font_weight(FontWeight::BOLD)
                .color(th.on_surface),
        ];
        for (user_id, lat, lon, color) in &live_entries {
            let row_host = host.clone();
            let row_open = sheet_open.clone();
            let row_selected = selected_user.clone();
            let row_follow = follow_bounds.clone();
            let row_user = user_id.clone();
            let row_name = format::format_display_name(user_id);
            let (row_lat, row_lon) = (*lat, *lon);
            let is_selected = selected_user.borrow().as_deref() == Some(user_id.as_str());
            rows.push(
                Row(Modifier::new()
                    .fill_max_width()
                    .clip_rounded(theme::spacing::SM)
                    .background(
                        if is_selected {
                            th.primary_container.with_alpha_f32(0.5)
                        } else {
                            th.surface_variant.with_alpha_f32(0.5)
                        },
                    )
                    .padding(theme::spacing::MD)
                    .align_items(AlignItems::CENTER)
                    .gap(theme::spacing::MD)
                    .on_click(move || {
                        *row_selected.borrow_mut() = Some(row_user.clone());
                        row_follow.set(false);
                        if let Some(created) = row_host.borrow().as_ref() {
                            created.jump_to(row_lat, row_lon, VIEWER_ZOOM, true);
                        }
                        row_open.set(false);
                    }))
                .child((
                    Box(Modifier::new()
                        .size(Dp(12.0), Dp(12.0))
                        .clip_rounded(Dp(6.0))
                        .background(parse_hex_color(color))),
                    avatar(
                        &store,
                        &row_name,
                        None,
                        Dp(40.0),
                        th.primary_container,
                        th.on_primary_container,
                    ),
                    Text(row_name)
                        .size(th.typography.body_large)
                        .color(th.on_surface)
                        .max_lines(1)
                        .overflow_ellipsize()
                        .modifier(Modifier::new().weight(1.0)),
                )),
            );
        }
        if sheet_own_active {
            let stop_store = store.clone();
            let stop_room = room_id.to_owned();
            let stop_open = sheet_open.clone();
            rows.push(TextButton(
                Modifier::new(),
                move || {
                    stop_open.set(false);
                    stop_store.stop_live_location(stop_room.clone());
                },
                ButtonConfig::default(),
                || Text(l10n::text("stop_sharing")),
            ));
        }
        scroll_sheet_content(
            &sheet_state,
            Column(Modifier::new()
                .fill_max_width()
                .padding(theme::spacing::LG)
                .gap(theme::spacing::MD))
            .with_children(rows),
        )
    };
    overlay_children.push(ModalBottomSheet(
        sheet_state.clone(),
        Modifier::new(),
        sheet_content,
        Default::default(),
    ));

    ZStack(Modifier::new().fill_max_size()).with_children(overlay_children)
}
