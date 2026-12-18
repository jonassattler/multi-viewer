//! Vector tiles: what there is on a tile by its outline, and not as a picture. They are read as
//! Mapbox wrote them down (MVT 2), and what is on them is told by the names that the Shortbread
//! schema has for it. This is of which kind each thing is; how it looks is said in `draw`.

use std::io::Read;

use prost::bytes::Bytes;
use prost::Message;

/// How many bytes a tile has at the most, once it is unpacked.
const MOST: u64 = 64 << 20;

// --- the file ------------------------------------------------------------------------------

/// A tile, with its layers as they are: most of them are not needed.
#[derive(Clone, PartialEq, Message)]
struct RawTile {
    #[prost(bytes = "bytes", repeated, tag = "3")]
    layers: Vec<Bytes>,
}

#[derive(Clone, PartialEq, Message)]
struct RawName {
    #[prost(string, tag = "1")]
    name: String,
}

#[derive(Clone, PartialEq, Message)]
struct RawLayer {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(message, repeated, tag = "2")]
    features: Vec<RawFeature>,
    #[prost(string, repeated, tag = "3")]
    keys: Vec<String>,
    #[prost(message, repeated, tag = "4")]
    values: Vec<RawValue>,
    /// How many steps there are from one side of the tile to the other.
    #[prost(uint32, optional, tag = "5")]
    extent: Option<u32>,
    #[prost(uint32, tag = "15")]
    version: u32,
}

#[derive(Clone, PartialEq, Message)]
struct RawFeature {
    #[prost(uint32, repeated, tag = "2")]
    tags: Vec<u32>,
    #[prost(int32, tag = "3")]
    kind: i32,
    #[prost(uint32, repeated, tag = "4")]
    geometry: Vec<u32>,
}

const LINE: i32 = 2;
const AREA: i32 = 3;

/// One of these is there.
#[derive(Clone, PartialEq, Message)]
struct RawValue {
    #[prost(string, optional, tag = "1")]
    text: Option<String>,
    #[prost(float, optional, tag = "2")]
    float: Option<f32>,
    #[prost(double, optional, tag = "3")]
    double: Option<f64>,
    #[prost(int64, optional, tag = "4")]
    int: Option<i64>,
    #[prost(uint64, optional, tag = "5")]
    uint: Option<u64>,
    #[prost(sint64, optional, tag = "6")]
    sint: Option<i64>,
    #[prost(bool, optional, tag = "7")]
    truth: Option<bool>,
}

impl RawValue {
    fn number(&self) -> Option<f64> {
        let float = self.double.or(self.float.map(f64::from));
        let int = self.int.or(self.sint).map(|v| v as f64);
        float.or(int).or(self.uint.map(|v| v as f64))
    }

    fn yes(&self) -> bool {
        let text = || self.text.as_deref().is_some_and(|t| matches!(t, "yes" | "true" | "1"));
        self.truth.unwrap_or_else(|| self.number().map_or_else(text, |v| v != 0.0))
    }
}

/// What is said of one thing on a tile.
struct Said<'a> {
    layer: &'a RawLayer,
    tags: &'a [u32],
}

impl<'a> Said<'a> {
    fn get(&self, name: &str) -> Option<&'a RawValue> {
        let of = self.tags.chunks_exact(2);
        let key = |pair: &&[u32]| self.layer.keys.get(pair[0] as usize).is_some_and(|k| k == name);
        self.layer.values.get(of.into_iter().find(key)?[1] as usize)
    }

    fn text(&self, name: &str) -> &'a str {
        self.get(name).and_then(|v| v.text.as_deref()).unwrap_or_default()
    }

    fn yes(&self, name: &str) -> bool {
        self.get(name).is_some_and(RawValue::yes)
    }
}

/// A tile out of what it is packed in, if it is.
fn unpack(tile: &[u8]) -> Result<Bytes, String> {
    if !tile.starts_with(&[0x1f, 0x8b]) {
        return Ok(Bytes::copy_from_slice(tile));
    }
    let mut out = Vec::new();
    let mut from = flate2::read::MultiGzDecoder::new(tile).take(MOST + 1);
    from.read_to_end(&mut out).map_err(|e| format!("it cannot be unpacked: {e}"))?;
    if out.len() as u64 > MOST {
        return Err("unpacked it is larger than 64 MB".to_owned());
    }
    Ok(out.into())
}

