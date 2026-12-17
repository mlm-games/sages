use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use game_utils::storage::{FsStorage, Storage};
use rlobkit_location::{
    LocationData, LocationError, LocationObserver, LocationSource, completion_of, location_source,
};
use sages_core::CoreClient;

use crate::store::{Event, EventSender};

const THROTTLE_MS: u64 = 3000;

#[derive(Clone, Debug, PartialEq)]
struct PendingLocation {
    geo_uri: String,
    ts_ms: u64,
}

#[derive(Default)]
struct CoordState {
    active: HashMap<String, u64>,
    beacon_ids: HashMap<String, String>,
    pending: HashMap<String, PendingLocation>,
    retry_tasks: HashMap<String, crate::store::DetachedHandle>,
    timeout_tasks: HashMap<String, crate::store::DetachedHandle>,
    dispatch_task: Option<crate::store::DetachedHandle>,
    started: bool,
    buffered: Option<LocationData>,
    last_dispatch_ms: u64,
    last_lat: f64,
    last_lon: f64,
    has_last: bool,
}

enum CoordMsg {
    Fix(LocationData),
    Error(String),
}

struct CoordObserver {
    tx: tokio::sync::mpsc::UnboundedSender<CoordMsg>,
}

impl LocationObserver for CoordObserver {
    fn on_location(&self, location: LocationData) {
        let _ = self.tx.send(CoordMsg::Fix(location));
    }

    fn on_error(&self, message: String) {
        let _ = self.tx.send(CoordMsg::Error(message));
    }
}

pub struct LocationCoordinator {
    core: Arc<CoreClient>,
    source: Arc<dyn LocationSource>,
    events: EventSender,
    persist_path: PathBuf,
    state: Mutex<CoordState>,
    min_distance_m: std::sync::atomic::AtomicU32,
}

