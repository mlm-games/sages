use std::sync::Mutex;
use web_time::Instant;

use jni::{
    EnvUnowned, jni_sig, jni_str,
    objects::{JByteBuffer, JClass, JObject, JValue},
    sys::{jboolean, jint, jlong},
};
use sages_call::{
    CallHandle, CaptureError, FrameSlot, PcmFrame, PixelFormat, Plane, Rotation, VideoFrame,
};
use sages_call_repose::CallMedia;
use tokio::runtime::Handle;

struct Capture {
    id: i64,
    call: CallHandle,
    runtime: Handle,
    preview: FrameSlot,
}

static CAPTURE: Mutex<Option<Capture>> = Mutex::new(None);

fn media_source(source: jint) -> Option<CallMedia> {
    match source {
        0 => Some(CallMedia::Microphone),
        1 => Some(CallMedia::Camera),
        2 => Some(CallMedia::ScreenShare),
        _ => None,
    }
}

pub struct CaptureLease {
    id: i64,
    preview: FrameSlot,
}

impl CaptureLease {
    pub fn attach(id: u64, call: CallHandle, runtime: Handle) -> Self {
        let id = id as i64;
        let preview = FrameSlot::new();
        *CAPTURE.lock().unwrap() = Some(Capture {
            id,
            call,
            runtime,
            preview: preview.clone(),
        });
        Self { id, preview }
    }

    pub fn preview(&self) -> FrameSlot {
        self.preview.clone()
    }
}

impl Drop for CaptureLease {
    fn drop(&mut self) {
        let mut active = CAPTURE.lock().unwrap();
        if active.as_ref().is_some_and(|capture| capture.id == self.id) {
            let stopped = active.take();
            drop(active);
            drop(stopped);
        }
        stop_audio(self.id);
        if let Err(error) = with_capture_class(|env, context, class| {
            env.call_static_method(
                &class,
                jni_str!("stopAll"),
                jni_sig!("(Landroid/content/Context;J)V"),
                &[(&context).into(), JValue::Long(self.id)],
            )?;
            Ok(())
        }) {
            log::warn!("could not stop Android call capture: {error}");
        }
    }
}

pub fn start_audio(id: i64) -> Result<(), String> {
    let started = with_class("org.mlm.sages.CallAudioEngine", |env, context, class| {
        env.call_static_method(
            &class,
            jni_str!("start"),
            jni_sig!("(Landroid/content/Context;J)Z"),
            &[(&context).into(), JValue::Long(id)],
        )?
        .z()
    })
    .map_err(|error| format!("Could not start Android call audio: {error}"))?;
    if started {
        Ok(())
    } else {
        Err("Android VOICE_COMMUNICATION audio unavailable".into())
    }
}

pub fn stop_audio(id: i64) {
    let _ = with_class("org.mlm.sages.CallAudioEngine", |env, _context, class| {
        env.call_static_method(
            &class,
            jni_str!("stop"),
            jni_sig!("(J)V"),
            &[JValue::Long(id)],
        )?;
        Ok(())
    });
}

pub fn audio_write(samples: &[i16]) -> Result<(), CaptureError> {
    let bytes: Vec<u8> = samples
        .iter()
        .flat_map(|sample| sample.to_le_bytes())
        .collect();
    let ok = with_class("org.mlm.sages.CallAudioEngine", |env, _context, class| {
        let array = env.byte_array_from_slice(&bytes)?;
        env.call_static_method(
            &class,
            jni_str!("write"),
            jni_sig!("([B)Z"),
            &[(&array).into()],
        )?
        .z()
    })
    .map_err(|error| CaptureError::DeviceUnavailable(format!("Android call audio: {error}")))?;
    if ok {
        Ok(())
    } else {
        Err(CaptureError::DeviceUnavailable(
            "Android call audio write failed".into(),
        ))
    }
}

pub fn set_speaker(enabled: bool) {
    let _ = with_class("org.mlm.sages.CallAudioEngine", |env, _context, class| {
        env.call_static_method(
            &class,
            jni_str!("setSpeaker"),
            jni_sig!("(Z)V"),
            &[enabled.into()],
        )?;
        Ok(())
    });
}

