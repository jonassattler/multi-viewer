//! The data of the tasks: made up, so that it is known what is to be found in it.

use std::f64::consts::TAU;
use std::fmt::Write as _;

/// By how much of its step the position in `control` overshoots, in %.
pub const OVERSHOOT: f64 = 25.0;

pub struct Table {
    names: Vec<(&'static str, &'static str)>,
    rows: Vec<Vec<f64>>,
}

impl Table {
    pub fn new(names: &[(&'static str, &'static str)], rows: Vec<Vec<f64>>) -> Table {
        Table { names: names.to_vec(), rows }
    }

    /// The numbers of one of its columns, as they are written.
    pub fn column(&self, name: &str) -> Vec<f64> {
        let at = self.names.iter().position(|(n, _)| *n == name).expect("there is such a column");
        self.rows.iter().map(|row| written(row[at]).parse().unwrap()).collect()
    }

    pub fn csv(&self) -> String {
        let line = |of: &dyn Fn(&(&'static str, &'static str)) -> &'static str| {
            self.names.iter().map(of).collect::<Vec<_>>().join(",")
        };
        let mut out = format!("{}\n{}\n", line(&|n| n.0), line(&|n| n.1));
        for row in &self.rows {
            let row: Vec<String> = row.iter().map(|v| written(*v)).collect();
            let _ = writeln!(out, "{}", row.join(","));
        }
        out
    }
}

fn written(v: f64) -> String {
    format!("{v:.4}")
}

/// Numbers from -1 to 1 that look like chance and are the same every time.
pub fn noise(i: usize) -> f64 {
    let mut x = i as u64 ^ 0x9e37_79b9_7f4a_7c15;
    for _ in 0..3 {
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x ^= x >> 27;
    }
    (x % 2_000_001) as f64 / 1e6 - 1.0
}

pub fn pressure(t: f64) -> f64 {
    5.0 + (TAU * t / 120.0).sin()
}

/// What Sensor_A of `delay` has: something slow without a period.
fn wanders(t: f64) -> f64 {
    let part = |by: f64, every: f64, from: f64| by * (TAU * (t + from) / every).sin();
    20.0 + part(3.0, 47.0, 3.0) + part(2.0, 19.3, 7.0) + part(1.2, 11.9, 1.0) + part(0.8, 7.1, 5.0)
}

/// One of the made-up files, None where that is a file of the test data.
pub fn table(name: &str) -> Option<Table> {
    let times = |n: usize, step: f64| (0..n).map(move |i| (i, i as f64 * step));
    Some(match name {
        "machine" => {
            let row = |(_, t): (usize, f64)| {
                let speed = 1500.0 - 1000.0 * (TAU * t / 20.0).cos();
                let torque = 40.0 + 0.02 * (speed - 500.0) + 5.0 * (TAU * 0.7 * t).sin();
                let shakes = 1.5 * (TAU * 50.0 * t).sin() + 0.6 * (TAU * 120.0 * t).sin();
                vec![t, speed, torque, shakes]
            };
            let names =
                [("Time", "s"), ("RotorSpeed", "1/min"), ("Torque", "N.m"), ("Vibration", "m/s2")];
            Table::new(&names, times(10_001, 0.002).map(row).collect())
        }
        "climate" => {
            let row = |(i, t): (usize, f64)| {
                let warm = (TAU * (t - 9.0) / 24.0).sin();
                vec![t, 18.0 + 7.0 * warm + 0.01 * t, 60.0 - 20.0 * warm + 2.0 * noise(i)]
            };
            let names = [("Time", "h"), ("Temperature", "Cel"), ("Humidity", "%")];
            Table::new(&names, times(1441, 1.0 / 6.0).map(row).collect())
        }
        "heart" => {
            let row = |(i, t): (usize, f64)| {
                let runs = [[300.0, 400.0], [700.0, 730.0], [1000.0, 1150.0], [1500.0, 1520.0]];
                let rate = match runs.iter().any(|[from, to]| (from..=to).contains(&&t)) {
                    true => 163.0,
                    false => 118.0 + 8.0 * (TAU * t / 600.0).sin(),
                };
                vec![
                    t,
                    match i {
                        350 => 175.0,
                        1077 => 171.0,
                        _ => (rate + 3.0 * noise(i)).round(),
                    },
                ]
            };
            Table::new(
                &[("Time", "s"), ("HeartRate", "1/min")],
                times(1801, 1.0).map(row).collect(),
            )
        }
        "power" => {
            let there = |&(_, t): &(usize, f64)| {
                !(50_030.0..53_990.0).contains(&t) && !(70_030.0..71_170.0).contains(&t)
            };
            let row = |(i, t): (usize, f64)| {
                let load = 300.0 - 120.0 * (TAU * t / 86_400.0).cos() + 15.0 * noise(i);
                let day = (21_600.0..79_200.0).contains(&t);
                vec![t, if i == 750 { 611.5 } else { load }, if day { 31.5 } else { 22.5 }]
            };
            let names = [("Time", "s"), ("Load", "kW"), ("Tariff", "")];
            Table::new(&names, times(1441, 60.0).filter(there).map(row).collect())
        }
        "pressure" => {
            let wrong = [311, 1277, 2050, 2844, 3603, 4419, 5190, 5741];
            let row = |(i, t): (usize, f64)| {
                let off = match wrong.iter().position(|w| *w == i) {
                    Some(n) if n % 2 == 0 => 20.0,
                    Some(_) => -12.0,
                    None => 0.0,
                };
                vec![t, pressure(t) + 0.02 * noise(i) + off]
            };
            Table::new(&[("Time", "s"), ("Pressure", "bar")], times(6001, 0.1).map(row).collect())
        }
        "delay" => {
            let row = |(i, t): (usize, f64)| {
                vec![t, wanders(t), 1.0 + wanders(t - 2.5) + 0.05 * noise(i)]
            };
            let names = [("Time", "s"), ("Sensor_A", "Cel"), ("Sensor_B", "Cel")];
            Table::new(&names, times(3001, 0.1).map(row).collect())
        }
        "tank" => {
            // Filled four times, each at a rate of its own, and drained slowly.
            let fills =
                [(120.0, 1.0, 10.0), (430.0, 3.0, 5.0), (600.0, 2.0, 12.0), (780.0, 1.5, 6.0)];
            let row = |(_, t): (usize, f64)| {
                let filled =
                    fills.iter().map(|(at, by, over)| by / (1.0 + (-(t - at) / over).exp()));
                vec![t, 1.0 + filled.sum::<f64>() - 0.004 * t]
            };
            Table::new(&[("Time", "s"), ("Level", "m")], times(1801, 0.5).map(row).collect())
        }
        "control" => {
            // A mass on a spring, damped so that it overshoots by that much.
            let ln = (OVERSHOOT / 100.0).ln();
            let damped = -ln / (ln * ln + std::f64::consts::PI.powi(2)).sqrt();
            let row = |(_, t): (usize, f64)| {
                let (after, fast) = ((t - 50.0).max(0.0), 0.4);
                let turns = fast * (1.0 - damped * damped).sqrt();
                let left = (-damped * fast * after).exp()
                    * ((turns * after).cos() + damped * fast / turns * (turns * after).sin());
                vec![t, if t >= 50.0 { 10.0 } else { 0.0 }, 10.0 * (1.0 - left)]
            };
            let names = [("Time", "s"), ("Setpoint", "mm"), ("Position", "mm")];
            Table::new(&names, times(2001, 0.1).map(row).collect())
        }
        _ => return None,
    })
}