fn layers_of(tile: &[u8]) -> Result<Vec<(String, Bytes)>, String> {
    let wrong = |e: prost::DecodeError| format!("it is no vector tile: {e}");
    let raw = RawTile::decode(unpack(tile)?).map_err(wrong)?;
    let named = |layer: Bytes| Ok((RawName::decode(layer.clone())?.name, layer));
    raw.layers.into_iter().map(named).collect::<Result<_, _>>().map_err(wrong)
}

/// The names of the layers of a tile, or why it is no vector tile.
pub fn layers(tile: &[u8]) -> Result<Vec<String>, String> {
    Ok(layers_of(tile)?.into_iter().map(|(name, _)| name).collect())
}

// --- the schema ----------------------------------------------------------------------------

/// The layers that only Shortbread has, or that only it calls that.
pub const ITS_OWN: [&str; 6] =
    ["streets", "street_polygons", "street_labels", "water_polygons", "water_lines", "ocean"];

/// The layers that something is drawn of, beside some of the former.
const OTHERS: [&str; 11] = [
    "land",
    "sites",
    "buildings",
    "bridges",
    "boundaries",
    "ferries",
    "aerialways",
    "pier_lines",
    "pier_polygons",
    "dam_lines",
    "dam_polygons",
];

/// What an area is. Those further down are drawn over those before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Area {
    Homes,
    Works,
    Field,
    Grass,
    Garden,
    Scrub,
    Forest,
    Graves,
    Rock,
    Sand,
    Wet,
    Site,
    Parking,
    Water,
    Ice,
    Pier,
    Bridge,
    Square,
    Runway,
    Building,
}

/// What goes along a line. The more important one is further down, and over the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Way {
    Path,
    Track,
    Service,
    Taxiway,
    Runway,
    Minor,
    Tertiary,
    Secondary,
    Primary,
    Trunk,
    Motorway,
    Tram,
    Rail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Tunnel,
    Ground,
    Bridge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Road {
    pub level: Level,
    pub way: Way,
    /// Whether it only leads to others: such a one is narrower.
    pub link: bool,
}

/// A line that is not a way. Those further down are drawn over those before.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Line {
    Stream,
    River,
    Pier,
    Ferry,
    Cable,
    State,
    /// Of a country that not everybody sees there.
    Disputed,
    Country,
}

fn area(layer: &str, said: &Said) -> Option<Area> {
    let kind = said.text("kind");
    Some(match layer {
        "ocean" => Area::Water,
        "water_polygons" if kind == "glacier" => Area::Ice,
        "water_polygons" => Area::Water,
        "land" => match kind {
            "residential" | "garages" => Area::Homes,
            "commercial" | "industrial" | "retail" | "railway" | "landfill" | "brownfield"
            | "farmyard" | "quarry" => Area::Works,
            "farmland" | "greenhouse_horticulture" | "plant_nursery" | "orchard" | "vineyard" => {
                Area::Field
            }
            "grass" | "grassland" | "meadow" | "greenfield" | "village_green" => Area::Grass,
            "park" | "garden" | "golf_course" | "miniature_golf" | "playground"
            | "recreation_ground" | "allotments" => Area::Garden,
            "scrub" | "heath" => Area::Scrub,
            "forest" => Area::Forest,
            "cemetery" | "grave_yard" => Area::Graves,
            "bare_rock" | "scree" | "shingle" => Area::Rock,
            "sand" | "beach" => Area::Sand,
            "swamp" | "bog" | "string_bog" | "wet_meadow" | "marsh" => Area::Wet,
            _ => return None,
        },
        "sites" => match kind {
            "parking" | "bicycle_parking" => Area::Parking,
            "construction" => Area::Works,
            _ => Area::Site,
        },
        "buildings" => Area::Building,
        "bridges" => Area::Bridge,
        "pier_polygons" | "dam_polygons" => Area::Pier,
        "street_polygons" if said.yes("tunnel") => return None,
        "street_polygons" => match kind {
            "runway" | "taxiway" => Area::Runway,
            _ => Area::Square,
        },
        _ => return None,
    })
}

