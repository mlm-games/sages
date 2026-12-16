use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

#[cfg(feature = "map")]
use mln_rs::mln_engine::camera::{
    AnimationOptions, CameraDelta, CameraOptions, CameraUpdate, CameraUpdateMode, GesturePhase,
};
#[cfg(feature = "map")]
use mln_rs::mln_engine::geo::EdgeInsets;
#[cfg(feature = "map")]
use mln_rs::mln_style::geo::LatLng;
#[cfg(feature = "map")]
use mln_rs::{
    AcquiredFrame, AttachOptions, BorrowedRing, ConsumerSync, DemandMode, Device, FrameDemand,
    FrameTextureKind, GpuSync, Map, RenderSession, RenderTarget, Runtime, RuntimeOptions, SyncKind,
    SyncKinds,
};
use repose_core::gesture::TransformableState;
use repose_core::input::{PointerButton, PointerEvent, PointerEventKind, PointerId};
use repose_core::{Color, ImageHandle, RenderContext, Vec2};

pub const FALLBACK_LAT: f64 = -25.947028;
pub const FALLBACK_LON: f64 = 133.209639;

const PIN_SOURCE: &str = "sages-location-pins";
const PIN_LAYER: &str = "sages-location-pins-layer";

#[cfg(feature = "map")]
fn discard(_: mln_rs::Error) {}

#[cfg(feature = "map")]
pub fn shared_runtime() -> Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME
        .get_or_init(|| Runtime::new(&RuntimeOptions::default()).expect("mln runtime must start"))
        .clone()
}

#[cfg(feature = "map")]
pub fn wake() -> mln_rs::Wake {
    Arc::new(|| {
        #[cfg(target_arch = "wasm32")]
        repose_core::request_frame();
        #[cfg(not(target_arch = "wasm32"))]
        {
            repose_core::request_frame_globally();
            crate::platform::wake_event_loop();
        }
    })
}

pub fn style_url(dark: bool) -> &'static str {
    if dark {
        "https://tiles.openfreemap.org/styles/dark"
    } else {
        "https://tiles.openfreemap.org/styles/liberty"
    }
}

pub fn color_hex(color: Color) -> String {
    format!("#{:02X}{:02X}{:02X}", color.0, color.1, color.2)
}

pub fn is_dark_surface(th: &repose_core::Theme) -> bool {
    let c = th.colors.surface;
    (0.299 * c.0 as f32 + 0.587 * c.1 as f32 + 0.114 * c.2 as f32) / 255.0 < 0.5
}

#[cfg(feature = "map")]
fn ring_textures(device: &wgpu::Device, width: u32, height: u32) -> Vec<wgpu::Texture> {
    (0..2)
        .map(|_| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("location map"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        })
        .collect()
}

#[cfg(feature = "map")]
fn borrowed_ring(textures: &[wgpu::Texture], width: u32, height: u32) -> BorrowedRing {
    BorrowedRing::webgpu(mln_rs::mln_webgpu::BorrowedTextures {
        textures: textures.to_vec(),
        size: mln_rs::mln_gfx::Size::new(width, height),
        depth_textures: Vec::new(),
    })
}

#[cfg(feature = "map")]
fn point(x: f64, y: f64) -> mln_rs::mln_style::geometry::Point<f64> {
    mln_rs::mln_style::geometry::Point::new(x, y)
}

#[cfg(feature = "map")]
fn release_frame(frame: AcquiredFrame) {
    let _ = frame.release(ConsumerSync::of(GpuSync::of(SyncKind::QueueOrder)));
}

pub fn pins_feature_collection(pins: &[(f64, f64, String)]) -> String {
    let features: Vec<serde_json::Value> = pins
        .iter()
        .map(|(lat, lon, color)| {
            serde_json::json!({
                "type": "Feature",
                "properties": {"color": color},
                "geometry": {"type": "Point", "coordinates": [lon, lat]},
            })
        })
        .collect();
    serde_json::json!({"type": "FeatureCollection", "features": features}).to_string()
}