// --- what is known of it ---------------------------------------------------------------------------

/// The stretches of samples that are so, each with its highest and its lowest value.
pub fn stretches(
    time: &[f64],
    values: &[f64],
    is: impl Fn(f64) -> bool,
) -> Vec<([f64; 2], f64, f64)> {
    let mut out: Vec<([f64; 2], f64, f64)> = Vec::new();
    let mut open = false;
    for (&t, &v) in time.iter().zip(values) {
        let here = is(v);
        match (here, open, out.last_mut()) {
            (true, true, Some((span, high, low))) => {
                (span[1], *high, *low) = (t, high.max(v), low.min(v));
            }
            (true, ..) => out.push(([t, t], v, v)),
            _ => {}
        }
        open = here;
    }
    out
}

/// The value at a time: that of the sample before it.
pub fn near(time: &[f64], values: &[f64], at: f64) -> f64 {
    values[time.partition_point(|t| *t <= at + 1e-6).saturating_sub(1)]
}

pub fn percentile(mut values: Vec<f64>, share: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    let at = share / 100.0 * (values.len() - 1) as f64;
    let (low, part) = (at.floor() as usize, at.fract());
    values[low] + part * (values[(low + 1).min(values.len() - 1)] - values[low])
}

/// How strong a frequency is in the middle of a series.
pub fn amplitude(time: &[f64], values: &[f64], frequency: f64) -> f64 {
    let some = time.len() / 4..time.len() * 3 / 4;
    let (mut a, mut b, n) = (0.0, 0.0, some.len() as f64);
    for i in some {
        let turn = TAU * frequency * time[i];
        (a, b) = (a + values[i] * turn.cos(), b + values[i] * turn.sin());
    }
    2.0 * a.hypot(b) / n
}

/// Whether nearly all of a series is what it should be, by a share of how far that reaches.
pub fn close(
    time: &[f64],
    values: &[f64],
    right_time: &[f64],
    right: &[f64],
    within: f64,
) -> Result<(), String> {
    let least = right.iter().copied().fold(f64::INFINITY, f64::min);
    let most = right.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let within = within * (most - least).max(most.abs());
    let there: Vec<_> = time.iter().zip(values).filter(|(_, v)| v.is_finite()).collect();
    if there.len() * 10 < right.len() {
        return Err(format!("it has {} samples", there.len()));
    }
    let off = there.iter().filter(|(t, v)| (near(right_time, right, **t) - **v).abs() > within);
    let off: Vec<_> = off.collect();
    match off.len() * 20 > there.len() {
        false => Ok(()),
        true => Err(format!("{} of {} are wrong, as {:?}", off.len(), there.len(), off[0])),
    }
}

/// The straight line that fits the best.
pub fn line(time: &[f64], values: &[f64]) -> Vec<f64> {
    let n = time.len() as f64;
    let mean = |v: &[f64]| v.iter().sum::<f64>() / n;
    let (t0, v0) = (mean(time), mean(values));
    let both: f64 = time.iter().zip(values).map(|(t, v)| (t - t0) * (v - v0)).sum();
    let slope = both / time.iter().map(|t| (t - t0).powi(2)).sum::<f64>();
    time.iter().map(|t| v0 + slope * (t - t0)).collect()
}
