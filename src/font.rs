//! The font of the window: Atkinson Hyperlegible, which Amsel brings, unless `font=` under
//! `[window]` in amsel.conf names the desktop's own or OpenDyslexic. Nothing is loaded from the
//! network; letters a font lacks come from the desktop's font.

use std::ffi::{CString, OsString, c_char, c_int, c_void};
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::Once;

use gettextrs::gettext;

use crate::page;

// Part of fontconfig, which pango stands on anyway.
#[link(name = "fontconfig")]
unsafe extern "C" {
    fn FcConfigAppFontAddDir(config: *mut c_void, folder: *const c_char) -> c_int;
}

/// Beside an installed program in `share`, beside a built one in the folder of the sources: a test
/// built by Cargo 1.101 lies seven folders below it.
pub fn folder() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let installed = program.parent()?.parent()?.join("share/amsel/fonts");
    let sources = program.ancestors().skip(1).take(7).map(|above| above.join("fonts/font"));
    std::iter::once(installed).chain(sources).find(|folder| folder.join("atkinson_400.ttf").is_file())
}

/// Lets this process, and no other, use the fonts Amsel brings. Needed before the first letter.
pub fn bring() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let Some(folder) = folder() else { return };
        let Ok(folder) = CString::new(folder.into_os_string().into_vec()) else { return };
        // SAFETY: no config stands for the current one, and the path is only read.
        unsafe { FcConfigAppFontAddDir(std::ptr::null_mut(), folder.as_ptr()) };
    });
}

/// The font amsel.conf names. It is read before the window is restricted, which closes the
/// settings of Amsel to it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Font {
    #[default]
    Atkinson,
    System,
    OpenDyslexic,
}

impl Font {
    /// What the settings name. `Err` holds a value which names no font.
    fn named(settings: &str) -> Result<Font, &str> {
        match page::setting(settings, "window", "font") {
            None | Some("atkinson") => Ok(Font::Atkinson),
            Some("system") => Ok(Font::System),
            Some("opendyslexic") => Ok(Font::OpenDyslexic),
            Some(other) => Err(other),
        }
    }

    /// What the settings of this user name; a wrong value is told and left aside.
    pub fn chosen(env: impl Fn(&str) -> Option<OsString>) -> Font {
        let file = page::config_file(env);
        let settings = file.as_ref().and_then(|file| std::fs::read(file).ok()).unwrap_or_default();
        Font::named(&String::from_utf8_lossy(&settings)).unwrap_or_else(|value| {
            let what =
                gettext("“font” under [window] in {} needs atkinson, system or opendyslexic, not “{}”.");
            let file = file.unwrap_or_default().display().to_string();
            eprintln!("amsel: {}", what.replacen("{}", &file, 1).replacen("{}", value, 1));
            Font::default()
        })
    }

    /// The fonts of a window as pango reads them, such as “Noto Sans 10”, with this one before the
    /// desktop's.
    pub fn before(self, desktop: &str) -> String {
        match self {
            Font::Atkinson => format!("Atkinson Hyperlegible,{desktop}"),
            Font::System => desktop.to_string(),
            Font::OpenDyslexic => format!("OpenDyslexic,{desktop}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pangocairo::pango::{self, prelude::*};

    #[test]
    fn atkinson_unless_the_settings_name_another() {
        let with = |value: &str| Font::named(&format!("[window]\nfont={value}\n")).ok();
        assert_eq!(Font::named("[call]\nfont=system\n"), Ok(Font::Atkinson));
        assert_eq!(with("atkinson"), Some(Font::Atkinson));
        assert_eq!(with("system"), Some(Font::System));
        assert_eq!(with("opendyslexic"), Some(Font::OpenDyslexic));
        assert_eq!(Font::named("[window]\nfont=comic\n"), Err("comic"));
        assert_eq!(Font::Atkinson.before("Sans 10"), "Atkinson Hyperlegible,Sans 10");
        assert_eq!(Font::System.before("Sans 10"), "Sans 10");
        assert_eq!(Font::OpenDyslexic.before("Sans 10"), "OpenDyslexic,Sans 10");
    }

    #[test]
    fn the_fonts_which_amsel_brings_are_found() {
        bring();
        let context = pangocairo::FontMap::default().create_context();
        for name in ["Atkinson Hyperlegible", "OpenDyslexic"] {
            let wanted = pango::FontDescription::from_string(&format!("{name} 10"));
            let found = context.load_font(&wanted).and_then(|font| font.describe().family());
            assert_eq!(found.as_deref(), Some(name));
        }
    }
}
