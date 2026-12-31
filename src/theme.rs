// SPDX-License-Identifier: GPL-3.0-or-later
//! The colours of the window, light and dark, and the font of the desktop. Whether it is dark, and the
//! font, KDE writes for programs without Qt into `gtk-4.0` below the configuration, where they are
//! read again when they change. The colours stand here and in `docs/development/design.md` only.

use crate::font::Font;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub type Colour = [f64; 4];

pub const WHITE: Colour = [1.0; 4];
pub const BLACK: Colour = [0.0, 0.0, 0.0, 1.0];

pub const fn rgb(value: u32) -> Colour {
    let [_, r, g, b] = value.to_be_bytes();
    [r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0, 1.0]
}

/// The rose of the logo and the ink on it: the one button which matters, on every device.
pub const ROSE: Colour = rgb(0xff91af);
pub const INK: Colour = rgb(0x1c1b1f);

/// How far two solid colours are apart, from 1 to 21, as WCAG counts it.
pub fn contrast(first: Colour, second: Colour) -> f64 {
    let light = |[r, g, b, _]: Colour| {
        let part = |v: f64| if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * part(r) + 0.7152 * part(g) + 0.0722 * part(b)
    };
    let (first, second) = (light(first), light(second));
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

/// The colour, taken towards another one only as far as it needs to stand out from a ground.
pub fn visible(colour: Colour, ground: Colour, towards: Colour, least: f64) -> Colour {
    let steps = (0..=20).map(|n| mix(colour, towards, f64::from(n) / 20.0));
    steps.into_iter().find(|&c| contrast(c, ground) >= least).unwrap_or(towards)
}

/// The first colour with a share of the second one, as `mix()` in CSS.
pub fn mix(first: Colour, second: Colour, share: f64) -> Colour {
    std::array::from_fn(|n| first[n] + (second[n] - first[n]) * share)
}

pub const fn faint(colour: Colour, alpha: f64) -> Colour {
    [colour[0], colour[1], colour[2], alpha]
}

/// Over a picture, light or dark: round buttons and what lies behind words, a button which cannot
/// be used, words which come second, and hanging up.
pub const NIGHT: Colour = rgb(0x1b1d22);
pub const PALE: Colour = rgb(0x9a9ea6);
pub const SAID: Colour = rgb(0xc3c7ce);
pub const HANG_UP: Colour = rgb(0xd92d20);
/// A round button of the call which is off, over any picture, and the sign on it.
pub const OFF: Colour = rgb(0xf7d0cd);
pub const OFF_INK: Colour = rgb(0x8c1d18);
/// Around what has the keyboard, over a picture or on a dark ground.
pub const RING: Colour = rgb(0xffb0c5);

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// The sidebar, and groups of rows.
    pub page: Colour,
    /// Behind what a view, a sheet or a menu says.
    pub card: Colour,
    pub text: Colour,
    /// Words which come second: headings of groups, values, explanations.
    pub soft: Colour,
    /// Between rows and around cards.
    pub line: Colour,
    /// A quiet button.
    pub chip: Colour,
    /// The row of the sidebar which is shown.
    pub chosen: Colour,
    /// Switches which are on, and what has the keyboard.
    pub action: Colour,
    pub error: Colour,
    pub success: Colour,
    pub warn: Colour,
    /// As pango reads it, such as “Noto Sans 10”.
    pub font: String,
    pub dpi: f64,
}

impl Default for Theme {
    fn default() -> Self {
        Theme::of(false)
    }
}

impl Theme {
    /// The one place for the colours of the window.
    pub fn of(dark: bool) -> Theme {
        let pick = |light, night| rgb(if dark { night } else { light });
        Theme {
            page: pick(0xf5f2ee, 0x131215),
            card: pick(0xfdfbf8, 0x211f24),
            text: pick(0x1c1b1f, 0xf1eef3),
            soft: pick(0x504c54, 0xaaa5ae),
            line: pick(0xe2ddd6, 0x37343b),
            chip: pick(0xebe6e0, 0x322f36),
            chosen: pick(0xded8d0, 0x3a363f),
            action: pick(0x9c2450, 0xffb0c5),
            error: pick(0xb3261e, 0xff8f86),
            success: pick(0x1a6e3e, 0x5fd68b),
            warn: pick(0x8a5100, 0xffc94d),
            font: "Sans 10".into(),
            dpi: 96.0,
        }
    }

    /// Around a field or a switch, which has to be seen where the line between rows need not.
    pub fn outline(&self) -> Colour {
        visible(self.line, self.card, self.text, 3.2)
    }

