use std::{
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded, unbounded};
use cxx::UniquePtr;
use sages_call::{CallHandle, ConnectionState, PixelFormat, Plane, Rotation, VideoFrame};
use sages_call_repose::{ShareAction, ShareControls, ShareSource, ShareSourceKind, ShareState};
use tokio::runtime::Handle;
use webrtc_sys::desktop_capturer::{
    CaptureError, DesktopCapturerCallback, DesktopCapturerCallbackWrapper,
    ffi::{self, DesktopCapturerOptions, DesktopFrame, SourceType},
};

pub struct DesktopShare {
    actions: Sender<ShareAction>,
    state: Arc<Mutex<ShareState>>,
}

impl DesktopShare {
    pub fn new(call: CallHandle, runtime: Handle) -> Option<Self> {
        let (actions, rx) = unbounded();
        let state = Arc::new(Mutex::new(ShareState::Idle));
        let worker = Worker {
            call,
            runtime,
            rx,
            state: state.clone(),
        };
        std::thread::Builder::new()
            .name("sages-share".into())
            .spawn(move || worker.run())
            .inspect_err(|e| log::warn!("Screen sharing unavailable: {e}"))
            .ok()?;
        Some(Self { actions, state })
    }

    pub fn controls(&self) -> ShareControls {
        let actions = self.actions.clone();
        ShareControls {
            state: self.state.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            dispatch: Rc::new(move |action| {
                let _ = actions.send(action);
            }),
        }
    }
}

impl Drop for DesktopShare {
    fn drop(&mut self) {
        let _ = self.actions.send(ShareAction::Stop);
    }
}

struct Worker {
    call: CallHandle,
    runtime: Handle,
    rx: Receiver<ShareAction>,
    state: Arc<Mutex<ShareState>>,
}

impl Worker {
    fn update(&self, state: ShareState) {
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = state;
        crate::platform::wake_event_loop();
    }

    fn run(self) {
        while let Ok(action) = self.rx.recv() {
            match action {
                ShareAction::List => {
                    self.update(ShareState::Loading);
                    self.update(ShareState::Sources(sources().into()));
                }
                ShareAction::Start(source) => {
                    self.update(ShareState::Starting);
                    let result = self.capture(source);
                    if let Err(e) = self
                        .runtime
                        .block_on(self.call.set_screen_share_enabled(false))
                    {
                        log::warn!("Could not unpublish screen share: {e}");
                    }
                    self.update(match result {
                        Ok(()) => ShareState::Idle,
                        Err(reason) => ShareState::Failed(reason.to_owned()),
                    });
                }
                ShareAction::Stop => self.update(ShareState::Idle),
            }
        }
    }

    fn capture(&self, source: ShareSource) -> Result<(), &'static str> {
        let (kind, id) = match source.kind {
            ShareSourceKind::System => (SourceType::Generic, None),
            ShareSourceKind::Screen(id) => (SourceType::Screen, Some(id)),
            ShareSourceKind::Window(id) => (SourceType::Window, Some(id)),
        };
        let mut capturer = new_capturer(kind);
        let device = capturer
            .as_ref()
            .ok_or("Screen capture is unavailable on this desktop.")?;
        if let Some(id) = id
            && (!device.get_source_list().iter().any(|s| s.id == id) || !device.select_source(id))
        {
            return Err("That screen or window is no longer available.");
        }
        let (tx, frames) = bounded(1);
        capturer
            .pin_mut()
            .start(Box::new(DesktopCapturerCallbackWrapper::new(Box::new(
                Frames(tx),
            ))));
        let mut published = false;
        let mut last_frame = Instant::now();
        let state = self.call.subscribe();
        loop {
            if matches!(
                state.borrow().connection,
                ConnectionState::Failed | ConnectionState::Ended | ConnectionState::Idle
            ) {
                return Ok(());
            }
            capturer.capture_frame();
            if let Ok(frame) = frames.try_recv() {
                let frame = frame?;
                if self.rx.try_recv().is_ok() {
                    return Ok(());
                }
                if !published {
                    self.runtime
                        .block_on(self.call.set_screen_share_enabled(true))
                        .map_err(|_| "The call could not publish your screen.")?;
                    if self.rx.try_recv().is_ok() {
                        return Ok(());
                    }
                    self.update(ShareState::Sharing(source.name.clone()));
                    published = true;
                }
                self.call.push_screen_frame(frame);
                last_frame = Instant::now();
            } else if last_frame.elapsed() > Duration::from_secs(if published { 12 } else { 90 }) {
                return Err("Screen capture timed out.");
            }
            match self.rx.recv_timeout(Duration::from_millis(66)) {
                Err(RecvTimeoutError::Timeout) => {}
                _ => return Ok(()),
            }
        }
    }
}

