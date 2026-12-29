//! Vector tiles: what there is on a tile by its outline, and not as a picture. They are read as
//! Mapbox wrote them down (MVT 2), and what is on them is told by the names that the Shortbread
//! schema has for it. This is of which kind each thing is, and what it is called; how it looks is
//! said in `draw` and in `names`.

use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;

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

const PLACE: i32 = 1;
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
pub(crate) fn unpack(tile: &[u8]) -> Result<Bytes, String> {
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

/// The layers that say what something is called, and where that is to be written.
const NAMES: [&str; 6] = [
    "place_labels",
    "boundary_labels",
    "street_labels",
    "streets_polygons_labels",
    "water_polygons_labels",
    "water_lines_labels",
];

/// The names of no tile are in as many places as this: of one that has more, the first ones are
/// read.
const MOST_PLACES: usize = 200_000;
/// Longer than this nothing is called.
const LONGEST: usize = 120;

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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

/// What has a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Called {
    Country,
    Capital,
    City,
    State,
    Town,
    Village,
    /// A part of a town, and a part of that.
    Suburb,
    Quarter,
    Hamlet,
    /// A part of the land, or a house on it.
    Spot,
    Lake,
    River,
    Stream,
    Square,
    Street(Way),
    /// Not what a road is called, but the number it has.
    Number(Way),
}

fn called(layer: &str, said: &Said) -> Option<Called> {
    let kind = said.text("kind");
    Some(match layer {
        "place_labels" => match kind {
            "capital" => Called::Capital,
            "state_capital" | "city" => Called::City,
            "town" => Called::Town,
            "village" => Called::Village,
            "suburb" => Called::Suburb,
            "quarter" | "neighbourhood" => Called::Quarter,
            "hamlet" => Called::Hamlet,
            "locality" | "isolated_dwelling" | "farm" | "island" => Called::Spot,
            _ => return None,
        },
        "boundary_labels" => match said.get("admin_level").and_then(RawValue::number) {
            Some(2.0) => Called::Country,
            Some(4.0) => Called::State,
            _ => return None,
        },
        "water_polygons_labels" => Called::Lake,
        // Nobody sees it.
        "water_lines_labels" if said.yes("tunnel") => return None,
        "water_lines_labels" => match kind {
            "river" | "canal" => Called::River,
            _ => Called::Stream,
        },
        "streets_polygons_labels" => Called::Square,
        "street_labels" => match road(said)? {
            Road { link: true, .. } => return None,
            Road { way: Way::Runway | Way::Taxiway | Way::Tram | Way::Rail, .. } => return None,
            Road { way, .. } => Called::Street(way),
        },
        _ => return None,
    })
}

/// A name as it can be written on one line: without what is no character of it.
fn written(name: &str) -> Option<String> {
    // These say how what is around them is read, and are nothing to be seen.
    const UNSEEN: [std::ops::RangeInclusive<char>; 4] = [
        '\u{200b}'..='\u{200f}',
        '\u{202a}'..='\u{202e}',
        '\u{2060}'..='\u{206f}',
        '\u{feff}'..='\u{feff}',
    ];
    let unseen = |c: char| UNSEEN.iter().any(|of| of.contains(&c));
    let seen: String = name.chars().filter(|&c| !unseen(c)).take(LONGEST + 1).collect();
    let line = seen.split(|c: char| c.is_whitespace() || c.is_control());
    let line = line.filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
    (!line.is_empty() && line.chars().count() <= LONGEST).then_some(line)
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

/// What something is called, and where that is.
#[derive(Clone, Debug, PartialEq)]
pub struct Name {
    pub of: Called,
    pub text: String,
    /// What it is called elsewhere, if there it is written in letters that not everybody has.
    pub abroad: Option<String>,
    /// How many live there, or how many square metres there are of it on the world as it is
    /// projected. 0 if nobody says.
    pub size: f32,
    /// How long the line is, in widths of the tile.
    pub long: f32,
    /// `[west, east, north, south]`
    pub bounds: [f32; 4],
    /// The line it is along, or the one place it is at.
    pub line: Vec<[f32; 2]>,
}

/// All that is to be drawn of a tile, in the order of that, and what is to be written on it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub areas: Vec<(Area, Shape)>,
    pub lines: Vec<(Line, Shape)>,
    pub roads: Vec<(Road, Shape)>,
    pub names: Arc<Vec<Name>>,
}

