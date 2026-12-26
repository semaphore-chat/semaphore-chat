//! The design system's theme on GPUI.
//!
//! A theme ([`ThemeInput`]) is a named theme, a custom background and accent, or a base colour,
//! mode and intensity. `semaphore_design` has or derives its colour roles (`design/guide/tokens-and-colour.md`), and [`Sem`] holds
//! them, as [`Sem::roles`] and [`Sem::role`]. [`apply`] installs a theme at runtime, onto
//! gpui-kit's `Theme` for the kit's own components, and as the [`Sem`] global for ours, so a
//! switch shows at once.
//!
//! Screens read the roles, and a state tint is the role at `state.*` alpha
//! (`semaphore_design::lounge`), or `text` mixed into a fill, exactly as the design system draws
//! it. There are no MUI-shaped names left.

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
use semaphore_core::model::AccentColor;
use semaphore_design::lounge::STATE_HOVER_ON_FILL;
use semaphore_design::{
    Intensity, Mode, NamedTheme, Palette, Rgba as Token, Shade, THEMES, derive_custom,
    derive_palette, parse_base, role_colour,
};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;

pub mod color;
use color::{blend, hsla_of};

/// The body font (`font.body` in `design/tokens.json`).
pub const FONT_FAMILY: &str = semaphore_design::lounge::FONT_BODY;
/// The heading font (`font.heading`), for titles and names in converted screens.
pub const HEADING_FONT_FAMILY: &str = semaphore_design::lounge::FONT_HEADING;

/// The design system's faces at the weights the text styles use (Figtree 400, 400 italic, 500,
/// 600; Bricolage Grotesque 600, 700), as static files cut from `design/fonts` by
/// `native/scripts/gen-fonts.sh`: GPUI draws a variable font at its default instance only. See
/// `assets/fonts/README`. Public for rig-shot's test that each weight draws as itself.
pub const FONTS: [&[u8]; 6] = [
    include_bytes!("../../assets/fonts/Figtree-400.ttf"),
    include_bytes!("../../assets/fonts/Figtree-400-italic.ttf"),
    include_bytes!("../../assets/fonts/Figtree-500.ttf"),
    include_bytes!("../../assets/fonts/Figtree-600.ttf"),
    include_bytes!("../../assets/fonts/BricolageGrotesque-600.ttf"),
    include_bytes!("../../assets/fonts/BricolageGrotesque-700.ttf"),
];

/// The design system's default base colour, `#8e75ff` (the server's default `baseColor`).
pub const DEFAULT_BASE: Token = Token(0x8e75ffff);

/// Where a theme's colours come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Derived from `base` and `intensity` alone.
    Plain,
    /// The named theme with this id, from the generated table.
    Named(&'static str),
    /// A custom look: `base` is its background.
    Custom {
        accent: Token,
        /// 100 to 600.
        tint_hundredths: u16,
        shade: Shade,
    },
}

/// What the app is drawn in. For a [`Source::Named`] one, `base` and `intensity` are what an app
/// without themes draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeInput {
    /// Opaque `0xRRGGBBff`.
    pub base: Token,
    pub mode: Mode,
    pub intensity: Intensity,
    pub source: Source,
}

impl Default for ThemeInput {
    /// The design default: `#8e75ff`, dark, minimal.
    fn default() -> Self {
        Self::new(DEFAULT_BASE, Mode::Dark, Intensity::Minimal)
    }
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Light => "light",
        Mode::Dark => "dark",
    }
}

fn intensity_name(intensity: Intensity) -> &'static str {
    match intensity {
        Intensity::Minimal => "minimal",
        Intensity::Balanced => "balanced",
        Intensity::Vibrant => "vibrant",
    }
}

impl ThemeInput {
    /// `base`'s alpha byte is ignored: a base is always opaque.
    pub const fn new(base: Token, mode: Mode, intensity: Intensity) -> Self {
        Self {
            base: Token(base.0 | 0xff),
            mode,
            intensity,
            source: Source::Plain,
        }
    }

    pub fn named(theme: &NamedTheme) -> Self {
        Self {
            source: Source::Named(theme.id),
            ..Self::new(theme.older_base, theme.mode, theme.older_intensity)
        }
    }