fn road(said: &Said) -> Option<Road> {
    let kind = said.text("kind");
    let (kind, link) = match kind.strip_suffix("_link") {
        Some(kind) => (kind, true),
        None => (kind, said.yes("link")),
    };
    let way = match kind {
        "motorway" => Way::Motorway,
        "trunk" => Way::Trunk,
        "primary" => Way::Primary,
        "secondary" => Way::Secondary,
        "tertiary" => Way::Tertiary,
        "unclassified" | "residential" | "living_street" | "pedestrian" | "busway" => Way::Minor,
        "service" => Way::Service,
        "track" => Way::Track,
        "footway" | "path" | "cycleway" | "steps" | "bridleway" => Way::Path,
        "runway" => Way::Runway,
        "taxiway" => Way::Taxiway,
        "rail" => Way::Rail,
        "narrow_gauge" | "tram" | "light_rail" | "funicular" | "subway" | "monorail" => Way::Tram,
        _ => return None,
    };
    let aside = way == Way::Rail && matches!(said.text("service"), "yard" | "siding" | "spur");
    let level = match (said.yes("tunnel"), said.yes("bridge")) {
        (true, _) => Level::Tunnel,
        (_, true) => Level::Bridge,
        _ => Level::Ground,
    };
    Some(Road { level, way, link: link || aside })
}

fn line(layer: &str, said: &Said) -> Option<Line> {
    Some(match layer {
        "water_lines" if said.yes("tunnel") => return None,
        "water_lines" => match said.text("kind") {
            "river" | "canal" => Line::River,
            _ => Line::Stream,
        },
        "pier_lines" | "dam_lines" => Line::Pier,
        "ferries" => Line::Ferry,
        "aerialways" => Line::Cable,
        // At sea it is nothing that can be seen.
        "boundaries" if said.yes("maritime") => return None,
        "boundaries" => match said.get("admin_level").and_then(RawValue::number) {
            Some(level) if level > 2.0 => Line::State,
            _ if said.yes("disputed") => Line::Disputed,
            _ => Line::Country,
        },
        _ => return None,
    })
}

// --- what is on a tile ---------------------------------------------------------------------

/// The outline of something, or the line it is. Places on it are from 0 to 1 to the east and to
/// the south, and some way over that: a tile knows a little of what is beside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    /// `[west, east, north, south]`
    pub bounds: [f32; 4],
    pub parts: Vec<Vec<[f32; 2]>>,
}

/// All that is to be drawn of a tile, in the order of that.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub areas: Vec<(Area, Shape)>,
    pub lines: Vec<(Line, Shape)>,
    pub roads: Vec<(Road, Shape)>,
}

impl Scene {
    pub fn read(tile: &[u8]) -> Result<Scene, String> {
        let mut scene = Scene::default();
        for (name, layer) in layers_of(tile)? {
            if !ITS_OWN.contains(&name.as_str()) && !OTHERS.contains(&name.as_str()) {
                continue;
            }
            let layer = RawLayer::decode(layer).map_err(|e| format!("{name}: {e}"))?;
            let extent = layer.extent.unwrap_or(4096);
            if extent == 0 {
                return Err(format!("{name}: it is nothing wide"));
            }
            for feature in &layer.features {
                let said = Said { layer: &layer, tags: &feature.tags };
                // One that is broken is left out, and the others are drawn.
                let shape = |least| shape(&feature.geometry, extent, least);
                match feature.kind {
                    AREA => scene.areas.extend(area(&name, &said).zip(shape(3))),
                    LINE if name == "streets" => scene.roads.extend(road(&said).zip(shape(2))),
                    LINE => scene.lines.extend(line(&name, &said).zip(shape(2))),
                    _ => {}
                }
            }
        }
        scene.areas.sort_by_key(|&(of, _)| of);
        scene.lines.sort_by_key(|&(of, _)| of);
        scene.roads.sort_by_key(|&(of, _)| of);
        Ok(scene)
    }
}