#[cfg(feature = "map")]
fn pin_layer_json() -> String {
    let mut json = String::from("{\"id\":\"");
    json.push_str(PIN_LAYER);
    json.push_str("\",\"type\":\"circle\",\"source\":\"");
    json.push_str(PIN_SOURCE);
    json.push_str(
        "\",\"paint\":{\"circle-radius\":8,\"circle-color\":[\"get\",\"color\"],\"circle-stroke-width\":3,\"circle-stroke-color\":\"#ffffff\"}}",
    );
    json
}

#[cfg(feature = "map")]
pub struct MapHost {
    held: VecDeque<AcquiredFrame>,
    session: Option<RenderSession>,
    map: Map,
    _runtime: Runtime,
    textures: Vec<wgpu::Texture>,
    pending_textures: Option<Vec<wgpu::Texture>>,
    resize_cell: Option<Arc<Mutex<Option<bool>>>>,
    pins_json: Arc<Mutex<String>>,
    device: wgpu::Device,
    rc: RenderContext,
    pub handle: ImageHandle,
    pub logical_w: u32,
    pub logical_h: u32,
    pixel_w: u32,
    pixel_h: u32,
    pub pixel_ratio: f32,
    token: u64,
    pub dark: bool,
    pub error: Option<String>,
}

#[cfg(feature = "map")]
impl Drop for MapHost {
    fn drop(&mut self) {
        self.rc.remove_image(self.handle);
    }
}

#[cfg(feature = "map")]
impl MapHost {
    pub fn new(
        rc: &RenderContext,
        logical_w: u32,
        logical_h: u32,
        pixel_ratio: f32,
        dark: bool,
        initial: Option<(f64, f64)>,
        zoom: f64,
        pins: &[(f64, f64, String)],
    ) -> Result<Self, String> {
        let (device, queue, format) = repose_render_wgpu::current_device()
            .ok_or_else(|| "renderer device unavailable".to_string())?;
        let pixel_w = ((logical_w as f32 * pixel_ratio).round() as u32).max(1);
        let pixel_h = ((logical_h as f32 * pixel_ratio).round() as u32).max(1);
        let runtime = shared_runtime();
        let engine_options = mln_rs::mln_engine::map::MapOptions {
            size: mln_rs::mln_style::size::Size::new(logical_w, logical_h),
            pixel_ratio,
            ..Default::default()
        };
        let options = mln_rs::MapOptions {
            map: engine_options,
            ..Default::default()
        };
        let (map, _created) = runtime.create_map(options).map_err(|e| e.to_string())?;
        let (lat, lon) = initial.unwrap_or((FALLBACK_LAT, FALLBACK_LON));
        jump(&map.discarding_results(discard), lat, lon, zoom, false);
        let textures = ring_textures(&device, pixel_w, pixel_h);
        let mln_device = Device::WebGpu(mln_rs::mln_webgpu::Device::from_wgpu(
            None,
            device.clone(),
            queue.clone(),
            Some(format),
        ));
        let target = RenderTarget::Borrowed {
            size: mln_rs::mln_style::size::Size::new(logical_w, logical_h),
            ring: borrowed_ring(&textures, pixel_w, pixel_h),
            device: mln_device,
        };
        let attach_options = AttachOptions {
            producer_sync_kinds: SyncKinds::of(&[SyncKind::QueueOrder]),
            frame_wake: Some(wake()),
            redraw_wake: Some(wake()),
            ..Default::default()
        };
        let (session, _attached) = map
            .attach(target, attach_options)
            .map_err(|e| e.to_string())?;
        let mut host = Self {
            held: VecDeque::new(),
            session: Some(session),
            map,
            _runtime: runtime,
            textures,
            pending_textures: None,
            resize_cell: None,
            pins_json: Arc::new(Mutex::new(pins_feature_collection(pins))),
            device: device.clone(),
            rc: rc.clone(),
            handle: rc.alloc_image_handle(),
            logical_w,
            logical_h,
            pixel_w,
            pixel_h,
            pixel_ratio,
            token: 0,
            dark,
            error: None,
        };
        host.load_style_and_pins();
        host.demand();
        Ok(host)
    }