    /// The ground of what cannot be used now, and the word or sign on it, which is still to be read.
    pub fn unusable(&self) -> (Colour, Colour) {
        (mix(self.card, self.text, 0.05), mix(self.card, self.text, 0.66))
    }

    /// From the contents of `settings.ini` and of the style sheets.
    fn from_texts(settings: &str, styles: &str) -> Theme {
        let value = |name: &str| {
            settings.lines().find_map(|line| {
                let (key, value) = line.split_once('=')?;
                (key.trim() == name).then(|| value.trim().to_string())
            })
        };
        let dark = value("gtk-application-prefer-dark-theme").is_some_and(|v| v == "true" || v == "1");
        let named = dark || value("gtk-theme-name").is_some_and(|name| name.ends_with("-dark"));
        // The ground of the desktop's own windows says it best: a scheme of one's own has any name.
        let ground = styles.lines().rev().find_map(|line| {
            let (name, value) =
                line.trim().strip_prefix("@define-color ")?.trim().split_once(char::is_whitespace)?;
            (name.strip_suffix("_breeze").unwrap_or(name) == "theme_bg_color")
                .then(|| colour(value.trim().trim_end_matches(';').trim()))?
        });
        let dark = ground.map_or(named, |ground| contrast(ground, WHITE) > contrast(ground, BLACK));
        let mut theme = Theme::of(dark);
        if let Some(font) = value("gtk-font-name").filter(|font| !font.is_empty()) {
            theme.font = font.trim_matches('"').replace(',', " ");
        }
        // 1024 times the dots per inch; -1 stands for the default.
        if let Some(dpi) = value("gtk-xft-dpi").and_then(|v| v.parse::<f64>().ok()).filter(|v| *v > 0.0) {
            theme.dpi = (dpi / 1024.0).clamp(48.0, 480.0);
        }
        theme
    }
}

fn colour(text: &str) -> Option<Colour> {
    if let Some(digits) = text.strip_prefix('#') {
        let value = u32::from_str_radix(digits, 16).ok()?;
        return (digits.len() == 6).then(|| rgb(value));
    }
    if text == "white" {
        return Some(WHITE);
    }
    let inside = text.strip_prefix("rgb(")?.strip_suffix(')')?;
    let mut parts = inside.split(',').map(|part| part.trim().parse::<u8>().ok());
    let [r, g, b] = [parts.next()??, parts.next()??, parts.next()??];
    Some([r, g, b, 255].map(|v| f64::from(v) / 255.0))
}

/// The files the theme comes from and when they changed last.
pub struct Files {
    paths: [PathBuf; 3],
    font: Font,
    seen: [Option<SystemTime>; 3],
}

