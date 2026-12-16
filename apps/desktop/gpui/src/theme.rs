//! The skins, as `dist/skins.css` defines them for the Tauri windows: every
//! color, corner, font and label style. `Skin` holds a skin's declared
//! values; `Tokens` resolves them, with the derived tokens `:root` computes
//! (`--dim`, `--deep`, `--border-hi`, `--hover`, the corner steps), into what
//! the views draw with. Keep both files in step until the Tauri app goes.

use crate::ui::px;
use gpui_kit::{App, Global, Hsla, Pixels, Rgba, SharedString, component::theme::Theme, rgb};
use strum::{EnumString, IntoStaticStr};

/// A skin's id, as `data-skin` names it and the Appearance page keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, EnumString, IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum SkinId {
    Flashmind,
    Linear,
    #[default]
    Classic,
    Quiet,
    Github,
    Zed,
    Tokyo,
    Mocha,
    Nord,
    Gruvbox,
    Rosepine,
    Geist,
    Mono,
    Paper,
    Solarized,
    Macos,
    Warm,
}

/// Everything shows, or only what a chat needs (`data-detail`). Simple is
/// what the app starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Detail {
    #[default]
    Simple,
    Full,
}

/// How section labels set their text (`--label-case`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelCase {
    AsWritten,
    Upper,
}

/// A skin's declared tokens. `None` takes the value `:root` derives.
struct Skin {
    ink: u32,
    surface: u32,
    elev: u32,
    border: u32,
    fg: u32,
    muted: u32,
    accent: u32,
    on_accent: u32,
    hot: u32,
    ok: u32,
    err: u32,
    warn: u32,
    link: u32,
    dim: Option<u32>,
    deep: Option<u32>,
    border_hi: Option<u32>,
    hover: Option<u32>,
    /// Font families in the order CSS tries them.
    body: &'static [&'static str],
    mono: &'static [&'static str],
    radius: f32,
    radius_sm: Option<f32>,
    radius_lg: Option<f32>,
    label_case: LabelCase,
    /// Letter spacing in em. GPUI has none yet, so it is kept for when it does.
    label_track: f32,
    label_size: f32,
    card_shadow: bool,
    light: bool,
}

const INTER: &[&str] = &[
    "Inter",
    "-apple-system",
    "BlinkMacSystemFont",
    "Helvetica Neue",
];
const PLEX_SANS: &[&str] = &["IBM Plex Sans", "-apple-system"];
const SYSTEM: &[&str] = &["-apple-system", "SF Pro Text", "Helvetica Neue"];
const MONO: &[&str] = &["IBM Plex Mono", "Menlo"];

/// `:root`, which is Linear's skin and what the others start from.
const LINEAR: Skin = Skin {
    ink: 0x0f1011,
    surface: 0x151617,
    elev: 0x1c1d1f,
    border: 0x222326,
    fg: 0xe3e4e6,
    muted: 0x8a8f98,
    accent: 0x5e6ad2,
    on_accent: 0xffffff,
    hot: 0xf2994a,
    ok: 0x4cb782,
    err: 0xeb5757,
    warn: 0xf2c94c,
    link: 0x8a9cf0,
    dim: None,
    deep: None,
    border_hi: None,
    hover: None,
    body: INTER,
    mono: MONO,
    radius: 8.,
    radius_sm: None,
    radius_lg: None,
    label_case: LabelCase::AsWritten,
    label_track: 0.,
    label_size: 12.,
    card_shadow: true,
    light: false,
};