    /// A custom look; the tint is held to 100..=600.
    pub fn custom(
        base: Token,
        accent: Token,
        mode: Mode,
        tint_hundredths: u16,
        shade: Shade,
    ) -> Self {
        let tint_hundredths = tint_hundredths.clamp(100, 600);
        let intensity = match tint_hundredths {
            ..=175 => Intensity::Minimal,
            176..=375 => Intensity::Balanced,
            _ => Intensity::Vibrant,
        };
        Self {
            source: Source::Custom {
                accent: Token(accent.0 | 0xff),
                tint_hundredths,
                shade,
            },
            ..Self::new(base, mode, intensity)
        }
    }

    pub fn palette(self) -> Palette {
        match self.source {
            Source::Plain => derive_palette(self.base, self.mode, self.intensity),
            Source::Named(id) => THEMES.iter().find(|theme| theme.id == id).map_or_else(
                || derive_palette(self.base, self.mode, self.intensity),
                |theme| theme.palette,
            ),
            Source::Custom {
                accent,
                tint_hundredths,
                shade,
            } => {
                let tint = f64::from(tint_hundredths) / 100.;
                derive_custom(self.base, accent, self.mode, tint, shade).palette
            }
        }
    }

    /// How the app remembers the last theme it showed, and how the screenshot rig names one:
    /// `<mode>-<intensity>-<rrggbb>` (`dark-minimal-8e75ff`), `theme:<id>`, or
    /// `custom:<mode>-<background>-<accent>-<tint in hundredths>-<shade>`.
    pub fn name(self) -> String {
        match self.source {
            Source::Plain => format!(
                "{}-{}-{:06x}",
                mode_name(self.mode),
                intensity_name(self.intensity),
                self.base.0 >> 8
            ),
            Source::Named(id) => format!("theme:{id}"),
            Source::Custom {
                accent,
                tint_hundredths,
                shade,
            } => format!(
                "custom:{}-{:06x}-{:06x}-{tint_hundredths}-{}",
                mode_name(self.mode),
                self.base.0 >> 8,
                accent.0 >> 8,
                shade.name()
            ),
        }
    }

    /// [`ThemeInput::name`]'s forms, or the old `<mode>-<accent>-<intensity>` one
    /// (`dark-teal-minimal`), read as that accent's primary as the base, as the server migrated
    /// accents to base colours. `None` for a theme this app doesn't have.
    pub fn parse(name: &str) -> Option<Self> {
        if let Some(id) = name.strip_prefix("theme:") {
            return THEMES.iter().find(|theme| theme.id == id).map(Self::named);
        }
        if let Some(custom) = name.strip_prefix("custom:") {
            return Self::parse_custom(custom);
        }
        let parts: Vec<&str> = name.split('-').collect();
        let [mode, second, third] = parts[..] else {
            return None;
        };
        let mode = Mode::ALL.into_iter().find(|m| mode_name(*m) == mode)?;
        let intensity_of = |text: &str| {
            Intensity::ALL
                .into_iter()
                .find(|i| intensity_name(*i) == text)
        };
        if let Some(intensity) = intensity_of(second) {
            let base = parse_colour(third)?;
            return Some(Self::new(base, mode, intensity));
        }
        let accent = AccentColor::parse(second)?;
        let intensity = intensity_of(third)?;
        let base = parse_base(&accent.primary().to_hex())?;
        Some(Self::new(base, mode, intensity))
    }

    fn parse_custom(rest: &str) -> Option<Self> {
        let parts: Vec<&str> = rest.split('-').collect();
        let [mode, base, accent, tint, shade] = parts[..] else {
            return None;
        };
        let mode = Mode::ALL.into_iter().find(|m| mode_name(*m) == mode)?;
        let tint: u16 = tint.parse().ok().filter(|t| (100..=600).contains(t))?;
        let shade = Shade::ALL.into_iter().find(|s| s.name() == shade)?;
        Some(Self::custom(
            parse_colour(base)?,
            parse_colour(accent)?,
            mode,
            tint,
            shade,
        ))
    }
}

