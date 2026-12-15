use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt, AnyElement, App, AppContext, Bounds, Context, Entity, FocusHandle,
    FontWeight, Image, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, ObjectFit, ParentElement, Pixels, Point, Render, ScrollEvent,
    StatefulInteractiveElement, Styled, StyledImage, Subscription, Task, Window,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, div,
    ease_out_quint, img, linear_color_stop, linear_gradient, point, px, rgba, size,
};

use crate::media::NowPlaying;
use crate::player::Player;
use crate::theme::{self, color};

pub const WIDTH: f32 = 340.0;
pub const HEIGHT: f32 = 318.0;
const PADDING: f32 = 18.0;
const BAR_WIDTH: f32 = WIDTH - PADDING * 2.0;
const VOLUME_ICON_SPACE: f32 = 30.0;
const VOLUME_LABEL_SPACE: f32 = 44.0;
const VOLUME_BAR_WIDTH: f32 = BAR_WIDTH - VOLUME_ICON_SPACE - VOLUME_LABEL_SPACE;
const TICK: Duration = Duration::from_millis(500);
const SCROLL_LINE: f32 = 20.0;

pub struct PlayerPopup {
    player: Entity<Player>,
    focus: FocusHandle,
    closed_at: Rc<Cell<Option<Instant>>>,
    _subscriptions: Vec<Subscription>,
}

/// Opens the popup with its top-left corner at `origin` (screen pixels).
pub fn open(
    player: Entity<Player>,
    origin: Point<Pixels>,
    closed_at: Rc<Cell<Option<Instant>>>,
    cx: &mut App,
) -> Task<anyhow::Result<WindowHandle<PlayerPopup>>> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin,
            size: size(px(WIDTH), px(HEIGHT)),
        })),
        titlebar: None,
        focus: true,
        show: true,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        ..Default::default()
    };
    cx.open_window(options, move |window, cx| {
        cx.new(|cx| PlayerPopup::new(player, closed_at, window, cx))
    })
}

impl PlayerPopup {
    fn new(
        player: Entity<Player>,
        closed_at: Rc<Cell<Option<Instant>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::log("popup opened");
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        window.activate_window();

        let subscriptions = vec![
            cx.observe(&player, |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, |popup, window, _| {
                if !window.is_window_active() {
                    crate::log("popup lost activation, closing");
                    popup.close(window);
                }
            }),
        ];

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let still_open = this.update(cx, |popup, cx| {
                    if popup.player.read(cx).is_playing() {
                        cx.notify();
                    }
                });
                if still_open.is_err() {
                    break;
                }
            }
        })
        .detach();

        Self {
            player,
            focus,
            closed_at,
            _subscriptions: subscriptions,
        }
    }

    fn close(&self, window: &mut Window) {
        self.closed_at.set(Some(Instant::now()));
        window.remove_window();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let player = self.player.clone();
        match event.keystroke.key.as_str() {
            "escape" => {
                crate::log("popup closed by escape");
                self.close(window);
            }
            "space" => player.update(cx, |player, cx| player.toggle(cx)),
            "left" => player.update(cx, |player, _| player.previous()),
            "right" => player.update(cx, |player, _| player.next()),
            "up" => player.update(cx, |player, cx| player.nudge_volume(1.0, cx)),
            "down" => player.update(cx, |player, cx| player.nudge_volume(-1.0, cx)),
            _ => {}
        }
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

impl Render for PlayerPopup {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let player = self.player.read(cx);
        let now = player.now().cloned();
        let progress = player.progress();
        let volume = player.volume();
        let cover = player.cover();
        let backdrop = player.backdrop();
        let card = match now {
            Some(now) => {
                let playing = now.playing;
                let mut content = vec![header(cover, &now).into_any_element()];
                if let Some((position, duration)) = progress {
                    content.push(progress_section(position, duration, cx).into_any_element());
                }
                content.push(controls(playing, cx).into_any_element());
                if let Some(level) = volume {
                    content.push(volume_row(level, cx).into_any_element());
                }
                card(backdrop, content)
            }
            None => card(
                None,
                vec![
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(color(theme::MUTED))
                        .child("Ничего не играет")
                        .into_any_element(),
                ],
            ),
        };

        div()
            .id("popup")
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_scroll(cx.listener(|popup, event, _, cx| popup.on_scroll(event, cx)))
            .child(card.with_animation(
                "enter",
                Animation::new(theme::ENTER).with_easing(ease_out_quint()),
                |card, delta| card.opacity(delta).mt(px(8.0 * (1.0 - delta))),
            ))
    }
}

fn card(backdrop: Option<Arc<Image>>, content: Vec<AnyElement>) -> gpui::Div {
    let layers = div()
        .absolute()
        .inset_0()
        .children(backdrop.map(|image| {
            img(image)
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Cover)
        }))
        .child(div().absolute().inset_0().bg(rgba(0x0000008c)))
        .child(div().absolute().inset_0().bg(linear_gradient(
            180.0,
            linear_color_stop(rgba(0x0000000d), 0.0),
            linear_color_stop(rgba(0x00000073), 1.0),
        )));

    div()
        .relative()
        .size_full()
        .rounded(px(18.0))
        .overflow_hidden()
        .bg(color(theme::GLASS_STRONG))
        .border_1()
        .border_color(color(theme::RIM))
        .child(layers)
        .child(
            div()
                .relative()
                .size_full()
                .p(px(PADDING))
                .flex()
                .flex_col()
                .gap(px(14.0))
                .children(content),
        )
}

