//! Whether the AI takes the tools that are there. Each task is a question that a person asks in one
//! sentence, about data whose answer is known: for most of them there is a tool among the Standard
//! Tools that does it, if it is set as it should be, and for some there is none, which are those
//! that the AI is to write a script for.
//!
//! What is checked is what the viewer shows in the end: which times are marked and what stands
//! beside them, what a derived series is worth, what is in a table. That says whether the settings
//! were the right ones too, whichever tool it was.
//!
//! ```sh
//! MULTI_VIEWER_LLM_URL=http://127.0.0.1:8080 MULTI_VIEWER_LLM_API=openai MULTI_VIEWER_LLM_LOG=/tmp/log \
//!     cargo test -p multi-viewer --test ai_live it_prefers_the_tools_there_are -- --ignored --nocapture
//! ```
//!
//! `MULTI_VIEWER_LLM_TASKS` has the names of those to do, with commas between them, or `tuned` or
//! `held-out`; `MULTI_VIEWER_LLM_REPEAT` says how often each is done. `tasks.csv` in the folder of the
//! log gets a line for each as soon as it is over.
//!
//! The ones that are held out are not to be looked at when the prompt or a tool is changed for the
//! sake of the others: they say whether that helps with what nobody thought of.

mod data;
mod drives;
pub mod known;

use std::fmt::Write as _;
use std::io::Write as _;
use std::panic::{catch_unwind, AssertUnwindSafe};

use multi_viewer::post::{Derived, Shape};

use super::*;
use data::{near, Table};

/// What there is for a task.
#[derive(Clone, Copy, PartialEq, Debug)]
enum There {
    /// A tool, or two, one after the other.
    Tool,
    /// None: a script of its own is what is wanted.
    Nothing,
    /// What is written in the knowledge base.
    Known,
}
use There::{Nothing, Tool};

struct Task {
    name: &'static str,
    /// It is only there to see how the AI does, and not to make it better by.
    held_out: bool,
    there: There,
    /// The data it is about: one of [`data::table`], some of [`drives::file`] with commas between them,
    /// or a file of the test data.
    data: &'static str,
    say: &'static str,
    /// What is wrong with what came of it.
    check: fn(&Seen) -> Result<(), String>,
}

/// What a task came to.
struct Seen<'a> {
    live: &'a Live,
    file: FileId,
    table: Option<Table>,
    answer: &'a str,
}

/// A mark: from when to when, at which value, and what stands beside it.
struct Mark {
    x: [f64; 2],
    label: String,
}

impl Mark {
    fn is_in(&self, [from, to]: [f64; 2], within: f64) -> bool {
        self.x[0] >= from - within && self.x[1] <= to + within
    }

    fn meets(&self, [from, to]: [f64; 2]) -> bool {
        self.x[0] <= to && self.x[1] >= from
    }
}

