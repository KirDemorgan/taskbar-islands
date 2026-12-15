use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    Animation, AnimationExt, AnyElement, App, AppContext, Bounds, BoxShadow, ElementId, Context, DispatchPhase, Div,
    Entity, FocusHandle, FontWeight, Hsla, Image, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement, Pixels,
    Point, Render, ScrollEvent, Stateful, StatefulInteractiveElement, Styled, StyledImage,
    Subscription, Task, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle,
    WindowKind, WindowOptions, canvas, div, ease_out_quint, img, quadratic, linear_color_stop,
    linear_gradient, point, px, size, svg,
};

use crate::media::{NowPlaying, Repeat};
use crate::player::Player;
use crate::slider::{SliderTrack, slider};
use crate::theme::{self, color};

pub const WIDTH: f32 = 340.0;
pub const HEIGHT: f32 = 482.0;
const COVER_SIZE: f32 = 176.0;
const PLAY_SIZE: f32 = 64.0;
const SKIP_SIZE: f32 = 52.0;
const GLOW_LIGHTNESS: f32 = 0.22;
const RADIUS: f32 = 24.0;
const PADDING: f32 = 22.0;
const TICK: Duration = Duration::from_millis(500);
const SCROLL_LINE: f32 = 20.0;

#[derive(Clone, Copy, PartialEq)]
enum Target {
    Progress,
    Volume,
}

#[derive(Clone, Copy)]
struct Drag {
    target: Target,
    fraction: f32,
}

pub struct PlayerPopup {
    player: Entity<Player>,
    focus: FocusHandle,
    closed_at: Rc<Cell<Option<Instant>>>,
    progress_track: SliderTrack,
    volume_track: SliderTrack,
    drag: Option<Drag>,
    closing_since: Option<Instant>,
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
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        window.activate_window();

        let subscriptions = vec![
            cx.observe(&player, |_, _, cx| cx.notify()),
            cx.observe_window_activation(window, |popup, window, cx| {
                if !window.is_window_active() {
                    popup.close(window, cx);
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
            progress_track: SliderTrack::default(),
            volume_track: SliderTrack::default(),
            drag: None,
            closing_since: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing_since.is_some() {
            return;
        }
        self.closing_since = Some(Instant::now());
        self.closed_at.set(Some(Instant::now()));
        cx.notify();
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor().timer(theme::EXIT).await;
            let _ = cx.update(|window, _| window.remove_window());
        })
        .detach();
    }

    /// The exit is driven from here rather than by a second animation element:
    /// swapping the wrapper would change the element ids below it and restart
    /// the track animation of the cover, which shows up as a jerk.
    fn leaving_progress(&self, window: &mut Window) -> f32 {
        let Some(since) = self.closing_since else {
            return 0.0;
        };
        let linear = (since.elapsed().as_secs_f32() / theme::EXIT.as_secs_f32()).min(1.0);
        if linear < 1.0 {
            window.request_animation_frame();
        }
        quadratic(linear)
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let player = self.player.clone();
        match event.keystroke.key.as_str() {
            "escape" => self.close(window, cx),
            "space" => player.update(cx, |player, cx| player.toggle(cx)),
            "left" => player.update(cx, |player, _| player.previous()),
            "right" => player.update(cx, |player, _| player.next()),
            "up" => player.update(cx, |player, cx| player.nudge_volume(1.0, cx)),
            "down" => player.update(cx, |player, cx| player.nudge_volume(-1.0, cx)),
            _ => {}
        }
    }

    fn track(&self, target: Target) -> &SliderTrack {
        match target {
            Target::Progress => &self.progress_track,
            Target::Volume => &self.volume_track,
        }
    }

    fn start_drag(&mut self, target: Target, position: Point<Pixels>, cx: &mut Context<Self>) {
        if target == Target::Volume && self.player.read(cx).volume().is_none() {
            return;
        }
        self.drag = Some(Drag {
            target,
            fraction: 0.0,
        });
        self.drag_to(position, cx);
    }

    fn drag_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = self.drag else {
            return;
        };
        let Some(fraction) = self.track(drag.target).fraction_at(position) else {
            return;
        };
        self.drag = Some(Drag { fraction, ..drag });
        if drag.target == Target::Volume {
            self.player
                .update(cx, |player, cx| player.set_volume(fraction, cx));
        }
        cx.notify();
    }