/// Six lower-case hex digits.
fn parse_colour(digits: &str) -> Option<Token> {
    if digits.len() != 6 || digits.bytes().any(|b| b.is_ascii_uppercase()) {
        return None;
    }
    parse_base(&format!("#{digits}"))
}

/// The roles as GPUI colours, named as `design/guide/tokens-and-colour.md` names them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Roles {
    pub ground: Hsla,
    pub surface: Hsla,
    pub fill: Hsla,
    pub hairline: Hsla,
    pub text: Hsla,
    pub text_secondary: Hsla,
    pub text_dim: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub accent_text: Hsla,
    pub focus: Hsla,
    pub positive: Hsla,
    pub warning: Hsla,
    pub danger: Hsla,
    pub on_danger: Hsla,
    pub on_positive: Hsla,
    pub scrim: Hsla,
    pub frame: Hsla,
    pub frame_end: Hsla,
    pub edge: Hsla,
}

impl Roles {
    fn of(palette: &Palette) -> Self {
        Self {
            ground: hsla_of(palette.ground),
            surface: hsla_of(palette.surface),
            fill: hsla_of(palette.fill),
            hairline: hsla_of(palette.hairline),
            text: hsla_of(palette.text),
            text_secondary: hsla_of(palette.text_secondary),
            text_dim: hsla_of(palette.text_dim),
            accent: hsla_of(palette.accent),
            on_accent: hsla_of(palette.on_accent),
            accent_text: hsla_of(palette.accent_text),
            focus: hsla_of(palette.focus),
            positive: hsla_of(palette.positive),
            warning: hsla_of(palette.warning),
            danger: hsla_of(palette.danger),
            on_danger: hsla_of(palette.on_danger),
            on_positive: hsla_of(palette.on_positive),
            scrim: hsla_of(palette.scrim),
            frame: hsla_of(palette.frame),
            frame_end: hsla_of(palette.frame_end),
            edge: hsla_of(palette.edge),
        }
    }
}

/// The theme in use: its input and the derived roles.
#[derive(Debug, Clone)]
pub struct Sem {
    pub input: ThemeInput,
    pub is_dark: bool,
    /// The derived palette, packed.
    pub roles: Palette,
    /// The same roles as GPUI colours.
    pub role: Roles,
}

impl Global for Sem {}

impl Default for Sem {
    fn default() -> Self {
        Self::new(ThemeInput::default())
    }
}

impl Sem {
    /// A community role's stored colour as this theme draws it (`design/guide/tokens-and-colour.md`,
    /// "Role colours"), worked out once per palette. `None` for no colour or a bad one: the caller
    /// keeps its own ink. A screen never draws the stored hex.
    pub fn role_colour(&self, hex: Option<&str>) -> Option<Hsla> {
        type Cache = (ThemeInput, HashMap<String, Option<Hsla>>);
        thread_local! {
            static CACHE: RefCell<Option<Cache>> = const { RefCell::new(None) };
        }
        let hex = hex?;
        CACHE.with_borrow_mut(|cache| {
            let (input, colours) = cache.get_or_insert_with(|| (self.input, HashMap::new()));
            if *input != self.input {
                *input = self.input;
                colours.clear();
            }
            if let Some(known) = colours.get(hex) {
                return *known;
            }
            let drawn = role_colour(hex, &self.roles, self.input.mode).map(hsla_of);
            colours.insert(hex.to_owned(), drawn);
            drawn
        })
    }

    pub fn new(input: ThemeInput) -> Self {
        let p = input.palette();
        Self {
            input,
            is_dark: input.mode == Mode::Dark,
            roles: p,
            role: Roles::of(&p),
        }
    }
}

impl Sem {
    /// The frame's colour `down` of the way from its top to its bottom, blended in sRGB as the
    /// frame's gradient is.
    pub fn frame_at(&self, down: f32) -> Hsla {
        let down = down.clamp(0., 1.);
        hsla_of(blend(self.roles.frame_end, self.roles.frame, down))
    }
}

