//! Every character the UI writes has a glyph in the fonts it ships with: IBM Plex, which the
//! plots are set in too, with egui's own fonts behind it -- and in egui's own alone, for
//! whatever is written in no font of Carbon's. egui draws a box for one that has none -- easy
//! to miss on screen, and egui 0.37 moved the symbol fonts behind a feature.

use std::path::{Path, PathBuf};

use egui::FontId;
use multi_viewer::carbon;

/// The contents of the string literals in Rust source, roughly: enough to find the
/// characters a UI writes.
fn literals(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = source.chars().peekable();
    let mut in_comment = false;
    let mut previous = '\0';
    while let Some(c) = chars.next() {
        if in_comment {
            if c == '\n' {
                in_comment = false;
            }
        } else if c == '/' && chars.peek() == Some(&'/') {
            in_comment = true;
        } else if c == '\'' && previous != '\\' {
            // A char literal such as '"' must not open a string.
            let mut lit = String::new();
            let mut ahead = chars.clone();
            let mut closed = false;
            for k in ahead.by_ref().take(12) {
                if k == '\'' {
                    closed = true;
                    break;
                }
                lit.push(k);
            }
            if closed && lit.chars().count() <= 10 && !lit.contains(' ') {
                chars = ahead;
                out.push(lit);
            }
        } else if c == '"' {
            let mut lit = String::new();
            let mut escaped = false;
            for k in chars.by_ref() {
                if escaped {
                    escaped = false;
                } else if k == '\\' {
                    escaped = true;
                } else if k == '"' {
                    break;
                }
                lit.push(k);
            }
            out.push(lit);
        }
        previous = c;
    }
    out
}

/// The Rust files in a folder and those below it.
fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_character_the_ui_writes_has_a_glyph() {
    // In the fonts the app sets -- IBM Plex, egui's own behind it -- which a context has from
    // the frame after they are set.
    let ctx = egui::Context::default();
    multi_viewer::carbon::install(&ctx);
    for _ in 0..2 {
        ctx.run_ui(egui::RawInput::default(), |_| {}).drop_without_applying_deltas();
    }
    let mut files = Vec::new();
    sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    assert!(files.iter().any(|f| f.ends_with("post/ui.rs")), "folders below are scanned too");
    let mut missing = Vec::new();
    let mut checked = 0;
    for path in files {
        let source = std::fs::read_to_string(&path).unwrap();
        for lit in literals(&source) {
            for c in lit.chars().filter(|c| !c.is_ascii()) {
                checked += 1;
                // The app's (Plex), and egui's own, which the plots write in.
                let fonts = [
                    carbon::sans(13.0),
                    carbon::semibold(13.0),
                    carbon::italic(&carbon::sans(13.0)),
                    carbon::italic(&carbon::semibold(13.0)),
                    carbon::mono(13.0),
                    FontId::proportional(13.0),
                    FontId::monospace(13.0),
                ];
                for font in fonts {
                    if !ctx.fonts_mut(|f| f.has_glyph(&font, c)) {
                        missing.push(format!(
                            "{} U+{:04X} in {:?} ({})",
                            c,
                            c as u32,
                            lit,
                            path.file_name().unwrap().to_string_lossy()
                        ));
                    }
                }
            }
        }
    }
    assert!(checked > 10, "the scan found too few characters to be working");
    missing.dedup();
    assert!(missing.is_empty(), "no glyph for:\n{}", missing.join("\n"));
}