fn now_ms() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn haversine_meters(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let earth_radius_m = 6_371_000.0;
    let d_lat = (lat2 - lat1).to_radians();
    let d_lon = (lon2 - lon1).to_radians();
    let a = (d_lat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (d_lon / 2.0).sin().powi(2);
    2.0 * earth_radius_m * a.sqrt().asin()
}

impl LocationCoordinator {
    pub fn new(
        core: Arc<CoreClient>,
        events: EventSender,
        persist_path: PathBuf,
        min_distance_m: f64,
    ) -> Self {
        Self {
            core,
            source: location_source(),
            events,
            persist_path,
            state: Mutex::new(CoordState::default()),
            min_distance_m: std::sync::atomic::AtomicU32::new((min_distance_m as f32).to_bits()),
        }
    }

    pub fn set_min_distance(&self, min_distance_m: f64) {
        self.min_distance_m.store(
            (min_distance_m as f32).to_bits(),
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, CoordState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn core_is(&self, core: &Arc<CoreClient>) -> bool {
        Arc::ptr_eq(&self.core, core)
    }

    pub fn is_supported(&self) -> bool {
        self.source.is_supported() && self.source.can_send()
    }

    pub fn is_sharing(&self, room_id: &str) -> bool {
        self.lock_state().active.contains_key(room_id)
    }

    pub fn sharing_rooms(&self) -> Vec<String> {
        self.lock_state().active.keys().cloned().collect()
    }

    pub fn beacon_event_id(&self, room_id: &str) -> Option<String> {
        self.lock_state().beacon_ids.get(room_id).cloned()
    }

    pub async fn current_location(&self) -> Result<LocationData, LocationError> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.source
            .clone()
            .current_location(completion_of(move |result| {
                let _ = tx.send(result);
            }));
        rx.await.unwrap_or_else(|_| {
            Err(LocationError::Unavailable(
                "location request dropped".into(),
            ))
        })
    }

    pub async fn request_permission(&self) -> bool {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.source
            .clone()
            .request_permission(completion_of(move |granted| {
                let _ = tx.send(granted);
            }));
        rx.await.unwrap_or(false)
    }

    pub async fn recover(self: &Arc<Self>) {
        let entries: Vec<(String, u64)> = match FsStorage.read(&self.persist_path) {
            Ok(Some(bytes)) => serde_json::from_slice(&bytes).unwrap_or_default(),
            _ => Vec::new(),
        };
        let now = now_ms();
        let mut resumed: Vec<(String, u64)> = Vec::new();
        for (room_id, expires_at) in entries {
            if expires_at > now {
                resumed.push((room_id, expires_at));
            }
        }
        if resumed.is_empty() {
            return;
        }
        let rooms: Vec<String> = resumed.iter().map(|(room, _)| room.clone()).collect();
        {
            let mut state = self.lock_state();
            for (room_id, expires_at) in &resumed {
                state.active.insert(room_id.clone(), *expires_at);
            }
        }
        if self.ensure_started().await.is_ok() {
            for (room_id, expires_at) in &resumed {
                self.schedule_timeout(room_id.clone(), *expires_at);
            }
            self.persist();
            self.emit_state();
        } else {
            {
                let mut state = self.lock_state();
                for room_id in &rooms {
                    state.active.remove(room_id);
                }
            }
            self.persist();
        }
    }

    pub async fn start_share(
        self: &Arc<Self>,
        room_id: &str,
        duration_minutes: u32,
    ) -> Result<String, String> {
        if !self.source.is_supported() || !self.source.can_send() {
            return Err("Live location is not supported on this platform".to_string());
        }
        self.ensure_started().await?;
        let duration_ms = duration_minutes as u64 * 60_000;
        let event_id = match self
            .core
            .start_live_location(room_id.to_string(), duration_ms, None)
            .await
        {
            Ok(event_id) => event_id,
            Err(error) => {
                if self.sharing_rooms().is_empty() {
                    self.stop_source();
                }
                return Err(error.to_string());
            }
        };
        self.confirm_share(room_id, &event_id, duration_minutes)
            .await;
        Ok(event_id)
    }

    async fn confirm_share(self: &Arc<Self>, room_id: &str, event_id: &str, duration_minutes: u32) {
        let expires_at = now_ms() + duration_minutes as u64 * 60_000;
        let was_empty = {
            let mut state = self.lock_state();
            let was_empty = state.active.is_empty();
            state.active.insert(room_id.to_string(), expires_at);
            state
                .beacon_ids
                .insert(room_id.to_string(), event_id.to_string());
            was_empty
        };
        self.schedule_timeout(room_id.to_string(), expires_at);
        self.persist();
        if was_empty {
            let buffered = {
                let mut state = self.lock_state();
                state.buffered.take()
            };
            if let Some(location) = buffered {
                self.dispatch_now(location).await;
            }
        }
        self.emit_state();
    }

    pub async fn stop_share(self: &Arc<Self>, room_id: &str) {
        let was_sharing = self.lock_state().active.contains_key(room_id);
        if was_sharing {
            let _ = self.core.stop_live_location(room_id.to_string()).await;
        }
        let now_empty = {
            let mut state = self.lock_state();
            state.active.remove(room_id);
            state.beacon_ids.remove(room_id);
            state.pending.remove(room_id);
            if let Some(handle) = state.timeout_tasks.remove(room_id) {
                handle.abort();
            }
            if let Some(handle) = state.retry_tasks.remove(room_id) {
                handle.abort();
            }
            state.active.is_empty()
        };
        self.persist();
        if now_empty {
            self.stop_source();
        }
        self.emit_state();
    }

    pub async fn send_picked_location(
        self: &Arc<Self>,
        room_id: &str,
        lat: f64,
        lon: f64,
    ) -> Result<(), String> {
        self.core
            .send_static_location(room_id.to_string(), format!("geo:{lat},{lon}"), None)
            .await
            .map_err(|error| error.to_string())
    }

    async fn ensure_started(self: &Arc<Self>) -> Result<(), String> {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<CoordMsg>();
        {
            let mut state = self.lock_state();
            if state.started {
                return Ok(());
            }
            state.started = true;
            state.buffered = None;
            state.last_dispatch_ms = 0;
            state.has_last = false;
        }
        let this = self.clone();
        let dispatch_task = crate::store::spawn_detached(async move {
            let mut rx = rx;
            while let Some(message) = rx.recv().await {
                match message {
                    CoordMsg::Fix(location) => this.dispatch_now(location).await,
                    CoordMsg::Error(message) => this.handle_source_error(message).await,
                }
            }
        });
        self.lock_state().dispatch_task = Some(dispatch_task);
        let observer: Arc<dyn LocationObserver> = Arc::new(CoordObserver { tx });
        match self.source.start_updates(observer) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.stop_source();
                Err(match error {
                    LocationError::PermissionDenied => "Location permission denied".to_string(),
                    LocationError::NotSupported => {
                        "Live location is not supported on this platform".to_string()
                    }
                    other => other.to_string(),
                })
            }
        }
    }

    fn stop_source(&self) {
        let (task, was_started) = {
            let mut state = self.lock_state();
            let was_started = state.started;
            state.started = false;
            state.buffered = None;
            (state.dispatch_task.take(), was_started)
        };
        if let Some(task) = task {
            task.abort();
        }
        if was_started {
            self.source.stop_updates();
        }
    }

    async fn handle_source_error(self: &Arc<Self>, message: String) {
        let room_ids: Vec<String> = self.lock_state().active.keys().cloned().collect();
        self.stop_source();
        for room_id in room_ids {
            self.stop_share(&room_id).await;
        }
        let _ = self.events.send(Event::LiveLocationShareError(message));
    }

    async fn dispatch_now(self: &Arc<Self>, location: LocationData) {
        let min_distance_m = f64::from(f32::from_bits(
            self.min_distance_m
                .load(std::sync::atomic::Ordering::Relaxed),
        ));
        let rooms: Vec<String> = {
            let mut state = self.lock_state();
            if state.active.is_empty() {
                state.buffered = Some(location);
                return;
            }
            let now = now_ms();
            if now.saturating_sub(state.last_dispatch_ms) < THROTTLE_MS {
                return;
            }
            if min_distance_m > 0.0
                && state.has_last
                && haversine_meters(
                    state.last_lat,
                    state.last_lon,
                    location.latitude,
                    location.longitude,
                ) < min_distance_m
            {
                return;
            }
            state.last_dispatch_ms = now;
            state.last_lat = location.latitude;
            state.last_lon = location.longitude;
            state.has_last = true;
            let pending = PendingLocation {
                geo_uri: location.geo_uri(),
                ts_ms: now,
            };
            let rooms: Vec<String> = state.active.keys().cloned().collect();
            for room_id in &rooms {
                state.pending.insert(room_id.clone(), pending.clone());
            }
            rooms
        };
        for room_id in rooms {
            self.ensure_retry_loop(room_id);
        }
    }

    fn ensure_retry_loop(self: &Arc<Self>, room_id: String) {
        {
            let mut state = self.lock_state();
            if state
                .retry_tasks
                .get(&room_id)
                .is_some_and(|handle| !handle.is_finished())
            {
                return;
            }
        }
        let this = self.clone();
        let room = room_id.clone();
        let handle = crate::store::spawn_detached(async move {
            let mut delay_ms = 500_u64;
            loop {
                let pending = {
                    let state = this.lock_state();
                    state.pending.get(&room).cloned()
                };
                let Some(pending) = pending else {
                    return;
                };
                match this
                    .core
                    .send_live_location(room.clone(), pending.geo_uri.clone())
                    .await
                {
                    Ok(()) => {
                        let mut state = this.lock_state();
                        if state.pending.get(&room) == Some(&pending) {
                            state.pending.remove(&room);
                        }
                        return;
                    }
                    Err(_) => {
                        matrix_sdk::sleep::sleep(Duration::from_millis(delay_ms)).await;
                        delay_ms = (delay_ms * 2).min(10_000);
                    }
                }
            }
        });
        self.lock_state().retry_tasks.insert(room_id, handle);
    }

    fn schedule_timeout(self: &Arc<Self>, room_id: String, expires_at: u64) {
        let delay_ms = expires_at.saturating_sub(now_ms());
        let this = self.clone();
        let room = room_id.clone();
        let handle = crate::store::spawn_detached(async move {
            if delay_ms > 0 {
                matrix_sdk::sleep::sleep(Duration::from_millis(delay_ms)).await;
            }
            this.stop_share(&room).await;
        });
        let mut state = self.lock_state();
        if let Some(old) = state.timeout_tasks.insert(room_id, handle) {
            old.abort();
        }
    }

    fn emit_state(&self) {
        let rooms = self.sharing_rooms();
        let _ = self.events.send(Event::LiveLocationShareState {
            sharing_rooms: rooms,
        });
    }

    fn persist(&self) {
        let entries: Vec<(String, u64)> = {
            let state = self.lock_state();
            state
                .active
                .iter()
                .map(|(room, expires)| (room.clone(), *expires))
                .collect()
        };
        if let Ok(bytes) = serde_json::to_vec(&entries) {
            if let Some(parent) = self.persist_path.parent() {
                let _ = FsStorage.create_dir_all(parent);
            }
            let tmp = self.persist_path.with_extension("tmp");
            if FsStorage.write(&tmp, &bytes).is_ok() {
                let _ = FsStorage.rename(&tmp, &self.persist_path);
            }
        }
    }
}

impl Drop for LocationCoordinator {
    fn drop(&mut self) {
        self.stop_source();
    }
}
