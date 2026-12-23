//! The text of a script as the app shows it, to be read and copied but not written: in the
//! dialog of Options ▸ Post Processing, and in the details of what a script made.

use std::io::Read;
use std::path::{Path, PathBuf};

use egui::{CornerRadius, Margin, RichText, Ui};

use super::ScriptKind;
use crate::carbon;

/// A file longer than this is not shown.
const MOST: u64 = 256 * 1024;

/// The files of the scripts in a folder: those the host reads as scripts, in its order, each
/// after the folder of its kind.
pub fn scripts_in(folder: &Path) -> std::io::Result<Vec<String>> {
    std::fs::read_dir(folder)?;
    let mut all = Vec::new();
    for kind in ScriptKind::ALL.map(ScriptKind::folder) {
        // Not every one of them has to be there.
        let there = std::fs::read_dir(folder.join(kind)).into_iter().flatten().flatten();
        let names = there.filter_map(|e| e.file_name().into_string().ok()).filter(|name| {
            let python = Path::new(name).extension().is_some_and(|x| x.eq_ignore_ascii_case("py"));
            python && !name.starts_with(['_', '.'])
        });
        let mut names: Vec<String> = names.map(|name| format!("{kind}/{name}")).collect();
        names.sort();
        all.extend(names);
    }
    Ok(all)
}

/// The text of one script at a time, read when another is shown and not at every frame.
#[derive(Debug)]
pub struct Source {
    /// The file that was read, and the version of it that was asked for.
    of: Option<(PathBuf, u64)>,
    text: Result<String, String>,
}

impl Default for Source {
    fn default() -> Self {
        Source { of: None, text: Ok(String::new()) }
    }
}

impl Source {
    /// Have the text of `path`. It is read again for another `version`.
    pub fn read(&mut self, path: &Path, version: u64) {
        if self.of.as_ref().is_some_and(|(p, v)| p == path && *v == version) {
            return;
        }
        self.of = Some((path.to_owned(), version));
        self.text = text_of(path).map_err(|e| format!("{} cannot be read: {e}", path.display()));
    }

    /// What is shown: the script, or why it is not.
    pub fn text(&self) -> Result<&str, &str> {
        self.text.as_deref().map_err(String::as_str)
    }

    /// The text in a field `height` tall, or only as tall as it is where it may `shrink`: it
    /// scrolls both ways, and what is in it can be selected and copied.
    pub fn show(&self, ui: &mut Ui, id: &str, height: f32, shrink: bool) -> egui::Response {
        let fill = ui.visuals().widgets.inactive.weak_bg_fill;
        let frame = egui::Frame::new().fill(fill).corner_radius(CornerRadius::ZERO);
        let shown = frame.show(ui, |ui| {
            // On the field's own ground, and so is the track of the scroll bars.
            let v = ui.visuals_mut();
            v.text_edit_bg_color = Some(fill);
            v.extreme_bg_color = fill;
            egui::ScrollArea::both()
                .id_salt((id, "scroll"))
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink([false, shrink])
                .show(ui, |ui| match self.text() {
                    Ok(mut text) => {
                        let view = egui::TextEdit::multiline(&mut text)
                            .id_salt(id)
                            .font(carbon::mono(carbon::LABEL))
                            .desired_width(f32::INFINITY)
                            .desired_rows(1)
                            .frame(egui::Frame::new().inner_margin(Margin::same(8)));
                        ui.add(view);
                    }
                    Err(why) => {
                        egui::Frame::new().inner_margin(Margin::same(8)).show(ui, |ui| {
                            let why = RichText::new(why)
                                .size(carbon::LABEL)
                                .color(carbon::of(ui).text_error);
                            ui.add(egui::Label::new(why).wrap());
                        });
                    }
                });
        });
        shown.response
    }
}

fn text_of(path: &Path) -> Result<String, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.take(MOST + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MOST {
        return Err(format!("it is longer than {}", crate::text::bytes(MOST)));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scripts_of_a_folder_are_listed_and_read() {
        let name = format!("multi-viewer sources {}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        assert!(scripts_in(&folder).is_err(), "there is no such folder yet");
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(scripts_in(&folder).unwrap(), Vec::<String>::new());
        std::fs::create_dir_all(folder.join("analysis")).unwrap();
        std::fs::create_dir_all(folder.join("timeseries")).unwrap();
        let files = ["old.py", "analysis/a.py", "timeseries/b.py", "timeseries/a.PY"];
        let others = ["timeseries/_shared.py", "timeseries/.hidden.py", "timeseries/README.md"];
        for name in files.into_iter().chain(others) {
            std::fs::write(folder.join(name), name).unwrap();
        }
        let found = ["timeseries/a.PY", "timeseries/b.py", "analysis/a.py"];
        assert_eq!(scripts_in(&folder).unwrap(), found);

        let mut source = Source::default();
        let path = folder.join("timeseries/b.py");
        source.read(&path, 1);
        assert_eq!(source.text(), Ok("timeseries/b.py"));
        // Changed, it is read again once that is asked for.
        std::fs::write(&path, "changed").unwrap();
        source.read(&path, 1);
        assert_eq!(source.text(), Ok("timeseries/b.py"));
        source.read(&path, 2);
        assert_eq!(source.text(), Ok("changed"));
        source.read(&folder.join("gone.py"), 2);
        assert!(source.text().is_err_and(|why| why.contains("gone.py")));
        std::fs::write(&path, vec![b'#'; MOST as usize + 1]).unwrap();
        source.read(&path, 3);
        assert!(source.text().is_err_and(|why| why.contains("longer than 256.0 KiB")));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
