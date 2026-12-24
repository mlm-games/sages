use std::{
    cell::{Cell, RefCell},
    num::{NonZeroU16, NonZeroU32},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use web_time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use repose_core::{FontWeight, Role, Semantics, prelude::*};
use repose_material::{Icon, Symbol, material3::*};
use repose_ui::*;

use crate::{
    app::show_snackbar,
    l10n,
    request::Request,
    store::{Command, Store},
    symbols::Symbols,
    theme,
};

const MAX_SECONDS: usize = 5 * 60;

#[derive(Default)]
struct Samples {
    pcm: Vec<i16>,
    peaks: Vec<f32>,
    error: Option<String>,
}

struct Capture {
    data: Arc<Mutex<Samples>>,
    rate: u32,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Capture {
    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

struct Recording {
    pcm: Vec<i16>,
    waveform: Vec<f32>,
    rate: u32,
}

impl Recording {
    fn duration_ms(&self) -> u64 {
        self.pcm.len() as u64 * 1000 / u64::from(self.rate)
    }

    fn wav(&self) -> Vec<u8> {
        let len = self.pcm.len() as u32 * 2;
        let mut wav = Vec::with_capacity(len as usize + 44);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(len + 36).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&self.rate.to_le_bytes());
        wav.extend_from_slice(&(self.rate * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&len.to_le_bytes());
        for sample in &self.pcm {
            wav.extend_from_slice(&sample.to_le_bytes());
        }
        wav
    }
}

#[derive(Default)]
pub(super) struct Recorder {
    capture: RefCell<Option<Capture>>,
    finished: RefCell<Option<Rc<Recording>>>,
    playback: RefCell<Option<(rodio::Player, rodio::MixerDeviceSink)>>,
    commands: RefCell<Option<crossbeam_channel::Sender<Command>>>,
    permission_retry_seq: Cell<u64>,
    pending_start: Cell<bool>,
}

pub(crate) struct Upload {
    request: Request<()>,
    room: String,
    revision: Option<u64>,
    reply: Option<sages_core::MessageEvent>,
}

pub(crate) fn finish_uploads(store: &Store) {
    store.voice_uploads.borrow_mut().retain_mut(|upload| {
        let Some(result) = upload.request.take() else {
            return true;
        };
        match result {
            Ok(_) => {
                if let Some(revision) = upload.revision {
                    store.thread_sent(revision);
                }
            }
            Err(error) => {
                let same_composer = match upload.revision {
                    Some(revision) => store.thread_revision.get() == revision,
                    None => {
                        store.thread_root_id.get().is_none()
                            && store.active_room.get().as_ref() == Some(&upload.room)
                    }
                };
                if same_composer && store.reply_to.get().is_none() && store.editing.get().is_none()
                {
                    store.reply_to.set(upload.reply.take());
                }
                show_snackbar(error);
            }
        }
        false
    });
}

pub(super) fn remember_recorder(
    account: Option<String>,
    room: &str,
    thread: Option<&str>,
) -> Rc<Recorder> {
    remember_with_key(
        format!(
            "voice-recorder:{account:?}:{room}:{}",
            thread.unwrap_or_default()
        ),
        Recorder::default,
    )
}

impl Recorder {
    pub(super) fn set_commands(&self, commands: crossbeam_channel::Sender<Command>) {
        *self.commands.borrow_mut() = Some(commands);
    }

    pub(super) fn maybe_retry_after_permission(&self, seq: u64) {
        if seq > self.permission_retry_seq.get() {
            self.permission_retry_seq.set(seq);
            if self.pending_start.get()
                && self.capture.borrow().is_none()
                && self.finished.borrow().is_none()
            {
                self.pending_start.set(false);
                self.start();
            }
        }
    }

    fn start(&self) {
        if self.capture.borrow().is_some() {
            return;
        }
        #[cfg(target_os = "android")]
        if !crate::platform::record_audio_granted() {
            self.pending_start.set(true);
            if let Some(tx) = self.commands.borrow().clone() {
                let _ = tx.send(Command::RequestRecordAudioPermission);
            }
            return;
        }
        match Capture::start() {
            Ok(capture) => {
                self.pending_start.set(false);
                self.playback.borrow_mut().take();
                self.finished.borrow_mut().take();
                *self.capture.borrow_mut() = Some(capture);
                repose_core::request_frame();
            }
            Err(error) => {
                self.pending_start.set(false);
                show_snackbar(error)
            }
        }
    }

    fn stop(&self) {
        self.pending_start.set(false);
        let capture = self.capture.borrow_mut().take();
        if let Some(mut capture) = capture {
            capture.shutdown();
            let Capture { data, rate, .. } = capture;
            let mut data = data.lock().unwrap_or_else(|error| error.into_inner());
            if data.pcm.is_empty() {
                show_snackbar(l10n::text("voice_message_empty"));
            } else {
                let chunks = data.peaks.len().div_ceil(64).max(1);
                let raw: Vec<f32> = data
                    .peaks
                    .chunks(chunks)
                    .map(|peaks| peaks.iter().copied().fold(0.0, f32::max))
                    .collect();
                let peak_max = raw.iter().copied().fold(0.0, f32::max);
                let scale = 1.0 / peak_max.max(0.02);
                let waveform = raw
                    .into_iter()
                    .map(|value| (value * scale).min(1.0))
                    .collect();
                *self.finished.borrow_mut() = Some(Rc::new(Recording {
                    pcm: std::mem::take(&mut data.pcm),
                    waveform,
                    rate,
                }));
            }
        }
        repose_core::request_frame();
    }

    pub(super) fn mic_button(self: &Rc<Self>) -> View {
        let state = self.clone();
        voice_button(
            Symbols::mic,
            "record_voice",
            theme().on_surface_variant,
            true,
            move || state.start(),
        )
    }

    pub(super) fn bar(self: &Rc<Self>) -> Option<View> {
        let (duration, amplitude, max, error) = {
            let active = self.capture.borrow();
            let capture = active.as_ref()?;
            let samples = capture
                .data
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let peak_max = samples.peaks.iter().copied().fold(0.0, f32::max);
            let amplitude = samples.peaks.last().copied().unwrap_or_default();
            (
                samples.pcm.len() as u64 * 1000 / u64::from(capture.rate),
                (amplitude / peak_max.max(0.02)).min(1.0),
                samples.pcm.len() >= capture.rate as usize * MAX_SECONDS,
                samples.error.clone(),
            )
        };
        if let Some(error) = error {
            if let Some(mut capture) = self.capture.borrow_mut().take() {
                capture.shutdown();
            }
            show_snackbar(error);
            return None;
        }
        if max {
            self.stop();
            return None;
        }
        let cancel = self.clone();
        let finish = self.clone();
        let live: Vec<_> = (0..28)
            .map(|i| amplitude * (0.25 + ((i * 13 + 7) % 16) as f32 / 16.0 * 0.75))
            .collect();
        let pulse = repose_ui::anim::animate_f32_from(
            "voice_recording_pulse",
            1.0,
            0.2,
            repose_core::animation::AnimationSpec::tween(
                Duration::from_millis(600),
                repose_core::animation::Easing::EaseInOut,
            )
            .repeated(repose_core::animation::RepeatableSpec::infinite().reverse()),
        );
        let insets = repose_core::locals::window_insets();
        let bottom_inset = Px(insets.bottom.max(insets.ime_bottom)).to_dp();
        Some(
            Row(Modifier::new()
                .fill_max_width()
                .background(theme().surface_container_highest)
                .padding_values(repose_core::PaddingValues {
                    left: Dp(8.0),
                    right: Dp(8.0),
                    top: Dp(8.0),
                    bottom: Dp(8.0) + bottom_inset,
                })
                .gap(Dp(8.0))
                .align_items(AlignItems::CENTER))
            .child((
                voice_button(
                    Symbols::delete,
                    "cancel_recording",
                    theme().error,
                    true,
                    move || {
                        if let Some(mut capture) = cancel.capture.borrow_mut().take() {
                            capture.shutdown();
                        }
                        repose_core::request_frame();
                    },
                ),
                Box(Modifier::new()
                    .size(Dp(8.0), Dp(8.0))
                    .clip_rounded(Dp(4.0))
                    .background(theme().error.with_alpha_f32(pulse))),
                Text(time(duration))
                    .type_style(theme().typography.body_medium)
                    .modifier(Modifier::new().min_width(Dp(36.0))),
                Box(Modifier::new().weight(1.0)).child(waveform(&live, |_| {})),
                FilledIconButton(
                    Icon(Symbols::send_filled).size(Sp(20.0)),
                    move || finish.stop(),
                    IconButtonConfig {
                        container_size: Some(repose_core::DpSize::new(Dp(44.0), Dp(44.0))),
                        ..Default::default()
                    },
                )
                .semantics(
                    Semantics::new(Role::Button).with_label(l10n::text("send_voice_message")),
                ),
            )),
        )
    }

    pub(super) fn preview(
        self: &Rc<Self>,
        store: &Rc<Store>,
        room: &str,
        thread: Option<&str>,
    ) -> Option<View> {
        let state = remember_with_key(
            format!("voice-preview:{room}:{}", thread.unwrap_or_default()),
            DialogState::new,
        );
        let Some(recording) = self.finished.borrow().clone() else {
            super::core::dismiss_dialog(state);
            return None;
        };
        state.show();
        let playing = self
            .playback
            .borrow()
            .as_ref()
            .is_some_and(|(player, _)| !player.is_paused() && !player.empty());
        let playback = self.clone();
        let audio = recording.clone();
        let play = IconButton(
            Icon(if playing {
                Symbols::pause_filled
            } else {
                Symbols::play_arrow_filled
            })
            .size(Sp(26.0))
            .color(theme().on_primary),
            move || {
                let mut playback = playback.playback.borrow_mut();
                if let Some((player, _)) = playback.as_ref().filter(|(player, _)| !player.empty()) {
                    if player.is_paused() {
                        player.play();
                    } else {
                        player.pause();
                    }
                } else {
                    match rodio::DeviceSinkBuilder::open_default_sink() {
                        Ok(output) => {
                            let player = rodio::Player::connect_new(output.mixer());
                            let pcm: Vec<_> = audio
                                .pcm
                                .iter()
                                .map(|sample| f32::from(*sample) / 32768.0)
                                .collect();
                            player.append(rodio::buffer::SamplesBuffer::new(
                                NonZeroU16::MIN,
                                NonZeroU32::new(audio.rate).unwrap_or(NonZeroU32::MIN),
                                pcm,
                            ));
                            *playback = Some((player, output));
                        }
                        Err(error) => show_snackbar(error.to_string()),
                    }
                }
                repose_core::request_frame();
            },
            IconButtonConfig::default(),
        )
        .semantics(
            Semantics::new(Role::Button).with_label(l10n::text(if playing {
                "pause"
            } else {
                "play"
            })),
        );
        let send = {
            let (recorder, store) = (self.clone(), store.clone());
            let (room, thread) = (room.to_owned(), thread.map(str::to_owned));
            move || {
                let Some(recording) = recorder.finished.take() else {
                    return;
                };
                recorder.playback.borrow_mut().take();
                let (room, thread) = (room.clone(), thread.clone());
                let upload = Upload {
                    request: Request::new(),
                    room: room.clone(),
                    revision: thread.as_ref().map(|_| store.thread_revision.get()),
                    reply: store.reply_to.get(),
                };
                store.reply_to.set(None);
                let reply = upload.reply.as_ref().map(|event| event.event_id.clone());
                let wav = recording.wav();
                let duration = recording.duration_ms();
                let waveform = recording.waveform.clone();
                upload.request.start(&store, move |core| async move {
                    core.send_voice_recording(room, wav, duration, waveform, reply, thread)
                        .await
                });
                store.voice_uploads.borrow_mut().push(upload);
            }
        };
        let playback_for_seek = self.clone();
        let duration_ms = recording.duration_ms();
        let play_button = Box(Modifier::new()
            .size(Dp(48.0), Dp(48.0))
            .clip_rounded(Dp(24.0))
            .background(theme().primary)
            .align_items(AlignItems::CENTER)
            .justify_content(JustifyContent::CENTER))
        .child(play);
        let position_ms = self
            .playback
            .borrow()
            .as_ref()
            .map(|(player, _)| {
                let position = player.get_pos();
                (position.as_millis() as u64).min(duration_ms)
            })
            .unwrap_or(0);
        let position_label = {
            let position = position_ms;
            if position > 0 || playing {
                format!(
                    "{} / {}",
                    crate::components::format::format_duration(position),
                    crate::components::format::format_duration(duration_ms)
                )
            } else {
                crate::components::format::format_duration(duration_ms)
            }
        };
        let body = Column(Modifier::new().fill_max_width()).child((Row(Modifier::new()
            .fill_max_width()
            .align_items(AlignItems::CENTER)
            .gap(Dp(12.0)))
        .child((
            play_button,
            Box(Modifier::new().weight(1.0)).child(
                Column(Modifier::new().fill_max_width()).child((
                    seek_waveform(
                        &recording.waveform,
                        if duration_ms > 0 {
                            position_ms as f32 / duration_ms as f32
                        } else {
                            0.0
                        },
                        move |fraction| {
                            let mut playback = playback_for_seek.playback.borrow_mut();
                            if let Some((player, _)) = playback.as_mut() {
                                let target =
                                    Duration::from_millis((fraction * duration_ms as f64) as u64);
                                let _ = player.try_seek(target);
                            }
                            repose_core::request_frame();
                        },
                    ),
                    Box(Modifier::new().height(Dp(2.0))),
                    Text(position_label)
                        .type_style(theme().typography.label_small)
                        .color(theme().on_surface_variant),
                )),
            ),
        )),));
        let retry = self.clone();
        let cancel = self.clone();
        let dismiss = Rc::new(move || {
            cancel.playback.borrow_mut().take();
            cancel.finished.borrow_mut().take();
            repose_core::request_frame();
        });
        let send_button = {
            let send = send.clone();
            IconButton(
                Icon(Symbols::send_filled)
                    .size(Sp(16.0))
                    .color(theme().on_surface),
                move || send(),
                IconButtonConfig::default(),
            )
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("send")))
        };
        let delete_button = {
            let dismiss = dismiss.clone();
            IconButton(
                Icon(Symbols::delete)
                    .size(Sp(16.0))
                    .color(theme().on_surface),
                move || dismiss(),
                IconButtonConfig::default(),
            )
            .semantics(Semantics::new(Role::Button).with_label(l10n::text("delete")))
        };
        let heading = Column(Modifier::new().fill_max_width()).child((
            Text(l10n::text("voice_message"))
                .type_style(theme().typography.title_medium)
                .color(theme().on_surface),
            Text(crate::components::format::format_duration(duration_ms))
                .type_style(theme().typography.body_small)
                .color(theme().on_surface_variant),
        ));
        let actions = Row(Modifier::new()
            .fill_max_width()
            .gap(Dp(8.0))
            .align_items(AlignItems::CENTER))
        .child((
            OutlinedButton(
                Modifier::new().weight(1.0),
                move || retry.start(),
                ButtonConfig {
                    content_padding: Some(ButtonDefaults::ICON_CONTENT_PADDING),
                    ..Default::default()
                },
                || Icon(Symbols::refresh).size(Sp(16.0)),
            ),
            Box(Modifier::new()
                .weight(1.0)
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(delete_button),
            Box(Modifier::new()
                .weight(1.0)
                .align_items(AlignItems::CENTER)
                .justify_content(JustifyContent::CENTER))
            .child(send_button),
        ));
        Some(BasicAlertDialog(
            state,
            Modifier::new().fill_max_width(),
            DialogProperties {
                on_dismiss_request: Some(dismiss),
                ..Default::default()
            },
            Column(
                Modifier::new()
                    .fill_max_width()
                    .clip_rounded(Dp(28.0))
                    .background(theme().surface_container_high)
                    .padding_values(repose_core::PaddingValues {
                        left: theme::spacing::XL,
                        right: theme::spacing::XL,
                        top: theme::spacing::XL,
                        bottom: theme::spacing::XL,
                    }),
            )
            .child((
                heading,
                Space(Modifier::new().height(theme::spacing::LG)),
                body,
                Space(Modifier::new().height(theme::spacing::XL)),
                actions,
            )),
        ))
    }
}

impl Capture {
    #[allow(unreachable_code)]
    fn start() -> Result<Self, String> {
        #[cfg(target_family = "wasm")]
        return Err("Voice recording is not available on the web.".to_owned());
        let device = cpal::default_host()
            .default_input_device()
            .ok_or_else(|| "No audio input available".to_owned())?;
        let supported = device
            .default_input_config()
            .map_err(|error| error.to_string())?;
        let config = supported.config();
        let data = Arc::new(Mutex::new(Samples::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_data = data.clone();
        let thread_stop = stop.clone();
        let rate = config.sample_rate;
        let channels = usize::from(config.channels).max(1);
        let handle = std::thread::spawn(move || {
            let samples = thread_data.clone();
            let errors = thread_data.clone();
            let mut last_frame = web_time::Instant::now();
            let stream = device.build_input_stream(
                config,
                move |values: &[f32], _| {
                    let mut samples = samples.lock().unwrap_or_else(|error| error.into_inner());
                    let cap = rate as usize * MAX_SECONDS;
                    let count = cap.saturating_sub(samples.pcm.len());
                    if count == 0 {
                        return;
                    }
                    let mut power = 0.0;
                    let mut length = 0;
                    for frame in values.chunks_exact(channels).take(count) {
                        let mono: f32 = frame.iter().sum::<f32>() / channels as f32;
                        samples.pcm.push((mono.clamp(-1.0, 1.0) * 32767.0) as i16);
                        power += mono * mono;
                        length += 1;
                    }
                    if length != 0 {
                        samples.peaks.push((power / length as f32).sqrt().min(1.0));
                    }
                    if last_frame.elapsed() >= Duration::from_millis(75) || samples.pcm.len() == cap
                    {
                        last_frame = web_time::Instant::now();
                        crate::platform::wake_event_loop();
                    }
                },
                move |error| {
                    errors
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .error = Some(error.to_string());
                    crate::platform::wake_event_loop();
                },
                None,
            );
            match stream {
                Ok(stream) => {
                    if let Err(error) = stream.play() {
                        if let Ok(mut guard) = thread_data.lock() {
                            guard.error = Some(error.to_string());
                        }
                    }
                    while !thread_stop.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
                Err(error) => {
                    if let Ok(mut guard) = thread_data.lock() {
                        guard.error = Some(error.to_string());
                    }
                }
            }
        });
        Ok(Self {
            data,
            rate,
            stop,
            handle: Some(handle),
        })
    }
}

fn voice_button(
    icon: Symbol,
    label: &str,
    color: Color,
    enabled: bool,
    click: impl Fn() + 'static,
) -> View {
    IconButton(
        Icon(icon).color(color).size(Sp(24.0)),
        click,
        IconButtonConfig {
            enabled,
            ..Default::default()
        },
    )
    .semantics(Semantics::new(Role::Button).with_label(l10n::text(label)))
}

fn waveform(samples: &[f32], on_seek: impl Fn(f64) + 'static) -> View {
    let on_seek = Rc::new(on_seek);
    let peaks: Vec<f32> = samples.to_vec();
    let count = peaks.len().max(1);
    let peak = peaks.iter().copied().fold(0.0f32, f32::max).clamp(0.0, 1.0);
    let alpha = 0.4 + peak * 0.6;
    let mut seek_bars: Vec<View> = Vec::new();
    for (index, value) in peaks.into_iter().enumerate() {
        let seek = on_seek.clone();
        let target_h = (3.0 + 29.0 * value.clamp(0.0, 1.0)).clamp(3.0, 32.0);
        let h = repose_ui::anim::animate_f32(
            format!("voice-live-bar:{index}"),
            target_h,
            repose_core::AnimationSpec::tween(
                Duration::from_millis(80),
                repose_core::Easing::EaseOut,
            ),
        );
        seek_bars.push(Box(Modifier::new()
            .width(Dp(3.0))
            .height(Dp(h))
            .clip_rounded(Dp(2.0))
            .background(theme().primary.with_alpha_f32(alpha))
            .on_click(move || seek(index as f64 / count as f64))));
    }
    Row(Modifier::new()
        .fill_max_width()
        .height(Dp(32.0))
        .gap(Dp(2.0))
        .align_items(AlignItems::CENTER)
        .justify_content(JustifyContent::CENTER))
    .with_children(seek_bars)
}

fn seek_waveform(samples: &[f32], progress: f32, on_seek: impl Fn(f64) + 'static) -> View {
    let on_seek = Rc::new(on_seek);
    let bar_count = 40usize;
    let amps = crate::components::format::waveform_bars(samples, bar_count);
    let progress_index = ((bar_count as f32 * progress.clamp(0.0, 1.0)) as usize).min(bar_count);
    let mut seek_bars: Vec<View> = Vec::new();
    for (index, amp) in amps.into_iter().enumerate() {
        let seek = on_seek.clone();
        let played = index < progress_index;
        seek_bars.push(Box(Modifier::new()
            .width(Dp(3.0))
            .height(Dp((4.0 + amp.clamp(0.0, 1.0) * 28.0).clamp(4.0, 32.0)))
            .clip_rounded(Dp(2.0))
            .background(if played {
                theme().primary
            } else {
                theme().on_surface.with_alpha_f32(0.20)
            })
            .on_click(move || seek(index as f64 / bar_count as f64))));
    }
    Row(Modifier::new()
        .fill_max_width()
        .height(Dp(32.0))
        .gap(Dp(2.0))
        .align_items(AlignItems::CENTER)
        .justify_content(JustifyContent::CENTER))
    .with_children(seek_bars)
}

fn time(ms: u64) -> String {
    let seconds = ms / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}
