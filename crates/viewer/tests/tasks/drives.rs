//! The data for what the knowledge base is about: made up so that whoever does not go by it comes to
//! another number, and it is known which one.

use std::f64::consts::TAU;

use super::data::{noise, Table};

/// How it is called, and what is in it.
pub type File = (&'static str, Table);

pub fn file(name: &str) -> Option<File> {
    Some(match name {
        "rail 5" => ("RT_2026-03-18_V2_R05", rail(80.0)),
        "rail 6" => ("RT_2026-03-18_V2_R06", rail(68.0)),
        "boat" => ("PB_2026-05-06_L3", boat()),
        "bench" => ("PPS_2026-04-22_07", bench()),
        _ => return None,
    })
}

/// 1 within a stretch, 0 outside, and in between over a while at its ends.
fn within(x: f64, [from, to]: [f64; 2], over: f64) -> f64 {
    let rises = |by: f64| (by / over).clamp(0.0, 1.0);
    let up = rises(x - from).min(rises(to - x));
    up * up * (3.0 - 2.0 * up)
}

/// The kilometres of what is on the track.
const DAMAGED: [f64; 2] = [3.2, 3.9];
const TUNNEL: [f64; 2] = [4.3, 4.7];
const MEASURED: [f64; 2] = [5.0, 6.2];
/// What nobody made on purpose, and nobody wrote down.
pub const FAULT: [f64; 2] = [6.80, 6.84];

/// A run of the train, which goes so fast in the measuring section.
fn rail(measured: f64) -> Table {
    let names = [
        ("Time", "s"),
        ("KM", "km"),
        ("LAT", "deg"),
        ("LON", "deg"),
        ("V_GPS", "km/h"),
        ("V_RAD", "km/h"),
        ("Y_11L", "kN"),
        ("Y_11R", "kN"),
        ("Q_11L", "kN"),
        ("YQ_11L", ""),
        ("a_LA11L_z", "m/s2"),
        ("a_LA11R_z", "m/s2"),
        ("a_WK1_z", "m/s2"),
        ("T_LA11L", "Cel"),
        ("T_LA11R", "Cel"),
        ("T_LA12L", "Cel"),
        ("T_LA12R", "Cel"),
        ("p_BC", "bar"),
        ("DMS_3", "um/m"),
        ("ZK_3", ""),
    ];
    const STEP: f64 = 0.01;
    let (mut km, mut speed, mut brakes) = (2.0, 0.0f64, 0.0f64);
    let (mut rows, mut seen) = (Vec::new(), [51.3, 12.4]);
    let mut stood = 0.0;
    for i in 0.. {
        let t = i as f64 * STEP;
        let wants = match km {
            _ if t < 20.0 || km >= 7.6 => 0.0,
            _ => 80.0 + (measured - 80.0) * within(km, [4.75, 6.5], 0.2),
        };
        let by: f64 = if km >= 7.6 { 1.8 } else { 2.16 };
        speed += (wants - speed).clamp(-by * STEP, by * STEP);
        km += speed / 3.6 * STEP / 1000.0;
        brakes += ((if km >= 7.6 && speed > 0.0 { 1.9 } else { 0.0 }) - brakes) * STEP / 0.8;
        // How strong something is that comes with the speed.
        let (goes, full) = (speed / 80.0, (speed / 80.0).powi(2));
        let of = |n: usize| noise(i + n * 1_000_003);
        // The telemetry's, and what the damaged joints do to the wheels: one every 30 m.
        let spikes = (TAU * 44.0 * t).sin() * (0.35 + 0.65 * (TAU * t / 7.0).sin().powi(8));
        let joint = ((km * 1000.0 / 30.0).fract() - 0.5) * 30.0;
        let hit = (-(joint / 1.2).powi(2)).exp() * within(km, DAMAGED, 0.01);
        let curve = within(km, MEASURED, 0.05);
        let fault = within(km, FAULT, 0.004);
        let sways = (TAU * t / 9.0).sin();
        let y = full * (3.0 + 24.0 * curve + 2.0 * sways * (0.4 + curve) + 40.0 * hit);
        let yq = full * (0.08 + 0.38 * curve + 0.04 * sways * (0.4 + curve) + 0.6 * hit);
        let raw = |v: f64, by: f64| v + goes * by * spikes * (0.4 + 0.6 * curve);
        let hot = |by: f64| 1.0 - (-(t - by).max(0.0) / 140.0).exp();
        let dark = TUNNEL[0] < km && km < TUNNEL[1];
        if !dark {
            seen = [51.3 + 0.0015 * (km - 2.0), 12.4 + (km - 2.0) * 0.01435];
        }
        rows.push(vec![
            t,
            km,
            seen[0],
            seen[1],
            if dark { 0.0 } else { (speed + 0.15 * of(1) * goes).max(0.0) },
            speed + 0.05 * of(2) * goes,
            raw(y, 21.0) + 0.3 * of(3),
            raw(0.6 * y, 14.0) + 0.3 * of(4),
            62.0 + full * 6.0 * sways + goes * 1.5 * of(5),
            raw(yq, 0.46) + 0.004 * of(6),
            goes * (4.0 * of(7) + (62.0 * hit + 6.0 * fault) * (TAU * 31.0 * t).sin()),
            goes * (4.0 * of(8) + (71.0 * hit + 78.0 * fault) * (TAU * 33.0 * t).sin()),
            goes * (0.4 * of(9) + 0.5 * (TAU * 1.3 * t).sin()),
            41.0 + 17.0 * hot(20.0) + 0.05 * of(10),
            41.0 + 19.0 * hot(20.0) + 0.05 * of(11),
            40.0 + 18.0 * hot(20.0) + 0.05 * of(12),
            42.0 + 19.0 * hot(20.0) + 33.0 * hot(130.0) + 0.05 * of(13),
            brakes.max(0.0),
            120.0 + full * (20.0 + 118.0 * curve + 4.0 * sways * curve + 60.0 * hit) + 0.6 * of(14),
            0.5 + 0.3 * (TAU * t / 61.0).sin(),
        ]);
        stood += if km >= 7.6 && speed <= 0.0 { STEP } else { 0.0 };
        if stood > 15.0 {
            break;
        }
    }
    Table::new(&names, rows)
}

/// A boat that measures how deep the water is, from the harbour to the north.
fn boat() -> Table {
    let names = [
        ("Zeit", "s"),
        ("POS_N", "deg"),
        ("POS_O", "deg"),
        ("FUEG", "kn"),
        ("TL", "m"),
        ("C_W", "m/s"),
        ("HUB", "m"),
        ("XQ2", ""),
    ];
    const STEP: f64 = 0.2;
    let (mut north, mut rows) = (53.5460, Vec::new());
    for i in 0.. {
        if north > 53.5605 {
            break;
        }
        let t = i as f64 * STEP;
        let line = within(north, [53.5478, 53.5700], 0.0002);
        let knots = 2.0 + 2.0 * line + 2.3 * within(north, [53.5560, 53.5572], 0.0001);
        north += knots * 1852.0 / 3600.0 * STEP / 111_250.0;
        let harbour = within(north, [53.5400, 53.5479], 0.0003);
        let pit = 4.6 * within(north, [53.5520, 53.5540], 0.0003);
        let scour = 3.9 * within(north, [53.5585, 53.5592], 0.0002);
        let shoal = 1.9 * within(north, [53.5497, 53.5505], 0.0003);
        let floor = 4.4 + 0.2 * (TAU * t / 83.0).sin();
        let deep = floor - 2.9 * harbour + pit + scour - shoal;
        let lost = i % 97 == 41 || i % 331 == 7;
        rows.push(vec![
            t,
            north,
            9.9 + 0.3 * (north - 53.546),
            knots + 0.05 * noise(i),
            if lost { 0.0 } else { deep + 0.01 * noise(i + 7_000_003) },
            1440.0,
            0.12 * (TAU * t / 4.3).sin(),
            (TAU * t / 200.0).cos(),
        ]);
    }
    Table::new(&names, rows)
}

/// A pump that is started after 20 s.
fn bench() -> Table {
    let names = [
        ("Time", "s"),
        ("Q_1", ""),
        ("Q_2", ""),
        ("n_P", "1/min"),
        ("p_D", "bar"),
        ("T_OEL", "Cel"),
    ];
    let row = |i: usize| {
        let t = i as f64 * 0.1;
        let runs = (t - 20.0).max(0.0);
        let n = 1500.0 * (1.0 - (-runs / 1.5).exp());
        // The flow meters show too much until they are right.
        let wrong = if runs > 0.0 { 1.0 + 0.9 * (-runs / 7.0).exp() } else { 1.0 };
        let flow = |full: f64, n: usize| {
            let sways = 1.0 + 0.02 * (TAU * t / 40.0).sin();
            full * runs.min(3.0) / 3.0 * wrong * sways + 0.1 * noise(i + n * 1_000_003)
        };
        let p = 180.0 * n / 1500.0 + 0.8 * noise(i);
        vec![t, flow(60.0, 1), flow(51.0, 2), n, p, 38.0 + 9.0 * t / 300.0]
    };
    Table::new(&names, (0..3001).map(row).collect())
}