    fn load_style_and_pins(&self) {
        let map = self.map.clone();
        let pins_json = self.pins_json.clone();
        if let Ok(completion) = map.set_style_url(style_url(self.dark)) {
            completion.on_complete(move |result| {
                if result.is_err() {
                    return;
                }
                let commands = map.discarding_results(discard);
                let _ = commands.add_geojson_source(PIN_SOURCE, Default::default());
                let _ = commands.add_style_layer_json(pin_layer_json(), None);
                let data = pins_json
                    .lock()
                    .map(|guard| guard.clone())
                    .unwrap_or_default();
                let _ = commands.set_geojson_source_data(PIN_SOURCE, data);
            });
        }
    }

    pub fn set_pins(&self, pins: &[(f64, f64, String)]) {
        let json = pins_feature_collection(pins);
        if let Ok(mut guard) = self.pins_json.lock() {
            *guard = json.clone();
        }
        let _ = self
            .map
            .discarding_results(discard)
            .set_geojson_source_data(PIN_SOURCE, json);
    }

    fn demand(&mut self) {
        if let Some(session) = &self.session {
            self.token += 1;
            if let Err(error) =
                session.demand_frame(FrameDemand::new(DemandMode::IfChanged, self.token))
                && self.error.is_none()
            {
                self.error = Some(error.to_string());
            }
        }
    }

    pub fn pump(&mut self) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let resize_result = self
            .resize_cell
            .as_ref()
            .and_then(|cell| cell.lock().ok().and_then(|mut guard| guard.take()));
        if let Some(applied) = resize_result {
            if applied {
                if let Some(textures) = self.pending_textures.take() {
                    self.textures = textures;
                }
            } else {
                self.pending_textures = None;
                if self.error.is_none() {
                    self.error = Some("map resize failed".to_string());
                }
            }
            self.resize_cell = None;
        }
        let mut repaint = false;
        match session.drain_frame_results() {
            Ok(results) => repaint = results.iter().any(|result| result.needs_repaint),
            Err(error) => {
                if self.error.is_none() {
                    self.error = Some(error.to_string());
                }
            }
        }
        let acquired = match session.acquire_frame() {
            Ok(frame) => frame,
            Err(error) => {
                if self.error.is_none() {
                    self.error = Some(error.to_string());
                }
                None
            }
        };
        if let Some(frame) = acquired {
            let rendered = frame
                .texture()
                .is_some_and(|texture| texture.kind == FrameTextureKind::WebGpu);
            if rendered && let Some(texture) = self.textures.get(frame.slot()) {
                self.rc.set_image_external_texture(
                    self.handle,
                    repose_core::ExternalTexturePayload(Arc::new(
                        repose_render_wgpu::ExternalTexturePayload {
                            texture: texture.clone(),
                        },
                    )),
                    self.pixel_w,
                    self.pixel_h,
                );
            }
            self.held.push_back(frame);
            while self.held.len() > 1 {
                release_frame(self.held.pop_front().expect("held frame"));
            }
        }
        self.demand();
        if repaint {
            repose_core::request_frame();
        }
    }

    pub fn resize(&mut self, logical_w: u32, logical_h: u32, pixel_ratio: f32) {
        self.pixel_ratio = pixel_ratio;
        self.logical_w = logical_w;
        self.logical_h = logical_h;
        self.pixel_w = ((logical_w as f32 * pixel_ratio).round() as u32).max(1);
        self.pixel_h = ((logical_h as f32 * pixel_ratio).round() as u32).max(1);
        while let Some(frame) = self.held.pop_front() {
            release_frame(frame);
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        let textures = ring_textures(&self.device, self.pixel_w, self.pixel_h);
        let ring = borrowed_ring(&textures, self.pixel_w, self.pixel_h);
        match session.set_ring(
            mln_rs::mln_style::size::Size::new(logical_w, logical_h),
            ring,
        ) {
            Ok(completion) => {
                let cell = Arc::new(Mutex::new(None));
                let callback_cell = cell.clone();
                completion.on_complete(move |result| {
                    if let Ok(mut guard) = callback_cell.lock() {
                        *guard = Some(result.is_ok());
                    }
                });
                self.pending_textures = Some(textures);
                self.resize_cell = Some(cell);
            }
            Err(error) => {
                if self.error.is_none() {
                    self.error = Some(error.to_string());
                }
            }
        }
        self.demand();
    }

    pub fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
        self.load_style_and_pins();
    }

    pub fn jump_to(&self, lat: f64, lon: f64, zoom: f64, ease: bool) {
        jump(&self.map.discarding_results(discard), lat, lon, zoom, ease);
    }

    pub fn center(&self) -> (f64, f64) {
        match self.map.snapshot() {
            Ok(snapshot) => {
                let center = snapshot.view.camera.center.wrapped();
                (center.latitude(), center.longitude())
            }
            Err(_) => (FALLBACK_LAT, FALLBACK_LON),
        }
    }

    pub fn project(&self, lat: f64, lon: f64) -> Option<(f64, f64)> {
        let lat_lng = LatLng::new(lat, lon).ok()?;
        let snapshot = self.map.snapshot().ok()?;
        let state = snapshot.view.to_state().ok()?;
        let screen = state.view().lat_lng_to_screen_coordinate(&lat_lng);
        if !screen.x.is_finite() || !screen.y.is_finite() {
            return None;
        }
        Some((screen.x, self.logical_h as f64 - screen.y))
    }

    pub fn zoom(&self) -> f64 {
        self.map
            .snapshot()
            .map(|snapshot| snapshot.view.camera.zoom)
            .unwrap_or(14.0)
    }

    pub fn apply_pan(&self, dx: f64, dy: f64, phase: GesturePhase) {
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let _ = self
            .map
            .discarding_results(discard)
            .apply_camera_delta(CameraDelta {
                offset: Some(point(dx, dy)),
                phase,
                ..Default::default()
            });
        repose_core::request_frame();
    }

    pub fn apply_pinch(&self, scale: f64, cx: f64, cy: f64, dx: f64, dy: f64) {
        if !scale.is_finite() || scale <= 0.0 || scale == 1.0 && dx == 0.0 && dy == 0.0 {
            return;
        }
        let _ = self
            .map
            .discarding_results(discard)
            .apply_camera_delta(CameraDelta {
                offset: (dx != 0.0 || dy != 0.0).then(|| point(dx, dy)),
                scale: (scale != 1.0).then_some(scale),
                anchor: Some(point(cx, cy)),
                phase: GesturePhase::Update,
                ..Default::default()
            });
        repose_core::request_frame();
    }
}

