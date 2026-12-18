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

mod camera;
mod globe;
mod scale;

pub use camera::{Camera, View, TILE};
pub use globe::{degrees, distance, world, EARTH, MOST_NORTH};
pub use scale::{coordinates, paint_note, paint_scale, Corner, Look, ScaleBar};
