use std::time::Duration;

use gpui::{Rgba, rgba};

pub const GLASS: u32 = 0x12121a29;
pub const GLASS_HOVER: u32 = 0x12121a66;
pub const GLASS_STRONG: u32 = 0x0f0f17e6;
pub const RIM: u32 = 0xa6c8ff4d;
pub const RIM_HOVER: u32 = 0xa6c8ffb3;
pub const STRONG: u32 = 0xffffff1a;
pub const TRACK: u32 = 0xffffff26;
pub const TEXT: u32 = 0xf5f5f7ff;
pub const MUTED: u32 = 0xffffff9e;
pub const FAINT: u32 = 0xffffff5c;
pub const SELECTED: u32 = 0xffffffe0;
pub const ON_SELECTED: u32 = 0x000000ff;

pub const ICON_FONT: &str = "Segoe Fluent Icons";
pub const ICON_PREVIOUS: &str = "\u{E892}";
pub const ICON_NEXT: &str = "\u{E893}";
pub const ICON_PLAY: &str = "\u{E768}";
pub const ICON_PAUSE: &str = "\u{E769}";
pub const ICON_VOLUME: &str = "\u{E767}";
pub const ICON_MUTE: &str = "\u{E74F}";

pub const ENTER: Duration = Duration::from_millis(200);

pub fn color(value: u32) -> Rgba {
    rgba(value)
}
