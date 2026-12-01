//! Local camera and microphone capture for the in-app call.
//!
//! Frames are pushed into the call actor for peers and into a local `FrameSlot`
//! for the self-tile preview. Remote audio is played through a cpal sink.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::{SyncSender, sync_channel},
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cpal::{
    FromSample, Sample, SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use mages_call::{
    AudioSink, CallHandle, CaptureError, FrameSlot, PcmFrame, PixelFormat, Plane, Rotation,
    SinkFormat, VideoFrame,
};
use nokhwa::{
    Camera,
    pixel_format::RgbFormat,
    query,
    utils::{ApiBackend, FrameFormat, RequestedFormat, RequestedFormatType, Resolution},
};

pub struct CallCapture {
    slot: FrameSlot,
    stop: Arc<AtomicBool>,
    mic_level: Arc<Mutex<f32>>,
    output: Arc<CpalAudioSink>,
}

impl CallCapture {
    pub fn slot(&self) -> FrameSlot {
        self.slot.clone()
    }

    pub fn mic_level(&self) -> f32 {
        *self.mic_level.lock().expect("mic level")
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.output.stop();
    }
}

pub fn start(handle: CallHandle) -> Result<CallCapture, String> {
    let slot = FrameSlot::new();
    let stop = Arc::new(AtomicBool::new(false));
    let mic_level = Arc::new(Mutex::new(0f32));
    let output = Arc::new(CpalAudioSink::new()?);

    start_camera(handle.clone(), slot.clone(), stop.clone())?;
    start_microphone(handle, mic_level.clone(), stop.clone())?;

    Ok(CallCapture {
        slot,
        stop,
        mic_level,
        output,
    })
}

fn start_camera(handle: CallHandle, slot: FrameSlot, stop: Arc<AtomicBool>) -> Result<(), String> {
    std::thread::Builder::new()
        .name("mages-call-camera".into())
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
                    RequestedFormat::new::<RgbFormat>(RequestedFormatType::None),
                    RequestedFormat::new::<RgbFormat>(RequestedFormatType::HighestResolution(
                        Resolution::new(640, 480),
                    )),
                    RequestedFormat::new::<RgbFormat>(RequestedFormatType::Closest(
                        nokhwa::utils::CameraFormat::new(
                            Resolution::new(640, 480),
                            FrameFormat::MJPEG,
                            30,
                        ),
                    )),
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
            while !stop.load(Ordering::Relaxed) {
                let frame = match camera.frame() {
                    Ok(frame) => frame,
                    Err(error) => {
                        log::warn!("call camera: frame failed: {error}");
                        std::thread::sleep(Duration::from_millis(100));
                        continue;
                    }
                };
                let width = frame.resolution().width();
                let height = frame.resolution().height();
                let converted = rgb_to_i420(frame.buffer(), width, height);
                let timestamp = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_micros() as i64;
                let frame = VideoFrame {
                    format: PixelFormat::I420,
                    width,
                    height,
                    planes: converted,
                    timestamp_us: timestamp,
                    rotation: Rotation::Deg0,
                    received_at: Instant::now(),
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

fn start_microphone(
    handle: CallHandle,
    level: Arc<Mutex<f32>>,
    stop: Arc<AtomicBool>,
) -> Result<(), String> {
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
        cpal::SampleFormat::F32 => device.build_input_stream(
            &config.into(),
            move |data: &[f32], _| {
                let mono = mono_i16(data, channels);
                push_audio(&handle, &level, mono, rate, &stop);
            },
            |error| log::warn!("call microphone: {error}"),
            None,
        ),
        cpal::SampleFormat::I16 => device.build_input_stream(
            &config.into(),
            move |data: &[i16], _| {
                let samples: Vec<f32> = data.iter().map(|s| f32::from(*s) / 32768.0).collect();
                let mono = mono_i16(&samples, channels);
                push_audio(&handle, &level, mono, rate, &stop);
            },
            |error| log::warn!("call microphone: {error}"),
            None,
        ),
        other => return Err(format!("unsupported microphone format {other:?}")),
    }
    .map_err(|error| error.to_string())?;
    stream.play().map_err(|error| error.to_string())?;
    std::mem::forget(stream);
    Ok(())
}

fn push_audio(
    handle: &CallHandle,
    level: &Mutex<f32>,
    samples: Vec<i16>,
    rate: u32,
    stop: &AtomicBool,
) {
    if stop.load(Ordering::Relaxed) || samples.is_empty() {
        return;
    }
    let sum: f64 = samples.iter().map(|s| f64::from(*s) * f64::from(*s)).sum();
    let rms = (sum / samples.len() as f64).sqrt() / 32768.0;
    *level.lock().expect("mic level") = rms.clamp(0.0, 1.0) as f32;
    handle.push_microphone_frame(PcmFrame::new(samples, rate, 1));
}

fn mono_i16<T: SizedSample>(data: &[T], channels: usize) -> Vec<i16>
where
    f32: FromSample<T>,
{
    data.iter()
        .collect::<Vec<_>>()
        .chunks(channels.max(1))
        .map(|chunk| {
            let sum: f32 = chunk
                .iter()
                .map(|sample| Sample::to_sample::<f32>(**sample))
                .sum();
            let value = sum / chunk.len() as f32;
            i16::from_sample(value.clamp(-1.0, 1.0))
        })
        .collect()
}

struct CpalAudioSink {
    tx: SyncSender<i16>,
    format: SinkFormat,
    stream: Option<cpal::Stream>,
}

impl CpalAudioSink {
    fn new() -> Result<Self, String> {
        let (tx, rx) = sync_channel::<i16>(4096);
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| "no audio output device".to_owned())?;
        let config = cpal::StreamConfig {
            channels: 1,
            sample_rate: 48_000,
            buffer_size: cpal::BufferSize::Default,
        };
        let stream = device
            .build_output_stream(
                &config,
                move |data: &mut [f32], _| {
                    for sample in data.iter_mut() {
                        *sample = rx
                            .try_recv()
                            .map_or(0.0, |value| f32::from(value) / 32768.0);
                    }
                },
                |error| log::warn!("call audio output: {error}"),
                None,
            )
            .map_err(|error| error.to_string())?;
        stream.play().map_err(|error| error.to_string())?;
        Ok(Self {
            tx,
            format: SinkFormat::DEFAULT,
            stream: Some(stream),
        })
    }
}

impl AudioSink for CpalAudioSink {
    fn format(&self) -> SinkFormat {
        self.format
    }

    fn write(&self, samples: &[i16]) -> Result<(), CaptureError> {
        for sample in samples {
            let _ = self.tx.try_send(*sample);
        }
        Ok(())
    }

    fn stop(&self) {
        if let Some(stream) = self.stream.as_ref() {
            let _ = stream.pause();
        }
    }
}
