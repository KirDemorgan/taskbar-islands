#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod media;
mod taskbar;

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    App, AppContext, Bounds, Context, Image, ImageFormat, InteractiveElement, IntoElement,
    MouseButton, ObjectFit, ParentElement, Render, StatefulInteractiveElement, Styled,
    StyledImage, TaskExt, Window, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions, div, img, point, px, rgba, size,
};
use media::{Command, Media, NowPlaying};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::io::Write;
use windows::Win32::Foundation::HWND;

const ISLAND_WIDTH: f32 = 380.0;
const ISLAND_HEIGHT: f32 = 40.0;
const ISLAND_LEFT_MARGIN: f32 = 16.0;
const LABEL_MAX_CHARS: usize = 48;
const UI_REFRESH: Duration = Duration::from_millis(250);

struct Island {
    media: Media,
    now: Option<NowPlaying>,
    cover: Option<Arc<Image>>,
}

impl Island {
    fn new(cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(UI_REFRESH).await;
                if this.update(cx, |island, cx| island.refresh(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        Self {
            media: Media::start(),
            now: None,
            cover: None,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let next = self.media.snapshot();
        if next == self.now {
            return;
        }

        let cover_changed = match (&self.now, &next) {
            (Some(old), Some(new)) => match (&old.cover, &new.cover) {
                (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
                (None, None) => false,
                _ => true,
            },
            _ => true,
        };
        if cover_changed {
            self.cover = next
                .as_ref()
                .and_then(|now| now.cover.as_ref())
                .map(|bytes| Arc::new(Image::from_bytes(image_format(bytes), bytes.to_vec())));
        }

        if let Some(now) = &next {
            log(&format!(
                "now playing: app={} label={:?} playing={} cover={}B",
                now.app,
                now.label(),
                now.playing,
                now.cover.as_ref().map_or(0, |c| c.len())
            ));
        } else {
            log("now playing: nothing");
        }
        self.now = next;
        cx.notify();
    }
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

fn shorten(label: String) -> String {
    if label.chars().count() <= LABEL_MAX_CHARS {
        return label;
    }
    let mut short: String = label.chars().take(LABEL_MAX_CHARS - 1).collect();
    short.push('…');
    short
}

impl Render for Island {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().size_full().flex().items_center();
        let Some(now) = self.now.clone().filter(|now| !now.label().is_empty()) else {
            return root;
        };

        let text_color = if now.playing {
            rgba(0xf5f5f7ff)
        } else {
            rgba(0xffffff9e)
        };

        let cover = div()
            .size(px(22.0))
            .rounded(px(6.0))
            .overflow_hidden()
            .bg(rgba(0xffffff1a))
            .flex()
            .items_center()
            .justify_center()
            .children(self.cover.clone().map(|cover| {
                img(cover)
                    .size(px(22.0))
                    .rounded(px(6.0))
                    .object_fit(ObjectFit::Cover)
            }))
            .when_paused(!now.playing);

        root.child(
            div()
                .id("island")
                .h(px(36.0))
                .px(px(14.0))
                .rounded_full()
                .bg(rgba(0x12121a29))
                .border_1()
                .border_color(rgba(0xa6c8ff4d))
                .hover(|style| style.bg(rgba(0x12121a66)).border_color(rgba(0xa6c8ffb3)))
                .flex()
                .items_center()
                .gap(px(9.0))
                .child(cover)
                .child(
                    div()
                        .max_w(px(300.0))
                        .truncate()
                        .text_size(px(13.0))
                        .text_color(text_color)
                        .child(shorten(now.label())),
                )
                .on_click(cx.listener(|island, _, _, _| {
                    island.media.send(Command::TogglePlayPause);
                }))
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(|island, _, _, _| island.media.send(Command::TogglePlayPause)),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|island, _, _, _| island.media.send(Command::Next)),
                ),
        )
    }
}

trait PausedOverlay {
    fn when_paused(self, paused: bool) -> Self;
}

impl PausedOverlay for gpui::Div {
    fn when_paused(self, paused: bool) -> Self {
        if !paused {
            return self;
        }
        self.relative().child(
            div()
                .absolute()
                .inset_0()
                .bg(rgba(0x00000099))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.0))
                .text_color(rgba(0xf5f5f7ff))
                .child("❚❚"),
        )
    }
}

fn log(message: &str) {
    let line = format!("{:?} {message}\n", std::time::SystemTime::now());
    eprint!("{line}");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("islands.log")
    {
        let _ = file.write_all(line.as_bytes());
    }
}

fn hwnd_of(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
        _ => None,
    }
}

fn main() {
    let _ = std::fs::remove_file("islands.log");
    let Some(taskbar) = taskbar::Taskbar::primary() else {
        log("Shell_TrayWnd not found");
        return;
    };
    log(&format!("taskbar {taskbar:?}"));

    gpui_platform::application().run(move |cx: &mut App| {
        let bounds = Bounds {
            origin: point(px(ISLAND_LEFT_MARGIN), px(taskbar.screen_top() as f32)),
            size: size(px(ISLAND_WIDTH), px(ISLAND_HEIGHT)),
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            focus: false,
            show: true,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };

        cx.open_window(options, move |window, cx| {
            window.on_next_frame(move |window, _| embed_into_taskbar(&taskbar, window));
            cx.new(Island::new)
        })
        .detach_and_log_err(cx);
    });
}

fn embed_into_taskbar(taskbar: &taskbar::Taskbar, window: &Window) {
    let Some(hwnd) = hwnd_of(window) else {
        log("no Win32 handle for GPUI window");
        return;
    };
    let scale = window.scale_factor();
    match taskbar.embed(hwnd, ISLAND_LEFT_MARGIN, ISLAND_WIDTH, ISLAND_HEIGHT, scale) {
        Ok(report) => log(&format!("embedded: {report}")),
        Err(error) => log(&format!("embed failed: {error}")),
    }
}