impl Scene {
    pub fn read(tile: &[u8]) -> Result<Scene, String> {
        let mut scene = Scene::default();
        let mut names = Names::default();
        for (name, layer) in layers_of(tile)? {
            let of_names = NAMES.contains(&name.as_str());
            let known = ITS_OWN.contains(&name.as_str()) || OTHERS.contains(&name.as_str());
            if !of_names && !known {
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
                    PLACE if of_names => names.add(&name, &said, shape(1)),
                    LINE if of_names => names.add(&name, &said, shape(2)),
                    _ if of_names => {}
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
        scene.names = Arc::new(names.read());
        Ok(scene)
    }
}

/// The names of a tile while it is read. A street has as many lines on it as it has corners with
/// others, and is called the same on each.
#[derive(Default)]
struct Names {
    places: Vec<Name>,
    /// What each is, what it is called abroad, and its pieces.
    lines: HashMap<(Called, String), (Option<String>, Pieces)>,
    many: usize,
}

type Pieces = Vec<Vec<[f32; 2]>>;

impl Names {
    fn add(&mut self, layer: &str, said: &Said, shape: Option<Shape>) {
        let Some((of, shape)) = called(layer, said).zip(shape) else { return };
        let numbered = match of {
            Called::Street(way) if way >= Way::Secondary => {
                // Of some the road has, the first one is the one it is known by.
                let first = said.text("ref").split([';', '\n', ',']).next();
                first.and_then(written).map(|text| (Called::Number(way), text, None))
            }
            _ => None,
        };
        let named = written(said.text("name")).map(|text| {
            let common = |c: char| c < '\u{250}' || ('\u{1e00}'..'\u{2030}').contains(&c);
            let other = || ["name_en", "name_de"].iter().find_map(|key| written(said.text(key)));
            let abroad = if text.chars().all(common) { None } else { other() };
            (of, text.clone(), abroad.filter(|abroad| *abroad != text))
        });
        for (of, text, abroad) in named.into_iter().chain(numbered) {
            self.many += shape.parts.iter().map(Vec::len).sum::<usize>();
            if self.many > MOST_PLACES {
                return;
            }
            if shape.parts.iter().any(|part| part.len() > 1) {
                let lines = self.lines.entry((of, text)).or_insert((abroad, Vec::new()));
                lines.1.extend(shape.parts.iter().cloned());
                continue;
            }
            let Some(&[at]) = shape.parts.first().map(Vec::as_slice) else { continue };
            // That of the tile beside this one is on that.
            if at.iter().any(|v| !(0.0..1.0).contains(v)) {
                continue;
            }
            let size = said.get("population").or_else(|| said.get("way_area"));
            let size = size.and_then(RawValue::number).unwrap_or(0.0) as f32;
            let bounds = [at[0], at[0], at[1], at[1]];
            self.places.push(Name { of, text, abroad, size, long: 0.0, bounds, line: vec![at] });
        }
    }

    fn read(self) -> Vec<Name> {
        let mut names = self.places;
        for ((of, text), (abroad, lines)) in self.lines {
            for line in joined(lines) {
                let long = line.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]));
                let long = long.sum();
                let (text, abroad, bounds) = (text.clone(), abroad.clone(), bounds_of(&line));
                names.push(Name { of, text, abroad, size: 0.0, long, bounds, line });
            }
        }
        // In the same order every time, whatever the one of the lines was.
        names.sort_by(|a, b| {
            let by = (a.of, &a.text).cmp(&(b.of, &b.text));
            by.then(b.long.total_cmp(&a.long)).then(a.bounds[0].total_cmp(&b.bounds[0]))
        });
        names
    }
}

