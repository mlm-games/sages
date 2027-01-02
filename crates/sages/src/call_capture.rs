//! Local camera and microphone capture for the in-app call.
//!
//! Frames are pushed into the call actor for peers and into a local `FrameSlot`
//! for the self-tile preview. Remote audio is played through a cpal sink.

use miniter_audio::playback::{
    FrameClock, Gain, OutputDevice, OutputStream, SampleSender, StreamResampler, output_devices,
    sample_queue,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use web_time::Duration;

use cpal::{
    FromSample, Sample, SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use nokhwa::{
    Camera,
    pixel_format::RgbFormat,
    query,
    utils::{ApiBackend, FrameFormat, RequestedFormat, RequestedFormatType, Resolution},
};
use sages_call::{
    AudioSink, CallHandle, CaptureError, FrameSlot, PcmFrame, PixelFormat, Plane, Rotation,
    SinkFormat, VideoFrame,
};
use sages_call_repose::CallMedia;

struct CaptureFlags {
    stop: Arc<AtomicBool>,
    microphone: AtomicBool,
    camera: AtomicBool,
}

pub struct CallCapture {
    slot: FrameSlot,
    flags: Arc<CaptureFlags>,
    _microphone: Option<cpal::Stream>,
}

impl CallCapture {
    pub fn slot(&self) -> FrameSlot {
        self.slot.clone()
    }

    pub fn stop(&self) {
        self.flags.stop.store(true, Ordering::Relaxed);
    }

    pub fn set_media(&self, source: CallMedia, enabled: bool) {
        match source {
            CallMedia::Microphone => self.flags.microphone.store(enabled, Ordering::Relaxed),
            CallMedia::Camera => self.flags.camera.store(enabled, Ordering::Relaxed),
            CallMedia::ScreenShare => {}
        }
    }
}

impl Drop for CallCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn start(handle: CallHandle, with_camera: bool) -> Result<CallCapture, String> {
    let slot = FrameSlot::new();
    let flags = Arc::new(CaptureFlags {
        stop: Arc::new(AtomicBool::new(false)),
        microphone: AtomicBool::new(true),
        camera: AtomicBool::new(with_camera),
    });
    if with_camera {
        start_camera(handle.clone(), slot.clone(), flags.clone())?;
    }
    let microphone = match start_microphone_gated(handle, &flags) {
        Ok(microphone) => Some(microphone),
        Err(error) => {
            log::warn!("call microphone unavailable: {error}");
            None
        }
    };

    Ok(CallCapture {
        slot,
        flags,
        _microphone: microphone,
    })
}

fn start_camera(
    handle: CallHandle,
    slot: FrameSlot,
    flags: Arc<CaptureFlags>,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name("sages-call-camera".into())
        .spawn(move || {
            let devices = match query(ApiBackend::Auto) {
                Ok(devices) => devices,
                Err(error) => {
                    log::warn!("call camera: cannot list devices: {error}");
                    return;
                }
            };
            let mut opened: Option<Camera> = None;
            for info in &devices {
                for format in [
                    RequestedFormat::new::<RgbFormat>(RequestedFormatType::Closest(
                        nokhwa::utils::CameraFormat::new(
                            Resolution::new(640, 480),
                            FrameFormat::MJPEG,
                            30,
                        ),
                    )),
                    RequestedFormat::new::<RgbFormat>(RequestedFormatType::HighestResolution(
                        Resolution::new(640, 480),
                    )),
                    RequestedFormat::new::<RgbFormat>(RequestedFormatType::None),
                ] {
                    match Camera::new(info.index().clone(), format) {
                        Ok(camera) => {
                            opened = Some(camera);
                            break;
                        }
                        Err(error) => {
                            log::warn!("call camera: {} refused: {error}", info.human_name());
                        }
                    }
                }
                if opened.is_some() {
                    break;
                }
            }
            let Some(mut camera) = opened else {
                log::warn!("call camera: no usable device");
                return;
            };
            if let Err(error) = camera.open_stream() {
                log::warn!("call camera: cannot start stream: {error}");
                return;
            }
            while !flags.stop.load(Ordering::Relaxed) {
                if !flags.camera.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(33));
                    continue;
                }
                let frame = match camera.frame() {
                    Ok(frame) => frame,
                    Err(error) => {
                        log::warn!("call camera: frame failed: {error}");
                        std::thread::sleep(Duration::from_millis(100));
                        continue;
                    }
                };
                if flags.stop.load(Ordering::Relaxed) || !flags.camera.load(Ordering::Relaxed) {
                    continue;
                }
                let width = frame.resolution().width();
                let height = frame.resolution().height();
                let converted = rgb_to_i420(frame.buffer(), width, height);
                let timestamp = web_time::SystemTime::now()
                    .duration_since(web_time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_micros() as i64;
                let frame = VideoFrame {
                    format: PixelFormat::I420,
                    width,
                    height,
                    planes: converted,
                    timestamp_us: timestamp,
                    rotation: Rotation::Deg0,
                    received_at: web_time::Instant::now(),
                };
                slot.publish(frame.clone());
                handle.push_camera_frame(frame);
                std::thread::sleep(Duration::from_millis(33));
            }
        })
        .map_err(|error| error.to_string())?;
    Ok(())
}

fn rgb_to_i420(rgb: &[u8], width: u32, height: u32) -> Vec<Plane> {
    let (w, h) = (width as usize, height as usize);
    let cw = width.div_ceil(2) as usize;
    let ch = height.div_ceil(2) as usize;
    let mut y = vec![0u8; w * h];
    let mut u = vec![128u8; cw * ch];
    let mut v = vec![128u8; cw * ch];
    for row in 0..h {
        for col in 0..w {
            let at = (row * w + col) * 3;
            if at + 2 >= rgb.len() {
                break;
            }
            let r = rgb[at] as i32;
            let g = rgb[at + 1] as i32;
            let b = rgb[at + 2] as i32;
            y[row * w + col] = clamp((77 * r + 150 * g + 29 * b + 128) >> 8);
        }
    }
    for row in 0..ch {
        for col in 0..cw {
            let mut cb = 0i32;
            let mut cr = 0i32;
            let mut count = 0i32;
            for dy in 0..2 {
                for dx in 0..2 {
                    let px = col * 2 + dx;
                    let py = row * 2 + dy;
                    if px >= w || py >= h {
                        continue;
                    }
                    let at = (py * w + px) * 3;
                    if at + 2 >= rgb.len() {
                        continue;
                    }
                    let r = rgb[at] as i32;
                    let g = rgb[at + 1] as i32;
                    let b = rgb[at + 2] as i32;
                    cb += ((-43 * r - 85 * g + 128 * b) >> 8) + 128;
                    cr += ((128 * r - 107 * g - 21 * b) >> 8) + 128;
                    count += 1;
                }
            }
            if count > 0 {
                u[row * cw + col] = clamp((cb + count / 2) / count);
                v[row * cw + col] = clamp((cr + count / 2) / count);
            }
        }
    }
    vec![
        Plane::new(y, width),
        Plane::new(u, width.div_ceil(2)),
        Plane::new(v, width.div_ceil(2)),
    ]
}

fn clamp(value: i32) -> u8 {
    value.clamp(0, 255) as u8
}

pub(crate) fn start_microphone(
    handle: CallHandle,
    stop: Arc<AtomicBool>,
) -> Result<cpal::Stream, String> {
    start_microphone_stream(handle, stop, None)
}

fn start_microphone_gated(
    handle: CallHandle,
    flags: &Arc<CaptureFlags>,
) -> Result<cpal::Stream, String> {
    let stop = flags.stop.clone();
    start_microphone_stream(handle, stop, Some(flags.clone()))
}

fn start_microphone_stream(
    handle: CallHandle,
    stop: Arc<AtomicBool>,
    gate: Option<Arc<CaptureFlags>>,
) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| "no microphone device".to_owned())?;
    let config = device
        .default_input_config()
        .map_err(|error| error.to_string())?;
    let rate = config.sample_rate();
    let channels = config.channels() as usize;
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => {
            let (handle, stop, gate) = (handle.clone(), stop.clone(), gate.clone());
            device.build_input_stream(
                config.into(),
                move |data: &[f32], _| {
                    if stop.load(Ordering::Relaxed)
                        || gate
                            .as_ref()
                            .is_some_and(|gate| !gate.microphone.load(Ordering::Relaxed))
                    {
                        return;
                    }
                    let mono = mono_i16(data, channels);
                    push_audio(&handle, mono, rate, &stop);
                },
                |error| log::warn!("call microphone: {error}"),
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let (handle, stop, gate) = (handle.clone(), stop.clone(), gate.clone());
            device.build_input_stream(
                config.into(),
                move |data: &[i16], _| {
                    if stop.load(Ordering::Relaxed)
                        || gate
                            .as_ref()
                            .is_some_and(|gate| !gate.microphone.load(Ordering::Relaxed))
                    {
                        return;
                    }
                    let mono = mono_i16(data, channels);
                    push_audio(&handle, mono, rate, &stop);
                },
                |error| log::warn!("call microphone: {error}"),
                None,
            )
        }
        other => return Err(format!("unsupported microphone format {other:?}")),
    }
    .map_err(|error| error.to_string())?;
    stream.play().map_err(|error| error.to_string())?;
    Ok(stream)
}

