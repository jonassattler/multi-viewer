//! Settings with numbers in them that nobody would set. They are read at every start, so one that
//! the viewer cannot draw with would keep it from ever starting again.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use egui::{Pos2, RawInput, Rect, Vec2};
use multi_viewer::app::{Action, App};
use multi_viewer::files::{SeriesKey, Status};
use multi_viewer::layout::GroupMode;
use multi_viewer::settings::Settings;

struct Window {
    ctx: egui::Context,
    app: App,
    time: f64,
}

impl Window {
    /// Draw one, of so many shapes.
    fn frame(&mut self) -> usize {
        self.time += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1500.0, 900.0))),
            time: Some(self.time),
            max_texture_side: Some(16_384),
            ..RawInput::default()
        };
        let app = &mut self.app;
        let output = self.ctx.run_ui(input, |ui| app.draw(ui));
        let shapes = output.shapes.len();
        output.drop_without_applying_deltas();
        shapes
    }

    fn settle(&mut self) {
        let start = Instant::now();
        let mut idle = 0;
        while idle < 3 && start.elapsed() < Duration::from_secs(20) {
            let opening = self
                .app
                .files
                .iter()
                .any(|f| matches!(f.status, Status::Opening | Status::Loading));
            let busy = opening || self.app.jobs.busy() > 0 || self.app.pane.building();
            idle = if busy { 0 } else { idle + 1 };
            self.frame();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// With plots under these settings, and in every dialog for them. How many of those were drawn.
    fn draw(&mut self, settings: Settings) -> usize {
        let mut drawn = 0;
        self.app.set_settings(settings);
        self.frame();
        let plots = self.frame();
        for n in 0..8 {
            let app = &mut self.app;
            let now = &app.settings;
            match n {
                0 => app.units_draft = Some(now.units.clone()),
                1 => app.controls_draft = Some(now.controls),
                2 => app.plot_settings_draft = Some(multi_viewer::plot_settings::Draft::new(now)),
                3 => app.locale_draft = Some(multi_viewer::locale_settings::Draft::new(now)),
                4 => app.watermark_draft = Some(now.watermark.clone()),
                5 => app.act(Action::PostDialog),
                6 => app.left_panel_draft = Some(now.left_panel),
                _ => app.act(Action::ExportAll),
            }
            // One that is asked for is there a frame later.
            self.frame();
            self.frame();
            let with_dialog = self.frame();
            drawn += usize::from(with_dialog > plots + 10);
            let app = &mut self.app;
            (app.units_draft, app.controls_draft, app.plot_settings_draft) = (None, None, None);
            (app.locale_draft, app.watermark_draft, app.left_panel_draft) = (None, None, None);
            (app.post.draft, app.export.window) = (None, None);
        }
        drawn
    }
}

/// Where the numbers are in settings as they are written, but for those in texts.
fn numbers(text: &str) -> Vec<std::ops::Range<usize>> {
    let (mut out, mut quoted) = (Vec::new(), false);
    let mut from = None;
    let mut before = ' ';
    for (i, c) in text.char_indices() {
        let part = c.is_ascii_digit() || (from.is_some() && matches!(c, '.' | 'e' | '-'));
        let begins = part || (c == '-' && from.is_none());
        match from {
            None if begins && !quoted && !before.is_alphanumeric() && before != '_' => {
                from = Some(i)
            }
            Some(start) if !part => {
                out.push(start..i);
                from = None;
            }
            _ => {}
        }
        quoted ^= c == '"' && before != '\\';
        before = c;
    }
    out
}

/// A window with a file, plots, several series in one, and paths.
fn window(settings: &Settings) -> Window {
    let mut window = Window { ctx: egui::Context::default(), app: App::new(), time: 0.0 };
    window.app.set_settings(settings.clone());
    let testdata = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/generated");
    window.app.open(testdata.join("geo/bremen.h5"));
    window.settle();
    let file = &window.app.files[0];
    let ds = file.dataset.clone().expect("it is open");
    let some: Vec<SeriesKey> =
        ds.series.iter().take(4).map(|s| SeriesKey { file: file.id, series: s.id }).collect();
    for &key in &some {
        window.app.act(Action::Plot(key));
    }
    window.app.act(Action::PlotGroup(some, GroupMode::Shared));
    window.settle();
    window
}

#[test]
fn whatever_number_is_in_the_settings_the_viewer_is_drawn() {
    const ODD: [&str; 11] =
        ["0", "-1", "1", "255", "65535", "4294967295", "-1e308", "1e308", "1e-300", "NaN", "inf"];
    let folder = std::env::temp_dir().join(format!("multi-viewer odd {}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut settings = Settings::default();
    settings.post.folder = folder.join("scripts").display().to_string();
    settings.post.python = folder.join("none").display().to_string();
    settings.ai.folder = folder.join("llm").display().to_string();
    settings.watermark.text = "Draft".to_owned();
    settings.watermark.enabled = true;

    let text = ron::to_string(&settings).unwrap();
    let places = numbers(&text);
    assert!(places.len() > 15, "{} numbers in {text}", places.len());
    // Not every number is one that can be read there.
    let with = |place: &std::ops::Range<usize>, number: &str| {
        let text = [&text[..place.start], number, &text[place.end..]].concat();
        ron::from_str::<Settings>(&text).ok()
    };
    let all: Vec<_> = places.iter().flat_map(|place| ODD.map(|number| (place, number))).collect();
    let (tried, failed) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for some in all.chunks(all.len().div_ceil(8)) {
            let (settings, text, with) = (&settings, &text, &with);
            let (tried, failed) = (&tried, &failed);
            s.spawn(move || {
                let mut window = window(settings);
                assert_eq!(window.draw(settings.clone()), 8, "there are dialogs that do not open");
                for (place, number) in some {
                    let Some(settings) = with(place, number) else { continue };
                    tried.fetch_add(1, Ordering::Relaxed);
                    if catch_unwind(AssertUnwindSafe(|| window.draw(settings))).is_err() {
                        let around = &text[place.start.saturating_sub(40)..place.start];
                        failed.lock().unwrap().push(format!("{around}{number}"));
                    }
                }
            });
        }
    });
    let _ = std::fs::remove_dir_all(&folder);
    let failed = failed.into_inner().unwrap();
    assert!(failed.is_empty(), "{} of {tried:?}: {failed:#?}", failed.len());
    assert!(tried.into_inner() > 100);
}