impl Files {
    /// `font` was read before, see `Font`.
    pub fn new(font: Font) -> Files {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))
            .unwrap_or_default();
        // The later one wins, as if it were imported last.
        let paths = ["settings.ini", "gtk.css", "colors.css"].map(|name| config.join("gtk-4.0").join(name));
        Files { paths, font, seen: [None; 3] }
    }

    pub fn read(&mut self) -> Theme {
        self.seen = self.stamps();
        let text = |path: &Path| std::fs::read_to_string(path).unwrap_or_default();
        let styles = text(&self.paths[1]) + "\n" + &text(&self.paths[2]);
        let mut theme = Theme::from_texts(&text(&self.paths[0]), &styles);
        theme.font = self.font.before(&theme.font);
        theme
    }

    /// The new theme if a file has changed since the last look.
    pub fn changed(&mut self) -> Option<Theme> {
        (self.stamps() != self.seen).then(|| self.read())
    }

    fn stamps(&self) -> [Option<SystemTime>; 3] {
        std::array::from_fn(|n| std::fs::metadata(&self.paths[n]).and_then(|m| m.modified()).ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The colour of a theme which has this role.
    type Role = fn(&Theme) -> Colour;

    #[test]
    fn dark_and_the_font_come_from_the_desktop() {
        let theme = Theme::from_texts(
            "[Settings]\ngtk-theme-name=Mine-dark\ngtk-font-name=Noto Sans,  20\ngtk-xft-dpi=196608\n",
            "@import 'colors.css';\n@define-color theme_bg_color_breeze #f6e6ee;\n",
        );
        assert_eq!(theme.card, Theme::of(false).card, "the ground of its windows says more than a name");
        assert_eq!((theme.font.as_str(), theme.dpi), ("Noto Sans   20", 192.0));
        let night = Theme::from_texts("", "@define-color theme_bg_color rgb(32, 35, 38);");
        assert_eq!(night, Theme::of(true));
        let odd = "@define-color theme_bg_color nonsense;";
        assert_eq!(Theme::from_texts("gtk-application-prefer-dark-theme=1", odd), Theme::of(true));
        assert_eq!(Theme::from_texts("", ""), Theme::default());
    }

    /// What every view builds on: words 4.5 to 1, signs and outlines 3 to 1. The pairs as they are
    /// drawn are measured in `view::tests::everything_can_be_read_in_every_state`.
    #[test]
    fn the_colours_can_be_read_on_every_ground() {
        assert!((contrast(WHITE, BLACK) - 21.0).abs() < 0.01);
        for dark in [false, true] {
            let t = Theme::of(dark);
            let grounds = [("page", t.page), ("card", t.card), ("chip", t.chip)];
            for (name, ground) in grounds {
                let words = [("text", t.text), ("soft", t.soft), ("action", t.action), ("error", t.error)];
                for (what, colour) in words.into_iter().chain([("success", t.success), ("warn", t.warn)]) {
                    let ratio = contrast(colour, ground);
                    println!("dark={dark} {what} on {name}: {ratio:.2}");
                    assert!(ratio >= 4.5, "dark={dark}, {what} on {name}: {ratio:.2}");
                }
            }
            assert!(contrast(t.text, t.chosen) >= 4.5);
            // Letters which are marked in a field.
            assert!(contrast(t.text, mix(t.card, t.action, 0.3)) >= 4.5);
            for ground in [t.page, t.card] {
                assert!(contrast(t.outline(), ground) >= 3.0, "dark={dark}, an outline");
            }
        }
        for ground in [ROSE, mix(ROSE, INK, 0.18), mix(ROSE, WHITE, 0.35)] {
            assert!(contrast(INK, ground) >= 4.5);
        }
        for (words, ground) in [(OFF_INK, OFF), (RING, INK), (SAID, NIGHT), (WHITE, NIGHT), (WHITE, HANG_UP)]
        {
            assert!(contrast(words, ground) >= 4.5);
        }
    }

    /// The tables in the guide for the design say the same, line by line.
    #[test]
    fn the_design_guide_names_the_same_colours() {
        let guide = include_str!("../docs/development/design.md");
        let name = |colour: Colour| {
            let [r, g, b] = [0, 1, 2].map(|n| (colour[n] * 255.0).round() as u8);
            format!("#{r:02x}{g:02x}{b:02x}")
        };
        // The colours in the line of a role, without what the last column says about its use.
        let told = |role: &str, columns: usize| -> Vec<String> {
            let mut lines = guide.lines().filter_map(|line| line.strip_prefix(&format!("| {role} | ")));
            let line = lines.next().unwrap_or_else(|| panic!("“{role}” is missing"));
            assert!(lines.next().is_none(), "“{role}” stands there twice");
            let cells = line.split(" | ").take(columns).flat_map(|cell| cell.split('`'));
            cells.filter(|part| part.starts_with('#')).map(str::to_string).collect()
        };
        let (light, dark) = (Theme::of(false), Theme::of(true));
        let roles: [(&str, Role); 12] = [
            ("Seite", |t| t.page),
            ("Karte", |t| t.card),
            ("Text", |t| t.text),
            ("Zweiter Text", |t| t.soft),
            ("Linie", |t| t.line),
            ("Chip", |t| t.chip),
            ("Auswahl", |t| t.chosen),
            ("Aktion", |t| t.action),
            ("Rot", |t| t.error),
            ("Gut", |t| t.success),
            ("Warnung", |t| t.warn),
            ("Hauptknopf", |_| ROSE),
        ];
        for (role, of) in roles {
            assert_eq!(told(role, 2), [name(of(&light)), name(of(&dark))], "{role}");
        }
        assert!(guide.contains(&format!("Text `{}`, ohne Rand", name(INK))));
        for (role, colours) in [
            ("Runder Knopf, Grund hinter Worten", vec![NIGHT]),
            ("Nicht benutzbar", vec![PALE]),
            ("Zweiter Text auf dem Bild", vec![SAID]),
            ("Auflegen", vec![HANG_UP]),
            ("Mikrofon oder Kamera aus", vec![OFF, OFF_INK]),
            ("Tastaturfokus", vec![RING]),
        ] {
            assert_eq!(told(role, 1), colours.into_iter().map(name).collect::<Vec<_>>(), "{role}");
        }
    }

    #[test]
    fn mixing_goes_from_the_first_to_the_second() {
        assert_eq!(mix(WHITE, BLACK, 0.0), WHITE);
        assert_eq!(mix(WHITE, BLACK, 1.0), BLACK);
        assert_eq!(mix(rgb(0x000000), rgb(0xff0000), 0.5)[0], 0.5);
    }
}