pub fn initialize() -> Result<(), String> {
    let initialized = with_capture_class(|env, context, class| {
        env.call_static_method(
            &class,
            jni_str!("initialize"),
            jni_sig!("(Landroid/content/Context;)Z"),
            &[(&context).into()],
        )?
        .z()
    })
    .map_err(|error| format!("Could not initialize Android calling: {error}"))?;
    initialized
        .then_some(())
        .ok_or_else(|| "Could not initialize Android WebRTC".into())
}

pub fn set_media(source: CallMedia, enabled: bool) {
    let Some(id) = CAPTURE.lock().unwrap().as_ref().map(|capture| capture.id) else {
        return;
    };
    let source = match source {
        CallMedia::Microphone => 0,
        CallMedia::Camera => 1,
        CallMedia::ScreenShare => 2,
    };
    if let Err(error) = with_capture_class(|env, context, class| {
        env.call_static_method(
            &class,
            jni_str!("change"),
            jni_sig!("(Landroid/content/Context;JIZ)V"),
            &[
                (&context).into(),
                JValue::Long(id),
                JValue::Int(source),
                enabled.into(),
            ],
        )?;
        Ok(())
    }) {
        crate::app::show_snackbar(format!("Could not change call media: {error}"));
    }
}

fn with_capture_class<T>(
    task: impl for<'local> FnOnce(
        &mut jni::Env<'local>,
        JObject<'local>,
        JClass<'local>,
    ) -> jni::errors::Result<T>,
) -> jni::errors::Result<T> {
    with_class("org.mlm.sages.CallCaptureActivity", task)
}

