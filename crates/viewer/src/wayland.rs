//! What winit 0.30 does under X11 only, done under Wayland here, over the window's own connection to
//! the compositor: files that are dropped onto the window, and the icon it has in a task bar.
//!
//! A compositor tells the data devices of a seat what is dragged over a window. There can be many
//! of them on a connection, and which of them it tells is its own affair: KWin has the first one
//! there was, Mutter one end or the other of its list, wlroots all. The clipboard of egui makes one
//! too, which knows nothing of files. So there are two here, one from before that and one from
//! after it, and whichever is told of a drag first has it.
//!
//! All of it is on a thread of its own with its own queue of events: the window's is winit's.

use std::ffi::{c_void, OsString};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use wayland_client::backend::{Backend, ObjectId};
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::{
    delegate_noop, event_created_child, Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
};

use wayland_protocols::xdg::shell::client::xdg_toplevel::XdgToplevel;
use wayland_protocols::xdg::toplevel_icon::v1::client::xdg_toplevel_icon_manager_v1::{
    self, XdgToplevelIconManagerV1,
};
use wayland_protocols::xdg::toplevel_icon::v1::client::xdg_toplevel_icon_v1::XdgToplevelIconV1;

/// What files are offered as: where each is, a line each.
const FILES: &str = "text/uri-list";
/// How long another application may take to say which they are, and how much it may say.
const PATIENCE: Duration = Duration::from_secs(3);
const MOST: usize = 16 << 20;

/// What is dragged over the window, and was dropped on it, for the application to ask for in
/// every frame.
#[derive(Clone, Debug, Default)]
pub struct Drops(Arc<Shared>);

#[derive(Debug, Default)]
struct Shared {
    /// What is drawn again once something changes.
    ctx: OnceLock<egui::Context>,
    now: Mutex<Now>,
}

#[derive(Debug, Default)]
struct Now {
    over: bool,
    dropped: Vec<PathBuf>,
}

impl Drops {
    /// Have `ctx` draw a frame whenever files come, go, or are dropped.
    pub fn seen_by(&self, ctx: &egui::Context) {
        let _ = self.0.ctx.set(ctx.clone());
    }

    /// Whether files are held over the window.
    pub fn over(&self) -> bool {
        self.now(|now| now.over)
    }

    /// Those that were dropped since this was asked the last time.
    pub fn take(&self) -> Vec<PathBuf> {
        self.now(|now| std::mem::take(&mut now.dropped))
    }

