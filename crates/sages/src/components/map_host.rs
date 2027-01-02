use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use web_time::Duration;

#[cfg(feature = "map")]
use mln_rs::mln_engine::camera::{
    AnimationOptions, CameraDelta, CameraOptions, CameraUpdate, CameraUpdateMode, GesturePhase,
    LogicalExtent,
};
#[cfg(feature = "map")]
use mln_rs::mln_style::geo::LatLng;
#[cfg(feature = "map")]
use mln_rs::{
    AcquiredFrame, BorrowedRing, BuiltinSourcesExt, ConsumerSync, ContextOptions, DemandMode,
    Device, FrameDisposition, FrameTextureKind, GpuSync, Map, MapOptions, MapTarget, SyncKind,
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
pub fn wake() -> Arc<dyn Fn() + Send + Sync> {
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

#[cfg(feature = "map")]
fn backend_device(
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
) -> Result<Device, String> {
    #[cfg(not(target_family = "wasm"))]
    {
        Ok(Device::WebGpu(mln_rs::mln_wgpu::Device::from_wgpu(
            None,
            device,
            queue,
            Some(format),
        )))
    }
    #[cfg(target_family = "wasm")]
    {
        use wasm_bindgen::JsCast;
        let _ = (queue, format);
        let raw = device
            .as_webgpu()
            .ok_or_else(|| "map requires the browser WebGPU backend".to_string())?;
        let value: &wasm_bindgen::JsValue = raw.unchecked_ref();
        let device = mln_rs::mln_webgpu::Device::from_raw(value).map_err(|e| e.to_string())?;
        Ok(Device::WebGpu(device))
    }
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
                texture_binding_view_dimension: None,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        })
        .collect()
}

#[cfg(feature = "map")]
fn borrowed_ring(
    textures: &[wgpu::Texture],
    width: u32,
    height: u32,
) -> Result<BorrowedRing, String> {
    let size = mln_rs::mln_gfx::Size::new(width, height);
    #[cfg(not(target_family = "wasm"))]
    {
        Ok(BorrowedRing::webgpu(mln_rs::mln_wgpu::BorrowedTextures {
            textures: textures.to_vec(),
            size,
            depth_textures: Vec::new(),
        }))
    }
    #[cfg(target_family = "wasm")]
    {
        use wasm_bindgen::JsCast;
        let mut converted = Vec::with_capacity(textures.len());
        for texture in textures {
            let raw = texture
                .as_webgpu()
                .ok_or_else(|| "map textures require the browser WebGPU backend".to_string())?;
            let value: &wasm_bindgen::JsValue = raw.unchecked_ref();
            let texture =
                mln_rs::mln_webgpu::Texture::new(value.clone()).map_err(|e| e.to_string())?;
            converted.push(texture);
        }
        Ok(BorrowedRing::webgpu(mln_rs::mln_webgpu::BorrowedTextures {
            textures: converted,
            size,
            depth_textures: Vec::new(),
        }))
    }
}

