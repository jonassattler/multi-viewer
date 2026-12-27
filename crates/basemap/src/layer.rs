//! The tiles of a map under a view of it: which of them are in view, how they are read, or drawn,
//! on threads of their own, and what is seen until they are there.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use egui::epaint::Vertex;
use egui::{
    Color32, ColorImage, Context, Mesh, Painter, Pos2, Rect, Shape, TextureFilter, TextureHandle,
    TextureOptions, Theme,
};

use crate::camera::{View, MOST_ZOOM, TILE};
use crate::draw::Pen;
use crate::library::Map;
use crate::mbtiles::{About, Format, Reader, Tile};
use crate::names::{Faces, Names, Over, Part};
use crate::shortbread::Name;
use crate::still::{self, Piece};

/// How many bytes of tiles are kept, beside those in view.
const KEPT: usize = 128 << 20;
/// How many tiles that are not there are remembered as such.
const REMEMBERED: usize = 20_000;
/// More tiles than this are never in view at once: a map that begins closer is not drawn.
const MOST: f64 = 1000.0;
/// So many tiles, and so many bytes of them, are taken in with a frame, for it not to take long.
const A_FRAME: usize = 12;
const BYTES_A_FRAME: usize = 24 << 20;
/// A vector tile is drawn as large as it is seen, to the pixel, and so much larger on a map that is
/// turned: there none of its pixels is where one of the screen is.
const LARGER: f64 = std::f64::consts::SQRT_2;
/// The least and the most pixels a vector tile is drawn wide, whatever the screen.
const WIDTHS: [f64; 2] = [64.0, 2048.0];
/// Once a map has been as large for so many seconds, its tiles are drawn anew for that. Until then
/// those there are do: while it is zoomed it is another size in every frame.
const STILL: f64 = 0.15;
/// A picture is seen at most so much larger than it is, of which nobody can tell, as an exponent
/// of 2: if it would be more, the ones for the next zoom are there, and smaller than they are.
const ENLARGED: f64 = 0.15;
/// Those are made smaller first by halves, or of most of their pixels nothing would be seen.
const PICTURE: TextureOptions =
    TextureOptions::LINEAR.with_mipmap_mode(Some(TextureFilter::Linear));
/// A map has only a rough picture of a place if the closest tile it has there is for a zoom so
/// much less than the one wanted.
const ROUGH: u8 = 4;
const THREADS: usize = 4;

/// A tile, as they are numbered on the web: at zoom 0 one is the world, at each further zoom there
/// are twice as many to the east, `x`, and to the south, `y`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileId {
    pub zoom: u8,
    pub x: u32,
    pub y: u32,
}

impl TileId {
    /// The one that this is a quarter of.
    pub(crate) fn parent(self) -> Option<TileId> {
        let zoom = self.zoom.checked_sub(1)?;
        Some(TileId { zoom, x: self.x / 2, y: self.y / 2 })
    }

    /// What part of a tile over it this is.
    fn within(self, over: TileId) -> Rect {
        let side = (1u64 << (self.zoom - over.zoom)) as f64;
        let part = |v: u32, first: u32| f64::from(v) - f64::from(first) * side;
        let (x, y) = (part(self.x, over.x), part(self.y, over.y));
        let at = |x: f64, y: f64| Pos2::new((x / side) as f32, (y / side) as f32);
        Rect::from_min_max(at(x, y), at(x + 1.0, y + 1.0))
    }
}

/// What there was to be seen of a map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sight {
    /// Some of it, or all.
    Map,
    /// Only what is on a tile of a much larger part of the world, such as one of the whole of it.
    Rough,
    /// Nothing yet.
    Loading,
    /// Nothing: it has no tiles there.
    Nothing,
    /// Nothing: its tiles are for a closer look.
    TooFar,
}

/// What a tile is seen by: a texture of the screen, or its pixels where it is for a picture.
enum Seen {
    OnScreen(TextureHandle),
    InPicture(Arc<ColorImage>),
}

/// A tile that can be painted, and which names are on it, or on the one that it is a part of.
struct Ready {
    seen: Seen,
    names: Option<(TileId, Arc<Vec<Name>>)>,
}

enum Slot {
    Ready(Ready),
    /// The map has none there, or one that cannot be read.
    None,
}

struct Kept {
    slot: Slot,
    /// What it was drawn with.
    pen: Pen,
    bytes: usize,
    /// The last frame it was needed in.
    seen: u64,
}

type Read = Result<Option<Tile>, String>;

/// A tile, and what it is drawn with: with another pen it is another.
type Job = (TileId, Pen);

/// What the threads are asked for, and what they found.
struct Desk {
    /// The tiles that are missed, the most wanted one first.
    wanted: Vec<Job>,
    doing: Vec<Job>,
    done: Vec<(Job, Read)>,
    /// Why the file cannot be read at all.
    failure: Option<String>,
    closed: bool,
}

struct Shared {
    desk: Mutex<Desk>,
    news: Condvar,
}

