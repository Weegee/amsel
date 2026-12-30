// SPDX-License-Identifier: GPL-3.0-or-later
//! Colours and font of the desktop. KDE writes them for programs without Qt into `gtk-4.0` below
//! the configuration, where they are read again when they change. Without them it is Breeze.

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

pub fn faint(colour: Colour, alpha: f64) -> Colour {
    [colour[0], colour[1], colour[2], alpha]
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub back: Colour,
    pub text: Colour,
    /// Behind lists.
    pub base: Colour,
    pub button: Colour,
    pub border: Colour,
    pub accent: Colour,
    pub error: Colour,
    pub success: Colour,
    /// As pango reads it, such as “Noto Sans 10”.
    pub font: String,
    pub dpi: f64,
}

impl Default for Theme {
    fn default() -> Self {
        Theme::breeze(false)
    }
}

impl Theme {
    pub fn breeze(dark: bool) -> Theme {
        let pick = |light, night| rgb(if dark { night } else { light });
        Theme {
            back: pick(0xeff0f1, 0x202326),
            text: pick(0x232629, 0xfcfcfc),
            base: pick(0xffffff, 0x141618),
            button: pick(0xfcfcfc, 0x292c30),
            border: pick(0xc6c8c9, 0x4c4e51),
            accent: rgb(0x3daee9),
            error: rgb(0xda4453),
            success: rgb(0x27ae60),
            font: "Sans 10".into(),
            dpi: 96.0,
        }
    }

    pub fn light(&self) -> bool {
        contrast(self.back, BLACK) > contrast(self.back, WHITE)
    }

    /// The accent of the desktop where it says something on the window: around what has the
    /// keyboard, on a ticked box. Darker or lighter where the accent alone is too weak to see.
    pub fn mark(&self) -> Colour {
        visible(self.accent, self.back, self.text, 3.0)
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
        let mut theme = Theme::breeze(dark || value("gtk-theme-name").is_some_and(|n| n.ends_with("-dark")));
        if let Some(font) = value("gtk-font-name").filter(|font| !font.is_empty()) {
            theme.font = font.trim_matches('"').replace(',', " ");
        }
        // 1024 times the dots per inch; -1 stands for the default.
        if let Some(dpi) = value("gtk-xft-dpi").and_then(|v| v.parse::<f64>().ok()).filter(|v| *v > 0.0) {
            theme.dpi = (dpi / 1024.0).clamp(48.0, 480.0);
        }
        for line in styles.lines() {
            let Some(rest) = line.trim().strip_prefix("@define-color ") else { continue };
            let Some((name, value)) = rest.trim().split_once(char::is_whitespace) else { continue };
            let Some(colour) = colour(value.trim().trim_end_matches(';').trim()) else { continue };
            let place = match name.strip_suffix("_breeze").unwrap_or(name) {
                "theme_bg_color" => &mut theme.back,
                "theme_fg_color" => &mut theme.text,
                "theme_base_color" => &mut theme.base,
                "theme_button_background_normal" => &mut theme.button,
                "borders" => &mut theme.border,
                "theme_selected_bg_color" => &mut theme.accent,
                "error_color" => &mut theme.error,
                "success_color" => &mut theme.success,
                _ => continue,
            };
            *place = colour;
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

    #[test]
    fn colours_and_font_come_from_the_desktop() {
        let theme = Theme::from_texts(
            "[Settings]\ngtk-application-prefer-dark-theme=true\ngtk-font-name=Noto Sans,  20\ngtk-xft-dpi=196608\n",
            "@import 'colors.css';\n@define-color theme_bg_color_breeze #f6e6ee;\n\
             @define-color error_color_breeze rgb(255, 0, 51);\n@define-color theme_fg_color_breeze nonsense;\n",
        );
        assert_eq!((theme.back, theme.error), (rgb(0xf6e6ee), rgb(0xff0033)));
        assert_eq!(theme.text, rgb(0xfcfcfc), "what cannot be read stays as in Breeze");
        assert_eq!((theme.font.as_str(), theme.dpi), ("Noto Sans   20", 192.0));
        assert_eq!(Theme::from_texts("", ""), Theme::default());
    }

    #[test]
    fn weak_colours_are_taken_as_far_as_they_need_to_be_seen() {
        assert!((contrast(WHITE, BLACK) - 21.0).abs() < 0.01);
        for theme in [Theme::breeze(false), Theme::breeze(true)] {
            for weak in [theme.border, theme.accent, theme.back] {
                assert!(contrast(visible(weak, theme.back, theme.text, 3.0), theme.back) >= 3.0);
            }
            assert_eq!(visible(theme.text, theme.back, theme.accent, 3.0), theme.text, "strong stays");
        }
        for (ground, least) in [(ROSE, 4.5), (mix(ROSE, INK, 0.18), 4.5), (mix(ROSE, WHITE, 0.35), 4.5)] {
            assert!(contrast(INK, ground) >= least);
        }
    }

    #[test]
    fn mixing_goes_from_the_first_to_the_second() {
        assert_eq!(mix(WHITE, BLACK, 0.0), WHITE);
        assert_eq!(mix(WHITE, BLACK, 1.0), BLACK);
        assert_eq!(mix(rgb(0x000000), rgb(0xff0000), 0.5)[0], 0.5);
    }
}
