use std::time::Duration;

use gpui::{Rgba, rgba};

pub const GLASS: u32 = 0x12121a29;
pub const GLASS_HOVER: u32 = 0x12121a66;
pub const RIM: u32 = 0xa6c8ff4d;
pub const RIM_HOVER: u32 = 0xa6c8ffb3;
pub const STRONG: u32 = 0xffffff1a;
pub const TRACK: u32 = 0xffffff26;
pub const TEXT: u32 = 0xf5f5f7ff;
pub const MUTED: u32 = 0xffffff9e;
pub const FAINT: u32 = 0xffffff5c;
pub const SELECTED: u32 = 0xffffffe0;
pub const ON_SELECTED: u32 = 0x000000ff;

pub const SOFT: u32 = 0xffffffc8;
pub const PRESSED: u32 = 0xffffffb0;
pub const EDGE: u32 = 0xffffff14;
pub const PANEL_BASE: u32 = 0x101014ff;

pub mod icon {
    pub const PLAY: &str = "icons/play.svg";
    pub const PAUSE: &str = "icons/pause.svg";
    pub const PREVIOUS: &str = "icons/previous.svg";
    pub const NEXT: &str = "icons/next.svg";
    pub const SHUFFLE: &str = "icons/shuffle.svg";
    pub const REPEAT: &str = "icons/repeat.svg";
    pub const REPEAT_ONE: &str = "icons/repeat-one.svg";
    pub const VOLUME_MUTE: &str = "icons/volume-mute.svg";
    pub const VOLUME_LOW: &str = "icons/volume-low.svg";
    pub const VOLUME_HIGH: &str = "icons/volume-high.svg";
}

pub const ENTER: Duration = Duration::from_millis(200);
/// Leaving is quicker than appearing, as in the Linux bar.
pub const EXIT: Duration = Duration::from_millis(120);
pub const TRACK_CHANGE: Duration = Duration::from_millis(320);

pub fn color(value: u32) -> Rgba {
    rgba(value)
}