/// Lines that end where others begin, as one. Where there are more than two, it goes on as straight
/// as it can, and never around more than a right angle.
fn joined(lines: Pieces) -> Pieces {
    /// More ends than this in one place are no street.
    const ENDS: usize = 8;
    let key = |[x, y]: [f32; 2]| (x.to_bits(), y.to_bits());
    let end = |(line, last): (usize, bool)| {
        let line: &Vec<[f32; 2]> = &lines[line];
        let (a, b) = match last {
            false => (line[0], line[1]),
            true => (line[line.len() - 1], line[line.len() - 2]),
        };
        let (x, y) = (b[0] - a[0], b[1] - a[1]);
        let long = x.hypot(y).max(f32::MIN_POSITIVE);
        (a, [x / long, y / long])
    };
    let mut ends: HashMap<(u32, u32), Vec<(usize, bool)>> = HashMap::new();
    let whole = (0..lines.len()).filter(|&i| lines[i].len() > 1);
    for i in whole.clone() {
        for last in [false, true] {
            ends.entry(key(end((i, last)).0)).or_default().push((i, last));
        }
    }
    // The end that each end goes on at.
    let mut on: HashMap<(usize, bool), (usize, bool)> = HashMap::new();
    for at in ends.values().filter(|at| (2..=ENDS).contains(&at.len())) {
        let mut pairs = Vec::new();
        for (i, &a) in at.iter().enumerate() {
            for &b in at[i + 1..].iter().filter(|b| b.0 != a.0) {
                let ([ax, ay], [bx, by]) = (end(a).1, end(b).1);
                // -1 is straight on, and 0 a right angle.
                pairs.push((ax * bx + ay * by, a, b));
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, a, b) in pairs.into_iter().filter(|pair| pair.0 < 0.0) {
            if !on.contains_key(&a) && !on.contains_key(&b) {
                on.insert(a, b);
                on.insert(b, a);
            }
        }
    }
    let mut out = Vec::new();
    let mut done = vec![false; lines.len()];
    let begins = whole.clone().flat_map(|i| [(i, false), (i, true)]);
    // First what begins somewhere, and then what is left: that goes around.
    let begins =
        begins.filter(|end| !on.contains_key(end)).chain(whole.clone().map(|i| (i, false)));
    for begin in begins.collect::<Vec<_>>() {
        let mut line: Vec<[f32; 2]> = Vec::new();
        let mut next = Some(begin);
        while let Some((i, last)) = next.filter(|&(i, _)| !done[i]) {
            done[i] = true;
            let places = lines[i].iter().copied();
            let skip = usize::from(!line.is_empty());
            match last {
                false => line.extend(places.skip(skip)),
                true => line.extend(places.rev().skip(skip)),
            }
            next = on.get(&(i, !last)).copied();
        }
        if !line.is_empty() {
            out.push(line);
        }
    }
    out
}

fn bounds_of<'a>(places: impl IntoIterator<Item = &'a [f32; 2]>) -> [f32; 4] {
    let none = [f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY];
    places
        .into_iter()
        .fold(none, |[x0, x1, y0, y1], &[x, y]| [x0.min(x), x1.max(x), y0.min(y), y1.max(y)])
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
    let bounds = bounds_of(parts.iter().flatten());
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

        /// With a thing of some parts: an area if it is `closed`, and a line if not, or a place if
        /// there is one only. What is said of it is `yes` for a truth, a number, or a text.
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
            let one = parts.iter().all(|part| part.len() == 1);
            let kind = if one {
                PLACE
            } else if closed {
                AREA
            } else {
                LINE
            };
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
    fn what_something_is_called_is_read_with_where_that_is() {
        let place =
            |said: &[(&str, &str)], at| Layer::new("place_labels").with(said, false, &[&[at]]);
        let town = [("kind", "town"), ("name", " Made\u{200e}-up\n Town "), ("population", "1200")];
        let far = [("kind", "city"), ("name", "\u{6771}\u{4eac}"), ("name_en", "Tokyo")];
        let road = [("kind", "primary"), ("name", "Main Road"), ("ref", "B 1;E 30")];
        let scene = Scene::read(&tile(vec![
            place(&town, [2048, 1024]),
            place(&far, [0, 0]),
            // The tile beside this one has it too, and nothing has no name.
            place(&town, [4096, 1024]),
            place(&[("kind", "town"), ("name", " ")], [1, 1]),
            place(&[("kind", "something new"), ("name", "New")], [1, 1]),
            Layer::new("street_labels")
                .with(&road, false, &[ACROSS])
                .with(&[("kind", "primary_link"), ("name", "Exit")], false, &[ACROSS])
                .with(&[("kind", "residential"), ("ref", "7"), ("name", "Lane")], false, &[ACROSS]),
            Layer::new("water_lines_labels").with(
                &[("kind", "ditch"), ("name", "Pipe"), ("tunnel", "yes")],
                false,
                &[ACROSS],
            ),
            Layer::new("boundary_labels")
                .with(&[("admin_level", "2"), ("name", "Nowhere")], false, &[&[[5, 5]]])
                .with(&[("admin_level", "3"), ("name", "A part of it")], false, &[&[[5, 5]]]),
        ]))
        .unwrap();
        let names: Vec<_> = scene.names.iter().map(|n| (n.of, n.text.as_str())).collect();
        assert_eq!(
            names,
            [
                (Called::Country, "Nowhere"),
                (Called::City, "\u{6771}\u{4eac}"),
                (Called::Town, "Made-up Town"),
                (Called::Street(Way::Minor), "Lane"),
                (Called::Street(Way::Primary), "Main Road"),
                (Called::Number(Way::Primary), "B 1"),
            ]
        );
        assert_eq!(scene.names[1].abroad.as_deref(), Some("Tokyo"));
        let (town, road) = (&scene.names[2], &scene.names[4]);
        assert_eq!((town.size, &town.line[..], town.long), (1200.0, &[[0.5, 0.25]][..], 0.0));
        assert_eq!((town.abroad.as_ref(), road.long), (None, 1.03125));
        assert_eq!(road.bounds, [-0.015625, 1.015625, 0.5, 0.5]);
    }

    #[test]
    fn a_street_in_pieces_is_one_line_as_far_as_it_goes_on() {
        let sorted = |mut lines: Vec<Vec<[f32; 2]>>| {
            for line in &mut lines {
                if line[0] > line[line.len() - 1] {
                    line.reverse();
                }
            }
            lines.sort_by(|a, b| a.partial_cmp(b).unwrap());
            lines
        };
        // From its middle both ways, and one piece on its own.
        let pieces = vec![
            vec![[0.5, 0.5], [0.75, 0.5]],
            vec![[0.5, 0.5], [0.25, 0.5]],
            vec![[0.0, 0.5], [0.25, 0.5]],
            vec![[0.0, 0.9], [0.1, 0.9]],
        ];
        let line = vec![[0.0, 0.5], [0.25, 0.5], [0.5, 0.5], [0.75, 0.5]];
        assert_eq!(sorted(joined(pieces.clone())), [line, pieces[3].clone()]);
        // Where a third one meets them, the two that are straight on are one.
        let third = vec![[0.5, 0.5], [0.6, 0.9]];
        let all = [pieces[0].clone(), pieces[1].clone(), third.clone()].to_vec();
        let line = vec![[0.25, 0.5], [0.5, 0.5], [0.75, 0.5]];
        assert_eq!(sorted(joined(all)), [line, third]);
        // No street goes back the way it came, and one that goes around is there once.
        let back = vec![vec![[0.0, 0.0], [0.5, 0.0]], vec![[0.5, 0.0], [0.0, 0.1]]];
        assert_eq!(joined(back).len(), 2);
        let corners = [[0.0, 0.0], [0.2, 0.1], [0.4, 0.0], [0.4, -0.3], [0.2, -0.5], [0.0, -0.3]];
        let around = (0..6).map(|i| vec![corners[i], corners[(i + 1) % 6]]).collect();
        let around = joined(around);
        assert_eq!((around.len(), around[0].len()), (1, 7));
        // More than any corner has, and nothing at all.
        let many = (0..5000).map(|i| vec![[0.0, 0.0], [1.0, i as f32]]).collect();
        assert_eq!(joined(many).len(), 5000);
        assert!(joined(vec![vec![], vec![[0.0, 0.0]]]).is_empty());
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
