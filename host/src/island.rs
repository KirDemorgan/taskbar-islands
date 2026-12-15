use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt, ElementId, ease_out_quint,
    Context, Entity, InteractiveElement, IntoElement, MouseButton, ObjectFit, ParentElement,
    Render, ScrollEvent, StatefulInteractiveElement, Styled, StyledImage, Window,
    svg,
    WindowHandle, div, img, px,
};

use crate::player::Player;
use crate::popup::{self, PlayerPopup};
use crate::theme::{self, color};

const LABEL_MAX_CHARS: usize = 48;
const POPUP_GAP: f32 = 10.0;
const SCROLL_LINE: f32 = 20.0;
/// A click on the island first deactivates an open popup, which closes it;
/// without this guard the same click would open it again.
const REOPEN_GUARD: Duration = Duration::from_millis(300);

pub struct Island {
    player: Entity<Player>,
    popup: Option<WindowHandle<PlayerPopup>>,
    popup_closed_at: Rc<Cell<Option<Instant>>>,
    left: f32,
    taskbar_top: f32,
}

impl Island {
    pub fn new(player: Entity<Player>, left: f32, taskbar_top: f32, cx: &mut Context<Self>) -> Self {
        cx.observe(&player, |_, _, cx| cx.notify()).detach();
        Self {
            player,
            popup: None,
            popup_closed_at: Rc::new(Cell::new(None)),
            left,
            taskbar_top,
        }
    }

    fn toggle_popup(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.popup.take() {
            if handle
                .update(cx, |popup, window, cx| popup.close(window, cx))
                .is_ok()
            {
                crate::log("popup closed from island");
                return;
            }
        }
        if self
            .popup_closed_at
            .get()
            .is_some_and(|closed| closed.elapsed() < REOPEN_GUARD)
        {
            crate::log("popup just closed, not reopening");
            return;
        }

        let origin = popup::origin_above(self.left, self.taskbar_top, POPUP_GAP);
        let opening = popup::open(
            self.player.clone(),
            origin,
            self.popup_closed_at.clone(),
            cx,
        );
        cx.spawn(async move |this, cx| match opening.await {
            Ok(handle) => {
                let _ = this.update(cx, |island, _| island.popup = Some(handle));
            }
            Err(error) => crate::log(&format!("popup failed to open: {error:#}")),
        })
        .detach();
    }

    fn on_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(SCROLL_LINE)).y / px(SCROLL_LINE);
        if delta != 0.0 {
            let steps = delta.signum();
            self.player
                .update(cx, |player, cx| player.nudge_volume(steps, cx));
        }
    }
}

impl Render for Island {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div().size_full().flex().items_center();
        let player = self.player.read(cx);
        let Some(now) = player.now() else {
            return root;
        };
        let playing = now.playing;
        let label = shorten(now.label());
        let track = now.track_key();

        let cover = div()
            .relative()
            .size(px(22.0))
            .rounded(px(6.0))
            .overflow_hidden()
            .bg(color(theme::STRONG))
            .children(player.cover().map(|cover| {
                img(cover)
                    .size(px(22.0))
                    .rounded(px(6.0))
                    .object_fit(ObjectFit::Cover)
            }))
            .children((!playing).then(|| {
                div()
                    .absolute()
                    .inset_0()
                    .bg(gpui::rgba(0x00000099))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(svg().path(theme::icon::PAUSE).size(px(10.0)).text_color(color(theme::TEXT)))
            }));

        root.child(
            div()
                .id("island")
                .h(px(36.0))
                .px(px(14.0))
                .rounded_full()
                .bg(color(theme::GLASS))
                .border_1()
                .border_color(color(theme::RIM))
                .hover(|style| {
                    style
                        .bg(color(theme::GLASS_HOVER))
                        .border_color(color(theme::RIM_HOVER))
                })
                .cursor_pointer()
                .flex()
                .items_center()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.0))
                        .child(cover)
                        .child(
                            div()
                                .max_w(px(300.0))
                                .truncate()
                                .text_size(px(13.0))
                                .text_color(color(if playing { theme::TEXT } else { theme::MUTED }))
                                .child(label),
                        )
                        .with_animation(
                            ElementId::named_usize("island-track", track),
                            Animation::new(theme::TRACK_CHANGE).with_easing(ease_out_quint()),
                            |content, delta| content.opacity(delta).mt(px(4.0 * (1.0 - delta))),
                        ),
                )
                .on_click(cx.listener(|island, _, _, cx| island.toggle_popup(cx)))
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(|island, _, _, cx| {
                        island.player.update(cx, |player, cx| player.toggle(cx))
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|island, _, _, cx| {
                        island.player.update(cx, |player, _| player.next())
                    }),
                )
                .on_scroll(cx.listener(|island, event, _, cx| island.on_scroll(event, cx))),
        )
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