impl Shared {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next tile that is to be read, once there is one. None once there will be no more.
    fn next(&self) -> Option<Job> {
        let mut desk = self.desk();
        loop {
            if desk.closed {
                return None;
            }
            if !desk.wanted.is_empty() {
                let job = desk.wanted.remove(0);
                desk.doing.push(job);
                return Some(job);
            }
            desk = self.news.wait(desk).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn close(&self, failure: Option<String>) {
        let mut desk = self.desk();
        desk.closed = true;
        desk.wanted.clear();
        if desk.failure.is_none() {
            desk.failure = failure;
        }
        drop(desk);
        self.news.notify_all();
    }
}

/// A map whose file is open, to be painted under what is drawn on a [`View`]. Dropped, it closes
/// the file before it returns: on Windows one that is open cannot be deleted.
pub struct Layer {
    vector: bool,
    /// It is for pictures, and not for the screen: see [`Layer::for_pictures`].
    still: bool,
    side: f64,
    /// The zooms there are tiles for. A vector tile is there for any that is closer, too.
    zooms: [u8; 2],
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    tiles: HashMap<TileId, Kept>,
    frame: u64,
    waiting: bool,
    failure: Option<String>,
    /// What tiles are to be drawn with now, and since when that is so.
    pen: Pen,
    since: f64,
    /// Whether a map of pictures is light or dark, once one of them was there that says so.
    looks: Option<Theme>,
    /// The tiles that were painted last.
    painted: Vec<Painted>,
    names: Names,
}

/// A tile, or a part of one, that was painted.
#[derive(Clone, Copy, Debug)]
struct Painted {
    id: TileId,
    part: Rect,
    /// What of the world it is: `[west, north, east, south]`, and past 1 to the east of it.
    world: [f64; 4],
    /// Where on the screen its corners are, from that in the north west by the north east.
    corners: [Pos2; 4],
}

/// The corners of a part of the world.
fn corners([west, north, east, south]: [f64; 4]) -> [[f64; 2]; 4] {
    [[west, north], [east, north], [east, south], [west, south]]
}

impl Painted {
    fn mesh(&self, texture: &TextureHandle) -> Mesh {
        let part = self.part;
        let parts = [part.left_top(), part.right_top(), part.right_bottom(), part.left_bottom()];
        let mut mesh = Mesh::with_texture(texture.id());
        let vertex = |(pos, uv)| Vertex { pos, uv, color: Color32::WHITE };
        mesh.vertices.extend(self.corners.into_iter().zip(parts).map(vertex));
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        mesh
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        self.shared.close(None);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// Read tiles until there is no more to do, and have a frame drawn for each.
fn work(path: &Path, about: &About, shared: &Shared, ctx: &Context) {
    let mut reader = match Reader::open(path, about) {
        Ok(reader) => reader,
        Err(e) => {
            shared.close(Some(e.to_string()));
            ctx.request_repaint();
            return;
        }
    };
    while let Some(job) = shared.next() {
        // A tile that no decoder should have fallen over is one that cannot be read.
        let tile = std::panic::AssertUnwindSafe(|| reader.tile(job.0, job.1));
        let read = std::panic::catch_unwind(tile);
        let read = read.unwrap_or_else(|_| Err("its reader failed on it (a bug)".to_owned()));
        let mut desk = shared.desk();
        desk.doing.retain(|&other| other != job);
        desk.done.push((job, read));
        drop(desk);
        ctx.request_repaint();
    }
}

impl Layer {
    /// Open a map. Whether that went well is known once it was painted: [`Layer::failure`].
    pub fn open(map: &Map, ctx: &Context) -> Layer {
        Layer::new(map, ctx, false)
    }

    /// Open a map for pictures of it, which are not painted but [made](Layer::still). What is
    /// written on it is so that each of its letters can be told where it is.
    pub fn for_pictures(map: &Map, ctx: &Context) -> Layer {
        Layer::new(map, ctx, true)
    }

    fn new(map: &Map, ctx: &Context, still: bool) -> Layer {
        let pen = Pen { theme: Theme::Light, side: TILE as u32 };
        let desk = Desk {
            wanted: Vec::new(),
            doing: Vec::new(),
            done: Vec::new(),
            failure: None,
            closed: false,
        };
        let shared = Arc::new(Shared { desk: Mutex::new(desk), news: Condvar::new() });
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let threads = (0..cores.clamp(1, THREADS))
            .filter_map(|_| {
                let (path, about) = (map.path.clone(), map.about.clone());
                let (shared, ctx) = (shared.clone(), ctx.clone());
                let thread = std::thread::Builder::new().name("map tiles".into());
                thread.spawn(move || work(&path, &about, &shared, &ctx)).ok()
            })
            .collect();
        let vector = map.about.format == Format::Vector;
        let [least, most] = map.about.zooms;
        Layer {
            vector,
            still,
            side: f64::from(map.about.side.max(1)),
            zooms: [least, if vector { most.max(MOST_ZOOM as u8) } else { most }],
            shared,
            threads,
            tiles: HashMap::new(),
            frame: 0,
            waiting: true,
            failure: None,
            pen,
            since: f64::NEG_INFINITY,
            looks: None,
            painted: Vec::new(),
            names: Names::new(still),
        }
    }

    /// Why the map, or some of its tiles, cannot be read.
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }

    /// Whether there is more to come of what was painted last.
    pub fn loading(&self) -> bool {
        self.waiting
    }

    /// Whether it is light or dark, for what is painted over it. One of pictures is what the first
    /// of them is that was there: it does not become the other as it is moved.
    pub fn looks(&self) -> Theme {
        match self.vector {
            true => self.pen.theme,
            false => self.looks.unwrap_or(Theme::Light),
        }
    }

    /// How many tiles were painted last.
    pub fn painted(&self) -> usize {
        self.painted.len()
    }

    /// The zoom whose tiles are drawn: the one at which a vector tile is the nearest to as wide as
    /// it is made for. It has as many pixels as it takes. Pictures have those they have: of them it
    /// is the first one at which these are no larger than those of the screen, or next to that.
    fn zoom(&self, view: &View, pixels_per_point: f32) -> u8 {
        let per = if self.vector { 1.0 } else { f64::from(pixels_per_point) };
        let tiles = (view.world_width() * per / self.side).log2();
        let zoom = if self.vector { tiles.round() } else { (tiles - ENLARGED).ceil() };
        let [least, most] = self.zooms.map(f64::from);
        zoom.max(least).min(most) as u8
    }

    /// Draw vector tiles like this from now on.
    fn with(&mut self, pen: Pen, now: f64) {
        if !self.vector || pen == self.pen {
            return;
        }
        let other = pen.theme != self.pen.theme;
        (self.pen, self.since) = (pen, now);
        if other {
            // None of what is there is any good.
            self.tiles.clear();
            self.shared.desk().done.clear();
        }
    }

    /// Paint what is in view, and have read what is missing of it. Until a tile is there, what is
    /// known of it from others is in its place. A map of pictures is as it is, and one of vector
    /// tiles in the colours of `theme`.
    pub fn paint(&mut self, p: &Painter, view: &View, theme: Theme) -> Sight {
        let sight = self.look_at(p.ctx(), view, p.pixels_per_point(), theme);
        for painted in &self.painted {
            let tile = self.tiles.get(&painted.id);
            if let Some(Kept { slot: Slot::Ready(Ready { seen: Seen::OnScreen(t), .. }), .. }) =
                tile
            {
                p.add(Shape::mesh(painted.mesh(t)));
            }
        }
        sight
    }

    /// What is in view as one picture, `pixels_per_point` of its pixels a point, and nothing where
    /// there is no map. It waits for the tiles that are missing, but no longer than for `patience`:
    /// a disk can be a slow one. None if there is nothing to be seen.
    ///
    /// The tiles are put together here, pixel by pixel: as pictures of their own beside one
    /// another, each would be drawn with soft edges of its own by whatever shows them, and there
    /// were lines between them.
    pub fn still(
        &mut self,
        ctx: &Context,
        view: &View,
        pixels_per_point: f32,
        theme: Theme,
        patience: Duration,
    ) -> (Sight, Option<ColorImage>) {
        let begun = Instant::now();
        let sight = loop {
            let sight = self.look_at(ctx, view, pixels_per_point, theme);
            if !self.waiting || begun.elapsed() > patience {
                break sight;
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        let pieces = self.painted.iter().filter_map(|painted| {
            let Kept { slot: Slot::Ready(tile), .. } = self.tiles.get(&painted.id)? else {
                return None;
            };
            let Seen::InPicture(image) = &tile.seen else { return None };
            Some(Piece { image, part: painted.part, corners: painted.corners })
        });
        let pieces: Vec<Piece> = pieces.collect();
        let made = (!pieces.is_empty()).then(|| still::of(view.rect(), pixels_per_point, &pieces));
        (sight, made)
    }

    /// Find what is in view, and have read what is missing of it.
    fn look_at(&mut self, ctx: &Context, view: &View, pixel: f32, theme: Theme) -> Sight {
        let zoom = self.zoom(view, pixel);
        // Tiles beside one another end at the same pixel: no line is seen between them. Those of a
        // map that is turned end nowhere at pixels, and at the very same places as each other.
        let square = view.camera().turn().is_square();
        let wide = view.world_width() * f64::from(pixel) / f64::from(zoom).exp2();
        let wide = if square { wide.round() } else { (wide * LARGER).ceil() };
        let now = ctx.input(|i| i.time);
        self.with(Pen { theme, side: wide.clamp(WIDTHS[0], WIDTHS[1]) as u32 }, now);
        // Of a picture there is no other frame.
        let still = if self.still { 0.0 } else { self.since + STILL - now };
        self.take_in(ctx);
        self.frame += 1;
        self.painted.clear();
        self.names.clear();
        self.waiting = false;
        let many = (1u64 << zoom) as f64;
        let [[x0, y0], [x1, y1]] = view.world().map(|at| at.map(|v| v * many));
        let (x0, x1) = (x0.floor(), x1.ceil());
        let (y0, y1) = (y0.floor().max(0.0), y1.ceil().min(many));
        if (x1 - x0) * (y1 - y0) > MOST {
            self.want(Vec::new());
            return Sight::TooFar;
        }
        let at = |place: [f64; 2]| {
            let at = view.on_screen(place);
            match square {
                true => Pos2::new((at.x * pixel).round() / pixel, (at.y * pixel).round() / pixel),
                false => at,
            }
        };
        let mut cells: Vec<(TileId, Rect, [f64; 4])> = Vec::new();
        for y in y0 as i64..y1 as i64 {
            for x in x0 as i64..x1 as i64 {
                // East of the world there is the world again.
                let id = TileId { zoom, x: x.rem_euclid(1 << zoom) as u32, y: y as u32 };
                let (x, y) = (x as f64, y as f64);
                let world = [x, y, x + 1.0, y + 1.0].map(|v| v / many);
                // Of a map that is turned these are more than there are in view.
                let rect = Rect::from_points(&corners(world).map(|at| view.on_screen(at)));
                if square || rect.intersects(view.rect()) {
                    cells.push((id, rect, world));
                }
            }
        }
        // What is in the middle is looked at.
        let middle = view.rect().center();
        cells.sort_by(|(_, a, _), (_, b, _)| {
            let off = |r: &Rect| r.center().distance_sq(middle);
            off(a).total_cmp(&off(b))
        });
        let mut wanted = Vec::new();
        for &(id, _, world) in &cells {
            self.cell(id, world, &mut wanted);
        }
        // Then those that are there, but as they were drawn for a map of another size.
        let pen = self.pen;
        let other = |id: &TileId| {
            let kept = self.tiles.get(id);
            kept.is_some_and(|kept| matches!(kept.slot, Slot::Ready(_)) && kept.pen != pen)
        };
        let old: Vec<TileId> = cells.iter().map(|(id, ..)| *id).filter(other).collect();
        let any = !wanted.is_empty() || !old.is_empty();
        if still <= 0.0 {
            wanted.extend(old);
        } else if !old.is_empty() {
            ctx.request_repaint_after(Duration::from_secs_f64(still));
        }
        for painted in &mut self.painted {
            painted.corners = corners(painted.world).map(at);
        }
        // It can have failed since what was read was taken in: that there is nothing more to come is
        // never said without why.
        let broken = self.failure_of_all();
        self.waiting = any && broken.is_none();
        if broken.is_some() {
            self.failure = broken;
        }
        self.want(wanted);
        self.forget();
        let rough = |painted: &Painted| painted.id.zoom + ROUGH <= zoom;
        match (self.painted.is_empty(), self.waiting) {
            (false, false) if self.painted.iter().all(rough) => Sight::Rough,
            (false, _) => Sight::Map,
            (true, true) => Sight::Loading,
            (true, false) => Sight::Nothing,
        }
    }

    /// Write what is called something on what was painted last, in the colours it is in, and beside
    /// what is drawn over it. Pictures have their names on them.
    pub fn paint_names(&mut self, p: &Painter, view: &View, faces: &Faces, over: &Over) {
        let named = self.painted.iter().filter_map(|painted| {
            let Some(Kept { slot: Slot::Ready(tile), .. }) = self.tiles.get(&painted.id) else {
                return None;
            };
            let (of, names) = tile.names.clone()?;
            Some((Part { of, world: painted.world }, names))
        });
        let named: Vec<_> = named.collect();
        if !named.is_empty() {
            self.names.paint(p, view, self.pen.theme, faces, over, named);
        }
    }

    /// What was written last, and where.
    pub fn names(&self) -> impl Iterator<Item = (&str, Rect)> {
        self.names.seen()
    }

    /// What is seen where a tile belongs: the tile, or else the part of one over it, larger, with
    /// those of its quarters on it that are there.
    fn cell(&mut self, id: TileId, world: [f64; 4], wanted: &mut Vec<TileId>) {
        let frame = self.frame;
        // Where that is on the screen is known once all of them are.
        let corners = [Pos2::ZERO; 4];
        let mut asked = false;
        let mut next = Some(id);
        while let Some(tile) = next {
            match self.tiles.get_mut(&tile) {
                Some(kept) => {
                    kept.seen = frame;
                    if matches!(kept.slot, Slot::Ready(_)) {
                        let part = id.within(tile);
                        self.painted.push(Painted { id: tile, part, world, corners });
                        break;
                    }
                }
                // One over it is wanted only where the map has none that is closer.
                None if !asked => {
                    wanted.push(tile);
                    asked = true;
                }
                None => {}
            }
            next = tile.parent().filter(|over| over.zoom >= self.zooms[0]);
        }
        if asked && !self.tiles.contains_key(&id) && id.zoom < self.zooms[1] {
            let quarters = [(0, 0), (1, 0), (0, 1), (1, 1)];
            for (x, y) in quarters {
                let quarter = TileId { zoom: id.zoom + 1, x: id.x * 2 + x, y: id.y * 2 + y };
                let Some(kept) = self.tiles.get_mut(&quarter) else { continue };
                kept.seen = frame;
                if matches!(kept.slot, Slot::Ready(_)) {
                    let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                    let [west, north, east, south] = world;
                    let (w, h) = ((east - west) / 2.0, (south - north) / 2.0);
                    let (west, north) = (west + f64::from(x) * w, north + f64::from(y) * h);
                    let world = [west, north, west + w, north + h];
                    self.painted.push(Painted { id: quarter, part: whole, world, corners });
                }
            }
        }
    }

    /// Have these read, the first one first, and none that was wanted before.
    fn want(&mut self, wanted: Vec<TileId>) {
        let mut once = HashSet::new();
        let pen = self.pen;
        let mut desk = self.shared.desk();
        if desk.closed {
            return;
        }
        let news = {
            let there = |job: &Job| {
                desk.doing.contains(job) || desk.done.iter().any(|(done, _)| done == job)
            };
            let jobs = wanted.into_iter().map(|id| (id, pen));
            jobs.filter(|job| !there(job) && once.insert(job.0)).collect::<Vec<_>>()
        };
        desk.wanted = news;
        let any = !desk.wanted.is_empty();
        drop(desk);
        if any {
            self.shared.news.notify_all();
        }
    }

    fn failure_of_all(&self) -> Option<String> {
        self.shared.desk().failure.clone()
    }

    /// Take what the threads read.
    fn take_in(&mut self, ctx: &Context) {
        let mut desk = self.shared.desk();
        let mut bytes = 0;
        let few = desk.done.iter().take(A_FRAME).take_while(|(_, read)| {
            let before = bytes;
            bytes += read.as_ref().ok().and_then(Option::as_ref).map_or(0, bytes_of);
            before < BYTES_A_FRAME
        });
        let n = few.count();
        let done: Vec<_> = desk.done.drain(..n).collect();
        let more = !desk.done.is_empty();
        if let Some(failure) = &desk.failure {
            self.failure = Some(failure.clone());
        }
        drop(desk);
        if more {
            ctx.request_repaint();
        }
        for ((id, pen), read) in done {
            // It may be wanted in other colours by now, or be there as large as it is wanted.
            let there = self.tiles.get(&id).is_some_and(|kept| kept.pen == self.pen);
            if pen.theme != self.pen.theme || (there && pen != self.pen) {
                continue;
            }
            let (slot, bytes) = match read {
                Ok(Some(tile)) => {
                    let bytes = bytes_of(&tile);
                    if !self.vector && self.looks.is_none() {
                        self.looks = looks_of(&tile.picture);
                    }
                    let seen = if self.still {
                        Seen::InPicture(Arc::new(tile.picture))
                    } else {
                        let name = format!("map tile {}/{}/{}", id.zoom, id.x, id.y);
                        let options = if self.vector { TextureOptions::LINEAR } else { PICTURE };
                        Seen::OnScreen(ctx.load_texture(name, tile.picture, options))
                    };
                    (Slot::Ready(Ready { seen, names: tile.names }), bytes)
                }
                Ok(None) => (Slot::None, 0),
                Err(e) => {
                    let name = format!("{}/{}/{}", id.zoom, id.x, id.y);
                    self.failure.get_or_insert(format!("its tile {name} cannot be read: {e}"));
                    (Slot::None, 0)
                }
            };
            self.tiles.insert(id, Kept { slot, pen, bytes, seen: self.frame });
        }
    }

    /// Let go of the tiles that were not needed for the longest, until few enough are left.
    fn forget(&mut self) {
        let mut bytes: usize = self.tiles.values().map(|kept| kept.bytes).sum();
        let mut many = self.tiles.len();
        if bytes <= KEPT && many <= REMEMBERED {
            return;
        }
        let mut old: Vec<(u64, TileId)> = self
            .tiles
            .iter()
            .filter(|(_, kept)| kept.seen < self.frame)
            .map(|(&id, kept)| (kept.seen, id))
            .collect();
        old.sort_by_key(|&(seen, _)| seen);
        for (_, id) in old {
            if bytes <= KEPT && many <= REMEMBERED {
                break;
            }
            if let Some(kept) = self.tiles.remove(&id) {
                bytes -= kept.bytes;
                many -= 1;
            }
        }
    }
}

fn bytes_of(tile: &Tile) -> usize {
    size_of_val(tile.picture.pixels())
}

/// Whether a picture is light or dark. None if there is nothing on it.
fn looks_of(picture: &ColorImage) -> Option<Theme> {
    // There is no need to look at all of it.
    let some = picture.pixels().iter().step_by(37).filter(|pixel| pixel.a() > 127);
    let (sum, many) = some.fold((0.0, 0), |(sum, many), pixel| {
        let [r, g, b, _] = pixel.to_array().map(f64::from);
        (sum + 0.299 * r + 0.587 * g + 0.114 * b, many + 1)
    });
    let light = sum / f64::from(many) >= 127.5;
    (many > 0).then_some(if light { Theme::Light } else { Theme::Dark })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{Camera, Turn};
    use crate::library::{Library, Progress};
    use crate::sample::{self, Folder, Sample};
    use crate::shortbread::made;
    use egui::{RawInput, Vec2};
    use image::ImageFormat;

    const ROOM: Vec2 = Vec2::new(900.0, 600.0);

    struct Run {
        ctx: Context,
        layer: Layer,
        _sample: Sample,
        _folder: Folder,
    }

    impl Run {
        fn new(sample: Sample) -> Run {
            let folder = Folder::new();
            let map = Library::new(&folder.0).link(&sample.path).unwrap();
            let ctx = Context::default();
            let layer = Layer::open(&map, &ctx);
            Run { ctx, layer, _sample: sample, _folder: folder }
        }

        fn frame(&mut self, view: &View) -> Sight {
            self.in_theme(view, Theme::Light)
        }

        fn in_theme(&mut self, view: &View, theme: Theme) -> Sight {
            let mut sight = Sight::Nothing;
            let screen_rect = Some(Rect::from_min_size(Pos2::ZERO, ROOM));
            let input = RawInput { screen_rect, ..RawInput::default() };
            let layer = &mut self.layer;
            self.ctx
                .run_ui(input, |ui| sight = layer.paint(ui.painter(), view, theme))
                .drop_without_applying_deltas();
            sight
        }

        fn settle(&mut self, view: &View) -> Sight {
            let start = Instant::now();
            loop {
                let sight = self.frame(view);
                if !self.layer.loading() {
                    return sight;
                }
                assert!(start.elapsed() < Duration::from_secs(20));
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }

    /// A view that has some place in it, its tiles at some zoom a pixel for a point.
    fn view(middle: [f64; 2], zoom: f64) -> View {
        let room = Rect::from_min_size(Pos2::ZERO, ROOM);
        let near = Camera::over([middle], ROOM).unwrap();
        // That is at zoom 24 of tiles twice as large.
        View::new(near.zoomed((zoom - 25.0).exp2(), Vec2::ZERO, ROOM), room)
    }

    #[test]
    fn every_tile_is_where_the_places_on_it_are() {
        let mut run = Run::new(Sample::new().tiles(0..=5, ImageFormat::Png, 256));
        let v = view([11.5755, 48.1374], 4.1);
        assert_eq!(run.settle(&v), Sight::Map);
        // Those that are drawn are hardly larger than they are, and cover all of the room.
        let covered: f32 =
            run.layer.painted.iter().map(|p| p.rect().intersect(v.rect()).area().max(0.0)).sum();
        assert!((covered - v.rect().area()).abs() < 1.0, "{covered}");
        for p in &run.layer.painted {
            let (id, part, rect) = (p.id, p.part, p.rect());
            assert_eq!((id.zoom, part.min, part.size()), (4, Pos2::ZERO, Vec2::splat(1.0)));
            // By the formula there is for the numbers of tiles.
            let [lon, lat] = v.under(rect.center());
            let n = f64::from(1u32 << id.zoom);
            let phi = lat.to_radians();
            let x = (lon + 180.0) / 360.0 * n;
            let y = (1.0 - (phi.tan() + 1.0 / phi.cos()).ln() / std::f64::consts::PI) / 2.0 * n;
            assert_eq!((id.x, id.y), (x as u32, y as u32), "{lon} {lat}");
        }
    }

    #[test]
    fn a_picture_of_a_map_has_every_tile_where_its_places_are() {
        let run = Run::new(Sample::new().tiles(0..=5, ImageFormat::Png, 256));
        let map = Library::new(&run._folder.0).maps().unwrap().remove(0);
        let mut layer = Layer::for_pictures(&map, &run.ctx);
        let north = view([11.5755, 48.1374], 4.2);
        for (degrees, per) in [(0.0, 1.0), (0.0, 1.5), (30.0, 1.0), (-137.0, 2.0)] {
            let turned = north.camera().turned(Turn::degrees(degrees), Vec2::ZERO, ROOM);
            let v = View::new(turned, north.rect());
            let patience = Duration::from_secs(20);
            let (sight, made) = layer.still(&run.ctx, &v, per, Theme::Light, patience);
            let made = made.expect("a picture");
            assert_eq!(sight, Sight::Map);
            assert_eq!(made.resolution(), [ROOM.x, ROOM.y].map(|side| (side * per) as usize));
            // Every place is of the colour of the tile it is on, but right at the edge of that.
            let zoom = layer.painted[0].id.zoom;
            let many = f64::from(1u32 << zoom);
            let mut seen = HashSet::new();
            for (x, y) in (0..45).flat_map(|x| (0..30).map(move |y| (x * 20 + 7, y * 20 + 7))) {
                let [lon, lat] = v.under(Pos2::new(x as f32, y as f32));
                let at = crate::globe::world([lon, lat]).map(|v| v * many);
                if at.iter().any(|v| !(0.02..0.98).contains(&v.fract())) {
                    continue;
                }
                let id = TileId { zoom, x: at[0] as u32, y: at[1] as u32 };
                let [px, py] = [x, y].map(|v| (v as f32 * per) as usize);
                assert_eq!(made[(px, py)], sample::colour(id), "{degrees}° {per} {x} {y}");
                seen.insert(id);
            }
            assert!(seen.len() >= 4, "{seen:?}");
        }
        assert_eq!(layer.failure(), None);
    }

    #[test]
    fn a_picture_is_light_or_dark() {
        let of = |grey: u8| ColorImage::filled([64, 64], Color32::from_gray(grey));
        assert_eq!(looks_of(&of(235)), Some(Theme::Light));
        assert_eq!(looks_of(&of(70)), Some(Theme::Dark));
        // What is not there is neither, whatever its colour.
        let mut half = of(235);
        half.pixels_mut()[..2048].fill(Color32::TRANSPARENT);
        assert_eq!(looks_of(&half), Some(Theme::Light));
        assert_eq!(looks_of(&ColorImage::filled([64, 64], Color32::TRANSPARENT)), None);
    }

    #[test]
    fn a_picture_is_seen_no_larger_than_it_is() {
        let mut run = Run::new(Sample::new().tiles(0..=5, ImageFormat::Png, 256));
        for (zoom, of) in [(3.0, 3), (3.1, 3), (3.2, 4), (3.9, 4), (4.0, 4), (4.5, 5), (6.0, 5)] {
            run.settle(&view([11.5755, 48.1374], zoom));
            assert!(run.layer.painted.iter().all(|p| p.id.zoom == of), "{zoom}");
        }
    }

    impl Painted {
        fn rect(&self) -> Rect {
            Rect::from_points(&self.corners)
        }

        /// Whether a point of the screen is on it.
        fn has(&self, at: Pos2) -> bool {
            let sides = [0, 1, 2, 3].map(|i| {
                let (a, b) = (self.corners[i], self.corners[(i + 1) % 4]);
                (b - a).rot90().dot(at - a)
            });
            // A point at the edge of the room may be at the edge of a tile.
            sides.iter().all(|s| *s <= 0.05)
        }
    }

    #[test]
    fn the_tiles_of_a_map_that_is_turned_cover_the_room_and_are_where_their_places_are() {
        let mut run = Run::new(Sample::new().tiles(0..=5, ImageFormat::Png, 256));
        let north = view([11.5755, 48.1374], 4.2);
        for degrees in [30.0, 90.0, -137.0, 180.0] {
            let camera = north.camera().turned(Turn::degrees(degrees), Vec2::ZERO, ROOM);
            let v = View::new(camera, north.rect());
            assert_eq!(run.settle(&v), Sight::Map);
            for (x, y) in (0..=20).flat_map(|x| (0..=20).map(move |y| (x, y))) {
                // Not right at an edge, where rounding to a pixel decides.
                let at = Pos2::ZERO + ROOM * Vec2::new(x as f32 / 20.0, y as f32 / 20.0);
                let on: Vec<&Painted> = run.layer.painted.iter().filter(|p| p.has(at)).collect();
                assert!((1..=4).contains(&on.len()), "{degrees}: {at} is on {}", on.len());
                let [lon, _] = v.under(at);
                let many = f64::from(1u32 << on[0].id.zoom);
                let x = (lon + 180.0) / 360.0 * many;
                let near = |p: &&Painted| {
                    let off = x - f64::from(p.id.x);
                    (-0.01..=1.01).contains(&off)
                };
                assert!(on.iter().all(near), "{degrees}: {at}");
            }
            // None is read or drawn that is not in view.
            assert!(run.layer.painted.iter().all(|p| p.rect().intersects(v.rect())));
        }
    }

    #[test]
    fn until_a_tile_is_there_others_are_in_its_place() {
        let mut run = Run::new(Sample::new().tiles(0..=5, ImageFormat::Png, 256));
        let at = [11.5755, 48.1374];
        run.settle(&view(at, 3.0));
        // Closer: those over them, larger, in the very first frame.
        let closer = view(at, 5.0);
        assert_eq!(run.frame(&closer), Sight::Map);
        let covered = |run: &Run| {
            let parts = run.layer.painted.iter();
            parts.map(|p| p.rect().intersect(closer.rect()).area()).sum::<f32>()
        };
        assert!(run.layer.painted.iter().any(|p| p.id.zoom == 3 && p.part.width() == 0.25));
        assert!((covered(&run) - closer.rect().area()).abs() < 1.0);
        run.settle(&closer);
        assert!(run.layer.painted.iter().all(|p| p.id.zoom == 5));
        // And from a little farther again their quarters.
        let farther = view(at, 4.0);
        run.frame(&farther);
        assert!(run.layer.painted.iter().any(|p| p.id.zoom == 5));
        run.settle(&farther);
        assert!(run.layer.painted.iter().all(|p| p.id.zoom == 4));
    }

    #[test]
    fn closer_than_its_last_zoom_a_map_is_drawn_larger() {
        let s = Sample::new().tiles(0..=3, ImageFormat::Png, 256);
        // Somewhere it has more.
        let more = TileId { zoom: 4, x: 8, y: 5 };
        s.tile(more, &sample::picture(more, ImageFormat::Png, 256));
        let mut run = Run::new(s);
        assert_eq!(run.settle(&view([11.5755, 48.1374], 7.0)), Sight::Map);
        assert!(run.layer.painted.iter().all(|p| p.id == more), "{:?}", run.layer.painted);
        assert_eq!(run.settle(&view([100.0, -30.0], 7.0)), Sight::Map);
        for Painted { id, part, .. } in &run.layer.painted {
            assert_eq!((id.zoom, part.width()), (3, 0.5));
        }
        // Nothing was asked for a second time.
        assert_eq!(run.layer.failure(), None);
    }

    #[test]
    fn a_map_that_has_nothing_there_says_so() {
        let s = Sample::new();
        for id in [TileId { zoom: 12, x: 5, y: 5 }, TileId { zoom: 13, x: 10, y: 10 }] {
            s.tile(id, &sample::picture(id, ImageFormat::Png, 256));
        }
        let mut run = Run::new(s);
        assert_eq!(run.frame(&view([11.5755, 48.1374], 13.0)), Sight::Loading);
        assert_eq!(run.settle(&view([11.5755, 48.1374], 13.0)), Sight::Nothing);
        assert_eq!(run.settle(&view([11.5755, 48.1374], 4.0)), Sight::TooFar);
    }

    #[test]
    fn a_map_that_has_only_a_rough_picture_there_says_so() {
        let s = Sample::new().tiles(0..=1, ImageFormat::Png, 256);
        let far = TileId { zoom: 9, x: 5, y: 5 };
        s.tile(far, &sample::picture(far, ImageFormat::Png, 256));
        let mut run = Run::new(s);
        let at = [11.5755, 48.1374];
        assert_eq!(run.settle(&view(at, 9.0)), Sight::Rough);
        assert!(run.layer.painted() > 0);
        assert_eq!(run.settle(&view(at, 2.0)), Sight::Map);
    }

    #[test]
    fn vector_tiles_are_drawn_in_the_colours_that_are_asked_for_and_as_large_as_seen() {
        let all: &[[i32; 2]] = &[[-80, -80], [4176, -80], [4176, 4176], [-80, 4176]];
        let forest = made::Layer::new("land").with(&[("kind", "forest")], true, &[all]);
        let tile = made::packed(&made::tile(vec![forest, made::Layer::new("ocean")]));
        let s = Sample::new();
        for (zoom, x, y) in [(0, 0, 0), (1, 0, 0), (1, 1, 0), (1, 0, 1), (1, 1, 1)] {
            s.tile(TileId { zoom, x, y }, &tile);
        }
        let mut run = Run::new(s);
        // Much closer than it has tiles for, it is still drawn for the zoom that is seen.
        let v = view([11.5755, 48.1374], 12.0);
        assert_eq!(run.settle(&v), Sight::Map);
        assert!(run.layer.painted.iter().all(|p| {
            // A zoom there is of tiles half as wide.
            p.id.zoom == 11 && p.part.width() == 1.0 && (p.rect().width() - 512.0).abs() < 1.5
        }));
        // To the pixel, and somewhat larger where it is turned.
        assert_eq!(sides(&run), HashSet::from([512]));
        let turned = v.camera().turned(Turn::degrees(20.0), Vec2::ZERO, ROOM);
        run.settle(&View::new(turned, v.rect()));
        assert_eq!(sides(&run), HashSet::from([725]));
        run.settle(&v);
        // In other colours it is drawn anew, and nothing of the former ones is left.
        assert_eq!(run.in_theme(&v, Theme::Dark), Sight::Loading);
        assert_eq!(run.in_theme(&v, Theme::Light), Sight::Loading);
        assert_eq!(run.settle(&v), Sight::Map);
        assert_eq!(run.layer.failure(), None);
        // What was begun in a colour that nobody waits for any more is still being drawn.
        let start = Instant::now();
        while !run.layer.shared.desk().doing.is_empty() {
            assert!(start.elapsed() < Duration::from_secs(30), "it is never let go of");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// How many pixels the tiles are wide that were painted last.
    fn sides(run: &Run) -> HashSet<usize> {
        let of = |p: &Painted| match &run.layer.tiles[&p.id].slot {
            Slot::Ready(Ready { seen: Seen::OnScreen(tile), .. }) => tile.resolution()[0],
            Slot::Ready(Ready { seen: Seen::InPicture(tile), .. }) => tile.resolution()[0],
            Slot::None => 0,
        };
        run.layer.painted.iter().map(of).collect()
    }

    #[test]
    fn a_vector_tile_is_drawn_anew_once_the_map_is_no_longer_zoomed() {
        let sea = made::packed(&made::tile(vec![made::Layer::new("ocean")]));
        let s = Sample::new();
        for (zoom, x, y) in [(0, 0, 0), (1, 0, 0), (1, 1, 0), (1, 0, 1), (1, 1, 1)] {
            s.tile(TileId { zoom, x, y }, &sea);
        }
        let mut run = Run::new(s);
        let at = |zoom: f64| view([11.5755, 48.1374], zoom).in_pixels(1.0);
        run.settle(&at(12.0));
        assert_eq!(sides(&run), HashSet::from([512]));
        // While it is another size in every frame, those that are there are seen, and no other is
        // asked for.
        for step in 1..30 {
            assert_eq!(run.frame(&at(12.0 + 0.01 * f64::from(step))), Sight::Map);
            assert_eq!(sides(&run), HashSet::from([512]));
            assert!(run.layer.loading());
            let desk = run.layer.shared.desk();
            assert!(desk.wanted.is_empty() && desk.doing.is_empty() && desk.done.is_empty());
        }
        // Then there is one for each, as wide as it is seen.
        let last = at(12.3);
        while run.layer.loading() {
            assert_eq!(run.frame(&last), Sight::Map);
            std::thread::sleep(Duration::from_millis(1));
        }
        let wide = (last.world_width() / 11f64.exp2()).round();
        assert_eq!(sides(&run), HashSet::from([wide as usize]));
        assert!(run.layer.painted.iter().all(|p| p.rect().width() == wide as f32));
    }

    #[test]
    fn the_map_goes_on_around_the_earth() {
        let mut run = Run::new(Sample::new().tiles(0..=2, ImageFormat::Png, 256));
        let v = view([179.9, 0.0], 2.0);
        assert_eq!(run.settle(&v), Sight::Map);
        let columns: HashSet<u32> = run.layer.painted.iter().map(|p| p.id.x).collect();
        assert!(columns.contains(&3) && columns.contains(&0));
        for p in &run.layer.painted {
            let [lon, _] = v.under(p.rect().center());
            assert_eq!(p.id.x, ((lon + 180.0) / 90.0) as u32);
        }
    }

    #[test]
    fn what_cannot_be_read_is_said_and_the_rest_is_seen() {
        let s = Sample::new().tiles(0..=2, ImageFormat::Png, 256);
        // A map is told by one of its closest tiles, which is another.
        let good = TileId { zoom: 3, x: 0, y: 0 };
        s.tile(good, &sample::picture(good, ImageFormat::Png, 256));
        let bad = TileId { zoom: 3, x: 4, y: 2 };
        s.tile(bad, &[0x89, b'P', b'N', b'G', 1, 2, 3]);
        let mut run = Run::new(s);
        assert_eq!(run.settle(&view([11.5755, 48.1374], 3.0)), Sight::Map);
        let failure = run.layer.failure().unwrap();
        assert!(failure.contains("3/4/2"), "{failure}");

        // Gone since it was listed: that is said, and nobody waits for it.
        let s = Sample::new().tiles(0..=0, ImageFormat::Png, 256);
        let folder = Folder::new();
        let map = Library::new(&folder.0).link(&s.path).unwrap();
        std::fs::rename(&s.path, s.path.with_extension("away")).unwrap();
        let ctx = Context::default();
        let layer = Layer::open(&map, &ctx);
        let mut run = Run { ctx, layer, _sample: s, _folder: folder };
        assert_eq!(run.settle(&view([11.5755, 48.1374], 0.0)), Sight::Nothing);
        assert!(run.layer.failure().is_some());
    }

    #[test]
    fn a_picture_without_the_map_is_never_made_without_saying_why() {
        let s = Sample::new().tiles(0..=0, ImageFormat::Png, 256);
        let folder = Folder::new();
        let map = Library::new(&folder.0).link(&s.path).unwrap();
        std::fs::rename(&s.path, s.path.with_extension("away")).unwrap();
        let ctx = Context::default();
        let view = view([11.5755, 48.1374], 0.0);
        // That it cannot be read is found by other threads, at any time while this one looks.
        for _ in 0..300 {
            let mut layer = Layer::for_pictures(&map, &ctx);
            let patience = Duration::from_secs(20);
            let (sight, image) = layer.still(&ctx, &view, 1.0, Theme::Dark, patience);
            assert!(sight == Sight::Nothing && image.is_none());
            assert!(layer.failure().is_some() && !layer.loading());
        }
    }

    #[test]
    fn a_map_that_is_let_go_of_can_be_deleted() {
        let (folder, s) = (Folder::new(), Sample::new().tiles(0..=4, ImageFormat::Png, 256));
        let library = Library::new(&folder.0);
        let map = library.import(&s.path, &Progress::default()).unwrap();
        let ctx = Context::default();
        let layer = Layer::open(&map, &ctx);
        let mut run = Run { ctx, layer, _sample: s, _folder: folder };
        // In the middle of reading it.
        run.frame(&view([11.5755, 48.1374], 4.0));
        drop(run.layer);
        library.clear().unwrap();
        assert!(!map.path.exists());
    }

    #[test]
    fn no_more_is_kept_than_there_is_room_for() {
        let mut run = Run::new(Sample::new().tiles(0..=0, ImageFormat::Png, 256));
        let v = view([11.5755, 48.1374], 0.0);
        run.settle(&v);
        let there = |run: &Run| run.layer.tiles.len();
        for x in 0..10 {
            let (slot, pen) = (Slot::None, run.layer.pen);
            let kept = Kept { slot, pen, bytes: KEPT / 8, seen: u64::from(x) };
            run.layer.tiles.insert(TileId { zoom: 9, x, y: 0 }, kept);
        }
        run.layer.frame = 100;
        run.frame(&v);
        // The oldest went, and the one in view did not.
        assert!(there(&run) < 10, "{}", there(&run));
        assert!(run.layer.tiles.contains_key(&TileId { zoom: 9, x: 9, y: 0 }));
        assert!(!run.layer.tiles.contains_key(&TileId { zoom: 9, x: 0, y: 0 }));
        assert!(run.layer.tiles.contains_key(&TileId { zoom: 0, x: 0, y: 0 }));
    }
}