fn push_audio(handle: &CallHandle, samples: Vec<i16>, rate: u32, stop: &AtomicBool) {
    if stop.load(Ordering::Relaxed) || samples.is_empty() {
        return;
    }
    handle.push_microphone_frame(PcmFrame::new(samples, rate, 1));
}

fn mono_i16<T: SizedSample>(data: &[T], channels: usize) -> Vec<i16>
where
    f32: FromSample<T>,
{
    let channels = channels.max(1);
    data.chunks(channels)
        .map(|chunk| {
            let sum: f32 = chunk
                .iter()
                .map(|sample| Sample::to_sample::<f32>(*sample))
                .sum();
            let value = sum / chunk.len() as f32;
            i16::from_sample(value.clamp(-1.0, 1.0))
        })
        .collect()
}

/// How much mixed call audio may wait in the output queue before pushes are
/// shortened. Keeps playback about 85 ms behind the network without blocking
/// the mixer on a slow device.
const QUEUE_SECONDS: f32 = 0.085;

pub(crate) struct CpalAudioSink {
    output: Mutex<Option<AudioOutputStream>>,
    stopped: std::sync::atomic::AtomicBool,
}

struct AudioOutputStream {
    id: String,
    stream: OutputStream,
    tx: SampleSender,
    converter: StreamResampler,
}

