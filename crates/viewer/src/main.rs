//! multi-viewer: time series from MDF, RPC III, Parquet, HDF5 and CSV files, plotted together.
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

use multi_viewer::{about, app, carbon, console, crash, files, i18n, self_test, settings};

/// The logo, for the window's entry in a task bar: `packaging/multi-viewer.svg` at 256 px.
const ICON: &[u8] = include_bytes!("../../../packaging/multi-viewer.png");

const USAGE: &str = "\
usage: multi-viewer [FILE…]
       multi-viewer --self-test [TESTDATA-DIR]
       multi-viewer --version
       multi-viewer --licenses

Opens MDF 3/4, RPC III, Parquet, HDF5 and CSV files and plots their time series.

On Linux it runs on Wayland where there is one. MULTI_VIEWER_BACKEND=x11 has it run on
X11, or through XWayland, where it is less sharp on a screen that is scaled by a fraction.
";

/// Have the memory a frame gives back kept for the next, up to this much. The triangles of a hundred
/// series are some 50 MB, which glibc otherwise hands to the system and asks for again in every
/// frame: half of what such a frame takes.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn keep_memory() {
    const KEPT: libc::c_int = 128 << 20;
    // SAFETY: two settings of the allocator, before there is another thread. If it has none such,
    // nothing is set.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, KEPT);
        libc::mallopt(libc::M_TRIM_THRESHOLD, KEPT);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn keep_memory() {}

fn main() -> eframe::Result {
    keep_memory();
    console::attach();
    crash::keep_log();
    // Files may have names that are no text.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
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
    if let Some(bad) = args.iter().find(|a| a.as_encoded_bytes().starts_with(b"--")) {
        eprintln!("multi-viewer: unknown option {}\n\n{USAGE}", bad.display());
        std::process::exit(2);
    }
    i18n::set_system();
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
        ..Default::default()
    };
    run(options, move |cc| {
        // Before the first frame, so that it is set in IBM Plex already.
        carbon::install(&cc.egui_ctx);
        let mut app = app::App::new();
        let kept = cc.storage.and_then(|s| s.get_string(settings::KEY));
        app.take_settings(settings::Kept::in_folder(files::data_folder(false)), kept);
        let scripts = app.settings.post.folder();
        if let Err(e) = multi_viewer::post::first_start(&scripts) {
            eprintln!("multi-viewer: {}: {e}", scripts.display());
        }
        app.jobs.set_repaint(cc.egui_ctx.clone());
        app.keep_maps_in(multi_viewer::geo::maps::default_folder());
        for p in paths {
            app.open(p);
        }
        app
    })
}

/// Show the window until it is closed, and in it what `make` makes.
#[cfg(not(target_os = "linux"))]
fn run(
    options: eframe::NativeOptions,
    make: impl FnOnce(&eframe::CreationContext<'_>) -> app::App,
) -> eframe::Result {
    eframe::run_native(
        "multi-viewer",
        options,
        Box::new(|cc| {
            #[cfg(windows)]
            bare(cc);
            Ok(Box::new(make(cc)))
        }),
    )
}

/// Have Windows leave the window as it is drawn: without the shadow, for which it keeps a line at
/// the top that is not drawn on, without a line around it, and with the corners it has. Windows 10
/// knows only the first, and does none of the others.
#[cfg(windows)]
fn bare(cc: &eframe::CreationContext<'_>) {
    use winit::platform::windows::{CornerPreference, WindowExtWindows};
    let Some(window) = cc.winit_window() else { return };
    window.set_undecorated_shadow(false);
    window.set_corner_preference(CornerPreference::DoNotRound);
    window.set_border_color(None);
}

/// Show the window until it is closed, and in it what `make` makes: on Wayland where there is one,
/// or on what `MULTI_VIEWER_BACKEND` says. What files are dropped on under Wayland is to be there
/// before the window is, and to go before the connection to the compositor does.
#[cfg(target_os = "linux")]
fn run(
    options: eframe::NativeOptions,
    make: impl FnOnce(&eframe::CreationContext<'_>) -> app::App,
) -> eframe::Result {
    use multi_viewer::wayland::{self, DropTarget};
    use winit::platform::run_on_demand::EventLoopExtRunOnDemand;
    use winit::platform::wayland::{EventLoopBuilderExtWayland, WindowExtWayland};
    use winit::platform::x11::EventLoopBuilderExtX11;
    use winit::raw_window_handle::{HasDisplayHandle, RawDisplayHandle};

    let mut builder = winit::event_loop::EventLoop::<eframe::UserEvent>::with_user_event();
    match std::env::var("MULTI_VIEWER_BACKEND").unwrap_or_default().to_lowercase().as_str() {
        "wayland" => builder.with_wayland(),
        "x11" => builder.with_x11(),
        _ => &mut builder,
    };
    let mut event_loop = builder.build()?;
    let display = match event_loop.owned_display_handle().display_handle().map(|h| h.as_raw()) {
        Ok(RawDisplayHandle::Wayland(h)) => Some(h.display.as_ptr()),
        _ => None,
    };
    // SAFETY: the event loop, whose connection it is, is dropped after the target.
    let target = display.and_then(|display| unsafe { DropTarget::new(display) });
    let icon = options.viewport.icon.clone();
    let drops = target.as_ref().map(|target| target.drops.clone());
    let mut shown = false;
    let mut window = eframe::create_native(
        "multi-viewer",
        options,
        Box::new(|cc| {
            shown = true;
            let toplevel = cc.winit_window().and_then(|window| window.xdg_toplevel());
            if let ((Some(display), Some(toplevel)), Some(icon)) = ((display, toplevel), icon) {
                // SAFETY: there is the window, and the event loop whose connection it is on.
                // Where no icon can be set, there is the one of the installed application or none.
                let _ = unsafe { wayland::set_icon(display, toplevel.as_ptr(), &icon) };
            }
            let mut app = make(cc);
            if let Some(drops) = drops {
                drops.seen_by(&cc.egui_ctx);
                app.drops = Some(drops);
            }
            Ok(Box::new(app))
        }),
        &event_loop,
    );
    event_loop.run_app_on_demand(&mut window)?;
    drop(window);
    drop(target);
    if !shown {
        // eframe says why only to a log, which there is none of.
        eprintln!("multi-viewer: no window with OpenGL can be made here");
        std::process::exit(1);
    }
    Ok(())
}
