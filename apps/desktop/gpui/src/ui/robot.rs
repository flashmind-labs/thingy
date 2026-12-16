//! Thingy's robot, the coral pager of `src/ui/avatar.tsx`: the body is a
//! fixed picture and the pixels on its green screen are drawn on it, so
//! each mood can move them. At rest it blinks every 4.2s and bobs every
//! third blink, each a short one-off from a slow timer, so an idle window
//! draws nothing in between.

use super::scale::px;
use super::scale::{cubic_bezier, keyframes};
use gpui_kit::{
    Animation, AnimationExt, Context, Div, Hsla, Image, ImageFormat, IntoElement, ParentElement,
    Render, Styled, Task, Window, div, img, prelude::*, rgb,
};
use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};
use strum::EnumIter;

/// What the robot is doing (`Mood` in `avatar/avatar-state.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, EnumIter)]
pub enum Mood {
    #[default]
    Idle,
    Listening,
    Working,
    Speaking,
}

/// The robot without the pixels on its screen, on its 64 unit grid.
const BODY: &str = r##"<svg width="64" height="64" viewBox="0 0 64 64" xmlns="http://www.w3.org/2000/svg">
<rect x="31" y="6" width="3" height="10" rx="1.5" fill="#cf6152" transform="rotate(14 32 16)"/>
<circle cx="35" cy="6" r="4" fill="#ee7d6d"/>
<rect x="25" y="13" width="14" height="6" rx="3" fill="#cf6152"/>
<rect x="4" y="29" width="7" height="15" rx="3" fill="#cf6152"/>
<rect x="53" y="29" width="7" height="15" rx="3" fill="#cf6152"/>
<rect x="8" y="16" width="48" height="42" rx="14" fill="#ee7d6d"/>
<rect x="8" y="16" width="48" height="10" rx="5" fill="#f6a092" opacity=".35"/>
<rect x="15" y="22" width="34" height="28" rx="7" fill="#4fbf8f"/>
<rect x="17" y="24" width="30" height="5" rx="2.5" fill="#fff" opacity=".12"/>
</svg>"##;

static BODY_IMAGE: LazyLock<Arc<Image>> = LazyLock::new(|| {
    Arc::new(Image::from_bytes(
        ImageFormat::Svg,
        BODY.as_bytes().to_vec(),
    ))
});

/// `--bot-pixel` and `--bot-light`.
const PIXEL: u32 = 0x173a2d;
const LIGHT: u32 = 0xf6a092;

/// `--bot-ease`, cubic-bezier(0.22, 1, 0.36, 1).
const BOT_EASE: [f32; 4] = [0.22, 1., 0.36, 1.];

/// How often the robot blinks at rest, and how long a blink and a bob take.
const BLINK_EVERY: Duration = Duration::from_millis(4200);
const BLINK: Duration = Duration::from_millis(220);
const BOB: Duration = Duration::from_millis(3200);

/// Thingy's face at rest, `size` pixels square (`.davatar`), not moving.
pub fn face(size: f32) -> impl IntoElement {
    figure(Mood::Idle, size, 0, 0.)
}

/// The robot in a mood, living: it blinks and bobs at rest, and its screen
/// moves while it listens, works or speaks.
pub struct Robot {
    mood: Mood,
    size: f32,
    /// The voice level its mouth shows while listening or speaking, 0 to 1.
    level: f32,
    /// How many blinks so far; each names its own animation.
    beat: usize,
    life: Option<Task<()>>,
}

impl Robot {
    pub fn new(mood: Mood, size: f32, cx: &mut Context<Self>) -> Self {
        let mut robot = Self {
            mood,
            size,
            level: 0.,
            beat: 0,
            life: None,
        };
        robot.live(cx);
        robot
    }

    pub fn mood(&self) -> Mood {
        self.mood
    }

    pub fn set_mood(&mut self, mood: Mood, cx: &mut Context<Self>) {
        if self.mood == mood {
            return;
        }

        self.mood = mood;
        self.live(cx);
        cx.notify();
    }

    pub fn set_level(&mut self, level: f32, cx: &mut Context<Self>) {
        self.level = level.clamp(0., 1.);
        cx.notify();
    }

    /// Runs the blink timer while idle, and stops it otherwise.
    fn live(&mut self, cx: &mut Context<Self>) {
        if self.mood != Mood::Idle {
            self.life = None;
            return;
        }

        self.life = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(BLINK_EVERY).await;
                let beat = this.update(cx, |robot, cx| {
                    robot.beat += 1;
                    cx.notify();
                });
                if beat.is_err() {
                    break;
                }
            }
        }));
    }
}

impl Render for Robot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        figure(self.mood, self.size, self.beat, self.level)
    }
}

/// `1 - |2p - 1|`: up to 1 halfway and back, the three keyframes of a
/// blink or a bob.
fn there_and_back(p: f32) -> f32 {
    1. - (2. * p - 1.).abs()
}

/// The robot drawn `size` pixels square. `beat` 0 is before any blink.
fn figure(mood: Mood, size: f32, beat: usize, level: f32) -> impl IntoElement {
    let k = size / 64.;
    let ease = || cubic_bezier(BOT_EASE);

    let body = div()
        .relative()
        .size_full()
        .child(img(BODY_IMAGE.clone()).size(px(size)).flex_none())
        .children(screen(mood, k, beat, level));
    let body = match mood {
        Mood::Idle if beat > 0 && beat.is_multiple_of(3) => body
            .with_animation(
                ("bob", beat),
                Animation::new(BOB).with_easing(ease()),
                |body, p| body.top(px(-3. * there_and_back(p))),
            )
            .into_any_element(),
        _ => body.into_any_element(),
    };

    div()
        .relative()
        .flex_none()
        .size(px(size))
        .when(mood == Mood::Listening, |d| d.children(pings(k)))
        .child(body)
}