fn with_class<T>(
    class_name: &str,
    task: impl for<'local> FnOnce(
        &mut jni::Env<'local>,
        JObject<'local>,
        JClass<'local>,
    ) -> jni::errors::Result<T>,
) -> jni::errors::Result<T> {
    super::with_context(|env, context| {
        let loader = env
            .call_method(
                &context,
                jni_str!("getClassLoader"),
                jni_sig!("()Ljava/lang/ClassLoader;"),
                &[],
            )?
            .l()?;
        let name = env.new_string(class_name)?;
        let class = env
            .call_method(
                &loader,
                jni_str!("loadClass"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"),
                &[(&name).into()],
            )?
            .l()?;
        let class = env.cast_local::<JClass>(class)?;
        task(env, context, class)
    })
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_mlm_sages_CallCaptureActivity_nativeInitialize(
    mut env: EnvUnowned<'_>,
    _class: JClass<'_>,
    context: JObject<'_>,
) -> jboolean {
    env.with_env(|env| -> jni::errors::Result<jboolean> {
        let vm = env.get_java_vm()?;
        let vm = unsafe { jni_webrtc::JavaVM::from_raw(vm.get_raw().cast()) }
            .expect("valid Android JVM");
        let context = unsafe { jni_webrtc::objects::JObject::from_raw(context.as_raw().cast()) };
        Ok(libwebrtc::android::initialize_android_context(
            &vm, &context,
        ))
    })
    .resolve::<jni::errors::LogErrorAndDefault>()
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_mlm_sages_CallCaptureActivity_nativeActive(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
    id: jlong,
) -> jboolean {
    CAPTURE
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|capture| capture.id == id)
        .into()
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_mlm_sages_CallCaptureActivity_nativeMedia(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
    id: jlong,
    source: jint,
    enabled: jboolean,
) {
    let Some(source) = media_source(source) else {
        return;
    };
    let mut active = CAPTURE.lock().unwrap();
    let Some(capture) = active.as_mut().filter(|capture| capture.id == id) else {
        return;
    };
    if matches!(source, CallMedia::Microphone) {
        if enabled {
            if let Err(error) = start_audio(id) {
                log::warn!("call microphone: {error}");
                return;
            }
        } else {
            stop_audio(id);
        }
    }
    if matches!(source, CallMedia::Camera) && !enabled {
        capture.preview.clear();
    }
    let call = capture.call.clone();
    capture.runtime.spawn(async move {
        let result = match source {
            CallMedia::Microphone => call.set_microphone_enabled(enabled).await,
            CallMedia::Camera => call.set_camera_enabled(enabled).await,
            CallMedia::ScreenShare => call.set_screen_share_enabled(enabled).await,
        };
        if let Err(error) = result {
            log::warn!("call publication: {error}");
        }
    });
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_mlm_sages_CallCaptureActivity_nativeVideo(
    mut env: EnvUnowned<'_>,
    _class: JClass<'_>,
    id: jlong,
    source: jint,
    width: jint,
    height: jint,
    rotation: jint,
    timestamp_ns: jlong,
    y: JByteBuffer<'_>,
    y_stride: jint,
    u: JByteBuffer<'_>,
    u_stride: jint,
    v: JByteBuffer<'_>,
    v_stride: jint,
) {
    let Some(source @ (CallMedia::Camera | CallMedia::ScreenShare)) = media_source(source) else {
        return;
    };
    if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
        return;
    }
    let Some((call, preview)) = CAPTURE
        .lock()
        .unwrap()
        .as_ref()
        .filter(|capture| capture.id == id)
        .map(|capture| (capture.call.clone(), capture.preview.clone()))
    else {
        return;
    };
    let (width, height) = (width as u32, height as u32);
    let frame = env
        .with_env(|env| -> jni::errors::Result<Option<VideoFrame>> {
            let buffers = [
                (y, y_stride, width, height),
                (u, u_stride, width.div_ceil(2), height.div_ceil(2)),
                (v, v_stride, width.div_ceil(2), height.div_ceil(2)),
            ];
            let mut planes = Vec::with_capacity(3);
            for (buffer, stride, cols, rows) in buffers {
                let cols = cols as usize;
                if stride < cols as jint {
                    return Ok(None);
                }
                let stride = stride as usize;
                let size = stride * (rows as usize - 1) + cols;
                if env.get_direct_buffer_capacity(&buffer)? < size {
                    return Ok(None);
                }
                let data = unsafe {
                    std::slice::from_raw_parts(env.get_direct_buffer_address(&buffer)?, size)
                };
                let tight: Vec<_> = data
                    .chunks(stride)
                    .flat_map(|row| &row[..cols])
                    .copied()
                    .collect();
                planes.push(Plane::new(tight, cols as u32));
            }
            Ok(Some(VideoFrame {
                format: PixelFormat::I420,
                width,
                height,
                planes,
                rotation: match rotation {
                    90 => Rotation::Deg90,
                    180 => Rotation::Deg180,
                    270 => Rotation::Deg270,
                    _ => Rotation::Deg0,
                },
                timestamp_us: timestamp_ns / 1_000,
                received_at: Instant::now(),
            }))
        })
        .resolve::<jni::errors::LogErrorAndDefault>();
    if let Some(frame) = frame {
        if matches!(source, CallMedia::Camera) {
            preview.publish(frame.clone());
            call.push_camera_frame(frame);
            repose_platform::wake_event_loop();
        } else {
            call.push_screen_frame(frame);
        }
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_org_mlm_sages_CallAudioEngine_nativeMicrophone(
    mut env: EnvUnowned<'_>,
    _class: JClass<'_>,
    id: jlong,
    pcm: JByteBuffer<'_>,
    frames: jint,
) {
    let Some(call) = CAPTURE
        .lock()
        .unwrap()
        .as_ref()
        .filter(|capture| capture.id == id)
        .map(|capture| capture.call.clone())
    else {
        return;
    };
    if frames <= 0 {
        return;
    }
    let samples = env
        .with_env(|env| -> jni::errors::Result<Option<Vec<i16>>> {
            let needed = (frames as usize) * 2;
            if env.get_direct_buffer_capacity(&pcm)? < needed {
                return Ok(None);
            }
            let data =
                unsafe { std::slice::from_raw_parts(env.get_direct_buffer_address(&pcm)?, needed) };
            Ok(Some(
                data.chunks_exact(2)
                    .map(|sample| i16::from_le_bytes([sample[0], sample[1]]))
                    .collect(),
            ))
        })
        .resolve::<jni::errors::LogErrorAndDefault>();
    if let Some(samples) = samples {
        let _ = call.push_microphone_frame(PcmFrame::new(samples, 48_000, 1));
    }
}