    fn now<R>(&self, of: impl FnOnce(&mut Now) -> R) -> R {
        of(&mut self.0.now.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn change(&self, how: impl FnOnce(&mut Now)) {
        self.now(how);
        if let Some(ctx) = self.0.ctx.get() {
            ctx.request_repaint();
        }
    }
}

/// What files can be dropped on, as long as it is there.
#[derive(Debug)]
pub struct DropTarget {
    pub drops: Drops,
    /// Closed, it ends the thread.
    stop: Option<UnixStream>,
    thread: Option<JoinHandle<()>>,
}

impl DropTarget {
    /// One for all windows of a connection to a compositor; None where that has nothing that is
    /// dragged. To be made before the first window is: see above.
    ///
    /// # Safety
    ///
    /// `display` is a `wl_display` that lives for as long as this does.
    pub unsafe fn new(display: *mut c_void) -> Option<DropTarget> {
        // SAFETY: as the caller promises.
        let backend = unsafe { Backend::from_foreign_display(display.cast()) };
        let conn = Connection::from_backend(backend);
        let (stop, stopped) = UnixStream::pair().ok()?;
        let drops = Drops::default();
        let (ready, is_ready) = sync_channel(1);
        let to = drops.clone();
        let thread = std::thread::Builder::new()
            .name("dropped files".into())
            .spawn(move || {
                // Without this nothing can be dropped, and all the rest is as it was.
                let _ = watch(&conn, &stopped, to, &ready);
            })
            .ok()?;
        let target = DropTarget { drops, stop: Some(stop), thread: Some(thread) };
        // An error when the thread ended without being so.
        is_ready.recv().ok().map(|()| target)
    }
}

impl Drop for DropTarget {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

type Failure = Box<dyn std::error::Error>;

/// Listen to what is dragged until `stopped` is closed.
fn watch(
    conn: &Connection,
    stopped: &UnixStream,
    drops: Drops,
    ready: &SyncSender<()>,
) -> Result<(), Failure> {
    let (globals, mut queue): (_, EventQueue<Target>) = registry_queue_init(conn)?;
    let qh = queue.handle();
    let manager: WlDataDeviceManager = globals.bind(&qh, 1..=3, ())?;
    let seats = globals.contents().with_list(|all| {
        let seats = all.iter().filter(|g| g.interface == WlSeat::interface().name);
        seats.map(|g| globals.registry().bind::<WlSeat, _, _>(g.name, 1, &qh, ())).collect()
    });
    let mut target =
        Target { conn: conn.clone(), manager, seats, drops, held: None, spare: vec![] };
    target.listen(&qh, Which::First);
    queue.roundtrip(&mut target)?;
    ready.send(())?;
    loop {
        queue.dispatch_pending(&mut target)?;
        queue.flush()?;
        // None while there are more events to dispatch.
        let Some(reading) = queue.prepare_read() else { continue };
        let [there, stop] = wait([reading.connection_fd(), stopped.as_fd()], None)?;
        if stop {
            return Ok(());
        }
        if there {
            reading.read()?;
        }
    }
}

/// Wait until something can be read from one of them, or until `most` is over. From which.
fn wait<const N: usize>(
    from: [BorrowedFd<'_>; N],
    most: Option<Duration>,
) -> io::Result<[bool; N]> {
    let mut fds =
        from.map(|fd| libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLIN, revents: 0 });
    let most = most.map_or(-1, |most| i32::try_from(most.as_millis()).unwrap_or(i32::MAX));
    loop {
        // SAFETY: `fds` are N of them, each open for as long as `from` borrows it.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), N as libc::nfds_t, most) };
        if n >= 0 {
            return Ok(fds.map(|fd| fd.revents != 0));
        }
        let why = io::Error::last_os_error();
        if why.kind() != io::ErrorKind::Interrupted {
            return Err(why);
        }
    }
}

/// One of the two data devices of a seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    First,
    Last,
}

/// What is told of the drags.
struct Target {
    conn: Connection,
    manager: WlDataDeviceManager,
    /// Those that have no last device yet.
    seats: Vec<WlSeat>,
    drops: Drops,
    held: Option<Held>,
    /// Offers of the same drag to the other device: given back while that is under way, they would
    /// end it on some compositors.
    spare: Vec<WlDataOffer>,
}

/// What is held over the window.
struct Held {
    by: WlDataDevice,
    offer: WlDataOffer,
    files: bool,
}

/// What is said of an offer, by itself and one after the other.
#[derive(Debug)]
struct Offered {
    files: bool,
    action: DndAction,
}

impl Default for Offered {
    fn default() -> Offered {
        Offered { files: false, action: DndAction::None }
    }
}

type OfferData = Mutex<Offered>;

fn of_offer<R>(offer: &WlDataOffer, of: impl FnOnce(&Offered) -> R) -> Option<R> {
    let data = offer.data::<OfferData>()?;
    Some(of(&data.lock().unwrap_or_else(PoisonError::into_inner)))
}

impl Target {
    /// Make a data device for each seat.
    fn listen(&mut self, qh: &QueueHandle<Target>, which: Which) {
        for seat in &self.seats {
            self.manager.get_data_device(seat, qh, which);
        }
        if which == Which::Last {
            self.seats.clear();
        }
    }

    fn entered(&mut self, by: &WlDataDevice, serial: u32, offer: WlDataOffer) {
        if self.held.as_ref().is_some_and(|held| held.by != *by) {
            self.spare.push(offer);
            return;
        }
        self.left();
        let files = of_offer(&offer, |of| of.files).unwrap_or_default();
        offer.accept(serial, files.then(|| FILES.to_owned()));
        if files && offer.version() >= wl_data_offer::REQ_SET_ACTIONS_SINCE {
            // They are only read: they are to stay where they are.
            offer.set_actions(DndAction::Copy, DndAction::Copy);
        }
        self.held = Some(Held { by: by.clone(), offer, files });
        if files {
            self.drops.change(|now| now.over = true);
        }
    }

    /// What was held over the window is not any more.
    fn left(&mut self) {
        if let Some(held) = self.held.take() {
            held.offer.destroy();
            if held.files {
                self.drops.change(|now| now.over = false);
            }
        }
        for offer in self.spare.drain(..) {
            offer.destroy();
        }
    }

    fn dropped(&mut self) {
        let Some(Held { offer, files: true, .. }) = &self.held else { return self.left() };
        let paths = self.read(offer).map(|said| paths(&said)).unwrap_or_default();
        // To say so when nothing was to be done with them is an error, and the end of the
        // connection.
        let done = of_offer(offer, |of| of.action != DndAction::None).unwrap_or_default();
        if done && offer.version() >= wl_data_offer::REQ_FINISH_SINCE {
            offer.finish();
        }
        self.drops.change(|now| now.dropped.extend(paths));
        self.left();
    }

    /// Have the other application say what it drags.
    fn read(&self, offer: &WlDataOffer) -> Result<Vec<u8>, Failure> {
        let (mut from, to) = UnixStream::pair()?;
        offer.receive(FILES.to_owned(), to.as_fd());
        self.conn.flush()?;
        // It has its own of that now, and ends what it says by closing it.
        drop(to);
        let until = Instant::now() + PATIENCE;
        let mut said = Vec::new();
        let mut part = [0; 4096];
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let [there] = wait([from.as_fd()], Some(left))?;
            if !there || said.len() > MOST {
                return Err("it does not end".into());
            }
            match from.read(&mut part)? {
                0 => return Ok(said),
                n => said.extend(&part[..n]),
            }
        }
    }
}

/// The files of a `text/uri-list`: those that are on this computer.
fn paths(list: &[u8]) -> Vec<PathBuf> {
    let lines = list.split(|b| matches!(b, b'\r' | b'\n' | 0));
    lines.filter_map(|line| path(line.trim_ascii())).collect()
}

fn path(uri: &[u8]) -> Option<PathBuf> {
    let (scheme, rest) = uri.split_at_checked(5)?;
    if !scheme.eq_ignore_ascii_case(b"file:") {
        return None;
    }
    // There may be the name of a computer before the path, which is that of this one.
    let path = match rest.strip_prefix(b"//") {
        Some(rest) => &rest[rest.iter().position(|&b| b == b'/')?..],
        None => rest,
    };
    if path.first() != Some(&b'/') {
        return None;
    }
    let mut out = Vec::with_capacity(path.len());
    let mut at = 0;
    while let Some(&b) = path.get(at) {
        let hex = |i: usize| path.get(at + i).and_then(|&b| char::from(b).to_digit(16));
        match (b, hex(1), hex(2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                at += 3;
            }
            _ => {
                out.push(b);
                at += 1;
            }
        }
    }
    Some(PathBuf::from(OsString::from_vec(out)))
}

impl Dispatch<WlDataDevice, Which> for Target {
    fn event(
        target: &mut Target,
        device: &WlDataDevice,
        event: wl_data_device::Event,
        _: &Which,
        _: &Connection,
        qh: &QueueHandle<Target>,
    ) {
        let by = |held: &Option<Held>| held.as_ref().is_some_and(|held| held.by == *device);
        match event {
            wl_data_device::Event::Enter { serial, id: Some(offer), .. } => {
                target.entered(device, serial, offer);
            }
            wl_data_device::Event::Leave if by(&target.held) => target.left(),
            wl_data_device::Event::Drop if by(&target.held) => target.dropped(),
            wl_data_device::Event::Selection { id } => {
                // What is on the clipboard is none of this. But it is said to whoever has the
                // keyboard: there is a window, and the clipboard of egui was made with that.
                if let Some(offer) = id {
                    offer.destroy();
                }
                target.listen(qh, Which::Last);
            }
            _ => {}
        }
    }