/// A row of pixels centred on `cy`, `h` tall, scaled by `sy` about its
/// middle and moved `dx` along; `xs` are each pixel's left edge and width.
fn band(k: f32, cy: f32, h: f32, sy: f32, dx: f32, xs: &[(f32, f32)]) -> Div {
    let tall = h * sy;

    div()
        .absolute()
        .left(px(dx * k))
        .top(px((cy - tall / 2.) * k))
        .w(px(64. * k))
        .h(px(tall * k))
        .children(xs.iter().map(|&(x, w)| {
            div()
                .absolute()
                .left(px(x * k))
                .top_0()
                .w(px(w * k))
                .h_full()
                .bg(Into::<Hsla>::into(rgb(PIXEL)))
        }))
}

const EYES: [(f32, f32); 2] = [(22., 4.), (38., 4.)];

/// The pixels on the screen for `mood`.
fn screen(mood: Mood, k: f32, beat: usize, level: f32) -> Vec<gpui_kit::AnyElement> {
    let ease = || cubic_bezier(BOT_EASE);

    match mood {
        Mood::Idle => {
            let eyes = match beat {
                0 => band(k, 32., 6., 1., 0., &EYES).into_any_element(),
                _ => div()
                    .absolute()
                    .inset_0()
                    .with_animation(
                        ("blink", beat),
                        Animation::new(BLINK).with_easing(ease()),
                        move |d, p| {
                            d.child(band(k, 32., 6., 1. - 0.9 * there_and_back(p), 0., &EYES))
                        },
                    )
                    .into_any_element(),
            };
            let smile = [
                band(k, 40., 2., 1., 0., &[(26., 2.)]),
                band(k, 42., 2., 1., 0., &[(28., 8.)]),
                band(k, 40., 2., 1., 0., &[(36., 2.)]),
            ];

            std::iter::once(eyes)
                .chain(smile.map(IntoElement::into_any_element))
                .collect()
        }
        Mood::Listening | Mood::Speaking => {
            // `av-blink`: shut for a moment near the end of every 4s.
            let blink = div()
                .absolute()
                .inset_0()
                .with_animation(
                    "blink",
                    Animation::new(Duration::from_secs(4)).repeat(),
                    move |d, t| {
                        let sy = keyframes(
                            &[(0., 1.), (0.92, 1.), (0.95, 0.1), (1., 1.)],
                            t,
                            &cubic_bezier(BOT_EASE),
                        );
                        d.child(band(k, 29.5, 5., sy, 0., &EYES))
                    },
                )
                .into_any_element();
            // The mouth is a meter of the voice level; each bar has its own reach.
            let meter = [
                (23., 0.55),
                (27., 0.85),
                (31., 0.75),
                (35., 0.95),
                (39., 0.6),
            ]
            .map(|(x, reach)| {
                band(k, 40., 10., 0.25 + level * reach, 0., &[(x, 2.4)]).into_any_element()
            });

            std::iter::once(blink).chain(meter).collect()
        }
        Mood::Working => {
            // `av-look`: the eyes glance left, then right, every 2.4s.
            let look = div()
                .absolute()
                .inset_0()
                .with_animation(
                    "look",
                    Animation::new(Duration::from_millis(2400)).repeat(),
                    move |d, t| {
                        let dx = keyframes(
                            &[
                                (0., 0.),
                                (0.2, 0.),
                                (0.35, -3.),
                                (0.55, -3.),
                                (0.7, 3.),
                                (0.9, 3.),
                                (1., 0.),
                            ],
                            t,
                            &cubic_bezier(BOT_EASE),
                        );
                        d.child(band(k, 30., 4., 1., dx, &EYES))
                    },
                )
                .into_any_element();
            // `av-dot`: three dots light up in turn, .2s apart.
            let dots = div()
                .absolute()
                .inset_0()
                .with_animation(
                    "dots",
                    Animation::new(Duration::from_millis(1200)).repeat(),
                    move |d, t| {
                        d.children([26., 31., 36.].into_iter().enumerate().map(|(i, x)| {
                            let phase = (t - i as f32 / 6.).rem_euclid(1.);
                            let lit = keyframes(
                                &[(0., 0.25), (0.4, 1.), (1., 0.25)],
                                phase,
                                &cubic_bezier(BOT_EASE),
                            );
                            band(k, 40.5, 3., 1., 0., &[(x, 3.)]).opacity(lit)
                        }))
                    },
                )
                .into_any_element();

            vec![look, dots]
        }
    }
}

/// Two rings that spread from the antenna's tip while listening
/// (`av-ping`), the second half a turn behind.
fn pings(k: f32) -> [gpui_kit::AnyElement; 2] {
    [0., 0.5].map(|lag| {
        div()
            .absolute()
            .inset_0()
            .with_animation(
                ("ping", (lag * 2.) as usize),
                Animation::new(Duration::from_millis(1400)).repeat(),
                move |d, t| {
                    let p = cubic_bezier(BOT_EASE)((t - lag).rem_euclid(1.));
                    let scale = 0.6 + 2. * p;
                    let r = 4. * scale;
                    d.child(
                        div()
                            .absolute()
                            .left(px((35. - r) * k))
                            .top(px((6. - r) * k))
                            .size(px(2. * r * k))
                            .rounded_full()
                            .border(px(1.5 * scale * k))
                            .border_color(Into::<Hsla>::into(rgb(LIGHT)))
                            .opacity(0.8 * (1. - p)),
                    )
                },
            )
            .into_any_element()
    })
}