impl CpalAudioSink {
    pub(crate) fn new() -> Self {
        let sink = Self {
            output: Mutex::new(None),
            stopped: std::sync::atomic::AtomicBool::new(false),
        };
        #[cfg(not(target_os = "android"))]
        if let Err(error) = sink.select_output(String::new()) {
            log::warn!("could not open default call audio output: {error}");
        }
        sink
    }

    pub(crate) fn outputs(&self) -> Vec<sages_call_repose::AudioOutput> {
        let selected = self
            .output
            .lock()
            .expect("call audio output")
            .as_ref()
            .map(|out| out.id.clone());
        let mut outputs = vec![sages_call_repose::AudioOutput {
            id: String::new(),
            name: "System default".into(),
            selected: selected.as_ref().is_some_and(String::is_empty),
        }];
        outputs.extend(
            output_devices()
                .unwrap_or_default()
                .into_iter()
                .map(|device| sages_call_repose::AudioOutput {
                    selected: selected.as_ref() == Some(&device.id),
                    name: device.name,
                    id: device.id,
                }),
        );
        outputs
    }

    /// Open `id` as the call output, replacing the current stream.
    ///
    /// The audio queued on the previous stream is dropped with it: a cpal
    /// stream owns its consumer, so the queue cannot be handed over, and the
    /// new device may run at a different rate anyway. The new stream is opened
    /// (and its resampler built) before the old one is paused, so a failing
    /// device leaves the current output playing.
    pub(crate) fn select_output(&self, id: String) -> Result<(), String> {
        #[cfg(target_os = "android")]
        {
            let _ = id;
            return Ok(());
        }
        #[cfg(not(target_os = "android"))]
        if self
            .output
            .lock()
            .expect("call audio output")
            .as_ref()
            .is_some_and(|out| out.id == id && out.stream.is_healthy())
        {
            return Ok(());
        }
        let rate = SinkFormat::DEFAULT.sample_rate;
        let device = OutputDevice::select(Some(&id), Some(rate)).map_err(|e| e.to_string())?;
        let format = device.format();
        let converter =
            StreamResampler::new(rate, format.sample_rate, usize::from(format.channels))
                .map_err(|e| e.to_string())?;
        let (tx, rx) = sample_queue(format.samples_for_seconds(QUEUE_SECONDS));
        let stream = device
            .open_queue(
                rx,
                Gain::default(),
                FrameClock::new(),
                Arc::new(AtomicBool::new(true)),
            )
            .map_err(|e| e.to_string())?;
        let next = AudioOutputStream {
            id,
            stream,
            tx,
            converter,
        };
        let mut output = self.output.lock().expect("call audio output");
        if self.stopped.load(std::sync::atomic::Ordering::Relaxed) {
            let _ = next.stream.pause();
            return Ok(());
        }
        if output
            .as_ref()
            .is_some_and(|out| out.id == next.id && out.stream.is_healthy())
        {
            let _ = next.stream.pause();
            return Ok(());
        }
        let previous = output.take();
        if let Some(previous) = &previous {
            let _ = previous.stream.pause();
        }
        if let Err(error) = next.stream.play() {
            if let Some(previous) = previous {
                let _ = previous.stream.play();
                *output = Some(previous);
            }
            return Err(error.to_string());
        }
        *output = Some(next);
        Ok(())
    }