/// The theme each mode would be drawn in: what something shown in both (a name's color) uses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PickedThemes {
    pub dark: ThemeInput,
    pub light: ThemeInput,
}

impl Global for PickedThemes {}

/// `mode`'s theme beside the one in use: the person's pick for it, as last set for the theme now
/// applied, else the one in use in the other mode.
pub fn input_for(mode: Mode, cx: &App) -> ThemeInput {
    let shown = cx.sem().input;
    if shown.mode == mode {
        return shown;
    }
    let of = |themes: &PickedThemes, mode| match mode {
        Mode::Dark => themes.dark,
        Mode::Light => themes.light,
    };
    match cx.try_global::<PickedThemes>() {
        Some(themes) if of(themes, shown.mode) == shown => of(themes, mode),
        _ => ThemeInput::new(shown.base, mode, shown.intensity),
    }
}

/// The operating system's light or dark setting, for `matchSystem`.
pub fn system_mode(cx: &App) -> Mode {
    mode_of(cx.window_appearance())
}

/// A window's appearance as a theme mode.
pub fn mode_of(appearance: WindowAppearance) -> Mode {
    match appearance {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => Mode::Dark,
        WindowAppearance::Light | WindowAppearance::VibrantLight => Mode::Light,
    }
}

pub trait SemTheme {
    fn sem(&self) -> &Sem;
}

impl SemTheme for App {
    fn sem(&self) -> &Sem {
        self.global::<Sem>()
    }
}

pub fn init(cx: &mut App) {
    let fonts = FONTS.iter().map(|font| Cow::Borrowed(*font)).collect();
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        // Text still draws, in a fallback font, so a bad font must not stop the app.
        eprintln!("semaphore-ui: registering the bundled fonts failed: {error}");
    }
    apply(ThemeInput::default(), cx);
    crate::kit::clipboard_keys::bind(cx);
}

pub fn apply(input: ThemeInput, cx: &mut App) {
    let sem = Sem::new(input);
    let mode = if sem.is_dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, None, cx);
    Theme::update(cx, |theme| map_onto_kit(&sem, theme));
    cx.set_global(sem);
    cx.refresh_windows();
}

fn map_onto_kit(sem: &Sem, theme: &mut Theme) {
    let r = &sem.role;
    let on_status = if sem.is_dark { r.ground } else { r.surface };
    let primary_hover = hsla_of(blend(sem.roles.text, sem.roles.accent, STATE_HOVER_ON_FILL));
    theme.font_family = FONT_FAMILY.into();
    theme.font_size = px(16.);
    theme.radius = px(4.);
    theme.radius_lg = px(12.);

    let c = &mut theme.colors;
    c.background = r.ground;
    c.foreground = r.text;
    c.muted = r.fill;
    c.muted_foreground = r.text_secondary;
    c.border = r.hairline;
    c.input = r.hairline;
    c.ring = r.focus;
    c.caret = r.text;
    c.selection = r.accent.opacity(0.3);
    c.accent = sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER);
    c.accent_foreground = r.text;
    c.primary = r.accent;
    c.primary_foreground = r.on_accent;
    c.primary_hover = primary_hover;
    c.primary_active = primary_hover;
    c.secondary = sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER);
    c.secondary_foreground = r.text;
    c.secondary_hover = sem
        .role
        .text
        .opacity(semaphore_design::lounge::STATE_PRESSED);
    c.secondary_active = sem
        .role
        .text
        .opacity(semaphore_design::lounge::STATE_PRESSED);
    c.danger = r.danger;
    c.danger_foreground = r.on_danger;
    c.warning = r.warning;
    c.warning_foreground = on_status;
    c.success = r.positive;
    c.success_foreground = on_status;
    c.info = r.accent;
    c.info_foreground = r.on_accent;
    c.popover = r.surface;
    c.popover_foreground = r.text;
    c.list = r.surface;
    c.list_hover = sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER);
    c.list_active = sem
        .role
        .accent
        .opacity(semaphore_design::lounge::STATE_HOVER_ON_FILL);
    c.list_active_border = r.accent;
    c.link = r.accent_text;
    c.link_hover = r.accent_text;
    c.link_active = r.accent_text;
    c.progress_bar = r.accent;
    c.skeleton = sem
        .role
        .text
        .opacity(semaphore_design::lounge::STATE_HOVER_ON_FILL);
    c.slider_bar = r.accent;
    c.slider_thumb = r.accent;
    c.switch = r.text_dim;
    c.switch_thumb = r.surface;
    c.sidebar = r.surface;
    c.sidebar_foreground = r.text;
    c.sidebar_border = r.hairline;
    c.sidebar_accent = sem
        .role
        .accent
        .opacity(semaphore_design::lounge::STATE_HOVER_ON_FILL);
    c.sidebar_accent_foreground = r.accent_text;
    c.tab = r.surface;
    c.tab_active = r.surface;
    c.tab_active_foreground = r.accent_text;
    c.tab_foreground = r.text_secondary;
    c.tab_bar = r.surface;
    c.table = r.surface;
    c.table_hover = sem.role.text.opacity(semaphore_design::lounge::STATE_HOVER);
    c.table_head = r.surface;
    c.table_head_foreground = r.text;
    c.table_row_border = r.hairline;
    c.title_bar = r.surface;
    c.title_bar_border = r.hairline;
    c.overlay = r.scrim;
    c.scrollbar_thumb = sem
        .role
        .text
        .opacity(semaphore_design::lounge::STATE_HOVER_ON_FILL);
    c.scrollbar_thumb_hover = sem
        .role
        .text
        .opacity(semaphore_design::lounge::STATE_HOVER_ON_FILL);
}