/// The parts of a shape that have so many places at `least`. It is written as what a pen does:
/// to go somewhere, to draw lines from there, and to close what it drew.
fn shape(commands: &[u32], extent: u32, least: usize) -> Option<Shape> {
    let mut parts: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut at = [0i32; 2];
    let mut rest = commands;
    while let Some((&command, after)) = rest.split_first() {
        rest = after;
        let (id, count) = (command & 7, (command >> 3) as usize);
        if id == 7 {
            continue;
        }
        if !matches!(id, 1 | 2) || count > rest.len() / 2 {
            return None;
        }
        let (steps, after) = rest.split_at(count * 2);
        rest = after;
        if id == 1 {
            parts.push(Vec::new());
        }
        let part = parts.last_mut()?;
        for step in steps.chunks_exact(2) {
            for (at, &by) in at.iter_mut().zip(step) {
                *at = at.wrapping_add((by >> 1) as i32 ^ -((by & 1) as i32));
            }
            part.push(at.map(|v| (f64::from(v) / f64::from(extent)) as f32));
        }
    }
    parts.retain(|part| part.len() >= least);
    let mut bounds = [f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY];
    for [x, y] in parts.iter().flatten().copied() {
        let [x0, x1, y0, y1] = bounds;
        bounds = [x0.min(x), x1.max(x), y0.min(y), y1.max(y)];
    }
    (!parts.is_empty()).then_some(Shape { bounds, parts })
}

// --- made up for the tests -----------------------------------------------------------------

/// Vector tiles for the tests.
#[cfg(test)]
pub mod made {
    use super::*;

    pub struct Layer(RawLayer);

    fn zigzag(v: i32) -> u32 {
        ((v << 1) ^ (v >> 31)) as u32
    }

    impl Layer {
        pub fn new(name: &str) -> Layer {
            let layer = RawLayer {
                name: name.to_owned(),
                extent: Some(4096),
                version: 2,
                ..RawLayer::default()
            };
            Layer(layer)
        }

        /// With a thing of some parts: an area if it is `closed`, and a line if not. What is said
        /// of it is `yes` for a truth, a number, or a text.
        pub fn with(mut self, said: &[(&str, &str)], closed: bool, parts: &[&[[i32; 2]]]) -> Layer {
            let mut tags = Vec::new();
            for (key, value) in said {
                tags.extend([self.0.keys.len() as u32, self.0.values.len() as u32]);
                self.0.keys.push((*key).to_owned());
                let mut to = RawValue::default();
                match (*value, value.parse()) {
                    ("yes" | "no", _) => to.truth = Some(*value == "yes"),
                    (_, Ok(number)) => to.double = Some(number),
                    (text, _) => to.text = Some(text.to_owned()),
                }
                self.0.values.push(to);
            }
            let mut geometry = Vec::new();
            let mut at = [0; 2];
            for part in parts {
                for (i, place) in part.iter().enumerate() {
                    match i {
                        0 => geometry.push(1 << 3 | 1),
                        1 => geometry.push(((part.len() - 1) as u32) << 3 | 2),
                        _ => {}
                    }
                    geometry.extend([0, 1].map(|i| zigzag(place[i] - at[i])));
                    at = *place;
                }
                if closed {
                    geometry.push(1 << 3 | 7);
                }
            }
            let kind = if closed { AREA } else { LINE };
            self.0.features.push(RawFeature { tags, kind, geometry });
            self
        }

        pub fn broken(mut self) -> Layer {
            let feature = self.0.features.last_mut().unwrap();
            feature.geometry.truncate(feature.geometry.len() / 2);
            self
        }
    }

    pub fn tile(layers: Vec<Layer>) -> Vec<u8> {
        let layers = layers.into_iter().map(|l| l.0.encode_to_vec().into()).collect();
        RawTile { layers }.encode_to_vec()
    }