    pub(crate) fn stop(&self) {
        self.stopped
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.output.lock().expect("call audio output").take();
    }
}

impl AudioSink for CpalAudioSink {
    fn format(&self) -> SinkFormat {
        SinkFormat::DEFAULT
    }

    fn write(&self, samples: &[i16]) -> Result<(), CaptureError> {
        #[cfg(target_os = "android")]
        {
            if self.stopped.load(Ordering::Relaxed) {
                return Ok(());
            }
            return crate::platform::call_media::audio_write(samples);
        }
        #[cfg(not(target_os = "android"))]
        {
            let mut output = self.output.lock().expect("call audio output");
            let out = output
                .as_mut()
                .filter(|out| out.stream.is_healthy())
                .ok_or_else(|| CaptureError::DeviceUnavailable("no call audio output".into()))?;
            let mono: Vec<_> = samples.iter().map(|&s| f32::from(s) / 32768.0).collect();
            let pcm = out
                .converter
                .process(&mono, 1)
                .map_err(|e| CaptureError::Rejected(e.to_string()))?;
            let channels = out.converter.channels();
            let frames = pcm.len() / channels;
            let pushed = out.tx.push_frames(&pcm, channels);
            if pushed < frames {
                log::warn!(
                    "call audio queue full: dropped {} of {frames} frames",
                    frames - pushed
                );
            }
            Ok(())
        }
    }

    fn stop(&self) {
        CpalAudioSink::stop(self);
    }
}
