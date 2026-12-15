use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Context, Hsla, Image, ImageFormat, Rgba};

use crate::media::{Command, Media, NowPlaying};

const REFRESH: Duration = Duration::from_millis(250);
/// How long a value set from the UI wins over what SMTC reports, so sliders do
/// not jump back while the player catches up.
const OPTIMISTIC_HOLD: Duration = Duration::from_millis(1500);
pub const VOLUME_STEP: f32 = 0.05;

pub struct Player {
    media: Media,
    now: Option<NowPlaying>,
    cover: Option<Arc<Image>>,
    tint: Option<Hsla>,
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
            tint: None,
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

    /// A dark colour taken from the cover, for the parts of the UI around it.
    pub fn tint(&self) -> Option<Hsla> {
        self.tint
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

    pub fn toggle_shuffle(&mut self, cx: &mut Context<Self>) {
        let Some(active) = self.now.as_mut().and_then(|now| now.shuffle.as_mut()) else {
            return;
        };
        *active = !*active;
        self.media.send(Command::SetShuffle(*active));
        cx.notify();
    }

    pub fn cycle_repeat(&mut self, cx: &mut Context<Self>) {
        let Some(mode) = self.now.as_mut().and_then(|now| now.repeat.as_mut()) else {
            return;
        };
        *mode = mode.next();
        self.media.send(Command::SetRepeat(*mode));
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
            self.tint = bytes.and_then(cover_tint);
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


const TINT_LIGHTNESS: f32 = 0.11;
const TINT_SATURATION: f32 = 0.35;

/// The average colour of the cover, darkened enough to keep white text readable on it.
fn cover_tint(bytes: &[u8]) -> Option<Hsla> {
    let average = image::load_from_memory(bytes).ok()?.thumbnail_exact(1, 1).to_rgb8();
    let [r, g, b] = average.get_pixel(0, 0).0;
    let color = Hsla::from(Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: 1.0,
    });
    Some(Hsla {
        s: color.s.min(TINT_SATURATION),
        l: TINT_LIGHTNESS,
        ..color
    })
}
