use gtk::prelude::*;

pub fn set_appearance(appearance: &str) {
    let scheme = match appearance {
        "dark" => adw::ColorScheme::ForceDark,
        "light" => adw::ColorScheme::ForceLight,
        _ => adw::ColorScheme::Default,
    };
    adw::StyleManager::default().set_color_scheme(scheme);
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    #[default]
    Midnight,
    Warm,
    NightOwl,
    Afterglow,
}

pub struct Palette {
    pub background: &'static str,
    pub surface: u32,
    pub foreground: u32,
    pub accent: u32,
    pub selection: u32,
    pub border: &'static str,
    pub focused_border: &'static str,
}

/// Same sRGB luminance adjustment as JamTheme.tabFill on macOS. Raised tabs
/// and prominent buttons both need white labels against arbitrary theme tints.
pub(crate) fn contrast_fill(rgb: u32) -> u32 {
    let components = [rgb >> 16, (rgb >> 8) & 255, rgb & 255].map(|c| f64::from(c) / 255.);
    let [r, g, b] = components.map(|v| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    let gain = (0.17 / (0.2126 * r + 0.7152 * g + 0.0722 * b).max(0.001))
        .powf(1. / 2.4)
        .min(1.);
    let [r, g, b] = components.map(|c| (255. * c * gain).round() as u32);
    r << 16 | g << 8 | b
}

impl Theme {
    pub fn apply(self, window: &impl IsA<gtk::Widget>, provider: &gtk::CssProvider) {
        for (class, active) in [
            ("warm", self == Self::Warm),
            ("dark", adw::StyleManager::default().is_dark()),
        ] {
            if active {
                window.add_css_class(class);
            } else {
                window.remove_css_class(class);
            }
        }
        let p = self.palette(adw::StyleManager::default().is_dark());
        provider.load_from_string(&format!(
            "@define-color jam_bg {}; @define-color jam_surface #{:06x}; @define-color jam_accent #{:06x}; @define-color jam_selection #{:06x}; @define-color jam_action #{:06x}; @define-color jam_border {}; @define-color jam_focused_border {};",
            p.background, p.surface, p.accent, p.selection, contrast_fill(p.accent), p.border, p.focused_border
        ));
    }
    pub fn from_name(name: &str) -> Self {
        match name.trim() {
            "Warm" | "warm" => Self::Warm,
            "Night Owl" | "night-owl" => Self::NightOwl,
            "Afterglow" | "afterglow" => Self::Afterglow,
            _ => Self::Midnight,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Midnight => "Midnight",
            Self::Warm => "Warm",
            Self::NightOwl => "Night Owl",
            Self::Afterglow => "Afterglow",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Midnight => "midnight",
            Self::Warm => "warm",
            Self::NightOwl => "night-owl",
            Self::Afterglow => "afterglow",
        }
    }

    pub fn syntax(self, dark: bool) -> Vec<String> {
        let p = self.palette(dark);
        let tokens = if dark {
            [0x9ecda5, 0xe9bb83, 0xd0b0e8, 0x82c9cb]
        } else {
            [0x306434, 0x854c10, 0x70409a, 0x21666a]
        };
        [
            p.foreground,
            if dark { 0xa8a8ae } else { 0x65656b },
            p.accent,
        ]
        .into_iter()
        .chain(tokens)
        .map(|rgb| format!("#{rgb:06x}"))
        .collect()
    }
    pub fn palette(self, dark: bool) -> Palette {
        let (background, surface, foreground, accent, selection, border, focused_border) =
            match (self, dark) {
                (Self::Midnight, true) => (
                    "#10141d", 0x0b0e15, 0xe4e8f0, 0x8bb5f2, 0x344f76, "#263249", "#435981",
                ),
                (Self::Midnight, false) => (
                    "#f0f3fa", 0xf8faff, 0x202737, 0x285db1, 0x285db1, "#c9d3e6", "#6888bd",
                ),
                (Self::Warm, true) => (
                    "#202020",
                    0x1b1b1b,
                    0xece6df,
                    0xff9b45,
                    0x78421e,
                    "alpha(currentColor, .18)",
                    "alpha(#ff9b45, .55)",
                ),
                (Self::Warm, false) => (
                    "#ffffff",
                    0xe6e6e6,
                    0x302b27,
                    0xa94f0a,
                    0x934d20,
                    "alpha(currentColor, .18)",
                    "alpha(#a94f0a, .55)",
                ),
                (Self::NightOwl, true) => (
                    "#101010", 0x080808, 0xf2f2f2, 0xc2c2c2, 0x414141, "#343434", "#646464",
                ),
                (Self::NightOwl, false) => (
                    "#f2f2f2", 0xfcfcfc, 0x242424, 0x494949, 0x484848, "#c9c9c9", "#777777",
                ),
                (Self::Afterglow, true) => (
                    "#19152a", 0x100d1c, 0xf2eeff, 0xaea4ff, 0x514087, "#403553", "#806aaa",
                ),
                (Self::Afterglow, false) => (
                    "#f1edfa", 0xfbf9ff, 0x28213c, 0x514099, 0x4b397e, "#c8bddc", "#796498",
                ),
            };
        Palette {
            background,
            surface,
            foreground,
            accent,
            selection,
            border,
            focused_border,
        }
    }
}

#[test]
fn prominent_actions_keep_dark_tints_and_shade_light_tints_for_white_text() {
    assert_eq!(contrast_fill(0), 0);
    for (theme, expected) in [
        (Theme::Midnight, 0x5d79a1),
        (Theme::Warm, 0xaa672e),
        (Theme::NightOwl, 0x787878),
        (Theme::Afterglow, 0x7670ae),
    ] {
        let light = theme.palette(false);
        assert_eq!(contrast_fill(light.accent), light.accent);
        assert_eq!(contrast_fill(theme.palette(true).accent), expected);
    }
}