    event_created_child!(Target, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, OfferData::default()),
    ]);
}

impl Dispatch<WlDataOffer, OfferData> for Target {
    fn event(
        _: &mut Target,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        data: &OfferData,
        _: &Connection,
        _: &QueueHandle<Target>,
    ) {
        let mut offered = data.lock().unwrap_or_else(PoisonError::into_inner);
        match event {
            wl_data_offer::Event::Offer { mime_type } => offered.files |= mime_type == FILES,
            wl_data_offer::Event::Action { dnd_action: WEnum::Value(action) } => {
                offered.action = action;
            }
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Target {
    fn event(
        _: &mut Target,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Target>,
    ) {
    }
}

delegate_noop!(Target: WlDataDeviceManager);
delegate_noop!(Target: ignore WlSeat);

// --- the icon -------------------------------------------------------------------------------

/// The sizes of the icon where the compositor has no wishes.
const SIZES: [u32; 5] = [16, 22, 32, 48, 64];

/// Give a window an icon. Without it a compositor has that of the application that is installed
/// under the window's name, and this one is started from wherever it is. An error where the
/// compositor takes none from a window: then there is that one or none.
///
/// # Safety
///
/// `display` is a `wl_display`, `toplevel` an `xdg_toplevel` of it, and both are there for as long
/// as this takes.
pub unsafe fn set_icon(
    display: *mut c_void,
    toplevel: *mut c_void,
    icon: &egui::IconData,
) -> Result<(), Failure> {
    // SAFETY: as the caller promises.
    let (backend, toplevel) = unsafe {
        let toplevel = ObjectId::from_ptr(XdgToplevel::interface(), toplevel.cast())?;
        (Backend::from_foreign_display(display.cast()), toplevel)
    };
    let conn = Connection::from_backend(backend);
    let toplevel = XdgToplevel::from_id(&conn, toplevel)?;
    let (globals, mut queue): (_, EventQueue<Wishes>) = registry_queue_init(&conn)?;
    let qh = queue.handle();
    let manager: XdgToplevelIconManagerV1 = globals.bind(&qh, 1..=1, ())?;
    let shm: WlShm = globals.bind(&qh, 1..=1, ())?;
    let mut wishes = Wishes::default();
    queue.roundtrip(&mut wishes)?;

    let all = image::RgbaImage::from_raw(icon.width, icon.height, icon.rgba.clone());
    let all = all.filter(|all| all.width() == all.height()).ok_or("the icon is no square")?;
    let mut sizes = if wishes.0.is_empty() { SIZES.to_vec() } else { wishes.0 };
    // As it is too: for whatever is larger than what is wished for.
    sizes.push(all.width());
    sizes.sort_unstable();
    sizes.dedup();
    sizes.retain(|&size| (1..=all.width()).contains(&size));
    let pictures: Vec<Vec<u8>> = sizes.iter().map(|&size| pixels(&all, size)).collect();

    let mut file = in_memory()?;
    for picture in &pictures {
        file.write_all(picture)?;
    }
    let long: usize = pictures.iter().map(Vec::len).sum();
    let pool = shm.create_pool(file.as_fd(), i32::try_from(long)?, &qh, ());
    let made = manager.create_icon(&qh, ());
    let mut buffers = Vec::new();
    let mut at = 0;
    for (&size, picture) in sizes.iter().zip(&pictures) {
        let side = size as i32;
        let format = wl_shm::Format::Argb8888;
        let buffer = pool.create_buffer(at, side, side, 4 * side, format, &qh, ());
        made.add_buffer(&buffer, 1);
        buffers.push(buffer);
        at += picture.len() as i32;
    }
    manager.set_icon(&toplevel, Some(&made));
    // The window keeps it; and what it is made of goes after it, not before.
    made.destroy();
    buffers.iter().for_each(WlBuffer::destroy);
    pool.destroy();
    manager.destroy();
    Ok(conn.flush()?)
}

/// A picture as large as that, as a compositor reads it: blue, green, red and how much there is of
/// them, which they are multiplied by.
fn pixels(of: &image::RgbaImage, size: u32) -> Vec<u8> {
    use image::imageops::{resize, FilterType};
    let part = |v: u8, a: u8| ((u32::from(v) * u32::from(a) + 127) / 255) as u8;
    let of = resize(of, size, size, FilterType::Lanczos3);
    of.pixels()
        .flat_map(|&image::Rgba([r, g, b, a])| [part(b, a), part(g, a), part(r, a), a])
        .collect()
}

/// A file that is nowhere but in memory, and gone once nobody has it open.
fn in_memory() -> io::Result<File> {
    // SAFETY: the name ends with a nought, and what is opened is nobody else's.
    unsafe {
        match libc::memfd_create(c"multi-viewer icon".as_ptr(), libc::MFD_CLOEXEC) {
            -1 => Err(io::Error::last_os_error()),
            fd => Ok(File::from_raw_fd(fd)),
        }
    }
}

/// How large a compositor would like an icon to be.
#[derive(Debug, Default)]
struct Wishes(Vec<u32>);

impl Dispatch<XdgToplevelIconManagerV1, ()> for Wishes {
    fn event(
        wishes: &mut Wishes,
        _: &XdgToplevelIconManagerV1,
        event: xdg_toplevel_icon_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Wishes>,
    ) {
        if let xdg_toplevel_icon_manager_v1::Event::IconSize { size } = event {
            wishes.0.extend(u32::try_from(size));
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Wishes {
    fn event(
        _: &mut Wishes,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Wishes>,
    ) {
    }
}

delegate_noop!(Wishes: ignore WlShm);
delegate_noop!(Wishes: WlShmPool);
delegate_noop!(Wishes: ignore WlBuffer);
delegate_noop!(Wishes: XdgToplevelIconV1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_icon_is_as_a_compositor_reads_it() {
        let image = image::RgbaImage::from_pixel(64, 64, image::Rgba([255, 128, 0, 255]));
        for size in [16, 22, 64] {
            let is = pixels(&image, size);
            assert_eq!(is.len(), (4 * size * size) as usize);
            assert!(is.chunks(4).all(|p| p == [0, 128, 255, 255]), "{size}");
        }
        // Where nothing is seen of it there is nothing of any colour.
        let clear = image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 255, 255, 0]));
        assert!(pixels(&clear, 8).iter().all(|&v| v == 0));
        let half = image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 100, 50, 128]));
        assert_eq!(pixels(&half, 8)[..4], [25, 50, 100, 128]);
    }