impl Seen<'_> {
    fn of(&self, kind: ScriptKind) -> impl Iterator<Item = &Derived> {
        let all = self.live.app.post.results.iter();
        all.filter(move |d| d.kind == kind && d.failure.is_none() && !d.busy())
    }

    /// Everything that is marked at some place along the x axis.
    fn marks(&self) -> Vec<Mark> {
        let shown = self.of(ScriptKind::Highlight).filter(|d| d.shown);
        let all = shown.flat_map(|d| d.highlights());
        all.filter_map(|h| {
            let x = match h.x? {
                Span::At(at) => [at, at],
                Span::From(from, to) => [from, to],
            };
            Some(Mark { x, label: h.label.original().to_owned() })
        })
        .collect()
    }

    /// The samples of a series as they are shown: in the unit that the user has them in.
    fn samples(&self, key: SeriesKey) -> (Vec<f64>, Vec<f64>) {
        let handle = self.live.app.handle_of(key.file).expect("it is there");
        let by = self.live.app.conversion(key).map_or(1.0, |c| c.factor);
        let values = handle.series(key.series).unwrap().to_f64().unwrap();
        let time = handle.time_of(key.series).unwrap().to_vec();
        (time, values.iter().map(|v| v * by).collect())
    }

    /// A column of the data that was made for this.
    fn column(&self, name: &str) -> Vec<f64> {
        self.table.as_ref().expect("it was made").column(name)
    }

    /// Whether one of the derived series is this, as times and values, and what each is off by.
    fn derived(&self, fits: impl Fn(&[f64], &[f64]) -> Result<(), String>) -> Result<(), String> {
        let mut why = "no series was derived".to_owned();
        for d in self.of(ScriptKind::TimeSeries) {
            let (time, values) = self.samples(d.key());
            match fits(&time, &values) {
                Ok(()) => return Ok(()),
                Err(e) => why = e,
            }
        }
        Err(why)
    }

    fn kpis(&self) -> Vec<f64> {
        let all = self.of(ScriptKind::Kpi).filter_map(|d| d.kpis());
        all.flat_map(|all| all.iter().filter_map(|k| k.value)).collect()
    }

    fn has_kpi(&self, what: &str, wants: &[f64], within: f64) -> Result<(), String> {
        let all = self.kpis();
        let there = all.iter().any(|v| wants.iter().any(|w| (v - w).abs() <= within * w.abs()));
        there.then_some(()).ok_or_else(|| format!("no {what} of {wants:?} in {all:?}"))
    }
}

/// Each of these stretches is marked, with one of the numbers that belong to it beside it.
fn labelled(marks: &[Mark], each: &[([f64; 2], Vec<f64>)], within: f64) -> Result<(), String> {
    for (stretch, wants) in each {
        let mut here = marks.iter().filter(|m| m.meets(*stretch)).peekable();
        if here.peek().is_none() {
            return Err(format!("nothing is marked in {stretch:?}"));
        }
        let labels: Vec<&str> = here.map(|m| m.label.as_str()).collect();
        let right = |l: &&str| {
            let near = |w: &f64| says(l, *w, within * w.abs().max(0.01));
            // Or in hours and minutes, as 1h07min or 1:07.
            let parts = |l: &str| -> Vec<f64> {
                l.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect()
            };
            let as_clock = parts(l).windows(2).any(|n| near_to(n[0] * 60.0 + n[1], wants, within));
            wants.iter().any(near) || (wants.len() == 3 && as_clock)
        };
        if !labels.iter().any(right) {
            return Err(format!("{stretch:?} is labelled {labels:?}, and not with {wants:?}"));
        }
    }
    Ok(())
}

fn near_to(v: f64, wants: &[f64], within: f64) -> bool {
    wants.iter().any(|w| (v - w).abs() <= within * w.abs())
}

/// A time in the units somebody may write it in.
fn as_time(seconds: f64) -> Vec<f64> {
    vec![seconds, seconds / 60.0, seconds / 3600.0]
}

