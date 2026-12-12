//! Every character the UI writes has a glyph in the fonts it ships with. egui draws a box
//! for one that has none -- easy to miss on screen, and egui 0.37 moved the symbol fonts
//! behind a feature.

use egui::FontId;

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

#[test]
fn every_character_the_ui_writes_has_a_glyph() {
    let ctx = egui::Context::default();
    ctx.run_ui(egui::RawInput::default(), |_| {}).drop_without_applying_deltas();
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    let mut missing = Vec::new();
    let mut checked = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let source = std::fs::read_to_string(&path).unwrap();
        for lit in literals(&source) {
            for c in lit.chars().filter(|c| !c.is_ascii()) {
                checked += 1;
                for font in [FontId::proportional(13.0), FontId::monospace(13.0)] {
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