    #[test]
    fn files_are_taken_from_what_a_file_manager_says() {
        // As Dolphin and Nautilus write them.
        let list = b"file:///home/me/drive%201.mf4\r\nfile:///data/Gr%C3%BC%C3%9Fe.h5\r\n";
        let want = ["/home/me/drive 1.mf4", "/data/Grüße.h5"].map(PathBuf::from);
        assert_eq!(paths(list), want);
        let odd = b"# a comment\nfile://localhost/a/b.rsp\nFILE:/c.parquet\n\nfile:///100%.mdf\n\0";
        assert_eq!(paths(odd), ["/a/b.rsp", "/c.parquet", "/100%.mdf"].map(PathBuf::from));
        // What is not a file here is none to open.
        for none in ["https://example.org/a.mf4", "file:", "file:a.mf4", "file://host", "", "%"] {
            assert_eq!(paths(none.as_bytes()), Vec::<PathBuf>::new(), "{none}");
        }
    }

    #[test]
    fn a_frame_is_asked_for_when_something_is_dropped_and_it_is_there_once() {
        let drops = Drops::default();
        drops.change(|now| now.over = true);
        let ctx = egui::Context::default();
        drops.seen_by(&ctx);
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = asked.clone();
        ctx.set_request_repaint_callback(move |_| {
            count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });
        assert!(drops.over() && drops.take().is_empty());
        drops.change(|now| *now = Now { over: false, dropped: vec!["/a.mf4".into()] });
        assert_eq!(asked.load(std::sync::atomic::Ordering::Relaxed), 1);
        assert!(!drops.over());
        assert_eq!(drops.take(), [PathBuf::from("/a.mf4")]);
        assert!(drops.take().is_empty());
    }
}