    /// Seeking is committed on release: players restart buffering on every
    /// seek, so sending one per mouse move would stutter.
    fn end_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        if drag.target == Target::Progress {
            self.player
                .update(cx, |player, cx| player.seek_to_fraction(drag.fraction, cx));
        }
        cx.notify();
    }

    fn dragged(&self, target: Target) -> Option<f32> {
        self.drag
            .filter(|drag| drag.target == target)
            .map(|drag| drag.fraction)
    }

    /// While a slider is held, pointer events are taken from the whole window,
    /// so the drag keeps going when the cursor leaves the slider.
    fn drag_listener(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        self.drag?;
        let popup = cx.entity();
        Some(
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let on_move = popup.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture {
                            on_move.update(cx, |popup, cx| popup.drag_to(event.position, cx));
                        }
                    });
                    let on_up = popup.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                            on_up.update(cx, |popup, cx| popup.end_drag(cx));
                        }
                    });
                },
            )
            .absolute()
            .size_full(),
        )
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let leaving = self.leaving_progress(window);
        let player = self.player.read(cx);
        let now = player.now().cloned();
        let progress = player.progress();
        let volume = player.volume();
        let cover = player.cover();
        let tint = player.tint().unwrap_or_else(|| color(theme::PANEL_BASE).into());

        let card = match now {
            Some(now) => {
                let mut body = Vec::new();
                if let Some((position, duration)) = progress {
                    body.push(self.progress_section(position, duration, cx).into_any_element());
                }
                body.push(controls(&now, cx).into_any_element());
                body.push(self.volume_row(volume, cx).into_any_element());
                let hero = hero(cover, &now).with_animation(
                    ElementId::named_usize("track", now.track_key()),
                    Animation::new(theme::TRACK_CHANGE).with_easing(ease_out_quint()),
                    |hero, delta| hero.opacity(delta).mt(px(6.0 * (1.0 - delta))),
                );
                card(tint, hero.into_any_element(), body)
            }
            None => card(
                tint,
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(color(theme::MUTED))
                    .child("Ничего не играет")
                    .into_any_element(),
                Vec::new(),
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
                move |card, delta| {
                    let shown = delta * (1.0 - leaving);
                    card.opacity(shown).mt(px(8.0 * (1.0 - shown)))
                },
            ))
            .children(self.drag_listener(cx))
    }
}

impl PlayerPopup {
    fn progress_section(
        &self,
        position: Duration,
        duration: Duration,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let reported = if duration.is_zero() {
            0.0
        } else {
            position.as_secs_f32() / duration.as_secs_f32()
        };
        let dragged = self.dragged(Target::Progress);
        let fraction = dragged.unwrap_or(reported);
        let shown = match dragged {
            Some(fraction) => duration.mul_f32(fraction),
            None => position,
        };
        let remaining = duration.saturating_sub(shown);

        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(slider(
                "progress",
                fraction,
                &self.progress_track,
                dragged.is_some(),
                cx.listener(|popup, event: &MouseDownEvent, _, cx| {
                    popup.start_drag(Target::Progress, event.position, cx)
                }),
            ))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(11.0))
                    .text_color(color(theme::FAINT))
                    .child(format_time(shown))
                    .child(format!("-{}", format_time(remaining))),
            )
    }

    /// Windows drops a player's audio session after a while on pause; the row
    /// then stays in place, dimmed, so the controls above it do not jump.
    fn volume_row(&self, level: Option<f32>, cx: &mut Context<Self>) -> impl IntoElement {
        let available = level.is_some();
        let dragged = self.dragged(Target::Volume);
        let level = dragged.or(level).unwrap_or(0.0);
        let low = if level <= 0.0 {
            theme::icon::VOLUME_MUTE
        } else {
            theme::icon::VOLUME_LOW
        };

        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(glyph(low, 16.0, theme::FAINT))
            .child(
                div().flex_1().child(slider(
                    "volume",
                    level,
                    &self.volume_track,
                    dragged.is_some(),
                    cx.listener(|popup, event: &MouseDownEvent, _, cx| {
                        popup.start_drag(Target::Volume, event.position, cx)
                    }),
                )),
            )
            .child(glyph(theme::icon::VOLUME_HIGH, 16.0, theme::FAINT))
            .opacity(if available { 1.0 } else { 0.35 })
    }
}

fn card(tint: Hsla, hero: AnyElement, body: Vec<AnyElement>) -> gpui::Div {
    let glow = linear_gradient(
        180.0,
        linear_color_stop(Hsla { l: GLOW_LIGHTNESS, ..tint }, 0.0),
        linear_color_stop(tint, 0.65),
    );

    div()
        .relative()
        .size_full()
        .rounded(px(RADIUS))
        .overflow_hidden()
        .bg(glow)
        .border_1()
        .border_color(color(theme::EDGE))
        .px(px(PADDING))
        .pt(px(18.0))
        .pb(px(PADDING))
        .flex()
        .flex_col()
        .gap(px(18.0))
        .child(hero)
        .children(body)
}

