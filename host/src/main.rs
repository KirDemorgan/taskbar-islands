#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod apps;
mod assets;
mod audio;
mod island;
mod media;
mod player;
mod popup;
mod slider;
mod taskbar;
mod theme;

use std::io::Write;

use gpui::{
    App, AppContext, Bounds, TaskExt, Window, WindowBackgroundAppearance, WindowBounds,
    WindowKind, WindowOptions, point, px, size,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::HWND;

use island::Island;
use player::Player;

const ISLAND_WIDTH: f32 = 380.0;
const ISLAND_HEIGHT: f32 = 40.0;
const ISLAND_LEFT_MARGIN: f32 = 16.0;
const LOG_FILE: &str = "islands.log";

pub fn log(message: &str) {
    let line = format!("{:?} {message}\n", std::time::SystemTime::now());
    eprint!("{line}");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(LOG_FILE)
    {
        let _ = file.write_all(line.as_bytes());
    }
}

fn main() {
    let _ = std::fs::remove_file(LOG_FILE);
    let Some(taskbar) = taskbar::Taskbar::primary() else {
        log("Shell_TrayWnd not found");
        return;
    };
    log(&format!("taskbar {taskbar:?}"));

    gpui_platform::application()
        .with_assets(assets::Assets)
        .run(move |cx: &mut App| {
        let player = cx.new(Player::new);
        let taskbar_top = taskbar.screen_top() as f32;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(ISLAND_LEFT_MARGIN), px(taskbar_top)),
                size: size(px(ISLAND_WIDTH), px(ISLAND_HEIGHT)),
            })),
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
            cx.new(|cx| Island::new(player, ISLAND_LEFT_MARGIN, taskbar_top, cx))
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

fn hwnd_of(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
        _ => None,
    }
}
