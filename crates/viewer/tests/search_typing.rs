//! Typing a search into the left panel, a key at a time, as a user does. A search that
//! found nothing once made the panel ask for more width with every key, until the plots had
//! none left and the time line's arithmetic panicked.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use multi_viewer::app::{Action, App, SeriesData};
use multi_viewer::channels::{By, Dimension};
use multi_viewer::files::{SeriesKey, Status};

fn frame(ctx: &egui::Context, app: &mut App, size: Vec2, events: Vec<Event>) {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        events,
        ..RawInput::default()
    };
    let out = ctx.run_ui(input, |ui| app.draw(ui));
    out.drop_without_applying_deltas();
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|x| {
            let x = x.to_string_lossy().to_lowercase();
            ["mf4", "mdf", "rsp", "parquet", "h5"].contains(&x.as_str())
        }) {
            out.push(p);
        }
    }
}

fn settle(ctx: &egui::Context, app: &mut App, size: Vec2) {
    let start = Instant::now();
    while app.jobs.busy() > 0
        || app
            .files
            .iter()
            .any(|f| matches!(f.status, Status::Opening | Status::Loading) || f.dbc_busy)
        || app.data.values().any(|d| matches!(d, SeriesData::Loading))
        || app.pane.building()
    {
        frame(ctx, app, size, vec![]);
        assert!(start.elapsed() < Duration::from_secs(120));
        std::thread::sleep(Duration::from_millis(2));
    }
    for _ in 0..3 {
        frame(ctx, app, size, vec![]);
    }
}

#[test]
fn typing_a_search_for_nothing() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata");
    let mut paths = Vec::new();
    files(&root, &mut paths);
    for size in [Vec2::new(1500.0, 900.0), Vec2::new(800.0, 500.0)] {
        let ctx = egui::Context::default();
        let mut app = App::new();
        app.tree.view.open(By::One(Dimension::File));
        frame(&ctx, &mut app, size, vec![]);
        for p in &paths {
            app.open(p.clone());
        }
        settle(&ctx, &mut app, size);
        // Decode the CAN logs with what they carry, and plot a few series.
        let ids: Vec<_> =
            app.files.iter().map(|f| (f.id, f.embedded_dbcs.first().cloned())).collect();
        for (id, dbc) in ids {
            if let Some((name, bytes)) = dbc {
                app.act(Action::ApplyDbc(id, name, multi_viewer::files::DbcSource::Bytes(bytes)));
            }
        }
        settle(&ctx, &mut app, size);
        let some: Vec<SeriesKey> = app
            .files
            .iter()
            .filter_map(|f| {
                let ds = f.dataset.as_ref()?;
                let s = ds.series.iter().find(|s| s.dtype.is_plottable() && s.len > 1)?;
                Some(SeriesKey { file: f.id, series: s.id })
            })
            .take(5)
            .collect();
        for k in some {
            app.act(Action::Plot(k));
        }
        settle(&ctx, &mut app, size);
        let plots = app.pane.last.stack.x_range();

        // Scroll the tree down, click into the search field, type.
        let tree = Pos2::new(120.0, size.y / 2.0);
        frame(&ctx, &mut app, size, vec![Event::PointerMoved(tree)]);
        for _ in 0..10 {
            frame(
                &ctx,
                &mut app,
                size,
                vec![Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: Vec2::new(0.0, -10.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: Modifiers::NONE,
                }],
            );
        }
        let at = app.tree.drawn.head.expect("the search is drawn").center();
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(&ctx, &mut app, size, vec![Event::PointerMoved(at)]);
        frame(&ctx, &mut app, size, vec![button(true)]);
        frame(&ctx, &mut app, size, vec![button(false)]);
        for c in "engine_xyz".chars() {
            frame(&ctx, &mut app, size, vec![Event::Text(c.to_string())]);
            settle(&ctx, &mut app, size);
            let now = app.pane.last.stack.x_range();
            assert!(
                (now.min - plots.min).abs() < 1.0 && (now.max - plots.max).abs() < 1.0,
                "the plots keep their width while {:?} is typed: {plots:?}, now {now:?}",
                app.tree.search
            );
        }
        assert_eq!(app.tree.search, "engine_xyz", "every key reached the search field");
        assert_eq!(app.tree.matches, 0);
        // Every file is still listed, closed, with nothing in it found.
        assert_eq!(app.files.len(), paths.len());
    }
}
