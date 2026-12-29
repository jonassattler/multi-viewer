//! The file dialogs of the system. Each is asked on a thread of its own, or the window would not
//! be drawn meanwhile, but the viewer waits for it as if it were one of its own: it is under a
//! modal that says so, and hears no key and takes no file until something was chosen or nothing.
//!
//! Where the system has it, the dialog belongs to the viewer's window and stays over it. One that
//! is lost all the same, or never answers, can be given up: what it says later is not heard.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use egui::{Event, Key, Rect, Ui};

use crate::app::App;
use crate::carbon::{self, Button};
use crate::tr;

/// Whether one is open, for all who ask with it: there is no more than one at a time.
#[derive(Clone, Default)]
pub struct Dialogs {
    /// The number of the one that is open; 0 while there is none.
    open: Arc<AtomicU64>,
    asked: Arc<AtomicU64>,
    /// One of the viewer's window, for all others to be made of.
    ours: Arc<Mutex<Option<rfd::FileDialog>>>,
}

/// One that is open, until this is dropped.
pub(crate) struct Asking {
    open: Arc<AtomicU64>,
    number: u64,
}

impl Asking {
    /// Whether nobody waits for its answer any more.
    pub fn given_up(&self) -> bool {
        self.open.load(Ordering::SeqCst) != self.number
    }
}

impl Drop for Asking {
    fn drop(&mut self) {
        // Another one may be open by now, if this one was given up.
        let _ = self.open.compare_exchange(self.number, 0, Ordering::SeqCst, Ordering::SeqCst);
    }
}

impl Dialogs {
    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::SeqCst) != 0
    }

    /// Go on without the one that is open.
    pub fn give_up(&self) {
        self.open.store(0, Ordering::SeqCst);
    }

    /// Have them belong to this window from now on.
    pub fn belong_to(&self, window: &eframe::Frame) {
        let mut ours = self.ours.lock().unwrap_or_else(|e| e.into_inner());
        ours.get_or_insert_with(|| rfd::FileDialog::new().set_parent(window));
    }

    /// One to be asked; None while another is open.
    pub(crate) fn begin(&self) -> Option<(rfd::FileDialog, Asking)> {
        let number = self.asked.fetch_add(1, Ordering::SeqCst) + 1;
        self.open.compare_exchange(0, number, Ordering::SeqCst, Ordering::SeqCst).ok()?;
        let asking = Asking { open: self.open.clone(), number };
        let ours = self.ours.lock().unwrap_or_else(|e| e.into_inner());
        Some((ours.clone().unwrap_or_default(), asking))
    }
}

/// While one is open, hear nothing that is meant for it, or for what is under the modal: no key but
/// those that get to its button and press it, and no file that is dropped.
pub(crate) fn hold_input(ui: &Ui) {
    ui.input_mut(|i| {
        i.raw.dropped_files.clear();
        i.raw.hovered_files.clear();
        i.events.retain(|event| match event {
            Event::Key { key, .. } => matches!(key, Key::Tab | Key::Enter | Key::Space),
            Event::Text(_) | Event::Paste(_) | Event::Copy | Event::Cut | Event::Ime(_) => false,
            _ => true,
        });
    });
}

const WIDTH: f32 = 400.0;

/// Say what the viewer waits for, over everything else. Where the button is that goes on without.
pub(crate) fn window(ui: &Ui, app: &mut App) -> Option<Rect> {
    if !app.jobs.dialogs().is_open() {
        return None;
    }
    let modal = carbon::modal(ui.ctx(), "file dialog", WIDTH, |ui| {
        let margin = egui::Margin { left: 16, right: 16, top: 16, bottom: 48 };
        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            // It has no ×: that would seem to close the dialog, which only that itself can.
            ui.set_width(ui.available_width());
            carbon::modal_heading(ui, tr!("chrome-asks"));
            ui.add(egui::Label::new(tr!("chrome-asks-about")).wrap());
        });
        let [leave] =
            carbon::button_row(ui, WIDTH, [(Button::secondary(tr!("common-cancel")), true)]);
        leave
    });
    if modal.inner.clicked() {
        app.jobs.dialogs().give_up();
        app.export.doing = None;
    }
    Some(modal.inner.rect)
}