    pub fn packed(tile: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut to = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        to.write_all(tile).unwrap();
        to.finish().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::made::{packed, tile, Layer};
    use super::*;

    const SQUARE: &[[i32; 2]] = &[[0, 0], [1024, 0], [1024, 1024], [0, 1024]];
    const HOLE: &[[i32; 2]] = &[[256, 256], [256, 512], [512, 512], [512, 256]];
    const ACROSS: &[[i32; 2]] = &[[-64, 2048], [4160, 2048]];

    #[test]
    fn what_is_on_a_tile_is_where_it_was_put_packed_or_not() {
        let made = tile(vec![
            Layer::new("streets").with(&[("kind", "primary"), ("bridge", "yes")], false, &[ACROSS]),
            Layer::new("land").with(&[("kind", "forest")], true, &[SQUARE, HOLE]),
            Layer::new("pois").with(&[("amenity", "bench")], true, &[SQUARE]),
        ]);
        for bytes in [&made, &packed(&made)] {
            assert_eq!(layers(bytes).unwrap(), ["streets", "land", "pois"]);
            let scene = Scene::read(bytes).unwrap();
            let [(Area::Forest, forest)] = &scene.areas[..] else { panic!("{scene:?}") };
            assert_eq!(forest.bounds, [0.0, 0.25, 0.0, 0.25]);
            assert_eq!(
                forest.parts[1],
                [[0.0625, 0.0625], [0.0625, 0.125], [0.125, 0.125], [0.125, 0.0625]]
            );
            let road = Road { level: Level::Bridge, way: Way::Primary, link: false };
            assert_eq!(scene.roads.len(), 1);
            assert_eq!(scene.roads[0].0, road);
            assert_eq!(scene.roads[0].1.parts, [[[-0.015625, 0.5], [1.015625, 0.5]]]);
        }
    }

    #[test]
    fn things_are_told_by_what_is_said_of_them_and_drawn_in_order() {
        let line = |layer: &str, said: &[(&str, &str)]| {
            Scene::read(&tile(vec![Layer::new(layer).with(said, false, &[ACROSS])])).unwrap()
        };
        let road = |said: &[(&str, &str)]| line("streets", said).roads.first().map(|r| r.0);
        let is = |way, level, link| Some(Road { level, way, link });
        assert_eq!(road(&[("kind", "motorway_link")]), is(Way::Motorway, Level::Ground, true));
        assert_eq!(
            road(&[("kind", "trunk"), ("link", "yes"), ("tunnel", "1")]),
            is(Way::Trunk, Level::Tunnel, true)
        );
        assert_eq!(
            road(&[("kind", "rail"), ("service", "yard")]),
            is(Way::Rail, Level::Ground, true)
        );
        assert_eq!(road(&[("kind", "something new")]), None);
        let other =
            |layer: &str, said: &[(&str, &str)]| line(layer, said).lines.first().map(|l| l.0);
        assert_eq!(other("water_lines", &[("kind", "canal")]), Some(Line::River));
        assert_eq!(other("water_lines", &[("kind", "ditch"), ("tunnel", "yes")]), None);
        let border = |said: &[(&str, &str)]| other("boundaries", said);
        assert_eq!(border(&[("admin_level", "4")]), Some(Line::State));
        assert_eq!(border(&[("admin_level", "2"), ("maritime", "no")]), Some(Line::Country));
        assert_eq!(border(&[("admin_level", "2"), ("disputed", "yes")]), Some(Line::Disputed));
        assert_eq!(border(&[("admin_level", "2"), ("maritime", "yes")]), None);

        let square =
            |layer: &str, kind: &str| Layer::new(layer).with(&[("kind", kind)], true, &[SQUARE]);
        let scene = Scene::read(&tile(vec![
            square("buildings", ""),
            square("water_polygons", "glacier"),
            square("water_polygons", "river"),
            square("land", "residential"),
            square("land", "unheard of"),
            square("street_polygons", "runway"),
        ]));
        let areas: Vec<Area> = scene.unwrap().areas.iter().map(|a| a.0).collect();
        assert_eq!(areas, [Area::Homes, Area::Water, Area::Ice, Area::Runway, Area::Building]);
    }

    #[test]
    fn what_is_broken_is_left_out_or_said() {
        let streets = |layer: Layer| layer.with(&[("kind", "primary")], false, &[ACROSS]);
        let made = streets(streets(Layer::new("streets")).broken());
        assert_eq!(Scene::read(&tile(vec![made])).unwrap().roads.len(), 1);
        // Nothing is drawn by going on from nowhere, by what no pen does, and by too few places.
        for commands in [&[2 << 3 | 2, 0, 0, 1, 1][..], &[1 << 3 | 5, 0, 0], &[9, 2, 2], &[]] {
            assert_eq!(shape(commands, 4096, 2), None, "{commands:?}");
        }
        assert_eq!(shape(&[u32::MAX - 5, 1, 1], 4096, 1), None);
        // As far as a number goes, and on from there.
        assert!(shape(&[9, u32::MAX, u32::MAX, 10, u32::MAX, 7], 4096, 2).is_some());
        assert!(Scene::read(b"\x89PNG and so on").is_err());
        assert!(Scene::read(&[0x1f, 0x8b, 8, 0, 1, 2]).is_err());
        assert_eq!(Scene::read(&[]), Ok(Scene::default()));
    }
}
