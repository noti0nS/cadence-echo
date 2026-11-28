use rune::{Color, Family, TextStyle, Theme};
use rune_kit::{Kit, PaletteFocus, PaletteSeed};

pub const FONT_INTER_LIGHT: &[u8] = include_bytes!("../../../assets/fonts/Inter-Light.ttf");
pub const FONT_INTER_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
pub const FONT_INTER_MEDIUM: &[u8] = include_bytes!("../../../assets/fonts/Inter-Medium.ttf");
pub const FONT_INTER_SEMIBOLD: &[u8] = include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf");
pub const FONT_NOTO_SANS: &[u8] = include_bytes!("../../../assets/fonts/NotoSans-Regular.ttf");
pub const FONT_JETBRAINS_MONO_REGULAR: &[u8] =
    include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf");
pub const FONT_JETBRAINS_MONO_MEDIUM: &[u8] =
    include_bytes!("../../../assets/fonts/JetBrainsMono-Medium.ttf");

pub const FONTS: &[&[u8]] = &[
    FONT_INTER_LIGHT,
    FONT_INTER_REGULAR,
    FONT_INTER_MEDIUM,
    FONT_INTER_SEMIBOLD,
    FONT_NOTO_SANS,
    FONT_JETBRAINS_MONO_REGULAR,
    FONT_JETBRAINS_MONO_MEDIUM,
];

pub const FAMILIES: (&str, &str) = ("Inter, Noto Sans", "JetBrains Mono");

const THEME_JSON: &str = include_str!("../../../assets/theme.json");

#[derive(Clone, Copy, Debug)]
pub struct CadenceTokens {
    pub bg_canvas: Color,
    pub bg_glow: Color,
    pub surface_1: Color,
    pub surface_2: Color,
    pub hairline: Color,
    pub hairline_strong: Color,
    pub ink_max: Color,
    pub ink_primary: Color,
    pub ink_body: Color,
    pub ink_secondary: Color,
    pub ink_tertiary: Color,
    pub ink_done: Color,
    pub ink_ghost: Color,
    pub ink_thinking: Color,
    pub ink_ready: Color,
    pub signal_live: Color,
    pub scrim: Color,
    pub sheet_top: Color,
    pub sheet_bottom: Color,
    pub dot_dim: Color,
}

impl CadenceTokens {
    pub fn load() -> Self {
        let t = Theme::from_json(THEME_JSON, true).expect("embedded theme.json must be valid");
        Self {
            bg_canvas: t.color("bg-canvas"),
            bg_glow: t.color("bg-glow"),
            surface_1: t.color("surface-1"),
            surface_2: t.color("surface-2"),
            hairline: t.color("hairline"),
            hairline_strong: t.color("hairline-strong"),
            ink_max: t.color("ink-max"),
            ink_primary: t.color("ink-primary"),
            ink_body: t.color("ink-body"),
            ink_secondary: t.color("ink-secondary"),
            ink_tertiary: t.color("ink-tertiary"),
            ink_done: t.color("ink-done"),
            ink_ghost: t.color("ink-ghost"),
            ink_thinking: t.color("ink-thinking"),
            ink_ready: t.color("ink-ready"),
            signal_live: t.color("signal-live"),
            scrim: t.color("scrim"),
            sheet_top: t.color("sheet-top"),
            sheet_bottom: t.color("sheet-bottom"),
            dot_dim: t.color("dot-dim"),
        }
    }

    pub fn build_kit(&self) -> Kit {
        let mut k = Kit::from_palette_focus(
            PaletteSeed {
                bg: self.bg_canvas,
                fg: self.ink_primary,
                accent: self.ink_primary,
            },
            PaletteFocus::Custom(self.ink_secondary),
        );
        k.c.layer_01 = self.sheet_top;
        k.c.layer_02 = self.surface_2;
        k.c.border_muted = self.hairline;
        k.c.border_base = self.hairline;
        k.c.border_strong = self.hairline_strong;
        k.c.scrim = self.scrim;
        k.c.text_base = self.ink_primary;
        k.c.text_muted = self.ink_secondary;
        k.c.text_faint = self.ink_tertiary;
        k.radius.sm = 8.0;
        k.radius.md = 12.0;
        k.radius.lg = 18.0;
        k.radius.xl = 24.0;
        k
    }

    pub fn sentence_style(&self) -> TextStyle {
        TextStyle::new(32.0, 300.0).tracking(-0.32).lh(44.0)
    }

    pub fn question_style(&self) -> TextStyle {
        TextStyle::new(30.0, 300.0).tracking(-0.30).lh(42.0)
    }

    pub fn coach_style(&self) -> TextStyle {
        TextStyle::new(17.0, 400.0).lh(26.35)
    }

    pub fn ipa_style(&self, size: f32) -> TextStyle {
        TextStyle::new(size, 400.0).family(Family::Named("Noto Sans"))
    }

    pub fn caption_style(&self) -> TextStyle {
        TextStyle::new(11.0, 500.0)
            .mono()
            .tracking(1.1)
            .features("'tnum' 1")
    }

    pub fn timer_style(&self) -> TextStyle {
        TextStyle::new(44.0, 400.0)
            .mono()
            .tracking(-0.88)
            .features("'tnum' 1")
    }
}