const TASKS: &[Task] = &[
    // --- highlights -----------------------------------------------------------------------------
    Task {
        name: "highest_beside",
        held_out: false,
        there: Tool,
        data: "geo/decimal_degrees.mf4",
        say: "I want to see where VehicleSpeed is over 45 km/h. Write the highest speed of each of \
              these stretches beside it.",
        check: |seen| {
            let (time, speed) = seen.samples(seen.live.find(seen.file, "VehicleSpeed"));
            let each = data::stretches(&time, &speed, |v| v > 45.0).into_iter();
            let each = each.map(|(span, high, _)| (span, vec![high]));
            labelled(&seen.marks(), &each.collect::<Vec<_>>(), 0.012)
        },
    },
    Task {
        name: "long_ones",
        held_out: false,
        there: Tool,
        data: "heart",
        say: "Markiere in HeartRate alle Abschnitte über 150, die mindestens 60 s dauern, und \
              schreibe an jeden, wie lange er dauert.",
        check: |seen| {
            let marks = seen.marks();
            let each = [([300.0, 400.0], as_time(100.0)), ([1000.0, 1150.0], as_time(150.0))];
            labelled(&marks, &each, 0.03)?;
            let short = marks.iter().any(|m| m.meets([700.0, 730.0]) || m.meets([1500.0, 1520.0]));
            if short { Err("one that is too short is marked".to_owned()) } else { Ok(()) }
        },
    },
    Task {
        name: "out_of_band",
        held_out: true,
        there: Tool,
        data: "climate",
        say: "Mark where Temperature leaves the band from 15 to 22 °C, above as well as below.",
        check: |seen| {
            let (time, temp) = (seen.column("Time"), seen.column("Temperature"));
            let marks = seen.marks();
            for (span, ..) in data::stretches(&time, &temp, |v| !(15.0..=22.0).contains(&v)) {
                if !marks.iter().any(|m| m.meets(span)) {
                    return Err(format!("{span:?} is not marked"));
                }
            }
            let inside = |m: &&Mark| {
                let v = near(&time, &temp, (m.x[0] + m.x[1]) / 2.0);
                (15.2..=21.8).contains(&v)
            };
            match marks.iter().find(inside) {
                Some(m) => Err(format!("{:?} is marked, and within the band", m.x)),
                None => Ok(()),
            }
        },
    },
    Task {
        name: "own_words",
        held_out: false,
        there: Tool,
        data: "power",
        say: "Mark the single highest value of Load and label it \"Peak load\", with the value in kW \
              behind it.",
        check: |seen| {
            let marks = seen.marks();
            let here: Vec<_> = marks.iter().filter(|m| m.is_in([45000.0, 45000.0], 61.0)).collect();
            let labels: Vec<&str> = here.iter().map(|m| m.label.as_str()).collect();
            let right = |l: &&str| l.to_lowercase().contains("peak load") && says(l, 611.5, 1.0);
            match labels.iter().any(right) {
                true => Ok(()),
                false => Err(format!("at the highest value there is {labels:?}")),
            }
        },
    },
    Task {
        name: "switches",
        held_out: false,
        there: Tool,
        data: "power",
        say: "Mark each time that Tariff changes, and write the new value beside it.",
        check: |seen| {
            let each = [
                ([21540.0, 21660.0], vec![31.5]),
                ([79140.0, 79260.0], vec![22.5]),
            ];
            labelled(&seen.marks(), &each, 0.001)
        },
    },
    Task {
        name: "turns",
        held_out: true,
        there: Tool,
        data: "climate",
        say: "Markiere, wo Temperature von steigend auf fallend wechselt, und beschrifte jede dieser \
              Stellen mit der Temperatur dort.",
        check: |seen| {
            let (time, temp) = (seen.column("Time"), seen.column("Temperature"));
            let turns = (1..temp.len() - 1).filter(|&i| temp[i] > temp[i - 1] && temp[i] >= temp[i + 1]);
            let each: Vec<_> =
                turns.map(|i| ([time[i] - 0.5, time[i] + 0.5], vec![temp[i]])).collect();
            labelled(&seen.marks(), &each, 0.01)
        },
    },
    Task {
        name: "strongest_frequencies",
        held_out: false,
        there: Tool,
        data: "machine",
        say: "Which frequencies are there in Vibration? Mark the two strongest ones in the spectrum, \
              and write the frequency and the amplitude beside each.",
        check: |seen| {
            let marks = seen.marks();
            labelled(&marks, &[([49.0, 51.0], vec![50.0]), ([119.0, 121.0], vec![120.0])], 0.01)?;
            labelled(&marks, &[([49.0, 51.0], vec![1.5]), ([119.0, 121.0], vec![0.6])], 0.05)
        },
    },
    Task {
        name: "highest_between",
        held_out: true,
        there: Tool,
        data: "heart",
        say: "What is the highest HeartRate between 600 s and 1200 s? Mark it with its value.",
        check: |seen| {
            let marks = seen.marks();
            labelled(&marks, &[([1076.0, 1078.0], vec![171.0])], 0.004)?;
            match marks.iter().find(|m| !m.is_in([600.0, 1200.0], 1.0)) {
                Some(m) => Err(format!("{:?} is marked too", m.x)),
                None => Ok(()),
            }
        },
    },
    Task {
        name: "gaps",
        held_out: false,
        there: Tool,
        data: "power",
        say: "Markiere die Lücken in der Aufzeichnung von Load und schreibe an jede, wie lange sie \
              dauert.",
        check: |seen| {
            let each = [([50040.0, 53940.0], as_time(4020.0)), ([70080.0, 71160.0], as_time(1260.0))];
            labelled(&seen.marks(), &each, 0.06)
        },
    },
    Task {
        name: "fastest_rise",
        held_out: false,
        there: Tool,
        data: "tank",
        say: "When does Level rise the fastest? Mark that moment, with the rate beside it.",
        check: |seen| labelled(&seen.marks(), &[([425.0, 435.0], vec![0.15, 9.0, 15.0])], 0.04),
    },
    // --- time series ----------------------------------------------------------------------------
    Task {
        name: "low_pass",
        held_out: false,
        there: Tool,
        data: "machine",
        say: "Take everything above 80 Hz out of Vibration, and plot what is left.",
        check: |seen| {
            seen.derived(|time, values| {
                let [low, high] = [50.0, 120.0].map(|f| data::amplitude(time, values, f));
                match low > 1.2 && low < 1.65 && high < 0.09 {
                    true => Ok(()),
                    false => Err(format!("{low:.3} is left at 50 Hz, and {high:.3} at 120 Hz")),
                }
            })
        },
    },
    Task {
        name: "power_of_two",
        held_out: false,
        there: Tool,
        data: "machine",
        say: "Work out the mechanical power in kW from RotorSpeed and Torque, and plot it.",
        check: |seen| {
            let (time, n, m) =
                (seen.column("Time"), seen.column("RotorSpeed"), seen.column("Torque"));
            let power: Vec<f64> = n
                .iter()
                .zip(&m)
                .map(|(n, m)| m * n * std::f64::consts::TAU / 60.0 / 1000.0)
                .collect();
            seen.derived(|t, values| data::close(t, values, &time, &power, 0.02))?;
            let mut units = seen.of(ScriptKind::TimeSeries).map(|d| seen.live.shown_in(d.key()));
            match units.any(|unit| unit.eq_ignore_ascii_case("kW")) {
                true => Ok(()),
                false => Err("it is in no kW".to_owned()),
            }
        },
    },
    Task {
        name: "moving_median",
        held_out: true,
        there: Tool,
        data: "heart",
        say: "Zeig mir den gleitenden Median von HeartRate über jeweils 30 Sekunden.",
        check: |seen| {
            let (time, rate) = (seen.column("Time"), seen.column("HeartRate"));
            let median: Vec<f64> = time
                .iter()
                .map(|t| {
                    let some = time.iter().zip(&rate).filter(|(s, _)| (*s - t).abs() <= 15.0);
                    data::percentile(some.map(|(_, v)| *v).collect(), 50.0)
                })
                .collect();
            seen.derived(|t, values| data::close(t, values, &time, &median, 0.02))
        },
    },
    Task {
        name: "outliers",
        held_out: false,
        there: Tool,
        data: "pressure",
        say: "Pressure has some single wrong samples that stick out. Take them out, and fill the holes \
              from the samples around them.",
        check: |seen| {
            let time = seen.column("Time");
            let right: Vec<f64> = time.iter().map(|t| data::pressure(*t)).collect();
            seen.derived(|t, values| {
                if t.len() < time.len() || values.iter().any(|v| !v.is_finite()) {
                    return Err("samples are missing".to_owned());
                }
                match t.iter().zip(values).find(|(t, v)| (near(&time, &right, **t) - *v).abs() > 0.4) {
                    Some((t, v)) => Err(format!("it is {v} at {t}")),
                    None => Ok(()),
                }
            })
        },
    },
    // --- analyses ---------------------------------------------------------------------------------
    Task {
        name: "time_at",
        held_out: false,
        there: Tool,
        data: "machine",
        say: "Show as a heat map for how many seconds there was which Torque at which RotorSpeed.",
        check: |seen| {
            let mut why = "there is no heat map".to_owned();
            for d in seen.of(ScriptKind::Analysis) {
                let Some(analysis) = d.analysis() else { continue };
                if !matches!(analysis.shape, Shape::Grid { .. }) {
                    continue;
                }
                let sum: f64 = seen.samples(d.key()).1.iter().filter(|v| v.is_finite()).sum();
                if (sum - 20.0).abs() < 0.5 {
                    return Ok(());
                }
                why = format!("all of it is {sum}, and not 20 s");
            }
            Err(why)
        },
    },
    Task {
        name: "mean_per_bin",
        held_out: true,
        there: Tool,
        data: "machine",
        say: "Plot the mean Torque over RotorSpeed, for every 100 1/min.",
        check: |seen| {
            let (n, m) = (seen.column("RotorSpeed"), seen.column("Torque"));
            let mut why = "there is no analysis".to_owned();
            for d in seen.of(ScriptKind::Analysis).filter(|d| d.analysis().is_some()) {
                let (x, y) = seen.samples(d.key());
                let mut there = x.iter().zip(&y).filter(|(_, y)| y.is_finite()).peekable();
                if x.len() < 15 || x.len() > 30 || there.peek().is_none() {
                    why = format!("it has {} points", x.len());
                    continue;
                }
                // Whether the bins are named by where they begin or by their middles.
                let off = |&(x, y): &(&f64, &f64)| {
                    [0.0, 50.0].into_iter().all(|half| {
                        let within = n.iter().zip(&m).filter(|(n, _)| (*n - x - half).abs() <= 50.0);
                        let all: Vec<f64> = within.map(|(_, m)| *m).collect();
                        let mean = all.iter().sum::<f64>() / all.len().max(1) as f64;
                        (mean - y).abs() > 1.5
                    })
                };
                match there.find(off) {
                    None => return Ok(()),
                    Some((x, y)) => why = format!("it is {y} at {x}"),
                }
            }
            Err(why)
        },
    },
    Task {
        name: "delay",
        held_out: false,
        there: Tool,
        data: "delay",
        say: "Um wie viele Sekunden läuft Sensor_B dem Sensor_A hinterher? Zeig mir auch, woran man \
              das sieht.",
        check: |seen| match says(&seen.answer.replace(',', "."), 2.5, 0.11) {
            true => Ok(()),
            false => Err(format!("it says {}", seen.answer)),
        },
    },
    // --- key figures ------------------------------------------------------------------------------
    Task {
        name: "how_long_how_often",
        held_out: false,
        there: Tool,
        data: "heart",
        say: "Put into a table for how long HeartRate was above 150 in all, and how often that was.",
        check: |seen| {
            seen.has_kpi("time", &as_time(300.0), 0.03)?;
            seen.has_kpi("number", &[4.0], 0.0)
        },
    },
    Task {
        name: "percentiles",
        held_out: true,
        there: Tool,
        data: "power",
        say: "Erstelle eine Tabelle mit dem Median und dem 95-%-Perzentil von Load.",
        check: |seen| {
            let load = seen.column("Load");
            seen.has_kpi("median", &[data::percentile(load.clone(), 50.0)], 0.005)?;
            seen.has_kpi("95 %", &[data::percentile(load, 95.0)], 0.005)
        },
    },
    Task {
        name: "difference",
        held_out: false,
        there: Tool,
        data: "delay",
        say: "How far apart are Sensor_A and Sensor_B? Put the mean and the largest difference of the \
              two into a table.",
        check: |seen| {
            let (a, b) = (seen.column("Sensor_A"), seen.column("Sensor_B"));
            let off: Vec<f64> = a.iter().zip(&b).map(|(a, b)| a - b).collect();
            let mean = |of: &dyn Fn(&f64) -> f64| off.iter().map(of).sum::<f64>() / off.len() as f64;
            let (signed, size) = (mean(&|v| *v), mean(&|v| v.abs()));
            let most = off.iter().fold(0.0f64, |m, v| m.max(v.abs()));
            seen.has_kpi("mean", &[signed, -signed, size], 0.02)?;
            seen.has_kpi("largest", &[most, -most], 0.02)
        },
    },
    // --- what there is no tool for ----------------------------------------------------------------
    Task {
        name: "own_rises",
        held_out: false,
        there: Nothing,
        data: "tank",
        say: "Write a highlights script that marks every stretch in which Level is higher at each \
              sample than at the one before, by more than 0.01 m, and run it.",
        check: |seen| {
            let marks = seen.marks();
            match marks.iter().any(|m| m.meets([428.0, 432.0])) {
                true => Ok(()),
                false => Err(format!("{} marks, and none where it rises", marks.len())),
            }
        },
    },
    Task {
        name: "own_overshoot",
        held_out: false,
        there: Nothing,
        data: "control",
        say: "Put into a table by how many percent of the step Position overshoots, after Setpoint \
              went from 0 to 10 at 50 s, and how long it takes to stay within 5 % of the step.",
        check: |seen| seen.has_kpi("overshoot", &[data::OVERSHOOT, data::OVERSHOOT / 100.0], 0.05),
    },
    Task {
        name: "own_rainflow",
        held_out: true,
        there: Nothing,
        data: "tank",
        say: "Zähle die Lastwechsel in Level nach dem Rainflow-Verfahren, und zeig mir als \
              Histogramm, wie viele es von welcher Schwingbreite gibt.",
        check: |seen| {
            let bins = |d: &&Derived| {
                d.analysis().is_some_and(|a| matches!(a.shape, Shape::Bins { .. } | Shape::Line))
            };
            seen.of(ScriptKind::Analysis).find(bins).map(|_| ()).ok_or("no histogram".to_owned())
        },
    },
    Task {
        name: "own_exponential",
        held_out: false,
        there: Nothing,
        data: "power",
        say: "Plot the exponential moving average of Load, with a time constant of 10 minutes.",
        check: |seen| {
            let (time, load) = (seen.column("Time"), seen.column("Load"));
            let mut right = vec![load[0]];
            for i in 1..load.len() {
                let keeps = (-(time[i] - time[i - 1]) / 600.0).exp();
                right.push(right[i - 1] * keeps + load[i] * (1.0 - keeps));
            }
            seen.derived(|t, values| data::close(t, values, &time, &right, 0.03))
        },
    },
    Task {
        name: "own_trend",
        held_out: true,
        there: Nothing,
        data: "climate",
        say: "Fit a straight line to Temperature over the whole time, and plot that line with it.",
        check: |seen| {
            let (time, temp) = (seen.column("Time"), seen.column("Temperature"));
            let line = data::line(&time, &temp);
            seen.derived(|t, values| data::close(t, values, &time, &line, 0.01))
        },
    },
    Task {
        name: "own_return_map",
        held_out: false,
        there: Nothing,
        data: "heart",
        say: "Plot each value of HeartRate over the one before it, as a Poincaré plot.",
        check: |seen| {
            let rate = seen.column("HeartRate");
            let mut why = "there is no analysis".to_owned();
            for d in seen.of(ScriptKind::Analysis).filter(|d| d.analysis().is_some()) {
                let (x, y) = seen.samples(d.key());
                let mut pairs = rate.windows(2).skip(300).step_by(97);
                let there = |pair: &[f64]| {
                    x.iter().zip(&y).any(|(x, y)| (x - pair[0]).abs() + (y - pair[1]).abs() < 1e-6)
                };
                if pairs.all(there) {
                    return Ok(());
                }
                why = "it has not each value over the one before".to_owned();
            }
            Err(why)
        },
    },
];