#[cfg(feature = "map")]
pub fn jump(map: &Map, lat: f64, lon: f64, zoom: f64, ease: bool) {
    let _ = map.update_camera(CameraUpdate {
        mode: if ease {
            CameraUpdateMode::Ease
        } else {
            CameraUpdateMode::Jump
        },
        camera: CameraOptions {
            center: LatLng::new(lat, lon).ok(),
            zoom: Some(zoom),
            bearing: Some(0.0),
            pitch: Some(0.0),
            padding: Some(EdgeInsets::new(0.0, 0.0, 0.0, 0.0)),
            ..Default::default()
        },
        animation: if ease {
            AnimationOptions::new(Duration::from_millis(300))
        } else {
            AnimationOptions::default()
        },
        phase: GesturePhase::None,
    });
    repose_core::request_frame();
}

#[cfg(not(feature = "map"))]
#[derive(Clone, Copy)]
pub enum GesturePhase {
    None,
    Begin,
    Update,
    End,
}

#[cfg(not(feature = "map"))]
pub struct MapHost {
    pub handle: ImageHandle,
    pub logical_w: u32,
    pub logical_h: u32,
    pub pixel_ratio: f32,
    pub dark: bool,
    pub error: Option<String>,
    center: (f64, f64),
    zoom: f64,
}

