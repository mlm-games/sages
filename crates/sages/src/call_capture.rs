//! Local camera and microphone capture for the in-app call.
//!
//! Frames are pushed into the call actor for peers and into a local `FrameSlot`
//! for the self-tile preview. Remote audio is played through a cpal sink.

use std::num::{NonZeroU16, NonZeroU32};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::{Receiver, SyncSender, sync_channel},
};
use std::time::Duration;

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

pub struct CallCapture {
    slot: FrameSlot,
    stop: Arc<AtomicBool>,
    _microphone: cpal::Stream,
}

impl CallCapture {
    pub fn slot(&self) -> FrameSlot {
        self.slot.clone()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub fn start(handle: CallHandle, with_camera: bool) -> Result<CallCapture, String> {
    let slot = FrameSlot::new();
    let stop = Arc::new(AtomicBool::new(false));
    if with_camera {
        start_camera(handle.clone(), slot.clone(), stop.clone())?;
    }
    let microphone = match start_microphone(handle, stop.clone()) {
        Ok(microphone) => microphone,
        Err(error) => {
            stop.store(true, Ordering::Relaxed);
            return Err(error);
        }
    };

    Ok(CallCapture {
        slot,
        stop,
        _microphone: microphone,
    })
}

fn start_camera(handle: CallHandle, slot: FrameSlot, stop: Arc<AtomicBool>) -> Result<(), String> {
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
            config.into(),
            move |data: &[f32], _| {
                let mono = mono_i16(data, channels);
                push_audio(&handle, mono, rate, &stop);
            },
            |error| log::warn!("call microphone: {error}"),
            None,
        ),
        cpal::SampleFormat::I16 => device.build_input_stream(
            config.into(),
            move |data: &[i16], _| {
                let samples: Vec<f32> = data.iter().map(|s| f32::from(*s) / 32768.0).collect();
                let mono = mono_i16(&samples, channels);
                push_audio(&handle, mono, rate, &stop);
            },
            |error| log::warn!("call microphone: {error}"),
            None,
        ),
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

pub(crate) struct CpalAudioSink {
    tx: SyncSender<i16>,
    rx: Arc<Mutex<Receiver<i16>>>,
    output: Mutex<Option<AudioOutputStream>>,
}

struct AudioOutputStream {
    id: String,
    stream: cpal::Stream,
    healthy: Arc<AtomicBool>,
}

impl CpalAudioSink {
    pub(crate) fn new() -> Self {
        let (tx, rx) = sync_channel::<i16>(4096);
        let sink = Self {
            tx,
            rx: Arc::new(Mutex::new(rx)),
            output: Mutex::new(None),
        };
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
            .filter(|output| output.healthy.load(Ordering::Relaxed))
            .map(|output| output.id.clone());
        let host = cpal::default_host();
        let mut outputs = vec![sages_call_repose::AudioOutput {
            id: String::new(),
            name: "System default".into(),
            selected: selected.as_ref().is_some_and(String::is_empty),
        }];
        if let Ok(devices) = host.output_devices() {
            outputs.extend(devices.filter_map(|device| {
                let id = device.id().ok().map(|device_id| device_id.to_string())?;
                let name = device.description().ok()?.name().to_owned();
                Some(sages_call_repose::AudioOutput {
                    name,
                    selected: selected.as_ref() == Some(&id),
                    id,
                })
            }));
        }
        outputs
    }

    pub(crate) fn select_output(&self, id: String) -> Result<(), String> {
        let mut output = self.output.lock().expect("call audio output");
        if output
            .as_ref()
            .is_some_and(|active| active.id == id && active.healthy.load(Ordering::Relaxed))
        {
            return Ok(());
        }
        let host = cpal::default_host();
        let device = if id.is_empty() {
            host.default_output_device()
        } else {
            id.parse::<cpal::DeviceId>()
                .ok()
                .and_then(|device_id| host.device_by_id(&device_id))
        }
        .ok_or_else(|| "This audio output is no longer available".to_owned())?;
        let default = device
            .default_output_config()
            .map_err(|error| error.to_string())?;
        let rate = SinkFormat::DEFAULT.sample_rate;
        let preferred = device
            .supported_output_configs()
            .ok()
            .and_then(|mut configs| {
                configs
                    .find(|config| {
                        config.sample_format() == default.sample_format()
                            && config.channels() == default.channels()
                            && (config.min_sample_rate()..=config.max_sample_rate()).contains(&rate)
                    })
                    .map(|config| config.with_sample_rate(rate))
            });
        let supported = preferred.unwrap_or(default);
        let config = supported.config();
        let healthy = Arc::new(AtomicBool::new(true));
        use cpal::SampleFormat::*;
        macro_rules! open {
            ($sample:ty) => {
                playback_stream::<$sample>(&device, &config, self.rx.clone(), healthy.clone())
            };
        }
        let stream = match supported.sample_format() {
            F32 => open!(f32),
            F64 => open!(f64),
            I8 => open!(i8),
            I16 => open!(i16),
            I24 => open!(cpal::I24),
            I32 => open!(i32),
            I64 => open!(i64),
            U8 => open!(u8),
            U16 => open!(u16),
            U24 => open!(cpal::U24),
            U32 => open!(u32),
            U64 => open!(u64),
            format => return Err(format!("Unsupported audio output format: {format}")),
        }
        .map_err(|error| error.to_string())?;
        if let Some(previous) = output.as_ref() {
            let _ = previous.stream.pause();
        }
        if let Err(error) = stream.play() {
            if let Some(previous) = output.as_ref() {
                let _ = previous.stream.play();
            }
            return Err(error.to_string());
        }
        *output = Some(AudioOutputStream {
            id,
            stream,
            healthy,
        });
        Ok(())
    }

    pub(crate) fn stop(&self) {
        self.output.lock().expect("call audio output").take();
    }
}

fn playback_stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    queue: Arc<Mutex<Receiver<i16>>>,
    healthy: Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = usize::from(config.channels);
    let source = std::iter::repeat_with(move || {
        let sample = queue
            .try_lock()
            .ok()
            .and_then(|queue| queue.try_recv().ok())
            .unwrap_or(0);
        f32::from(sample) / 32_768.0
    });
    let mut resampled = rodio::conversions::SampleRateConverter::new(
        source,
        NonZeroU32::new(SinkFormat::DEFAULT.sample_rate).unwrap(),
        NonZeroU32::new(config.sample_rate).expect("valid audio sample rate"),
        NonZeroU16::MIN,
    );
    device.build_output_stream(
        config.clone(),
        move |data: &mut [T], _| {
            for frame in data.chunks_mut(channels) {
                frame.fill(T::from_sample(resampled.next().unwrap_or(0.0)));
            }
        },
        move |error| {
            healthy.store(false, Ordering::Relaxed);
            log::warn!("call audio output: {error}");
        },
        None,
    )
}

impl AudioSink for CpalAudioSink {
    fn format(&self) -> SinkFormat {
        SinkFormat::DEFAULT
    }

    fn write(&self, samples: &[i16]) -> Result<(), CaptureError> {
        for sample in samples {
            let _ = self.tx.try_send(*sample);
        }
        Ok(())
    }

    fn stop(&self) {
        CpalAudioSink::stop(self);
    }
}