impl SkinId {
    fn skin(self) -> Skin {
        use LabelCase::Upper;

        match self {
            Self::Linear => LINEAR,
            Self::Flashmind => Skin {
                ink: 0x080e14,
                surface: 0x0d161e,
                elev: 0x16242d,
                border: 0x26323b,
                fg: 0xf1f4f2,
                muted: 0x9baab1,
                dim: Some(0x60747d),
                accent: 0x82e7e0,
                on_accent: 0x080e14,
                hot: 0xf09b83,
                ok: 0x82e7a8,
                err: 0xf07878,
                warn: 0xe8c57a,
                link: 0x82e7e0,
                deep: Some(0x060b10),
                border_hi: Some(0x526873),
                ..LINEAR
            },
            Self::Classic => Skin {
                ink: 0x181818,
                surface: 0x1f1f1f,
                elev: 0x272727,
                border: 0x272727,
                border_hi: Some(0x333333),
                hover: Some(0x1f1f1f),
                fg: 0xececec,
                muted: 0x9b9b9b,
                dim: Some(0x858585),
                accent: 0x3b9b7a,
                on_accent: 0x04140e,
                hot: 0xf07a6a,
                ok: 0x6fcf97,
                err: 0xf07a6a,
                warn: 0xe9b949,
                link: 0x9dc3f0,
                deep: Some(0x131313),
                body: &[
                    "-apple-system",
                    "BlinkMacSystemFont",
                    "SF Pro Text",
                    "Segoe UI",
                    "Inter",
                    "Helvetica Neue",
                ],
                radius: 12.,
                radius_sm: Some(8.),
                radius_lg: Some(12.),
                label_case: Upper,
                label_track: 0.06,
                label_size: 12.,
                card_shadow: false,
                ..LINEAR
            },
            Self::Quiet => Skin {
                ink: 0x121614,
                surface: 0x161b18,
                elev: 0x1f2622,
                border: 0x232a26,
                fg: 0xdfe5e1,
                muted: 0x87928c,
                accent: 0x5fb98f,
                on_accent: 0x0b1410,
                hot: 0xe5826f,
                ok: 0x5fb98f,
                err: 0xd9786d,
                warn: 0xe3b450,
                link: 0xa9c4e8,
                body: SYSTEM,
                radius: 8.,
                label_case: Upper,
                label_track: 0.07,
                label_size: 10.5,
                ..LINEAR
            },
            Self::Github => Skin {
                ink: 0x0d1117,
                surface: 0x0d1117,
                elev: 0x161b22,
                border: 0x30363d,
                fg: 0xe6edf3,
                muted: 0x8d96a0,
                accent: 0x238636,
                on_accent: 0xffffff,
                hot: 0xdb6d28,
                ok: 0x3fb950,
                err: 0xf85149,
                warn: 0xd29922,
                link: 0x4493f8,
                deep: Some(0x010409),
                body: &[
                    "-apple-system",
                    "Segoe UI",
                    "Noto Sans",
                    "Helvetica",
                    "Arial",
                ],
                radius: 6.,
                label_size: 13.,
                ..LINEAR
            },
            Self::Zed => Skin {
                ink: 0x282c33,
                surface: 0x2f343e,
                elev: 0x3b414d,
                border: 0x3d424b,
                fg: 0xdce0e5,
                muted: 0xa9afbc,
                accent: 0x74ade8,
                on_accent: 0x1b1e23,
                hot: 0xd07277,
                ok: 0xa1c181,
                err: 0xd07277,
                warn: 0xdec184,
                link: 0x74ade8,
                body: PLEX_SANS,
                radius: 5.,
                label_case: Upper,
                label_track: 0.05,
                label_size: 10.5,
                ..LINEAR
            },
            Self::Tokyo => Skin {
                ink: 0x1a1b26,
                surface: 0x1f2335,
                elev: 0x292e42,
                border: 0x2a2f45,
                fg: 0xc0caf5,
                muted: 0x7f87ad,
                accent: 0x7aa2f7,
                on_accent: 0x16161e,
                hot: 0xff9e64,
                ok: 0x9ece6a,
                err: 0xf7768e,
                warn: 0xe0af68,
                link: 0x7dcfff,
                deep: Some(0x16161e),
                radius: 6.,
                ..LINEAR
            },
            Self::Mocha => Skin {
                ink: 0x1e1e2e,
                surface: 0x181825,
                elev: 0x313244,
                border: 0x2c2d3f,
                fg: 0xcdd6f4,
                muted: 0x9399b2,
                accent: 0xcba6f7,
                on_accent: 0x1e1e2e,
                hot: 0xfab387,
                ok: 0xa6e3a1,
                err: 0xf38ba8,
                warn: 0xf9e2af,
                link: 0x89b4fa,
                deep: Some(0x11111b),
                radius: 10.,
                ..LINEAR
            },
            Self::Nord => Skin {
                ink: 0x2e3440,
                surface: 0x3b4252,
                elev: 0x434c5e,
                border: 0x444c5c,
                fg: 0xeceff4,
                muted: 0xa3abbc,
                accent: 0x88c0d0,
                on_accent: 0x2e3440,
                hot: 0xd08770,
                ok: 0xa3be8c,
                err: 0xbf616a,
                warn: 0xebcb8b,
                link: 0x88c0d0,
                deep: Some(0x292e39),
                body: PLEX_SANS,
                radius: 4.,
                label_case: Upper,
                label_track: 0.06,
                label_size: 10.5,
                ..LINEAR
            },
            Self::Gruvbox => Skin {
                ink: 0x282828,
                surface: 0x32302f,
                elev: 0x3c3836,
                border: 0x45403d,
                fg: 0xebdbb2,
                muted: 0xa89984,
                accent: 0xfabd2f,
                on_accent: 0x282828,
                hot: 0xfe8019,
                ok: 0xb8bb26,
                err: 0xfb4934,
                warn: 0xfabd2f,
                link: 0x83a598,
                deep: Some(0x1d2021),
                body: PLEX_SANS,
                radius: 3.,
                label_case: Upper,
                label_track: 0.06,
                label_size: 10.5,
                ..LINEAR
            },
            Self::Rosepine => Skin {
                ink: 0x191724,
                surface: 0x1f1d2e,
                elev: 0x26233a,
                border: 0x2a2740,
                fg: 0xe0def4,
                muted: 0x908caa,
                accent: 0xebbcba,
                on_accent: 0x191724,
                hot: 0xf6c177,
                ok: 0x9ccfd8,
                err: 0xeb6f92,
                warn: 0xf6c177,
                link: 0x9ccfd8,
                ..LINEAR
            },
            Self::Geist => Skin {
                ink: 0x000000,
                surface: 0x0a0a0a,
                elev: 0x1a1a1a,
                border: 0x262626,
                fg: 0xededed,
                muted: 0x8f8f8f,
                accent: 0xededed,
                on_accent: 0x000000,
                hot: 0xff990a,
                ok: 0xededed,
                err: 0xff6166,
                warn: 0xffb224,
                link: 0xededed,
                deep: Some(0x000000),
                body: &["Geist", "Inter", "-apple-system"],
                mono: &["Geist Mono", "IBM Plex Mono", "Menlo"],
                radius: 6.,
                ..LINEAR
            },
            Self::Mono => Skin {
                ink: 0x000000,
                surface: 0x000000,
                elev: 0x2e2e2e,
                border: 0x7a7a7a,
                border_hi: Some(0xffffff),
                fg: 0xffffff,
                muted: 0xd0d0d0,
                dim: Some(0xa0a0a0),
                accent: 0xffffff,
                on_accent: 0x000000,
                hot: 0xffffff,
                ok: 0xffffff,
                err: 0xffffff,
                warn: 0xffffff,
                link: 0xffffff,
                deep: Some(0x000000),
                body: PLEX_SANS,
                radius: 2.,
                label_case: Upper,
                label_track: 0.07,
                label_size: 10.5,
                ..LINEAR
            },
            Self::Paper => Skin {
                ink: 0xfafaf9,
                surface: 0xffffff,
                elev: 0xf0f0ee,
                border: 0xe2e2de,
                fg: 0x1d1f21,
                muted: 0x6b6f74,
                accent: 0x1f5fbf,
                on_accent: 0xffffff,
                hot: 0xc9473a,
                ok: 0x2f8a4c,
                err: 0xc9473a,
                warn: 0xa66a00,
                link: 0x1f5fbf,
                deep: Some(0xffffff),
                body: PLEX_SANS,
                radius: 7.,
                label_case: Upper,
                label_track: 0.07,
                label_size: 10.5,
                light: true,
                ..LINEAR
            },
            Self::Solarized => Skin {
                ink: 0xfdf6e3,
                surface: 0xfffbef,
                elev: 0xeee8d5,
                border: 0xe2dac2,
                fg: 0x073642,
                muted: 0x657b83,
                accent: 0x268bd2,
                on_accent: 0xffffff,
                hot: 0xcb4b16,
                ok: 0x859900,
                err: 0xdc322f,
                warn: 0xb58900,
                link: 0x268bd2,
                deep: Some(0xfffbef),
                body: PLEX_SANS,
                radius: 4.,
                label_case: Upper,
                label_track: 0.07,
                label_size: 10.5,
                light: true,
                ..LINEAR
            },
            Self::Macos => Skin {
                ink: 0xffffff,
                surface: 0xffffff,
                elev: 0xececee,
                border: 0xe3e3e6,
                fg: 0x1d1d1f,
                muted: 0x86868b,
                accent: 0x007aff,
                on_accent: 0xffffff,
                hot: 0xff9500,
                ok: 0x28a745,
                err: 0xff3b30,
                warn: 0xb07800,
                link: 0x007aff,
                deep: Some(0xf6f6f7),
                body: SYSTEM,
                radius: 8.,
                label_size: 11.,
                light: true,
                ..LINEAR
            },
            Self::Warm => Skin {
                ink: 0xfbf9f6,
                surface: 0xfffdf9,
                elev: 0xf0ebe2,
                border: 0xe8e1d4,
                fg: 0x2b2824,
                muted: 0x857d72,
                accent: 0xd4524c,
                on_accent: 0xffffff,
                hot: 0xd4524c,
                ok: 0x4f8f46,
                err: 0xc9473a,
                warn: 0xa66a00,
                link: 0xb8433d,
                deep: Some(0xfffdf9),
                radius: 9.,
                light: true,
                ..LINEAR
            },
        }
    }
}