#[cfg(not(feature = "map"))]
impl MapHost {
    pub fn new(
        _rc: &RenderContext,
        _logical_w: u32,
        _logical_h: u32,
        _pixel_ratio: f32,
        _dark: bool,
        _initial: Option<(f64, f64)>,
        _zoom: f64,
        _pins: &[(f64, f64, String)],
    ) -> Result<Self, String> {
        Err("map unavailable".to_string())
    }

    pub fn set_pins(&self, _pins: &[(f64, f64, String)]) {}

    pub fn pump(&mut self) {}

    pub fn resize(&mut self, logical_w: u32, logical_h: u32, pixel_ratio: f32) {
        self.logical_w = logical_w;
        self.logical_h = logical_h;
        self.pixel_ratio = pixel_ratio;
    }

    pub fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
    }

    pub fn jump_to(&self, _lat: f64, _lon: f64, _zoom: f64, _ease: bool) {}

    pub fn center(&self) -> (f64, f64) {
        self.center
    }

    pub fn project(&self, _lat: f64, _lon: f64) -> Option<(f64, f64)> {
        None
    }

    pub fn zoom(&self) -> f64 {
        self.zoom
    }

    pub fn apply_pan(&self, _dx: f64, _dy: f64, _phase: GesturePhase) {}

    pub fn apply_pinch(&self, _scale: f64, _cx: f64, _cy: f64, _dx: f64, _dy: f64) {}
}

pub struct MapGestureState {
    pointers: Vec<(PointerId, Vec2)>,
    pan_started: bool,
}

impl MapGestureState {
    pub fn new() -> Self {
        Self {
            pointers: Vec::new(),
            pan_started: false,
        }
    }

    pub fn reset(&mut self) {
        self.pointers.clear();
        self.pan_started = false;
    }
}

pub struct MapGestureHandlers {
    pub down: Rc<dyn Fn(PointerEvent)>,
    pub move_: Rc<dyn Fn(PointerEvent)>,
    pub up: Rc<dyn Fn(PointerEvent)>,
    pub cancel: Rc<dyn Fn(PointerEvent)>,
}

pub fn map_gesture_handlers(
    host: Rc<RefCell<Option<MapHost>>>,
    gesture: Rc<RefCell<MapGestureState>>,
    scale: Rc<Cell<f32>>,
) -> MapGestureHandlers {
    let down_gesture = gesture.clone();
    let down: Rc<dyn Fn(PointerEvent)> = Rc::new(move |event| {
        if !matches!(event.event, PointerEventKind::Down(PointerButton::Primary)) {
            return;
        }
        let mut state = down_gesture.borrow_mut();
        if !state.pointers.iter().any(|(id, _)| *id == event.id) {
            state.pointers.push((event.id, event.position));
        }
    });
    let move_host = host.clone();
    let move_gesture = gesture.clone();
    let move_scale = scale.clone();
    let move_: Rc<dyn Fn(PointerEvent)> = Rc::new(move |event| {
        let scale = move_scale.get().max(0.01) as f64;
        let mut state = move_gesture.borrow_mut();
        let Some(entry) = state.pointers.iter_mut().find(|(id, _)| *id == event.id) else {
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
            let binding = move_host.borrow();
            if let Some(created) = binding.as_ref() {
                created.apply_pan(delta.x as f64 / scale, delta.y as f64 / scale, phase);
            }
            event.consume();
        }
    });
    let up_gesture = gesture.clone();
    let up: Rc<dyn Fn(PointerEvent)> = Rc::new(move |event| {
        let mut state = up_gesture.borrow_mut();
        state.pointers.retain(|(id, _)| *id != event.id);
        state.pan_started = false;
    });
    let cancel_gesture = gesture.clone();
    let cancel: Rc<dyn Fn(PointerEvent)> = Rc::new(move |event| {
        let mut state = cancel_gesture.borrow_mut();
        state.pointers.retain(|(id, _)| *id != event.id);
        state.pan_started = false;
    });
    MapGestureHandlers {
        down,
        move_,
        up,
        cancel,
    }
}

pub fn new_map_transformable(
    host: Rc<RefCell<Option<MapHost>>>,
    origin: Rc<Cell<Vec2>>,
    scale: Rc<Cell<f32>>,
) -> TransformableState {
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
}