/// The role names in `design/gen/colour_ref.py`'s `ROLES` order, for the roles story and tests.
pub const ROLE_NAMES: [&str; 20] = [
    "ground",
    "surface",
    "fill",
    "hairline",
    "text",
    "textSecondary",
    "textDim",
    "accent",
    "onAccent",
    "accentText",
    "focus",
    "positive",
    "warning",
    "danger",
    "onDanger",
    "onPositive",
    "scrim",
    "frame",
    "frameEnd",
    "edge",
];

#[cfg(feature = "stories")]
pub fn stories() -> Vec<crate::stories::Story> {
    use crate::kit::Variant;
    use crate::kit::text;
    use crate::stories::Story;

    /// The bases the roles story derives: the default, the old accents' teal, and the edges of the
    /// hue circle and the grey axis.
    const BASES: [u32; 4] = [0x8e75ff, 0x0d9488, 0xff0000, 0x808080];

    struct Roles;

    impl Render for Roles {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let sem = cx.sem().clone();
            let column =
                |input: ThemeInput| {
                    let tile = Sem::new(input);
                    let rows = tile.roles.roles().into_iter().zip(ROLE_NAMES).map(
                        move |(colour, name)| {
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .size(px(12.))
                                        .rounded(px(2.))
                                        .border_1()
                                        .border_color(tile.role.hairline)
                                        .bg(hsla_of(colour)),
                                )
                                .child(text(Variant::Xs, format!("{name} {:08x}", colour.0)))
                        },
                    );
                    div()
                        .w(px(150.))
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .p_1()
                        .rounded(px(4.))
                        .bg(tile.role.ground)
                        .text_color(tile.role.text)
                        .border_1()
                        .border_color(tile.role.hairline)
                        .child(text(Variant::Xs, input.name()).text_color(tile.role.accent_text))
                        .children(rows)
                };
            div()
                .id("theme-roles")
                .size_full()
                .overflow_y_scroll()
                .p_2()
                .bg(sem.role.ground)
                .flex()
                .flex_wrap()
                .gap_1()
                .font_family(FONT_FAMILY)
                .children(BASES.into_iter().flat_map(|base| {
                    Mode::ALL.into_iter().flat_map(move |mode| {
                        Intensity::ALL.into_iter().map(move |intensity| {
                            column(ThemeInput::new(Token(base << 8 | 0xff), mode, intensity))
                        })
                    })
                }))
        }
    }

    vec![Story::new("theme-roles", |_, _, cx| {
        cx.new(|_| Roles).into()
    })]
}

#[cfg(test)]
mod tests;