/// The resolved tokens of the skin in use, named as the CSS variables are.
/// The views ported so far read only some of them.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct Tokens {
    pub skin: SkinId,
    pub detail: Detail,
    pub ink: Hsla,
    pub surface: Hsla,
    pub elev: Hsla,
    pub border: Hsla,
    pub border_hi: Hsla,
    pub fg: Hsla,
    pub muted: Hsla,
    pub dim: Hsla,
    pub deep: Hsla,
    pub hover: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub hot: Hsla,
    pub ok: Hsla,
    pub err: Hsla,
    pub warn: Hsla,
    pub link: Hsla,
    pub radius: Pixels,
    pub radius_sm: Pixels,
    pub radius_lg: Pixels,
    pub label_case: LabelCase,
    pub label_track: f32,
    pub label_size: Pixels,
    pub card_shadow: bool,
    pub light: bool,
    /// The first of the skin's body fonts this computer has.
    pub body: SharedString,
    pub mono: SharedString,
    /// `--ease`, cubic-bezier(.2, .8, .2, 1).
    pub ease: [f32; 4],
    /// `--glide`, cubic-bezier(.22, 1, .36, 1), the simple layout's easing.
    pub glide: [f32; 4],
}

impl Global for Tokens {}

/// What CSS's `-apple-system` and `BlinkMacSystemFont` are in GPUI.
const SYSTEM_FONT: &str = ".SystemUIFont";