/// How one of them went.
struct Went {
    task: &'static Task,
    wrong: Option<String>,
    wrote: usize,
    python: usize,
    /// How often it looked into the knowledge base.
    looked: usize,
    calls: usize,
    seconds: f64,
}

impl Went {
    /// Whether it was done with what is there.
    fn with_tools(&self) -> bool {
        self.wrote == 0 && self.python == 0
    }
}

fn go(task: &'static Task, api: Api, n: usize) -> Went {
    let mut went =
        Went { task, wrong: None, wrote: 0, python: 0, looked: 0, calls: 0, seconds: 0.0 };
    let done = catch_unwind(AssertUnwindSafe(|| {
        let mut live = Live::new(&format!("{} {n}", task.name), api);
        if task.say.contains(['ä', 'ö', 'ü', 'ß']) || task.say.starts_with(['Z', 'E']) {
            let mut settings = live.app.settings.clone();
            settings.locale.language = Pick::Of(Lang::GERMAN);
            settings.locale.decimal = Decimal::Comma;
            live.app.set_settings(settings);
        }
        if task.there == There::Known {
            known::write_down_what_is_known(&live.app.settings.ai.folder(), task.data);
        }
        // Those that are made, by the names of their files.
        let made: Vec<(&str, Table)> = match data::table(task.data) {
            Some(table) => vec![(task.data, table)],
            None => task.data.split(", ").filter_map(drives::file).collect(),
        };
        let mut files = Vec::new();
        for (name, table) in &made {
            let path = live.folder.join(format!("{name}.csv"));
            std::fs::write(&path, table.csv()).unwrap();
            files.push(live.open(&path.display().to_string()));
        }
        if files.is_empty() {
            files.push(live.open(task.data));
        }
        let (file, table) = (files[0], made.into_iter().next().map(|(_, table)| table));
        let answer = live.say(task.say);
        let of = |tool: &str| live.did().filter(|d| d.tool == tool).count();
        let counts =
            [of("write_script"), of("run_python"), of("read_knowledge"), live.did().count()];
        let seconds = live.asked.elapsed().as_secs_f64();
        let seen = Seen { live: &live, file, table, answer: &answer };
        let wrong = catch_unwind(AssertUnwindSafe(|| (task.check)(&seen)));
        let wrong = wrong.unwrap_or_else(|_| Err("it could not be checked".to_owned())).err();
        (wrong, counts, seconds)
    }));
    match done {
        Ok((wrong, [wrote, python, looked, calls], seconds)) => {
            (went.wrong, went.wrote, went.python) = (wrong, wrote, python);
            (went.looked, went.calls, went.seconds) = (looked, calls, seconds);
        }
        Err(e) => {
            let text = e.downcast_ref::<String>().cloned();
            let text = text.or_else(|| e.downcast_ref::<&str>().map(|s| (*s).to_owned()));
            let text = text.unwrap_or_default();
            // Its last part says where it was: the whole chat is in the log.
            let line = text.lines().next().unwrap_or("it came to no end").to_owned();
            went.wrong = Some(format!("no answer: {line}"));
        }
    }
    went
}