fn hero(cover: Option<Arc<Image>>, now: &NowPlaying) -> Div {
    let line = |text: String, size: f32, tint: u32| {
        div()
            .w_full()
            .truncate()
            .text_center()
            .text_size(px(size))
            .text_color(color(tint))
            .child(text)
    };
    let artwork = div()
        .size(px(COVER_SIZE))
        .rounded(px(18.0))
        .overflow_hidden()
        .bg(color(theme::STRONG))
        .shadow(vec![BoxShadow {
            color: Hsla::black().opacity(0.45),
            offset: point(px(0.0), px(12.0)),
            blur_radius: px(32.0),
            spread_radius: px(0.0),
            inset: false,
        }])
        .children(cover.map(|cover| {
            img(cover)
                .size(px(COVER_SIZE))
                .rounded(px(18.0))
                .object_fit(ObjectFit::Cover)
        }));

    div()
        .flex()
        .flex_col()
        .items_center()
        .child(
            line(now.app_name.to_uppercase(), 10.0, theme::FAINT)
                .font_weight(FontWeight::BOLD)
                .mb(px(14.0)),
        )
        .child(artwork)
        .child(
            line(now.title.clone(), 20.0, theme::TEXT)
                .font_weight(FontWeight::BOLD)
                .mt(px(18.0)),
        )
        .child(line(now.artist.clone(), 14.0, theme::SOFT).mt(px(2.0)))
}

/// Shuffle and repeat are left out when the player does not let other apps
/// change them, so the main buttons stay together instead of leaving holes.
fn controls(now: &NowPlaying, cx: &mut Context<PlayerPopup>) -> impl IntoElement {
    let shuffle = now.shuffle.map(|active| {
        toggle_button("shuffle", theme::icon::SHUFFLE, active).on_click(cx.listener(
            |popup, _, _, cx| popup.player.update(cx, |player, cx| player.toggle_shuffle(cx)),
        ))
    });
    let repeat = now.repeat.map(|mode| {
        let icon = match mode {
            Repeat::Track => theme::icon::REPEAT_ONE,
            _ => theme::icon::REPEAT,
        };
        toggle_button("repeat", icon, mode != Repeat::Off).on_click(cx.listener(
            |popup, _, _, cx| popup.player.update(cx, |player, cx| player.cycle_repeat(cx)),
        ))
    });

    let play = div()
        .id("toggle")
        .size(px(PLAY_SIZE))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(color(theme::SELECTED))
        .hover(|style| style.bg(color(theme::TEXT)))
        .active(|style| style.bg(color(theme::PRESSED)))
        .cursor_pointer()
        .child(glyph(
            if now.playing { theme::icon::PAUSE } else { theme::icon::PLAY },
            30.0,
            theme::ON_SELECTED,
        ))
        .on_click(cx.listener(|popup, _, _, cx| {
            popup.player.update(cx, |player, cx| player.toggle(cx))
        }));

    div()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(if shuffle.is_some() || repeat.is_some() { 10.0 } else { 26.0 }))
        .children(shuffle)
        .child(
            round_button("previous", theme::icon::PREVIOUS).on_click(cx.listener(
                |popup, _, _, cx| popup.player.update(cx, |player, _| player.previous()),
            )),
        )
        .child(play)
        .child(
            round_button("next", theme::icon::NEXT).on_click(cx.listener(
                |popup, _, _, cx| popup.player.update(cx, |player, _| player.next()),
            )),
        )
        .children(repeat)
}

fn round_button(id: &'static str, icon: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(SKIP_SIZE))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .hover(|style| style.bg(color(theme::STRONG)))
        .active(|style| style.bg(color(theme::TRACK)))
        .cursor_pointer()
        .child(glyph(icon, 30.0, theme::TEXT))
}

fn toggle_button(id: &'static str, icon: &'static str, active: bool) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .size(px(44.0))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .hover(|style| style.bg(color(theme::STRONG)))
        .cursor_pointer()
        .child(glyph(icon, 20.0, if active { theme::TEXT } else { theme::FAINT }))
        .children(active.then(|| {
            div()
                .absolute()
                .bottom(px(4.0))
                .size(px(4.0))
                .rounded_full()
                .bg(color(theme::TEXT))
        }))
}

fn glyph(icon: &'static str, size: f32, tint: u32) -> impl IntoElement {
    svg().path(icon).size(px(size)).flex_none().text_color(color(tint))
}

fn format_time(duration: Duration) -> String {
    let seconds = duration.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Top-left corner for a popup that sits `gap` pixels above the taskbar.
pub fn origin_above(left: f32, taskbar_top: f32, gap: f32) -> Point<Pixels> {
    point(px(left), px(taskbar_top - HEIGHT - gap))
}
