use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, Bounds, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement,
    Pixels, Point, Styled, Window, canvas, div, px, relative,
};

use crate::theme::{self, color};

const HIT_HEIGHT: f32 = 16.0;
const TRACK_HEIGHT: f32 = 4.0;
const TRACK_HEIGHT_ACTIVE: f32 = 6.0;
const KNOB: f32 = 12.0;

/// Remembers where a slider was laid out last frame, so pointer positions can
/// be turned into a fraction no matter where the slider sits in the layout.
#[derive(Clone, Default)]
pub struct SliderTrack {
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl SliderTrack {
    pub fn fraction_at(&self, position: Point<Pixels>) -> Option<f32> {
        let bounds = self.bounds.get()?;
        let width = f32::from(bounds.size.width);
        if width <= 0.0 {
            return None;
        }
        Some((f32::from(position.x - bounds.left()) / width).clamp(0.0, 1.0))
    }
}

pub fn slider(
    id: &'static str,
    fraction: f32,
    track: &SliderTrack,
    active: bool,
    on_press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let fraction = fraction.clamp(0.0, 1.0);
    let bounds = track.bounds.clone();
    let track_height = if active { TRACK_HEIGHT_ACTIVE } else { TRACK_HEIGHT };

    div()
        .id(id)
        .group(id)
        .relative()
        .w_full()
        .h(px(HIT_HEIGHT))
        .flex()
        .items_center()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, on_press)
        .child(
            canvas(move |layout, _, _| bounds.set(Some(layout)), |_, _, _, _| {})
                .absolute()
                .size_full(),
        )
        .child(
            div()
                .w_full()
                .h(px(track_height))
                .group_hover(id, |style| style.h(px(TRACK_HEIGHT_ACTIVE)))
                .rounded_full()
                .bg(color(theme::TRACK))
                .child(
                    div()
                        .w(relative(fraction))
                        .h_full()
                        .rounded_full()
                        .bg(color(theme::SELECTED)),
                ),
        )
        .child(
            div()
                .absolute()
                .top(px((HIT_HEIGHT - KNOB) / 2.0))
                .left(relative(fraction))
                .ml(px(-KNOB / 2.0))
                .size(px(KNOB))
                .rounded_full()
                .bg(color(theme::TEXT))
                .opacity(if active { 1.0 } else { 0.0 })
                .group_hover(id, |style| style.opacity(1.0)),
        )
}
