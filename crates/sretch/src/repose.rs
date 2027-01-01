#![allow(non_snake_case)]

use std::sync::OnceLock;

use repose_core::animation::{AnimationSpec, Easing, reduce_motion};
use repose_core::prelude::*;
use repose_ui::anim::animate_f32_from;
use repose_ui::Image;
use web_time::Duration;

pub const DEFAULT_CROSSFADE_MILLIS: u32 = 100;

#[derive(Clone, Copy, Debug)]
pub struct ImageOptions {
    pub crossfade: bool,
    pub crossfade_millis: u32,
}

impl Default for ImageOptions {
    fn default() -> Self {
        Self {
            crossfade: false,
            crossfade_millis: DEFAULT_CROSSFADE_MILLIS,
        }
    }
}

impl ImageOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn crossfade(mut self, enable: bool) -> Self {
        self.crossfade = enable;
        self
    }

    pub fn crossfade_millis(mut self, millis: u32) -> Self {
        self.crossfade_millis = millis;
        self
    }
}

static DEFAULT_OPTIONS: OnceLock<ImageOptions> = OnceLock::new();

pub fn set_default_options(options: ImageOptions) {
    let _ = DEFAULT_OPTIONS.set(options);
}

pub fn default_options() -> ImageOptions {
    *DEFAULT_OPTIONS.get().unwrap_or(&ImageOptions::default())
}

#[derive(Clone, Debug, Default)]
pub struct ImageRequest {
    key: String,
    crossfade: Option<bool>,
    crossfade_millis: Option<u32>,
}

impl ImageRequest {
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            ..Self::default()
        }
    }

    pub fn crossfade(mut self, enable: bool) -> Self {
        self.crossfade = Some(enable);
        self
    }

    pub fn crossfade_millis(mut self, millis: u32) -> Self {
        self.crossfade_millis = Some(millis);
        self
    }

    fn crossfade_enabled(&self, options: &ImageOptions) -> bool {
        !reduce_motion() && self.crossfade.unwrap_or(options.crossfade)
    }

    fn crossfade_duration(&self, options: &ImageOptions) -> Duration {
        Duration::from_millis(u64::from(
            self.crossfade_millis.unwrap_or(options.crossfade_millis),
        ))
    }
}

pub fn AsyncImage(modifier: Modifier, handle: ImageHandle) -> View {
    AsyncImageWithOptions(
        modifier,
        handle,
        &ImageRequest::default(),
        &default_options(),
    )
}

pub fn AsyncImageWithOptions(
    modifier: Modifier,
    handle: ImageHandle,
    request: &ImageRequest,
    options: &ImageOptions,
) -> View {
    let alpha = if request.crossfade_enabled(options) {
        animate_f32_from(
            format!("sretch:crossfade:{}:{handle}", request.key),
            0.0,
            1.0,
            AnimationSpec::tween(request.crossfade_duration(options), Easing::FastOutSlowIn),
        )
    } else {
        1.0
    };
    Image(modifier.alpha(alpha), handle)
}
