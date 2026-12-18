//! A map of the Earth in egui, to draw on.
//!
//! Places are `[longitude, latitude]` in degrees, as x and y are. On the map they are places on
//! the *world*: the square that Web Mercator makes of the Earth, from 0 to 1 to the east and to
//! the south, as the tiles of every map on the web are numbered ([`world`], [`degrees`]).
//!
//! A [`Camera`] is what part of the world is looked at, and is moved and zoomed. With the room on
//! the screen it is a [`View`], which says where on the screen a place is and what place is under
//! a point of it; whatever egui can paint can be painted over the map by that.
//!
//! ```
//! use basemap::{Camera, View};
//! use egui::{pos2, vec2, Rect};
//!
//! let room = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
//! let (marienplatz, odeonsplatz) = ([11.5755, 48.1374], [11.5776, 48.1427]);
//! let camera = Camera::over([marienplatz, odeonsplatz], room.size()).unwrap();
//! let view = View::new(camera, room);
//! assert!(room.contains(view.place(marienplatz)));
//! // North is up.
//! assert!(view.place(odeonsplatz).y < view.place(marienplatz).y);
//! ```

//!
//! What the map is of comes from files of tiles ([`Library`]): pictures of the world, the whole of
//! it in one and ever more of them for a closer look. A [`Layer`] is one such map that is open,
//! and paints what is in view. Nothing here asks the network for anything.

mod camera;
mod globe;
mod layer;
mod library;
mod mbtiles;
#[cfg(test)]
mod sample;
mod scale;

use std::path::{Path, PathBuf};

pub use camera::{Camera, View, TILE};
pub use globe::{degrees, distance, world, EARTH, MOST_NORTH};
pub use layer::{Layer, Sight, TileId};
pub use library::{Library, Map, Progress};
pub use mbtiles::{About, Format};
pub use scale::{coordinates, paint_note, paint_scale, Corner, Look, ScaleBar};

/// Why something could not be done with a map, as it can be read by who wanted it.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The file is no map, or none that can be read.
    #[error("{0}")]
    NoMap(String),
    #[error(
        "it has vector tiles, which cannot be drawn yet: only maps whose tiles are PNG, JPEG or \
         WebP pictures can"
    )]
    Vector,
    #[error(
        "another program is not done with it: some of it is in a file beside it that ends in -wal"
    )]
    Unfinished,
    #[error("it was changed while it was copied")]
    Changed,
    #[error("it was cancelled")]
    Cancelled,
    #[error("it is in the list already")]
    Already,
    #[error("its path has characters in it that are no text, and cannot be kept")]
    Name,
    #[error("another window or program has it open")]
    InUse,
    #[error("the maps were last used by a later version of this program")]
    Newer,
    #[error("{}: {error}", .path.display())]
    File { path: PathBuf, error: std::io::Error },
    #[error("{0}")]
    Database(#[from] rusqlite::Error),
}

impl Error {
    fn file(path: &Path, error: std::io::Error) -> Error {
        Error::File { path: path.to_owned(), error }
    }
}