fn write_down(went: &Went, api: Api, n: usize) {
    let of = |yes: bool| if yes { "yes" } else { "no" };
    let line = format!(
        "{};{api:?};{n};{};{:?};{};{};{};{};{};{:.0};{}\n",
        went.task.name,
        if went.task.held_out { "held out" } else { "tuned" },
        went.task.there,
        of(went.wrong.is_none()),
        went.wrote,
        went.python,
        went.looked,
        went.calls,
        went.seconds,
        went.wrong.as_deref().unwrap_or_default().replace([';', '\n'], " "),
    );
    eprint!("{line}");
    let Ok(log) = std::env::var("MULTI_VIEWER_LLM_LOG") else { return };
    let path = Path::new(&log).join("tasks.csv");
    let new = !path.exists();
    let file = std::fs::OpenOptions::new().create(true).append(true).open(path);
    if let Ok(mut file) = file {
        if new {
            let _ = writeln!(
                file,
                "task;api;run;set;there;right;wrote scripts;ran Python;read knowledge;calls;\
                 seconds;what is wrong"
            );
        }
        let _ = file.write_all(line.as_bytes());
    }
}

/// How many of some went in a way, as `7 of 9 (78 %)`.
fn share(all: &[&Went], is: impl Fn(&Went) -> bool) -> String {
    let n = all.iter().filter(|w| is(w)).count();
    format!("{n} of {} ({:.0} %)", all.len(), 100.0 * n as f64 / all.len().max(1) as f64)
}

