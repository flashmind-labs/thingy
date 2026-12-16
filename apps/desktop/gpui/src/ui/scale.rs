//! The measures every view shares: the type scale, the spacing steps, the
//! shadows and the focus ring of `dist/skins.css`, and the CSS easing curves
//! the motion runs on.

use crate::theme::Tokens;
use gpui_kit::{BoxShadow, Hsla, Pixels, rgb};
use std::sync::atomic::{AtomicU16, Ordering};
use strum::EnumIter;

/// The page zoom (⌘= ⌘- ⌘0) in percent, as CSS `zoom` scales a web page:
/// every size drawn through `px` follows it. One level for the app, as the
/// Tauri app has; set it with `set_zoom` and draw every window again.
static ZOOM: AtomicU16 = AtomicU16::new(100);

/// `pixels` CSS pixels at the page zoom.
pub fn px(pixels: f32) -> Pixels {
    gpui_kit::px(pixels * zoom())
}

/// The page zoom as a factor, 1.0 at 100%.
pub fn zoom() -> f32 {
    f32::from(ZOOM.load(Ordering::Relaxed)) / 100.
}

pub fn set_zoom(percent: u16) {
    ZOOM.store(percent, Ordering::Relaxed);
}

/// The sizes the CSS sets text in, each with the line height it uses there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, EnumIter)]
pub enum Text {
    /// Tags and the sidebar's key caps (`.dtag`, `.cc-si kbd`).
    Tag,
    /// Key caps and menu headings (`kbd`, `.cc-menu .lbl`).
    Caption,
    /// Hints under the prompt (`.dhints`).
    Hint,
    /// A field's label and notes (`.dfield`).
    Note,
    /// Buttons, menu items and tooltips (`.dbtn`, `.cc-menu`, `.tip`).
    Control,
    /// Sheet text and steps (`.am-msg`, `.dstep`).
    Small,
    /// Reply text and rows (`.dbody`, `.cc-si`).
    Body,
    /// A sheet's title (`.am-head b`).
    Title,
    /// The bar's prompt (`.dinput`).
    Prompt,
    /// The welcome screen's heading (`.dwin h4`).
    Display,
}

impl Text {
    pub fn size(self) -> Pixels {
        px(match self {
            Self::Tag => 10.5,
            Self::Caption => 11.,
            Self::Hint => 11.5,
            Self::Note => 12.,
            Self::Control => 12.5,
            Self::Small => 13.,
            Self::Body => 14.,
            Self::Title => 15.,
            Self::Prompt => 19.,
            Self::Display => 22.,
        })
    }

    pub fn line(self) -> Pixels {
        px(match self {
            Self::Tag => 15.,
            Self::Caption => 16.,
            Self::Hint => 16.,
            Self::Note => 16.,
            Self::Control => 17.,
            Self::Small => 19.,
            Self::Body => 21.,
            Self::Title => 20.,
            Self::Prompt => 26.,
            Self::Display => 28.,
        })
    }
}

/// The gaps and paddings the CSS uses most, smallest first.
pub const SPACE: [f32; 10] = [2., 4., 6., 8., 10., 12., 14., 16., 20., 24.];

/// `color-mix(in srgb, var(--shade) <amount>, transparent)`; every skin's
/// shade is black.
fn shade(amount: f32) -> Hsla {
    Into::<Hsla>::into(rgb(0x000000)).opacity(amount)
}

/// A CSS `box-shadow` layer. GPUI blurs by the Gaussian's deviation, which
/// is half of what CSS calls the blur radius.
fn layer(y: f32, blur: f32, color: Hsla) -> BoxShadow {
    BoxShadow::new(px(0.), px(y), color).blur_radius(px(blur / 2.))
}

/// A shadow `0 <y>px <blur>px` in the shade at `amount`, as menus, popovers
/// and the settings sheet set their own.
pub fn lift(y: f32, blur: f32, amount: f32) -> Vec<BoxShadow> {
    vec![layer(y, blur, shade(amount))]
}

/// `--shadow-card`, a resting card. Classic has none.
pub fn card_shadow(t: &Tokens) -> Vec<BoxShadow> {
    if !t.card_shadow {
        return Vec::new();
    }

    vec![layer(1., 2., shade(0.12)), layer(4., 14., shade(0.14))]
}

/// `--shadow-pop`, a sheet or popover above the page.
pub fn pop_shadow() -> Vec<BoxShadow> {
    vec![layer(2., 6., shade(0.16)), layer(16., 40., shade(0.32))]
}

/// `.cc-menu`'s shadow.
pub fn menu_shadow() -> Vec<BoxShadow> {
    lift(12., 32., 0.5)
}

/// `--halo`, the ring a focused field shows around itself: 3px of the
/// accent at 14%.
pub fn halo(t: &Tokens) -> BoxShadow {
    BoxShadow::new(px(0.), px(0.), t.accent.opacity(0.14)).spread_radius(px(3.))
}

/// CSS `cubic-bezier(x1, y1, x2, y2)` as an easing function.
pub fn cubic_bezier([x1, y1, x2, y2]: [f32; 4]) -> impl Fn(f32) -> f32 + Clone {
    // Each coordinate is a cubic in the curve's parameter s.
    let at = |a: f32, b: f32, s: f32| {
        let r = 1. - s;
        3. * r * r * s * a + 3. * r * s * s * b + s * s * s
    };
    let slope = |a: f32, b: f32, s: f32| {
        let r = 1. - s;
        3. * r * r * a + 6. * r * s * (b - a) + 3. * s * s * (1. - b)
    };

    move |t: f32| {
        let t = t.clamp(0., 1.);
        let mut s = t;

        for _ in 0..8 {
            let d = slope(x1, x2, s);
            if d.abs() < 1e-6 {
                break;
            }
            s = (s - (at(x1, x2, s) - t) / d).clamp(0., 1.);
        }

        // Newton can stall on flat stretches; halving always lands.
        if (at(x1, x2, s) - t).abs() > 1e-4 {
            let (mut lo, mut hi) = (0., 1.);
            for _ in 0..30 {
                s = (lo + hi) / 2.;
                if at(x1, x2, s) < t {
                    lo = s;
                } else {
                    hi = s;
                }
            }
        }

        at(y1, y2, s)
    }
}

/// The value of a CSS `@keyframes` track at `t` (0 to 1 through one turn),
/// with `ease` run across each step as `animation-timing-function` does.
/// `stops` are `(offset, value)` pairs in order, from 0 to 1.
pub fn keyframes(stops: &[(f32, f32)], t: f32, ease: &impl Fn(f32) -> f32) -> f32 {
    let t = t.clamp(0., 1.);
    let Some(&(_, first)) = stops.first() else {
        return 0.;
    };

    for pair in stops.windows(2) {
        let [(from, a), (to, b)] = [pair[0], pair[1]];
        if t <= to {
            let span = to - from;
            let p = if span > 0. { (t - from) / span } else { 1. };
            return a + (b - a) * ease(p);
        }
    }

    stops.last().map_or(first, |&(_, last)| last)
}