fn header(cover: Option<Arc<Image>>, now: &NowPlaying) -> impl IntoElement {
    let cover = div()
        .size(px(84.0))
        .flex_none()
        .rounded(px(12.0))
        .overflow_hidden()
        .bg(color(theme::STRONG))
        .children(cover.map(|cover| {
            img(cover)
                .size(px(84.0))
                .rounded(px(12.0))
                .object_fit(ObjectFit::Cover)
        }));

    let line = |text: String, size: f32, tint: u32| {
        div()
            .w_full()
            .truncate()
            .text_size(px(size))
            .text_color(color(tint))
            .child(text)
    };

    div().flex().gap(px(14.0)).items_center().child(cover).child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(3.0))
            .child(line(now.app_name.clone(), 11.0, theme::FAINT))
            .child(
                line(now.title.clone(), 16.0, theme::TEXT).font_weight(FontWeight::SEMIBOLD),
            )
            .child(line(now.artist.clone(), 13.0, theme::MUTED))
            .children((!now.album.is_empty()).then(|| line(now.album.clone(), 12.0, theme::FAINT))),
    )
}

fn progress_section(
    position: Duration,
    duration: Duration,
    cx: &mut Context<PlayerPopup>,
) -> impl IntoElement {
    let fraction = if duration.is_zero() {
        0.0
    } else {
        position.as_secs_f32() / duration.as_secs_f32()
    };
    let remaining = duration.saturating_sub(position);

    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(slider(
            "progress",
            fraction,
            BAR_WIDTH,
            cx.listener(|popup, event: &MouseDownEvent, _, cx| {
                let fraction = (f32::from(event.position.x) - PADDING) / BAR_WIDTH;
                popup
                    .player
                    .update(cx, |player, cx| player.seek_to_fraction(fraction, cx));
            }),
        ))
        .child(
            div()
                .flex()
                .justify_between()
                .text_size(px(11.0))
                .text_color(color(theme::FAINT))
                .child(format_time(position))
                .child(format!("-{}", format_time(remaining))),
        )
}

fn controls(playing: bool, cx: &mut Context<PlayerPopup>) -> impl IntoElement {
    let button = |id: &'static str, icon: &'static str, diameter: f32, primary: bool| {
        div()
            .id(id)
            .size(px(diameter))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .font_family(theme::ICON_FONT)
            .text_size(px(diameter * 0.4))
            .when_primary(primary)
            .cursor_pointer()
            .child(icon)
    };

    div()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(22.0))
        .child(
            button("previous", theme::ICON_PREVIOUS, 40.0, false).on_click(cx.listener(
                |popup, _, _, cx| popup.player.update(cx, |player, _| player.previous()),
            )),
        )
        .child(
            button(
                "toggle",
                if playing { theme::ICON_PAUSE } else { theme::ICON_PLAY },
                56.0,
                true,
            )
            .on_click(cx.listener(|popup, _, _, cx| {
                popup.player.update(cx, |player, cx| player.toggle(cx))
            })),
        )
        .child(
            button("next", theme::ICON_NEXT, 40.0, false).on_click(cx.listener(
                |popup, _, _, cx| popup.player.update(cx, |player, _| player.next()),
            )),
        )
}

trait PrimaryButton {
    fn when_primary(self, primary: bool) -> Self;
}

impl PrimaryButton for gpui::Stateful<gpui::Div> {
    fn when_primary(self, primary: bool) -> Self {
        if primary {
            self.bg(color(theme::SELECTED))
                .text_color(color(theme::ON_SELECTED))
                .hover(|style| style.bg(color(theme::TEXT)))
        } else {
            self.text_color(color(theme::TEXT))
                .hover(|style| style.bg(color(theme::STRONG)))
        }
    }
}

fn volume_row(level: f32, cx: &mut Context<PlayerPopup>) -> impl IntoElement {
    let icon = if level <= 0.0 {
        theme::ICON_MUTE
    } else {
        theme::ICON_VOLUME
    };
    let bar_left = PADDING + VOLUME_ICON_SPACE;

    div()
        .flex()
        .items_center()
        .child(
            div()
                .w(px(VOLUME_ICON_SPACE))
                .font_family(theme::ICON_FONT)
                .text_size(px(14.0))
                .text_color(color(theme::MUTED))
                .child(icon),
        )
        .child(slider(
            "volume",
            level,
            VOLUME_BAR_WIDTH,
            cx.listener(move |popup, event: &MouseDownEvent, _, cx| {
                let level = (f32::from(event.position.x) - bar_left) / VOLUME_BAR_WIDTH;
                popup
                    .player
                    .update(cx, |player, cx| player.set_volume(level, cx));
            }),
        ))
        .child(
            div()
                .w(px(VOLUME_LABEL_SPACE))
                .text_right()
                .text_size(px(11.0))
                .text_color(color(theme::FAINT))
                .child(format!("{}%", (level * 100.0).round() as i32)),
        )
}

/// A thin bar with a generous hit area; clicks report window coordinates and the
/// caller converts them, because every bar sits at a fixed horizontal offset.
fn slider(
    id: &'static str,
    fraction: f32,
    width: f32,
    on_press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let fraction = fraction.clamp(0.0, 1.0);
    div()
        .id(id)
        .w(px(width))
        .h(px(14.0))
        .flex()
        .items_center()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, on_press)
        .child(
            div()
                .w_full()
                .h(px(4.0))
                .rounded_full()
                .bg(color(theme::TRACK))
                .child(
                    div()
                        .w(px(width * fraction))
                        .h_full()
                        .rounded_full()
                        .bg(color(theme::SELECTED)),
                ),
        )
}

fn format_time(duration: Duration) -> String {
    let seconds = duration.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Top-left corner for a popup that sits `gap` pixels above the taskbar.
pub fn origin_above(left: f32, taskbar_top: f32, gap: f32) -> Point<Pixels> {
    point(px(left), px(taskbar_top - HEIGHT - gap))
}