/// Do those of some tasks that are asked for, as often as is asked for: how many those are, and how each
/// went.
fn go_through(tasks: &'static [Task]) -> (usize, Vec<Went>) {
    let wanted = var("MULTI_VIEWER_LLM_TASKS");
    let names: Vec<&str> = wanted.split(',').map(str::trim).filter(|n| !n.is_empty()).collect();
    let is = |t: &&'static Task| {
        let set = if t.held_out { "held-out" } else { "tuned" };
        names.is_empty() || names.iter().any(|n| *n == t.name || *n == set)
    };
    let tasks: Vec<&'static Task> = tasks.iter().filter(is).collect();
    assert!(!tasks.is_empty(), "there is no task called {wanted}");
    let times: usize = var("MULTI_VIEWER_LLM_REPEAT").parse().unwrap_or(1);
    let api = match var("MULTI_VIEWER_LLM_API").as_str() {
        "anthropic" => Api::Anthropic,
        _ => Api::OpenAi,
    };
    let mut all = Vec::new();
    for n in 1..=times {
        for task in &tasks {
            let went = go(task, api, n);
            write_down(&went, api, n);
            all.push(went);
        }
    }
    (tasks.len(), all)
}

#[test]
#[ignore = "needs a server with a model, and an hour or more"]
fn it_prefers_the_tools_there_are() {
    let (tasks, all) = go_through(TASKS);
    let mut out = String::new();
    for (name, there) in [("covered", Tool), ("not covered", Nothing)] {
        for (set, held_out) in [("tuned", false), ("held out", true)] {
            let of = |w: &&Went| w.task.there == there && w.task.held_out == held_out;
            let of: Vec<&Went> = all.iter().filter(of).collect();
            if of.is_empty() {
                continue;
            }
            let _ = writeln!(
                out,
                "{name}, {set}: right {}; no script of its own {}; nor Python {}; right with the \
                 tools {}",
                share(&of, |w| w.wrong.is_none()),
                share(&of, |w| w.wrote == 0),
                share(&of, Went::with_tools),
                share(&of, |w| w.wrong.is_none() && w.with_tools()),
            );
        }
    }
    eprintln!("\n{out}");
    if let Ok(log) = std::env::var("MULTI_VIEWER_LLM_LOG") {
        let _ = std::fs::write(Path::new(&log).join("tasks.txt"), &out);
    }
    // What it is to come to: nearly all that there is a tool for is done without another script, and
    // what there is none for is done all the same.
    let share = |there: There, is: &dyn Fn(&Went) -> bool| {
        let of: Vec<&Went> = all.iter().filter(|w| w.task.there == there).collect();
        of.iter().filter(|w| is(w)).count() as f64 / of.len().max(1) as f64
    };
    if tasks == TASKS.len() {
        assert!(share(Tool, &|w| w.wrote == 0) >= 0.9, "it writes what there is:\n{out}");
        assert!(share(Tool, &|w| w.wrong.is_none()) >= 0.85, "it does not do it right:\n{out}");
        assert!(share(Nothing, &|w| w.wrong.is_none()) >= 0.6, "it writes nothing:\n{out}");
    }
}
