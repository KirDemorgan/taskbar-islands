use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Context, Image, ImageFormat};
use image::{DynamicImage, ImageFormat as CodecFormat};

use crate::media::{Command, Media, NowPlaying};

const REFRESH: Duration = Duration::from_millis(250);
/// How long a value set from the UI wins over what SMTC reports, so sliders do
/// not jump back while the player catches up.
const OPTIMISTIC_HOLD: Duration = Duration::from_millis(1500);
const BACKDROP_SIZE: u32 = 48;
const BACKDROP_BLUR: f32 = 4.0;
pub const VOLUME_STEP: f32 = 0.05;

pub struct Player {
    media: Media,
    now: Option<NowPlaying>,
    cover: Option<Arc<Image>>,
    backdrop: Option<Arc<Image>>,
    pending_volume: Option<(f32, Instant)>,
    pending_seek: Option<(Duration, Instant)>,
}

impl Player {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REFRESH).await;
                if this.update(cx, |player, cx| player.refresh(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        Self {
            media: Media::start(),
            now: None,
            cover: None,
            backdrop: None,
            pending_volume: None,
            pending_seek: None,
        }
    }

    pub fn now(&self) -> Option<&NowPlaying> {
        self.now.as_ref().filter(|now| !now.label().is_empty())
    }

    pub fn cover(&self) -> Option<Arc<Image>> {
        self.cover.clone()
    }

    pub fn backdrop(&self) -> Option<Arc<Image>> {
        self.backdrop.clone()
    }

    pub fn is_playing(&self) -> bool {
        self.now().is_some_and(|now| now.playing)
    }

    /// Current position and track length, if the player reports a timeline.
    pub fn progress(&self) -> Option<(Duration, Duration)> {
        let now = self.now()?;
        let timeline = now.timeline?;
        let position = match self.pending_seek {
            Some((position, at)) if at.elapsed() < OPTIMISTIC_HOLD => {
                let moved = if now.playing { at.elapsed() } else { Duration::ZERO };
                (position + moved).min(timeline.duration)
            }
            _ => timeline.position_now(now.playing),
        };
        Some((position, timeline.duration))
    }

    pub fn volume(&self) -> Option<f32> {
        match self.pending_volume {
            Some((level, at)) if at.elapsed() < OPTIMISTIC_HOLD => Some(level),
            _ => self.now()?.volume,
        }
    }

    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        if let Some(now) = self.now.as_mut() {
            now.playing = !now.playing;
        }
        self.media.send(Command::TogglePlayPause);
        cx.notify();
    }

    pub fn next(&mut self) {
        self.media.send(Command::Next);
    }

    pub fn previous(&mut self) {
        self.media.send(Command::Previous);
    }

    pub fn seek_to_fraction(&mut self, fraction: f32, cx: &mut Context<Self>) {
        let Some((_, duration)) = self.progress() else {
            return;
        };
        let position = duration.mul_f32(fraction.clamp(0.0, 1.0));
        self.pending_seek = Some((position, Instant::now()));
        self.media.send(Command::Seek(position));
        cx.notify();
    }

    pub fn set_volume(&mut self, level: f32, cx: &mut Context<Self>) {
        if self.now().and_then(|now| now.volume).is_none() {
            return;
        }
        let level = level.clamp(0.0, 1.0);
        self.pending_volume = Some((level, Instant::now()));
        self.media.send(Command::SetVolume(level));
        cx.notify();
    }

    pub fn nudge_volume(&mut self, steps: f32, cx: &mut Context<Self>) {
        if let Some(level) = self.volume() {
            self.set_volume(level + steps * VOLUME_STEP, cx);
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let next = self.media.snapshot();
        if next == self.now {
            return;
        }

        let track_changed = match (&self.now, &next) {
            (Some(old), Some(new)) => !old.same_track(new),
            (None, None) => false,
            _ => true,
        };
        let cover_changed = cover_bytes(&self.now) != cover_bytes(&next);
        if cover_changed {
            let bytes = cover_bytes(&next);
            self.cover = bytes.map(|bytes| Arc::new(Image::from_bytes(image_format(bytes), bytes.to_vec())));
            self.backdrop = bytes.and_then(blurred_backdrop);
        }
        if track_changed {
            self.pending_seek = None;
            crate::log(&match &next {
                Some(now) => format!("now playing: app={} label={:?}", now.app, now.label()),
                None => "now playing: nothing".to_owned(),
            });
        }

        self.now = next;
        cx.notify();
    }
}

fn cover_bytes(now: &Option<NowPlaying>) -> Option<&[u8]> {
    now.as_ref()?.cover.as_deref().map(Vec::as_slice)
}

fn image_format(bytes: &[u8]) -> ImageFormat {
    match bytes {
        [0xFF, 0xD8, ..] => ImageFormat::Jpeg,
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => ImageFormat::Webp,
        [b'G', b'I', b'F', ..] => ImageFormat::Gif,
        [b'B', b'M', ..] => ImageFormat::Bmp,
        _ => ImageFormat::Png,
    }
}

/// GPUI has no blur filter, so the popup background is a tiny blurred copy of the
/// cover that the renderer stretches.
fn blurred_backdrop(bytes: &[u8]) -> Option<Arc<Image>> {
    let blurred: DynamicImage = image::load_from_memory(bytes)
        .ok()?
        .thumbnail(BACKDROP_SIZE, BACKDROP_SIZE)
        .fast_blur(BACKDROP_BLUR);
    let mut png = Vec::new();
    blurred
        .write_to(&mut std::io::Cursor::new(&mut png), CodecFormat::Png)
        .ok()?;
    Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
}
