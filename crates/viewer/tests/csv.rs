//! CSV files in the viewer: opened, plotted over their time, and read again another way.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::{Pos2, RawInput, Rect, Vec2};
use multi_viewer::app::{Action, App, Selection, SeriesData};
use multi_viewer::files::{FileId, FileKind, SeriesKey, Status};
use tsio::Layout;

struct Run {
    ctx: egui::Context,
    app: App,
}

impl Run {
    fn frame(&mut self) {
        let size = Vec2::new(1500.0, 900.0);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            ..RawInput::default()
        };
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.draw(ui)).drop_without_applying_deltas();
    }

    fn settle(&mut self) {
        let start = Instant::now();
        self.frame();
        while self.app.jobs.busy() > 0
            || self.app.files.iter().any(|f| matches!(f.status, Status::Opening | Status::Loading))
            || self.app.data.values().any(|d| matches!(d, SeriesData::Loading))
            || self.app.pane.building()
        {
            self.frame();
            assert!(start.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(1));
        }
        self.frame();
    }

    fn act(&mut self, action: Action) {
        self.app.act(action);
        self.settle();
    }

    fn series(&self, file: FileId, name: &str) -> SeriesKey {
        let ds = self.app.dataset(file).unwrap();
        let s = ds.series.iter().find(|s| s.name == name);
        SeriesKey { file, series: s.unwrap_or_else(|| panic!("no {name}")).id }
    }

    /// The time of a plotted series, and its values.
    fn plotted(&self, key: SeriesKey) -> (Option<[f64; 2]>, Vec<f64>) {
        match &self.app.data[&key] {
            SeriesData::Ready(p) => (p.x_range, p.y().to_vec()),
            _ => panic!("it is not there"),
        }
    }
}

#[test]
fn a_table_is_opened_plotted_and_read_another_way() {
    let mut run = Run { ctx: egui::Context::default(), app: App::new() };
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("drive.csv");
    let rows = ["Zeit;Weg;Tempo [km/h]", "0,0;10;1,5", "0,5;20;2,5", "1,0;40;3,5"];
    std::fs::write(&path, rows.join("\r\n")).unwrap();
    let file = run.app.open(path);
    run.settle();
    let f = run.app.file(file).unwrap();
    assert_eq!((f.status.clone(), f.format()), (Status::Ready, Some(FileKind::Csv)));

    let speed = run.series(file, "Tempo");
    run.act(Action::Plot(speed));
    assert_eq!(run.plotted(speed), (Some([0.0, 1.0]), vec![1.5, 2.5, 3.5]));
    assert_eq!(run.app.label(speed), "Tempo [km/h]");

    // The panel on the right has what the file is and which column is the time; another can be.
    run.act(Action::Select(Selection::File(file)));
    run.act(Action::Reopen(file, Layout::Wide { time: Some("Weg".into()) }));
    let speed = run.series(file, "Tempo");
    run.act(Action::Plot(speed));
    assert_eq!(run.plotted(speed).0, Some([10.0, 40.0]));
}
