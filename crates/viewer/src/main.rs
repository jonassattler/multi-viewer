//! multi-viewer: time series from MDF, RPC III, Parquet and HDF5 files, plotted together.
//!
//! ```text
//! multi-viewer [FILE…]        open the files and show them
//! multi-viewer --self-test    open the test files, plot, group, zoom and check, headless
//! multi-viewer --version      say which version this is
//! multi-viewer --licenses     print its licence, and those of what it is made of
//! ```

// On Windows, no console beside the window. What is printed is seen to by `console`.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::io::Write;
use std::path::PathBuf;

use multi_viewer::{about, app, carbon, console, self_test, settings};

/// The logo, for the window's entry in a task bar: `packaging/multi-viewer.svg` at 256 px.
const ICON: &[u8] = include_bytes!("../../../packaging/multi-viewer.png");

const USAGE: &str = "\
usage: multi-viewer [FILE…]
       multi-viewer --self-test [TESTDATA-DIR]
       multi-viewer --version
       multi-viewer --licenses

Opens MDF 3/4, RPC III, Parquet and HDF5 files and plots their time series.

On Linux under Wayland it runs through XWayland when there is one, because only there
can files be dropped onto its window. MULTI_VIEWER_BACKEND=wayland runs it natively
(without drag and drop), MULTI_VIEWER_BACKEND=x11 always through X11.
";

fn main() -> eframe::Result {
    console::attach();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{USAGE}");
        return Ok(());
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("multi-viewer {}", about::VERSION);
        return Ok(());
    }
    if args.iter().any(|a| a == "--licenses") {
        // Not print!, which panics when a pager is closed before the end.
        let _ = write!(std::io::stdout(), "{}\n{}", about::LICENSE, about::THIRD_PARTY);
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "--self-test") {
        let dir = args.get(1).map(PathBuf::from).unwrap_or_else(self_test::default_dir);
        std::process::exit(i32::from(self_test::run(&dir) != 0));
    }
    if let Some(bad) = args.iter().find(|a| a.starts_with("--")) {
        eprintln!("multi-viewer: unknown option {bad}\n\n{USAGE}");
        std::process::exit(2);
    }
    let paths: Vec<PathBuf> = args.into_iter().map(PathBuf::from).collect();
    let icon = eframe::icon_data::from_png_bytes(ICON).expect("the logo is a PNG");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(icon)
            .with_inner_size([1500.0, 900.0])
            .with_min_inner_size([800.0, 500.0])
            .with_title("multi-viewer")
            .with_app_id("multi-viewer")
            .with_drag_and_drop(true)
            // The header is the title bar, with the window's buttons in it (chrome.rs).
            .with_decorations(false),
        event_loop_builder: backend(),
        ..Default::default()
    };
    eframe::run_native(
        "multi-viewer",
        options,
        Box::new(move |cc| {
            // Before the first frame, so that it is set in IBM Plex already.
            carbon::install(&cc.egui_ctx);
            let mut app = app::App::new();
            if let Some(s) = cc.storage.and_then(|s| eframe::get_value(s, settings::KEY)) {
                app.set_settings(settings::Settings::updated(s));
            }
            app.jobs.set_repaint(cc.egui_ctx.clone());
            app.keep_maps_in(multi_viewer::geo::maps::default_folder());
            for p in paths {
                app.open(p);
            }
            Ok(Box::new(app))
        }),
    )
}

/// The windowing system to run on. winit 0.30 hands a dropped file on under X11 only, so
/// under Wayland the window is an XWayland one when there is an X server to be had.
#[cfg(target_os = "linux")]
fn backend() -> Option<eframe::EventLoopBuilderHook> {
    use winit::platform::wayland::EventLoopBuilderExtWayland;
    use winit::platform::x11::EventLoopBuilderExtX11;
    let wanted = std::env::var("MULTI_VIEWER_BACKEND").unwrap_or_default().to_lowercase();
    let has = |var: &str| std::env::var_os(var).is_some_and(|v| !v.is_empty());
    match wanted.as_str() {
        "wayland" => Some(Box::new(|b| {
            b.with_wayland();
        })),
        "x11" => Some(Box::new(|b| {
            b.with_x11();
        })),
        _ if has("WAYLAND_DISPLAY") && has("DISPLAY") => Some(Box::new(|b| {
            b.with_x11();
        })),
        _ => None,
    }
}

#[cfg(not(target_os = "linux"))]
fn backend() -> Option<eframe::EventLoopBuilderHook> {
    None
}