fn new_capturer(source_type: SourceType) -> UniquePtr<ffi::DesktopCapturer> {
    ffi::new_desktop_capturer(DesktopCapturerOptions {
        source_type,
        include_cursor: true,
        allow_sck_system_picker: cfg!(target_os = "macos"),
    })
}

fn sources() -> Vec<ShareSource> {
    if cfg!(target_os = "macos")
        || cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some()
    {
        return vec![ShareSource {
            kind: ShareSourceKind::System,
            name: "Screen or window".to_owned(),
        }];
    }
    let mut list = Vec::new();
    for source_type in [SourceType::Screen, SourceType::Window] {
        let screen = source_type == SourceType::Screen;
        let device = new_capturer(source_type);
        if device.is_null() {
            continue;
        }
        for (i, source) in device.get_source_list().into_iter().enumerate() {
            let title = source.title.trim();
            let (kind, name) = if screen {
                (
                    ShareSourceKind::Screen(source.id),
                    if title.is_empty() {
                        format!("Screen {}", i + 1)
                    } else {
                        title.to_owned()
                    },
                )
            } else if !title.is_empty() {
                (
                    ShareSourceKind::Window(source.id),
                    title.chars().take(120).collect(),
                )
            } else {
                continue;
            };
            list.push(ShareSource { kind, name });
        }
    }
    list
}

struct Frames(Sender<Result<VideoFrame, &'static str>>);

impl DesktopCapturerCallback for Frames {
    fn on_capture_result(&mut self, result: Result<UniquePtr<DesktopFrame>, CaptureError>) {
        let frame = match result {
            Err(CaptureError::Temporary) => return,
            Err(CaptureError::Permanent) => Err("Screen capture stopped or permission was denied."),
            Ok(frame) => frame
                .as_ref()
                .and_then(convert)
                .ok_or("Unsupported screen capture format."),
        };
        let _ = self.0.try_send(frame);
    }
}

fn convert(frame: &DesktopFrame) -> Option<VideoFrame> {
    let width = u32::try_from(frame.width()).ok()?;
    let height = u32::try_from(frame.height()).ok()?;
    let stride = u32::try_from(frame.stride()).ok()?;
    let size = stride.checked_mul(height)?;
    if width == 0
        || height == 0
        || stride < width.checked_mul(4)?
        || size > 160 * 1024 * 1024
        || frame.data().is_null()
    {
        return None;
    }
    let pixels = unsafe { std::slice::from_raw_parts(frame.data(), size as usize) };
    let chroma = width.div_ceil(2);
    let mut y = vec![0; (width * height) as usize];
    let mut u = vec![0; (chroma * height.div_ceil(2)) as usize];
    let mut v = vec![0; u.len()];
    libwebrtc::native::yuv_helper::argb_to_i420(
        pixels,
        stride,
        &mut y,
        width,
        &mut u,
        chroma,
        &mut v,
        chroma,
        frame.width(),
        frame.height(),
    );
    Some(VideoFrame {
        format: PixelFormat::I420,
        width,
        height,
        planes: vec![
            Plane::new(y, width),
            Plane::new(u, chroma),
            Plane::new(v, chroma),
        ],
        timestamp_us: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_micros() as i64,
        rotation: Rotation::Deg0,
        received_at: Instant::now(),
    })
}