#[cfg(feature = "map")]
fn point(x: f64, y: f64) -> mln_rs::mln_style::geometry::Point<f64> {
    mln_rs::mln_style::geometry::Point::new(x, y)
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
    map: RefCell<Map>,
    frame: Option<AcquiredFrame>,
    textures: Vec<wgpu::Texture>,
    pins_json: Arc<Mutex<String>>,
    pins_added: bool,
    device: wgpu::Device,
    rc: RenderContext,
    pub handle: ImageHandle,
    pub logical_w: u32,
    pub logical_h: u32,
    pixel_w: u32,
    pixel_h: u32,
    pub pixel_ratio: f32,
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
fn camera_options(lat: f64, lon: f64, zoom: f64) -> CameraOptions {
    CameraOptions {
        center: LatLng::new(lat, lon).ok(),
        zoom: Some(zoom),
        bearing: Some(0.0),
        pitch: Some(0.0),
        ..Default::default()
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
        let context = mln_rs::context(&ContextOptions::default()).map_err(|e| e.to_string())?;
        let mut map = context
            .create_map(MapOptions {
                size: mln_rs::mln_style::size::Size::new(logical_w, logical_h),
                scale_factor: pixel_ratio as f64,
                ..Default::default()
            })
            .map_err(|e| e.to_string())?;
        map.set_waker(Some(wake()));
        let textures = ring_textures(&device, pixel_w, pixel_h);
        let ring = borrowed_ring(&textures, pixel_w, pixel_h)?;
        map.set_target(MapTarget::Borrowed {
            size: mln_rs::mln_style::size::Size::new(logical_w, logical_h),
            ring,
            device: backend_device(device.clone(), queue.clone(), format)?,
            producer_sync_kinds: SyncKinds::of(&[SyncKind::QueueOrder]),
        })
        .map_err(|e| e.to_string())?;
        let (lat, lon) = initial.unwrap_or((FALLBACK_LAT, FALLBACK_LON));
        map.jump_to(&camera_options(lat, lon, zoom));
        let mut host = Self {
            map: RefCell::new(map),
            frame: None,
            textures,
            pins_json: Arc::new(Mutex::new(pins_feature_collection(pins))),
            pins_added: false,
            device: device.clone(),
            rc: rc.clone(),
            handle: rc.alloc_image_handle(),
            logical_w,
            logical_h,
            pixel_w,
            pixel_h,
            pixel_ratio,
            dark,
            error: None,
        };
        host.load_style_and_pins();
        repose_core::request_frame();
        Ok(host)
    }

    fn load_style_and_pins(&mut self) {
        self.pins_added = false;
        self.map.borrow_mut().set_style_url(style_url(self.dark));
    }

    pub fn set_pins(&self, pins: &[(f64, f64, String)]) {
        let json = pins_feature_collection(pins);
        if let Ok(mut guard) = self.pins_json.lock() {
            *guard = json.clone();
        }
        let Ok(data) = mln_rs::parse_geojson(&json) else {
            return;
        };
        let Ok(mut map) = self.map.try_borrow_mut() else {
            return;
        };
        if map.style_document_loaded() {
            let _ = map.set_geojson_source_data(PIN_SOURCE, data);
        }
    }

    pub fn pump(&mut self) {
        let mut map = self.map.borrow_mut();
        if !self.pins_added && map.style_document_loaded() {
            let json = self
                .pins_json
                .lock()
                .map(|guard| guard.clone())
                .unwrap_or_default();
            if let Ok(data) = mln_rs::parse_geojson(&json)
                && map
                    .add_geojson_source(PIN_SOURCE, data.clone(), &Default::default())
                    .is_ok()
            {
                let _ = map.add_style_layer_json(&pin_layer_json(), None);
                let _ = map.set_geojson_source_data(PIN_SOURCE, data);
                self.pins_added = true;
            }
        }
        let mut repaint = false;
        match map.render(DemandMode::IfChanged) {
            Ok(result) => {
                repaint = result.needs_repaint;
                if result.disposition == FrameDisposition::Failed && self.error.is_none() {
                    self.error = Some("map render failed".to_string());
                }
            }
            Err(error) => {
                if self.error.is_none() {
                    self.error = Some(error.to_string());
                }
            }
        }
        let acquired = match map.acquire_frame() {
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
            let previous = self.frame.replace(frame);
            if let Some(previous) = previous {
                let _ = map.release_frame(
                    previous,
                    ConsumerSync::of(GpuSync::of(SyncKind::QueueOrder)),
                );
            }
        }
        drop(map);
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
        let textures = ring_textures(&self.device, self.pixel_w, self.pixel_h);
        let ring = match borrowed_ring(&textures, self.pixel_w, self.pixel_h) {
            Ok(ring) => ring,
            Err(error) => {
                if self.error.is_none() {
                    self.error = Some(error);
                }
                return;
            }
        };
        let mut map = self.map.borrow_mut();
        if let Some(frame) = self.frame.take() {
            let _ = map.release_frame(frame, ConsumerSync::of(GpuSync::of(SyncKind::QueueOrder)));
        }
        match map.set_ring(
            LogicalExtent::new(
                mln_rs::mln_style::size::Size::new(logical_w, logical_h),
                pixel_ratio as f64,
            ),
            ring,
        ) {
            Ok(_) => self.textures = textures,
            Err(error) => {
                if self.error.is_none() {
                    self.error = Some(error.to_string());
                }
            }
        }
        drop(map);
        repose_core::request_frame();
    }

    pub fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
        self.load_style_and_pins();
    }

    pub fn jump_to(&self, lat: f64, lon: f64, zoom: f64, ease: bool) {
        jump(&mut self.map.borrow_mut(), lat, lon, zoom, ease);
        repose_core::request_frame();
    }

    pub fn center(&self) -> (f64, f64) {
        let snapshot = self.map.borrow().snapshot();
        let center = snapshot.view.camera.center.wrapped();
        (center.latitude(), center.longitude())
    }

    pub fn project(&self, lat: f64, lon: f64) -> Option<(f64, f64)> {
        let lat_lng = LatLng::new(lat, lon).ok()?;
        let snapshot = self.map.borrow().snapshot();
        let state = snapshot.view.to_state().ok()?;
        let screen = state.view().lat_lng_to_screen_coordinate(&lat_lng);
        if !screen.x.is_finite() || !screen.y.is_finite() {
            return None;
        }
        Some((screen.x, self.logical_h as f64 - screen.y))
    }

    pub fn zoom(&self) -> f64 {
        self.map.borrow().snapshot().view.camera.zoom
    }

    pub fn apply_pan(&self, dx: f64, dy: f64, phase: GesturePhase) {
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let mut map = self.map.borrow_mut();
        let _ = map.apply_camera_delta(&CameraDelta {
            offset: Some(point(dx, dy)),
            phase,
            ..Default::default()
        });
        drop(map);
        repose_core::request_frame();
    }

    pub fn apply_pinch(&self, scale: f64, cx: f64, cy: f64, dx: f64, dy: f64) {
        if !scale.is_finite() || scale <= 0.0 || scale == 1.0 && dx == 0.0 && dy == 0.0 {
            return;
        }
        let mut map = self.map.borrow_mut();
        let _ = map.apply_camera_delta(&CameraDelta {
            offset: (dx != 0.0 || dy != 0.0).then(|| point(dx, dy)),
            scale: (scale != 1.0).then_some(scale),
            anchor: Some(point(cx, cy)),
            phase: GesturePhase::Update,
            ..Default::default()
        });
        drop(map);
        repose_core::request_frame();
    }
}

#[cfg(feature = "map")]
pub fn jump(map: &mut Map, lat: f64, lon: f64, zoom: f64, ease: bool) {
    let _ = map.update_camera(&CameraUpdate {
        mode: if ease {
            CameraUpdateMode::Ease
        } else {
            CameraUpdateMode::Jump
        },
        camera: camera_options(lat, lon, zoom),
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