impl Tokens {
    /// Resolves `id`, picking the first font of each list that `installed`
    /// names, as a browser does.
    pub fn resolve(id: SkinId, detail: Detail, installed: &[String]) -> Self {
        let skin = id.skin();
        let c = |hex: u32| Into::<Hsla>::into(rgb(hex));
        let fg = rgb(skin.fg);

        Self {
            skin: id,
            detail,
            ink: c(skin.ink),
            surface: c(skin.surface),
            elev: c(skin.elev),
            border: c(skin.border),
            border_hi: skin
                .border_hi
                .map(c)
                .unwrap_or_else(|| mix(rgb(skin.border), 0.75, fg).into()),
            fg: fg.into(),
            muted: c(skin.muted),
            dim: skin
                .dim
                .map(c)
                .unwrap_or_else(|| mix(rgb(skin.muted), 0.62, rgb(skin.ink)).into()),
            deep: skin
                .deep
                .map(c)
                .unwrap_or_else(|| mix(rgb(skin.ink), 0.8, rgb(0x000000)).into()),
            hover: skin.hover.map(c).unwrap_or_else(|| alpha(fg, 0.06).into()),
            accent: c(skin.accent),
            on_accent: c(skin.on_accent),
            hot: c(skin.hot),
            ok: c(skin.ok),
            err: c(skin.err),
            warn: c(skin.warn),
            link: c(skin.link),
            radius: px(skin.radius),
            radius_sm: px(skin.radius_sm.unwrap_or(skin.radius * 0.75)),
            radius_lg: px(skin.radius_lg.unwrap_or(skin.radius * 1.5)),
            label_case: skin.label_case,
            label_track: skin.label_track,
            label_size: px(skin.label_size),
            card_shadow: skin.card_shadow,
            light: skin.light,
            body: pick_font(skin.body, installed),
            mono: pick_font(skin.mono, installed),
            ease: [0.2, 0.8, 0.2, 1.],
            glide: [0.22, 1., 0.36, 1.],
        }
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    /// Makes these the tokens every view draws with, and gives the stock
    /// gpui-component widgets the same colors, corners and fonts.
    pub fn install(self, cx: &mut App) {
        Theme::update(cx, |theme| {
            let colors = &mut theme.colors;
            colors.background = self.ink;
            colors.foreground = self.fg;
            colors.border = self.border;
            colors.input = self.border;
            colors.muted = self.elev;
            colors.muted_foreground = self.muted;
            colors.accent = self.hover;
            colors.accent_foreground = self.fg;
            colors.primary = self.accent;
            colors.primary_hover = self.accent.opacity(0.9);
            colors.primary_active = self.accent.opacity(0.8);
            colors.primary_foreground = self.on_accent;
            colors.secondary = self.elev;
            colors.secondary_foreground = self.fg;
            colors.danger = self.err;
            colors.danger_foreground = self.on_accent;
            colors.link = self.link;
            colors.link_hover = self.link;
            colors.link_active = self.link;
            colors.popover = self.elev;
            colors.popover_foreground = self.fg;
            colors.list = self.ink;
            colors.list_hover = self.hover;
            colors.list_active = self.elev;
            colors.list_active_border = self.elev;
            colors.ring = self.accent;
            colors.caret = self.accent;
            colors.scrollbar_thumb = self.border_hi;
            theme.font_family = self.body.clone();
            theme.mono_font_family = self.mono.clone();
            theme.font_size = px(14.);
            theme.radius = self.radius_sm;
            theme.radius_lg = self.radius_lg;
            theme.shadow = self.card_shadow;
        });
        cx.set_global(self);
    }

    /// Draws every window in skin `id` from the next frame, keeping the
    /// detail level: the live switch the Appearance page makes.
    pub fn switch(id: SkinId, cx: &mut App) {
        let detail = Self::global(cx).detail;
        let installed = cx.text_system().all_font_names();

        Self::resolve(id, detail, &installed).install(cx);
        cx.refresh_windows();
    }
}

fn pick_font(families: &[&str], installed: &[String]) -> SharedString {
    families
        .iter()
        .find_map(|family| match *family {
            "-apple-system" | "BlinkMacSystemFont" => Some(SYSTEM_FONT),
            name => installed.iter().any(|have| have == name).then_some(name),
        })
        .unwrap_or(SYSTEM_FONT)
        .into()
}

/// `color-mix(in srgb, a <amount>, b)`, alpha premultiplied as CSS does.
pub fn mix(a: Rgba, amount: f32, b: Rgba) -> Rgba {
    let (wa, wb) = (a.a * amount, b.a * (1. - amount));
    let total = wa + wb;

    if total == 0. {
        return Rgba {
            r: 0.,
            g: 0.,
            b: 0.,
            a: 0.,
        };
    }

    let channel = |x: f32, y: f32| (x * wa + y * wb) / total;
    Rgba {
        r: channel(a.r, b.r),
        g: channel(a.g, b.g),
        b: channel(a.b, b.b),
        a: total,
    }
}

/// `color-mix(in srgb, color <amount>, transparent)`.
fn alpha(color: Rgba, amount: f32) -> Rgba {
    Rgba {
        a: color.a * amount,
        ..color
    }
}

#[cfg(test)]
#[path = "tests/theme.rs"]
mod tests;
