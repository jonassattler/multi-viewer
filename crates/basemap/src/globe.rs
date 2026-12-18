//! The Earth, and the square that Web Mercator makes of it.

use std::f64::consts::{PI, TAU};

/// The mean radius of the Earth, in metres.
pub const EARTH: f64 = 6_371_008.8;

/// The latitude at which the world ends in the north, and in the south: there it is as high as
/// it is wide. The poles would be infinitely far off.
pub const MOST_NORTH: f64 = 85.051_128_779_806_59;

/// Where on the world a place is: x from 0 at 180° west to 1 at 180° east, y from 0 in the north
/// to 1 in the south. A longitude past 180° is past the edge, on the next world beside this one;
/// a latitude past [`MOST_NORTH`] is at the edge.
pub fn world([lon, lat]: [f64; 2]) -> [f64; 2] {
    let lat = lat.clamp(-MOST_NORTH, MOST_NORTH).to_radians();
    [lon / 360.0 + 0.5, 0.5 - lat.sin().atanh() / TAU]
}

/// The place that is somewhere on the world. Past its edge in the east or the west it has a
/// longitude past 180°.
pub fn degrees([x, y]: [f64; 2]) -> [f64; 2] {
    [(x - 0.5) * 360.0, ((0.5 - y) * TAU).sinh().atan().to_degrees()]
}

/// How far it is from a place to another, in metres, the shortest way over a ball as large as
/// the Earth. It is right to half a percent, as the Earth is no ball.
pub fn distance([lon, lat]: [f64; 2], [to_lon, to_lat]: [f64; 2]) -> f64 {
    let [a, b] = [lat, to_lat].map(f64::to_radians);
    let half = |d: f64| (d / 2.0).sin().powi(2);
    let h = half(b - a) + a.cos() * b.cos() * half((to_lon - lon).to_radians());
    2.0 * EARTH * h.sqrt().min(1.0).asin()
}

/// How many metres the world is wide at a latitude.
pub(crate) fn metres_across(lat: f64) -> f64 {
    2.0 * PI * EARTH * lat.to_radians().cos()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f64; 2], b: [f64; 2], off: f64) -> bool {
        (a[0] - b[0]).abs() <= off && (a[1] - b[1]).abs() <= off
    }

    #[test]
    fn the_world_is_a_square_with_the_north_at_the_top() {
        assert_eq!(world([0.0, 0.0]), [0.5, 0.5]);
        assert!(near(world([-180.0, MOST_NORTH]), [0.0, 0.0], 1e-14));
        assert!(near(world([180.0, -MOST_NORTH]), [1.0, 1.0], 1e-14));
        assert_eq!(world([0.0, 90.0]), world([0.0, MOST_NORTH]));
        assert!(world([190.0, 0.0])[0] > 1.0);
    }

    #[test]
    fn tiles_are_where_every_map_has_them() {
        // The number of a tile as openstreetmap.org reckons it.
        let tile = |lon: f64, lat: f64, zoom: i32| {
            let n = 2f64.powi(zoom);
            let y = (1.0 - lat.to_radians().tan().asinh() / PI) / 2.0 * n;
            [((lon + 180.0) / 360.0 * n).floor(), y.floor()]
        };
        for place in [[11.5755, 48.1374], [-70.67, -33.45], [174.76, -36.85], [-0.0015, 51.4779]] {
            for zoom in [0, 5, 14, 19] {
                let n = 2f64.powi(zoom);
                let is = world(place).map(|v| (v * n).floor());
                assert_eq!(is, tile(place[0], place[1], zoom), "{place:?} {zoom}");
            }
        }
    }

    #[test]
    fn there_and_back_a_place_is_the_same_one() {
        for lon in [-540.0, -180.0, -0.001, 0.0, 11.5755, 180.0, 359.0] {
            for lat in [-85.0, -33.45, -1e-9, 0.0, 48.1374, 85.0] {
                let back = degrees(world([lon, lat]));
                assert!(near(back, [lon, lat], 1e-12), "{lon} {lat}: {back:?}");
            }
        }
    }

    #[test]
    fn distances_are_those_on_the_globe() {
        let degree = EARTH.to_radians();
        assert!((distance([0.0, 0.0], [1.0, 0.0]) - degree).abs() < 1e-6);
        assert!((distance([7.0, 10.0], [7.0, 11.0]) - degree).abs() < 1e-6);
        // At 60° north a degree of longitude is half as long.
        assert!((distance([0.0, 60.0], [0.01, 60.0]) / (degree * 0.01) - 0.5).abs() < 1e-8);
        // Over 180° it is not once around the Earth.
        assert!((distance([179.5, 0.0], [-179.5, 0.0]) - degree).abs() < 1e-6);
        assert!((distance([0.0, -90.0], [50.0, 90.0]) - PI * EARTH).abs() < 1e-6);
        assert_eq!(distance([11.5, 48.1], [11.5, 48.1]), 0.0);
        // A centimetre is one too.
        let step = 0.01 / degree;
        assert!((distance([11.5, 48.1], [11.5, 48.1 + step]) - 0.01).abs() < 1e-8);
    }
}
