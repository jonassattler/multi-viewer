//! Which language the system is in.

use std::sync::OnceLock;

use super::Lang;

static SYSTEM: OnceLock<Lang> = OnceLock::new();

/// Find out what the system speaks: once, and by the program itself. Tests do not, and are in English
/// on every computer.
pub fn set_system() {
    let _ = SYSTEM.set(among(sys_locale::get_locales()));
}

/// What it speaks, or English where nobody asked.
pub fn system() -> Lang {
    SYSTEM.get().copied().unwrap_or_default()
}

/// The first of what the user prefers that there is; English if there is none.
fn among(preferred: impl Iterator<Item = String>) -> Lang {
    preferred.into_iter().find_map(|code| Lang::of(&code)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_language_there_is_counts() {
        let of = |codes: &[&str]| among(codes.iter().map(|&c| c.to_owned()));
        for german in
            ["de", "de-DE", "de-AT", "de-CH", "de_CH.UTF-8", "DE-li", "de-Latn-CH", "de@euro"]
        {
            assert_eq!(of(&[german]), Lang::GERMAN, "{german}");
        }
        for other in ["en-GB", "en", "fr-CH", "gsw", "C", "C.UTF-8", "POSIX", "", "d", "den", "-de"]
        {
            assert_eq!(of(&[other]), Lang::ENGLISH, "{other}");
        }
        assert_eq!(of(&["fr-CH", "de-CH", "en-US"]), Lang::GERMAN);
        assert_eq!(of(&["en-US", "de-DE"]), Lang::ENGLISH);
        assert_eq!(of(&[]), Lang::ENGLISH);
    }
}
