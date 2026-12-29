//! Physical quantities, the units one can pick for them, and what turns values of one unit
//! into another. Three places read from here: the Units menu in Options, which sets a unit
//! per quantity for every new series to convert to; "Convert to" under the right panel's
//! Transform Data, which does it for one series; and the left panel's quantity filter,
//! which classifies a series' unit by the same rules the unit assignment uses.
//!
//! Classification works on the UCUM code a file's unit became (see `tsmodel::ucum`): the
//! `analyse` walk yields the atoms an expression is built from, atoms carry dimensions, and
//! the dimensions decide the quantity — `km/h` is length over time and so a speed, `N.m` is
//! a torque, `deg` an angle. Quantities nothing is known of are Other; units that never
//! became UCUM are Unknown (no quantity at all: [`classify`]'s None).
//!
//! Conversions are multiplicative only, which is all the quantities here need: a value in
//! some unit times `source factor / target factor`, factors counted in one base unit per
//! dimension (metres, seconds, newtons …). A Celsius value therefore never becomes Kelvin —
//! that would need an offset, and there is none anywhere in this module: Celsius and
//! Fahrenheit have no factor, so nothing is offered to convert them to.

use egui::Ui;
use serde::{Deserialize, Serialize};
use tsmodel::{ucum, UcumStatus, Unit};

use crate::carbon::{self, Dropdown, Hint};
use crate::search::Pattern;
use crate::tr;

// --- quantities ---------------------------------------------------------------------------

/// A physical quantity a unit can be a unit of. "Unknown" is not a variant: a unit that
/// cannot be understood has no quantity, and [`classify`] says so with None.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Measure {
    // The six the Units menu sets units for, in the order it lists them.
    Displacement,
    Speed,
    Acceleration,
    Force,
    Torque,
    Frequency,
    // The rest the filter and the unit dialogs list, alphabetical.
    Angle,
    AngularVelocity,
    Current,
    Energy,
    Mass,
    Power,
    Pressure,
    Resistance,
    Temperature,
    Time,
    Voltage,
    /// A unit understood enough to read, of no quantity listed here.
    Other,
}

impl Measure {
    /// The six the Units menu is a table of.
    pub const MENU: [Measure; 6] = [
        Measure::Displacement,
        Measure::Speed,
        Measure::Acceleration,
        Measure::Force,
        Measure::Torque,
        Measure::Frequency,
    ];

    /// The others, in the order the filter lists them.
    pub const EXTRA: [Measure; 11] = [
        Measure::Angle,
        Measure::AngularVelocity,
        Measure::Current,
        Measure::Energy,
        Measure::Mass,
        Measure::Power,
        Measure::Pressure,
        Measure::Resistance,
        Measure::Temperature,
        Measure::Time,
        Measure::Voltage,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Measure::Displacement => tr!("units-displacement"),
            Measure::Speed => tr!("units-speed"),
            Measure::Acceleration => tr!("units-acceleration"),
            Measure::Force => tr!("units-force"),
            Measure::Torque => tr!("units-torque"),
            Measure::Frequency => tr!("units-frequency"),
            Measure::Angle => tr!("units-angle"),
            Measure::AngularVelocity => tr!("units-angular-velocity"),
            Measure::Current => tr!("units-current"),
            Measure::Energy => tr!("units-energy"),
            Measure::Mass => tr!("units-mass"),
            Measure::Power => tr!("units-power"),
            Measure::Pressure => tr!("units-pressure"),
            Measure::Resistance => tr!("units-resistance"),
            Measure::Temperature => tr!("units-temperature"),
            Measure::Time => tr!("units-time"),
            Measure::Voltage => tr!("units-voltage"),
            Measure::Other => tr!("units-other"),
        }
    }

    /// Whether the Units menu sets units for this quantity.
    pub fn is_menu(self) -> bool {
        Measure::MENU.contains(&self)
    }
}

/// What the left panel's filter lists: the quantities, and Unknown for the series whose
/// unit nothing could be read out of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QuantityFilter {
    Measure(Measure),
    Unknown,
}

impl QuantityFilter {
    pub fn label(self) -> &'static str {
        match self {
            QuantityFilter::Measure(m) => m.label(),
            QuantityFilter::Unknown => tr!("units-unknown"),
        }
    }
}

/// The six of the Units menu, then Other and Unknown below a line, then the rest. The
/// unit assignment has no Unknown to offer, so it asks for the list without one.
fn filter_entries(with_unknown: bool) -> Vec<Vec<QuantityFilter>> {
    let menu = Measure::MENU.iter().map(|&m| QuantityFilter::Measure(m)).collect();
    let mut middle = vec![QuantityFilter::Measure(Measure::Other)];
    if with_unknown {
        middle.push(QuantityFilter::Unknown);
    }
    let extra = Measure::EXTRA.iter().map(|&m| QuantityFilter::Measure(m)).collect();
    vec![menu, middle, extra]
}

/// The quantity list the filter and the unit dialogs share. A click sets `picked` and the
/// bool comes back true, so the caller can close what it opened.
pub fn quantity_options(
    ui: &mut Ui,
    pat: &Pattern,
    picked: &mut Option<QuantityFilter>,
    with_unknown: bool,
) -> bool {
    let mut chosen = false;
    for (at, group) in filter_entries(with_unknown).into_iter().enumerate() {
        let shown: Vec<&QuantityFilter> =
            group.iter().filter(|q| pat.is_empty() || pat.matches(q.label())).collect();
        if shown.is_empty() {
            continue;
        }
        if at > 0 {
            carbon::menu_divider(ui);
        }
        for &q in shown {
            if carbon::option(ui, picked, Some(q), q.label()).clicked() {
                *picked = Some(q);
                chosen = true;
                ui.close();
            }
        }
    }
    chosen
}

// --- dimensions -------------------------------------------------------------------------

/// [length, mass, time, angle, current, temperature], in small integers: enough for every
/// unit that reaches a viewer, and every product or quotient of them.
type Dim = [i8; 6];

const L: Dim = [1, 0, 0, 0, 0, 0];
const M: Dim = [0, 1, 0, 0, 0, 0];
const T: Dim = [0, 0, 1, 0, 0, 0];
const A: Dim = [0, 0, 0, 1, 0, 0];
const I: Dim = [0, 0, 0, 0, 1, 0];
const TH: Dim = [0, 0, 0, 0, 0, 1];
const ZERO: Dim = [0, 0, 0, 0, 0, 0];

/// What an atom means, stripped of any prefix, with brackets and annotations kept whole.
/// A prefix never changes an atom's dimension — a kilometre is still length.
fn atom_dim(sym: &str) -> Option<Dim> {
    let d = match sym {
        "m" | "[in_i]" | "[ft_i]" | "[yd_i]" | "[mi_i]" | "[nmi_i]" | "[mil_i]" => L,
        "l" | "L" => [3, 0, 0, 0, 0, 0], // litres: a cube of length
        "s" | "min" | "h" | "d" => T,
        "g" | "t" | "u" | "[lb_av]" | "[oz_av]" => M,
        "rad" | "deg" | "gon" => A,
        "{rev}" => ZERO, // turns counted, not an angle unit of its own
        "Hz" => [0, 0, -1, 0, 0, 0],
        "N" | "[lbf_av]" => [1, 1, -2, 0, 0, 0], // M·L·T⁻²
        "[g]" => [1, 0, -2, 0, 0, 0],            // standard gravity: an acceleration
        "Pa" | "bar" | "atm" | "[psi]" | "m[Hg]" | "m[H2O]" => [-1, 1, -2, 0, 0, 0], // M·L⁻¹·T⁻²
        "J" | "eV" => [2, 1, -2, 0, 0, 0],
        "W" => [2, 1, -3, 0, 0, 0],
        "A" => I,
        "V" => [2, 1, -3, 0, -1, 0],
        "C" => [0, 0, 1, 0, 1, 0], // coulomb
        "Ohm" => [2, 1, -3, 0, -2, 0],
        "K" | "Cel" | "[degF]" => TH,
        "%" | "[ppth]" | "[ppm]" | "[ppb]" | "[pptr]" | "1" => ZERO,
        _ => return None,
    };
    Some(d)
}

/// Dimensions of the quantities, matched in this order — the first match is the answer.
/// Energy and torque share theirs; the atoms decide above, not here.
const DIM_TABLE: &[(Dim, Measure)] = &[
    ([1, 0, 0, 0, 0, 0], Measure::Displacement),
    ([1, 0, -1, 0, 0, 0], Measure::Speed),
    ([1, 0, -2, 0, 0, 0], Measure::Acceleration),
    ([1, 1, -2, 0, 0, 0], Measure::Force),
    ([0, 0, -1, 0, 0, 0], Measure::Frequency),
    ([0, 0, 1, 0, 0, 0], Measure::Time),
    ([0, 1, 0, 0, 0, 0], Measure::Mass),
    ([0, 0, 0, 1, 0, 0], Measure::Angle),
    ([0, 0, -1, 1, 0, 0], Measure::AngularVelocity),
    ([-1, 1, -2, 0, 0, 0], Measure::Pressure),
    ([2, 1, -2, 0, 0, 0], Measure::Energy),
    ([2, 1, -3, 0, 0, 0], Measure::Power),
    ([0, 0, 0, 0, 0, 1], Measure::Temperature),
    ([2, 1, -3, 0, -1, 0], Measure::Voltage),
    ([0, 0, 0, 0, 1, 0], Measure::Current),
    ([2, 1, -3, 0, -2, 0], Measure::Resistance),
];

/// What quantity a unit is a unit of; None when the unit says nothing: no unit at all, or
/// one that never became UCUM. Anything else, understood or not, is some quantity —
/// Other when it is none of the ones listed here.
pub fn classify(unit: &Unit) -> Option<Measure> {
    if unit.is_none() || matches!(unit.status, UcumStatus::Annotated | UcumStatus::Unknown) {
        return None;
    }
    let atoms = ucum::analyse(unit.ucum.as_deref()?)?;
    let mut unknown = false;
    let mut dim = ZERO;
    for a in &atoms {
        match atom_dim(&a.atom) {
            Some(d) => {
                for k in 0..6 {
                    dim[k] = dim[k].saturating_add(d[k].saturating_mul(a.exponent as i8));
                }
            }
            None => unknown = true,
        }
    }
    // A unit built partly of unknown atoms — "{count}/s" — is not the quantity its known
    // atoms would suggest.
    if unknown {
        return Some(Measure::Other);
    }
    if dim == [2, 1, -2, 0, 0, 0] && atoms.iter().any(|a| a.atom == "N" && a.exponent > 0) {
        return Some(Measure::Torque); // newton-metres are torque, joules are energy
    }
    DIM_TABLE.iter().find(|(d, _)| *d == dim).map(|&(_, m)| m).or(Some(Measure::Other))
}

// --- units and picks ---------------------------------------------------------------------

/// The length units the menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LengthUnit {
    M,
    Mm,
    Km,
}

impl LengthUnit {
    fn label(self) -> &'static str {
        match self {
            LengthUnit::M => "m",
            LengthUnit::Mm => "mm",
            LengthUnit::Km => "km",
        }
    }
    fn ucum(self) -> &'static str {
        self.label()
    }
    /// Metres in one of these.
    fn factor(self) -> f64 {
        match self {
            LengthUnit::M => 1.0,
            LengthUnit::Mm => 1e-3,
            LengthUnit::Km => 1e3,
        }
    }
}

/// The time units the menu offers; `h` is for hours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeUnit {
    S,
    Min,
    H,
}

impl TimeUnit {
    fn label(self) -> &'static str {
        match self {
            TimeUnit::S => "s",
            TimeUnit::Min => "min",
            TimeUnit::H => "h",
        }
    }
    fn ucum(self) -> &'static str {
        self.label()
    }
    /// Seconds in one of these.
    fn factor(self) -> f64 {
        match self {
            TimeUnit::S => 1.0,
            TimeUnit::Min => 60.0,
            TimeUnit::H => 3600.0,
        }
    }
}

/// The force units the menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ForceUnit {
    N,
    /// Written as one writes kilo-newtons; it is the label, not the name, a user sees.
    #[allow(non_camel_case_types)]
    kN,
}

impl ForceUnit {
    fn label(self) -> &'static str {
        match self {
            ForceUnit::N => "N",
            ForceUnit::kN => "kN",
        }
    }
    fn ucum(self) -> &'static str {
        self.label()
    }
    /// Newtons in one of these.
    fn factor(self) -> f64 {
        match self {
            ForceUnit::N => 1.0,
            ForceUnit::kN => 1e3,
        }
    }
}

/// Whether acceleration is written in its base units or as multiples of g.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccelMode {
    Base,
    G,
}

/// The units chosen for one quantity. The six of the Units menu carry their own; anything
/// else converts by a factor the user picked or gave, shown under a label.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum UnitPick {
    Displacement(LengthUnit),
    Speed(LengthUnit, TimeUnit),
    Acceleration(AccelMode, LengthUnit, TimeUnit),
    Force(ForceUnit),
    Torque(ForceUnit, LengthUnit),
    Frequency(TimeUnit),
    /// A unit of no listed quantity: shown as `label`, values multiplied by `factor`.
    Custom {
        label: String,
        factor: f64,
    },
}

impl UnitPick {
    /// The quantity this is a pick for; None for a custom pick.
    pub fn measure(&self) -> Option<Measure> {
        Some(match self {
            UnitPick::Displacement(_) => Measure::Displacement,
            UnitPick::Speed(..) => Measure::Speed,
            UnitPick::Acceleration(..) => Measure::Acceleration,
            UnitPick::Force(_) => Measure::Force,
            UnitPick::Torque(..) => Measure::Torque,
            UnitPick::Frequency(_) => Measure::Frequency,
            UnitPick::Custom { .. } => return None,
        })
    }

    /// How to write one of these units: the text the axis and the menus show.
    pub fn label(&self) -> String {
        match self {
            UnitPick::Displacement(l) => l.label().to_owned(),
            UnitPick::Speed(l, t) => format!("{}/{}", l.label(), t.label()),
            UnitPick::Acceleration(AccelMode::G, ..) => "g".to_owned(),
            UnitPick::Acceleration(AccelMode::Base, l, t) => {
                format!("{}/{}^2", l.label(), t.label())
            }
            UnitPick::Force(f) => f.label().to_owned(),
            UnitPick::Torque(f, l) => format!("{}·{}", f.label(), l.label()),
            UnitPick::Frequency(t) => format!("1/{}", t.label()),
            UnitPick::Custom { label, factor } => {
                // Without a name, what was done to the values; nothing, if nothing was.
                if label.trim().is_empty() && *factor != 1.0 {
                    format!("×{}", crate::text::number(*factor))
                } else {
                    label.trim().to_owned()
                }
            }
        }
    }

    /// The pick a quantity starts with: its base units.
    pub fn default_for(m: Measure) -> UnitPick {
        match m {
            Measure::Displacement => UnitPick::Displacement(LengthUnit::M),
            Measure::Speed => UnitPick::Speed(LengthUnit::M, TimeUnit::S),
            Measure::Acceleration => {
                UnitPick::Acceleration(AccelMode::Base, LengthUnit::M, TimeUnit::S)
            }
            Measure::Force => UnitPick::Force(ForceUnit::N),
            Measure::Torque => UnitPick::Torque(ForceUnit::N, LengthUnit::M),
            Measure::Frequency => UnitPick::Frequency(TimeUnit::S),
            _ => UnitPick::Custom { label: String::new(), factor: 1.0 },
        }
    }

    /// The UCUM code for one of these, so dimensions and factors can be read from it;
    /// None for a custom pick, which stands for no code.
    fn ucum(&self) -> Option<String> {
        Some(match self {
            UnitPick::Displacement(l) => l.ucum().to_owned(),
            UnitPick::Speed(l, t) => format!("{}/{}", l.ucum(), t.ucum()),
            UnitPick::Acceleration(AccelMode::G, ..) => "[g]".to_owned(),
            UnitPick::Acceleration(AccelMode::Base, l, t) => {
                format!("{}/{}2", l.ucum(), t.ucum())
            }
            UnitPick::Force(f) => f.ucum().to_owned(),
            UnitPick::Torque(f, l) => format!("{}.{}", f.ucum(), l.ucum()),
            UnitPick::Frequency(t) => format!("/{}", t.ucum()),
            UnitPick::Custom { .. } => return None,
        })
    }

    /// How big one of these is in the base units of its quantity; None for a custom pick,
    /// whose factor is already the ratio to the series' own unit.
    fn base(&self) -> Option<f64> {
        Some(match self {
            UnitPick::Displacement(l) => l.factor(),
            UnitPick::Speed(l, t) => l.factor() / t.factor(),
            UnitPick::Acceleration(AccelMode::G, ..) => STANDARD_G,
            UnitPick::Acceleration(AccelMode::Base, l, t) => l.factor() / (t.factor() * t.factor()),
            UnitPick::Force(f) => f.factor(),
            UnitPick::Torque(f, l) => f.factor() * l.factor(),
            UnitPick::Frequency(t) => 1.0 / t.factor(),
            UnitPick::Custom { .. } => return None,
        })
    }
}

/// Nothing picked yet.
impl Default for UnitPick {
    fn default() -> UnitPick {
        UnitPick::Custom { label: String::new(), factor: 1.0 }
    }
}

/// Standard gravity: the g an acceleration can be specified as multiples of.
const STANDARD_G: f64 = 9.80665;

/// The units the dialogs offer for a quantity outside the six: label and UCUM code. The
/// factors come from the source, so these are only candidates to turn into a pick.
pub fn catalog(m: Measure) -> &'static [(&'static str, &'static str)] {
    match m {
        Measure::Angle => &[("deg", "deg"), ("rad", "rad"), ("gon", "gon")],
        Measure::AngularVelocity => &[("deg/s", "deg/s"), ("rad/s", "rad/s")],
        Measure::Current => &[("A", "A"), ("mA", "mA")],
        Measure::Energy => {
            &[("J", "J"), ("kJ", "kJ"), ("MJ", "MJ"), ("W.h", "W.h"), ("kW.h", "kW.h")]
        }
        Measure::Mass => &[("g", "g"), ("kg", "kg"), ("t", "t")],
        Measure::Power => &[("W", "W"), ("kW", "kW"), ("MW", "MW")],
        Measure::Pressure => &[
            ("Pa", "Pa"),
            ("kPa", "kPa"),
            ("MPa", "MPa"),
            ("bar", "bar"),
            ("mbar", "mbar"),
            ("psi", "[psi]"),
        ],
        Measure::Resistance => &[("Ohm", "Ohm"), ("kOhm", "kOhm")],
        // No Celsius, no Fahrenheit: they would need an offset, and this converts by
        // multiplication only.
        Measure::Temperature => &[("K", "K")],
        Measure::Time => &[("s", "s"), ("h", "h"), ("min", "min")],
        Measure::Voltage => &[("V", "V"), ("mV", "mV"), ("kV", "kV")],
        _ => &[],
    }
}

/// A unit as the app writes it: what is raised, after a caret -- `m/s^2`, where a file has
/// `m/s²`. At the size of a label a raised 2 and a raised 3 look the same.
pub fn shown(unit: &str) -> String {
    const RAISED: &str = "⁰¹²³⁴⁵⁶⁷⁸⁹";
    let mut out = String::with_capacity(unit.len());
    let mut raised = false;
    for c in unit.chars() {
        let plain = match c {
            '\u{207b}' => Some('-'),
            '\u{207a}' => Some('+'),
            _ => RAISED.chars().zip('0'..='9').find(|(r, _)| *r == c).map(|(_, d)| d),
        };
        if plain.is_some() && !raised {
            out.push('^');
        }
        raised = plain.is_some();
        out.push(plain.unwrap_or(c));
    }
    out
}

/// A unit as it is written after a name, if there is one.
pub fn in_brackets(unit: &str) -> String {
    match unit {
        "" => String::new(),
        unit => format!(" [{}]", shown(unit)),
    }
}

/// The unit a pick stands for — what assigning units writes into the app: a menu quantity
/// keeps its exact UCUM code, anything else is read back from the label the user picked or
/// typed, the way a file's spelling would be.
pub fn unit_for(pick: &UnitPick) -> Unit {
    match pick.ucum() {
        Some(code) => {
            Unit { raw: Some(pick.label()), ucum: Some(code), status: UcumStatus::Mapped }
        }
        None => Unit::from_raw(&pick.label()),
    }
}

// --- conversion -------------------------------------------------------------------------

/// How much one of an atom is in SI: metres, kilograms, seconds, radians, amperes, and the
/// newtons, joules and watts made of them -- kilograms and not grams, though UCUM's own atom
/// is the gram, or a force written `kg.m/s2` would be a thousand newtons. An atom without a
/// factor is a unit values cannot be converted through: a temperature above a zero of its
/// own -- Celsius, Fahrenheit -- is one, and so is a unit nothing is known of.
fn atom_factor(sym: &str) -> Option<f64> {
    let f = match sym {
        "m" => 1.0,
        "[in_i]" => 0.0254,
        "[ft_i]" => 0.3048,
        "[yd_i]" => 0.9144,
        "[mi_i]" => 1609.344,
        "[nmi_i]" => 1852.0,
        "[mil_i]" => 2.54e-5,
        "l" | "L" => 1e-3,
        "s" => 1.0,
        "min" => 60.0,
        "h" => 3600.0,
        "d" => 86400.0,
        "g" => 1e-3,
        "t" => 1e3,
        "u" => 1.660_539_066_6e-27,
        "[lb_av]" => 0.453_592_37,
        "[oz_av]" => 0.028_349_523_125,
        "rad" => 1.0,
        "deg" => std::f64::consts::PI / 180.0,
        "gon" => std::f64::consts::PI / 200.0,
        "{rev}" => 1.0,
        "Hz" => 1.0,
        "N" => 1.0,
        "[lbf_av]" => 4.448_221_615_260_5,
        "[g]" => STANDARD_G,
        "Pa" => 1.0,
        "bar" => 1e5,
        "atm" => 101_325.0,
        "[psi]" => 6_894.757_293_168,
        "m[Hg]" => 133_322.387_415,
        "m[H2O]" => 9806.65,
        "J" => 1.0,
        "eV" => 1.602_176_634e-19,
        "W" => 1.0,
        "A" => 1.0,
        "V" => 1.0,
        "C" => 1.0,
        "Ohm" => 1.0,
        "K" => 1.0,
        "1" => 1.0,
        // A part of one: what grows by 100 % in a second does so once.
        "%" => 1e-2,
        "[ppth]" => 1e-3,
        "[ppm]" => 1e-6,
        "[ppb]" => 1e-9,
        "[pptr]" => 1e-12,
        _ => return None,
    };
    Some(f)
}

/// What to multiply a value with to count it without its prefix.
fn prefix_factor(p: &str) -> Option<f64> {
    let f = match p {
        "da" => 1e1,
        "Ki" => 1024.0,
        "Mi" => 1024.0 * 1024.0,
        "Gi" => 1024.0 * 1024.0 * 1024.0,
        "Ti" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        "Y" => 1e24,
        "Z" => 1e21,
        "E" => 1e18,
        "P" => 1e15,
        "T" => 1e12,
        "G" => 1e9,
        "M" => 1e6,
        "k" => 1e3,
        "h" => 1e2,
        "d" => 1e-1,
        "c" => 1e-2,
        "m" => 1e-3,
        "u" => 1e-6,
        "n" => 1e-9,
        "p" => 1e-12,
        "f" => 1e-15,
        "a" => 1e-18,
        "z" => 1e-21,
        "y" => 1e-24,
        _ => return None,
    };
    Some(f)
}

/// How big one unit is in the base units of its quantity: `km/h` becomes a seventh of its
/// value in metres per second, so 0.277…; None when some atom cannot be weighed.
pub fn base_factor(code: &str) -> Option<f64> {
    let atoms = ucum::analyse(code)?;
    let mut f = 1.0f64;
    for a in &atoms {
        let mut x = atom_factor(&a.atom)?;
        if let Some(p) = &a.prefix {
            x *= prefix_factor(p)?;
        }
        f *= x.powi(a.exponent);
    }
    (f.is_finite() && f != 0.0).then_some(f)
}

/// The dimensions of a unit's code; None when some atom carries no dimension of its own.
fn dim_of(code: &str) -> Option<Dim> {
    let atoms = ucum::analyse(code)?;
    let mut dim = ZERO;
    for a in &atoms {
        let d = atom_dim(&a.atom)?;
        for k in 0..6 {
            dim[k] = dim[k].saturating_add(d[k].saturating_mul(a.exponent as i8));
        }
    }
    Some(dim)
}

/// What to multiply values written in `code` by to show them in the picked units. None
/// when the source unit cannot be weighed or is of another quantity than the pick's — the
/// caller keeps values and labels untouched then.
pub fn convert_factor(code: &str, pick: &UnitPick) -> Option<f64> {
    let target = match pick {
        UnitPick::Custom { factor, .. } => {
            return (*factor != 0.0 && factor.is_finite()).then_some(*factor)
        }
        p => p.base()?,
    };
    if target == 0.0 || !target.is_finite() {
        return None;
    }
    if dim_of(code)? != dim_of(&pick.ucum()?)? {
        return None;
    }
    Some(base_factor(code)? / target)
}

/// What to multiply values in one unit by to have them in another: 1 where the two are the same,
/// whatever they are; None where they are of two quantities, or nothing is known of one of them.
pub fn factor_between(from: &Unit, to: &Unit) -> Option<f64> {
    if from.label() == to.label() || (from.ucum.is_some() && from.ucum == to.ucum) {
        return Some(1.0);
    }
    // What has no unit is a number, as what is in `1` or in percent is.
    let code = |unit: &Unit| match unit.is_none() {
        true => Some("1".to_owned()),
        false => unit.ucum.clone(),
    };
    let (from, to) = (code(from)?, code(to)?);
    if dim_of(&from)? != dim_of(&to)? {
        return None;
    }
    Some(base_factor(&from)? / base_factor(&to)?)
}

/// The unit of a value in one unit divided by one in another.
pub fn quotient(of: &Unit, by: &Unit) -> Unit {
    let text = |unit: &Unit| match unit.ucum.as_deref().filter(|_| unit.is_known()) {
        Some(code) => code.to_owned(),
        None => unit.label().to_owned(),
    };
    let (of, by) = (text(of), text(by));
    let one = |unit: &str| unit.is_empty() || unit == "1";
    // All that is after a slash is divided by, and only up to the next sign.
    let by = match by.contains(['/', '.']) {
        true => format!("({by})"),
        false => by,
    };
    match (one(&of), one(&by)) {
        (true, true) => Unit::none(),
        (false, true) => Unit::from_raw(&of),
        (true, false) => Unit::from_raw(&format!("1/{by}")),
        (false, false) => Unit::from_raw(&format!("{of}/{by}")),
    }
}

// --- what the user turns on per series ----------------------------------------------------

/// The right panel's "Convert to": this series, into these units.
#[derive(Clone, Debug, PartialEq)]
pub struct UnitConvert {
    pub enabled: bool,
    pub pick: UnitPick,
}

/// What the Information's unit assignment holds between frames.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct AssignDraft {
    pub query: String,
    pub measure: Option<Measure>,
    pub pick: UnitPick,
}

impl AssignDraft {
    pub fn new() -> AssignDraft {
        AssignDraft::default()
    }
}

// --- the settings of the Units menu -------------------------------------------------------

/// One row of the Units menu: whether its quantity converts at all, and to what.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuantityPrefs {
    pub auto: bool,
    pub pick: UnitPick,
}

/// What the Units menu in Options sets, kept between runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UnitsSettings {
    pub displacement: QuantityPrefs,
    pub speed: QuantityPrefs,
    pub acceleration: QuantityPrefs,
    pub force: QuantityPrefs,
    pub torque: QuantityPrefs,
    pub frequency: QuantityPrefs,
}

impl Default for UnitsSettings {
    fn default() -> Self {
        let row = |m| QuantityPrefs { auto: false, pick: UnitPick::default_for(m) };
        UnitsSettings {
            displacement: row(Measure::Displacement),
            speed: row(Measure::Speed),
            acceleration: row(Measure::Acceleration),
            force: row(Measure::Force),
            torque: row(Measure::Torque),
            frequency: row(Measure::Frequency),
        }
    }
}

impl UnitsSettings {
    pub fn prefs(&self, m: Measure) -> Option<&QuantityPrefs> {
        Some(match m {
            Measure::Displacement => &self.displacement,
            Measure::Speed => &self.speed,
            Measure::Acceleration => &self.acceleration,
            Measure::Force => &self.force,
            Measure::Torque => &self.torque,
            Measure::Frequency => &self.frequency,
            _ => return None,
        })
    }

    pub fn prefs_mut(&mut self, m: Measure) -> Option<&mut QuantityPrefs> {
        Some(match m {
            Measure::Displacement => &mut self.displacement,
            Measure::Speed => &mut self.speed,
            Measure::Acceleration => &mut self.acceleration,
            Measure::Force => &mut self.force,
            Measure::Torque => &mut self.torque,
            Measure::Frequency => &mut self.frequency,
            _ => return None,
        })
    }
}

// --- ui -----------------------------------------------------------------------------------

/// Where the Units window drew its widgets last frame: the self-test's way to click
/// them, and their `id`s the way to check no two widgets share one.
#[derive(Clone, Debug)]
pub struct MenuGeom {
    /// The dialog's own bounds.
    pub rect: Option<egui::Rect>,
    /// Its buttons.
    pub discard: egui::Rect,
    pub apply: egui::Rect,
    pub rows: Vec<RowGeom>,
}

impl Default for MenuGeom {
    fn default() -> MenuGeom {
        MenuGeom {
            rect: None,
            discard: egui::Rect::NOTHING,
            apply: egui::Rect::NOTHING,
            rows: Vec::new(),
        }
    }
}

/// One row of the table: the tick, and the unit dropdowns after it, in order.
#[derive(Clone, Debug)]
pub struct RowGeom {
    pub measure: Measure,
    pub check: egui::Rect,
    pub combos: Vec<ComboGeom>,
}

/// One unit dropdown: its button, and the items of its list while it is open.
#[derive(Clone, Debug)]
pub struct ComboGeom {
    pub id: Option<egui::Id>,
    pub button: egui::Rect,
    pub items: Vec<(String, egui::Rect)>,
}

/// A small Carbon dropdown for a choice, `width` wide.
pub(crate) fn pick_menu<V: PartialEq + Clone>(
    ui: &mut Ui,
    id: &str,
    current: &mut V,
    items: &[(V, String)],
    width: f32,
    geom: Option<&mut ComboGeom>,
) -> egui::Response {
    let selected =
        items.iter().find(|(v, _)| *v == *current).map_or_else(String::new, |(_, t)| t.clone());
    let mut shown_items: Vec<(String, egui::Rect)> = Vec::new();
    let response = Dropdown::new(id, selected).width(width).show(ui, |ui| {
        for (v, text) in items {
            let response = carbon::option(ui, current, v.clone(), text);
            // The list is only drawn while the dropdown is open: record every item
            // then, so the self-test can click one wherever it landed.
            shown_items.push((text.clone(), response.rect));
        }
    });
    if let Some(g) = geom {
        g.id = Some(response.id);
        g.button = response.rect;
        g.items = shown_items;
    }
    response
}

/// Items for a choice list: the value and its text.
fn items_of<T: Clone + PartialEq>(list: &[(T, &'static str)]) -> Vec<(T, String)> {
    list.iter().map(|(v, t)| (v.clone(), (*t).to_owned())).collect()
}

/// The pickers for one of the six, inline as the Units menu draws it: `mm ▾ / h ▾` for a
/// speed, `m ▾ / s ▾ ^2` or `g ▾` for an acceleration. Greyed unless `active`. Every quantity
/// picks under its own id, so two of them in one pass never share a dropdown's state.
pub fn picker(
    ui: &mut Ui,
    m: Measure,
    active: bool,
    pick: &mut UnitPick,
    mut geom: Option<&mut Vec<ComboGeom>>,
) {
    if pick.measure() != Some(m) {
        *pick = UnitPick::default_for(m);
    }
    ui.push_id(m.label(), |ui| {
        // On a line, or where that has no room on more.
        let wrap = ui.available_width() < convert_width(Some(m));
        let line = egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(wrap);
        let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(size, line, |ui| {
            ui.add_enabled_ui(active, |ui| match m {
                Measure::Displacement => {
                    if let UnitPick::Displacement(l) = pick {
                        length_menu(ui, "len", l, geom.as_deref_mut().map(next));
                    }
                }
                Measure::Speed => {
                    if let UnitPick::Speed(l, t) = pick {
                        length_menu(ui, "len", l, geom.as_deref_mut().map(next));
                        ui.label("/");
                        time_menu(ui, "time", t, geom.as_deref_mut().map(next));
                    }
                }
                Measure::Acceleration => {
                    if let UnitPick::Acceleration(mode, l, t) = pick {
                        acceleration_menu(ui, mode, l, geom.as_deref_mut().map(next));
                        // A g is all of a unit; what it was in before is there again after it.
                        if *mode == AccelMode::Base {
                            ui.label("/");
                            time_menu(ui, "time", t, geom.as_deref_mut().map(next));
                            ui.label("^2");
                        }
                    }
                }
                Measure::Force => {
                    if let UnitPick::Force(f) = pick {
                        force_menu(ui, "force", f, geom.as_deref_mut().map(next));
                    }
                }
                Measure::Torque => {
                    if let UnitPick::Torque(f, l) = pick {
                        force_menu(ui, "force", f, geom.as_deref_mut().map(next));
                        ui.label("·");
                        length_menu(ui, "len", l, geom.as_deref_mut().map(next));
                    }
                }
                Measure::Frequency => {
                    if let UnitPick::Frequency(t) = pick {
                        ui.label("1 /");
                        time_menu(ui, "time", t, geom.map(next));
                    }
                }
                _ => {}
            });
        });
    });
}

/// The geometry slot for the next dropdown of a row: a fresh one at the end of the list.
fn next(geoms: &mut Vec<ComboGeom>) -> &mut ComboGeom {
    geoms.push(ComboGeom { id: None, button: egui::Rect::NOTHING, items: Vec::new() });
    geoms.last_mut().unwrap()
}

/// A unit's dropdown: the longest of them, `min`, beside the chevron.
const UNIT_W: f32 = 66.0;

const LENGTHS: [(LengthUnit, &str); 3] =
    [(LengthUnit::M, "m"), (LengthUnit::Mm, "mm"), (LengthUnit::Km, "km")];

fn length_menu(ui: &mut Ui, id: &str, cur: &mut LengthUnit, geom: Option<&mut ComboGeom>) {
    pick_menu(ui, id, cur, &items_of(&LENGTHS), UNIT_W, geom);
}

/// The lengths an acceleration can be in, and after them g, which is one by itself.
fn acceleration_menu(
    ui: &mut Ui,
    mode: &mut AccelMode,
    length: &mut LengthUnit,
    geom: Option<&mut ComboGeom>,
) {
    let mut items = items_of(&LENGTHS.map(|(l, text)| (Some(l), text)));
    items.push((None, "g".to_owned()));
    let mut picked = (*mode == AccelMode::Base).then_some(*length);
    let button = pick_menu(ui, "len", &mut picked, &items, UNIT_W, geom);
    match picked {
        Some(l) => (*mode, *length) = (AccelMode::Base, l),
        None => {
            *mode = AccelMode::G;
            button.hint(tr!("units-gravity.hint"));
        }
    }
}

fn time_menu(ui: &mut Ui, id: &str, cur: &mut TimeUnit, geom: Option<&mut ComboGeom>) {
    let items = items_of(&[(TimeUnit::S, "s"), (TimeUnit::Min, "min"), (TimeUnit::H, "h")]);
    pick_menu(ui, id, cur, &items, UNIT_W, geom);
}

fn force_menu(ui: &mut Ui, id: &str, cur: &mut ForceUnit, geom: Option<&mut ComboGeom>) {
    let items = items_of(&[(ForceUnit::N, "N"), (ForceUnit::kN, "kN")]);
    pick_menu(ui, id, cur, &items, UNIT_W, geom);
}

/// The Units dialog: the table of quantities, where Options ▸ Units Menu puts it. Carbon's
/// modal: the app behind it is greyed out and takes no input until the dialog is answered,
/// and there is nothing to close it by but its two buttons -- what is picked is a draft,
/// which Apply takes over and Discard, or Escape, throws away. A dialog and not a menu: egui
/// dismisses a menu the moment a dropdown inside it is clicked.
///
/// Some(true) when it is to be applied, Some(false) when it is to be discarded, and None
/// while it is open.
pub fn window(
    ctx: &egui::Context,
    s: &mut UnitsSettings,
    mut geom: Option<&mut MenuGeom>,
) -> Option<bool> {
    let mut answer = None;
    let modal = carbon::modal(ctx, "units", MODAL_W, |ui| {
        carbon::modal_body(ui, tr!("units-title"), |ui| {
            carbon::helper(ui, tr!("units-about"));
            ui.add_space(8.0);
            table(ui, s, geom.as_deref_mut());
        });
        let [discard, apply] =
            carbon::modal_buttons(ui, MODAL_W, tr!("common-discard"), tr!("common-apply"));
        if discard.clicked() {
            answer = Some(false);
        }
        if apply.clicked() {
            answer = Some(true);
        }
        if let Some(g) = geom.as_deref_mut() {
            (g.discard, g.apply) = (discard.rect, apply.rect);
        }
    });
    if answer.is_none() && carbon::left(&modal) {
        answer = Some(false);
    }
    if let Some(g) = geom {
        g.rect = Some(modal.response.rect);
    }
    answer
}

/// The dialog's width, and its table's columns: the quantity, whether it converts, the units.
const MODAL_W: f32 = 640.0;
const NAME_W: f32 = 136.0;
const AUTO_W: f32 = 112.0;
/// The height of the table's rows.
const TABLE_ROW: f32 = 40.0;

/// The table itself: a row per quantity of the set — its name, whether it converts, and
/// the units, drawn as Carbon's data table.
fn table(ui: &mut Ui, s: &mut UnitsSettings, mut geom: Option<&mut MenuGeom>) {
    let t = carbon::of(ui);
    let width = ui.available_width();
    ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);
    let line = |ui: &mut Ui, height: f32, add: &mut dyn FnMut(&mut [Ui; 3])| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
        let x =
            [rect.left() + 16.0, rect.left() + 16.0 + NAME_W, rect.left() + 16.0 + NAME_W + AUTO_W];
        let ends = [x[1], x[2], rect.right() - 16.0];
        let mut cell = |k: usize| {
            ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(k)
                    .max_rect(egui::Rect::from_min_max(
                        egui::pos2(x[k], rect.top()),
                        egui::pos2(ends[k], rect.bottom()),
                    ))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            )
        };
        let mut cells = [cell(0), cell(1), cell(2)];
        add(&mut cells);
        rect
    };
    // Its header, on the accent: painted under what is in it.
    let ground = ui.painter().add(egui::Shape::Noop);
    let header = line(ui, 32.0, &mut |cells| {
        for (ui, title) in
            cells.iter_mut().zip([tr!("tree-quantity"), tr!("units-auto"), tr!("units-title")])
        {
            let text = egui::RichText::new(title).font(carbon::semibold(carbon::BODY));
            ui.add(egui::Label::new(text).extend());
        }
    });
    ui.painter().set(ground, egui::Shape::rect_filled(header, 0.0, t.layer_accent_01));
    for m in Measure::MENU {
        let Some(p) = s.prefs_mut(m) else { continue };
        let mut row = RowGeom { measure: m, check: egui::Rect::NOTHING, combos: Vec::new() };
        let rect = line(ui, TABLE_ROW, &mut |cells| {
            let [name, auto, units] = cells;
            name.add(egui::Label::new(m.label()).extend());
            let check = carbon::checkbox(auto, &mut p.auto, "");
            row.check = check.rect;
            check.hint(tr!("units-auto.hint", quantity = m.label()));
            let mut combos = Vec::new();
            picker(units, m, p.auto, &mut p.pick, Some(&mut combos));
            row.combos = combos;
        });
        let rule = egui::Stroke::new(1.0, t.border_subtle_01);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, rule);
        if let Some(g) = geom.as_deref_mut() {
            g.rows.push(row);
        }
    }
}

/// The right panel's "Convert to" row, under Scale: the tick is the caller's; this draws the
/// units for the series' quantity — as the Units menu for its six, from a list of units of
/// the same kind for the rest. Nothing for what [`converts`] says no to.
pub fn convert_to(ui: &mut Ui, m: Option<Measure>, src: &Unit, conv: &mut UnitConvert) {
    match m {
        // The six pick as the Units menu does.
        Some(m) if m.is_menu() => picker(ui, m, conv.enabled, &mut conv.pick, None),
        // The known rest: units of the same kind, listed.
        Some(m) if !convertible(m, src).is_empty() => {
            ui.add_enabled_ui(conv.enabled, |ui| catalog_menu(ui, m, src, conv));
        }
        _ => {}
    }
}

/// Whether values in a unit can be shown in another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Converts {
    Yes,
    /// There is no unit to convert from: one is to be assigned first.
    NeedsUnit,
    /// It is a unit, and there is no other for it: °C, %.
    NoOther,
}

pub fn converts(src: &Unit) -> Converts {
    if says_nothing(src) {
        return Converts::NeedsUnit;
    }
    let known = classify(src).is_some_and(|m| {
        if m.is_menu() {
            let code = src.ucum.as_deref().unwrap_or_default();
            convert_factor(code, &UnitPick::default_for(m)).is_some()
        } else {
            !convertible(m, src).is_empty()
        }
    });
    if known {
        Converts::Yes
    } else {
        Converts::NoOther
    }
}

/// Whether a unit leaves open what values are in: there is none, it only says that there is
/// none (`-`, `1`, `none`), or it cannot be read.
pub fn says_nothing(unit: &Unit) -> bool {
    unit.is_none()
        || matches!(unit.status, UcumStatus::Annotated | UcumStatus::Unknown)
        || unit.ucum.as_deref() == Some("1")
}

/// The width [`convert_to`] draws in, about.
pub fn convert_width(m: Option<Measure>) -> f32 {
    match m {
        Some(Measure::Acceleration) => 2.5 * UNIT_W + 24.0,
        Some(Measure::Speed | Measure::Torque) => 2.5 * UNIT_W,
        _ => 1.5 * UNIT_W,
    }
}

/// The units of `m` that values in `src` can be shown in, each with its factor: those of the
/// list both can be weighed of. Nothing for a Celsius, which no factor makes a Kelvin of.
fn convertible(m: Measure, src: &Unit) -> Vec<(&'static str, f64)> {
    let Some(from) = src.ucum.as_deref().and_then(base_factor) else { return Vec::new() };
    catalog(m)
        .iter()
        .filter_map(|&(label, code)| Some((label, from / base_factor(code)?)))
        .filter(|(_, factor)| factor.is_finite() && *factor != 0.0)
        .collect()
}

/// Some units that values in `src` can be shown in, as they are written.
pub fn choices_for(src: &Unit) -> Vec<String> {
    let Some(m) = classify(src) else { return Vec::new() };
    let menu = || menu_picks(m).into_iter().filter(|p| pick_for(src, &p.label()).is_some());
    let mut all: Vec<String> = match m.is_menu() {
        true => menu().map(|p| shown(&p.label())).collect(),
        false => convertible(m, src).into_iter().map(|(label, _)| shown(label)).collect(),
    };
    all.dedup();
    all.truncate(12);
    all
}

/// What values in `src` are shown in `to` by, a unit as somebody writes it: one that the menus have,
/// if they do, or else one of the user's own with the factor between the two. None where the two are
/// not of one quantity.
pub fn pick_for(src: &Unit, to: &str) -> Option<UnitPick> {
    let to = to.trim();
    let same = |label: &str| shown(label) == shown(to);
    let unit = Unit::from_raw(to);
    if let Some(m) = classify(src).filter(|m| m.is_menu()) {
        let code = src.ucum.as_deref()?;
        let picks = menu_picks(m);
        // `g` is what an acceleration is a multiple of there, and no gram.
        let by_label = picks.iter().find(|p| same(&p.label()));
        let found = by_label
            .or_else(|| picks.iter().find(|p| unit.ucum.is_some() && p.ucum() == unit.ucum));
        if let Some(pick) = found {
            return convert_factor(code, pick).map(|_| pick.clone());
        }
    } else if let Some(m) = classify(src) {
        if let Some((label, factor)) = convertible(m, src).into_iter().find(|(l, _)| same(l)) {
            return Some(UnitPick::Custom { label: label.to_owned(), factor });
        }
    }
    let factor = factor_between(src, &unit).filter(|f| f.is_finite() && *f != 0.0)?;
    Some(UnitPick::Custom { label: to.to_owned(), factor })
}

/// Everything that can be picked for one of the six.
fn menu_picks(m: Measure) -> Vec<UnitPick> {
    use {ForceUnit as F, LengthUnit as L, TimeUnit as T};
    let (lengths, times) = ([L::M, L::Mm, L::Km], [T::S, T::Min, T::H]);
    let forces = [F::N, F::kN];
    let each = |of: &dyn Fn(L, T) -> UnitPick| -> Vec<UnitPick> {
        lengths.iter().flat_map(|&l| times.map(|t| of(l, t))).collect()
    };
    match m {
        Measure::Displacement => lengths.map(UnitPick::Displacement).to_vec(),
        Measure::Speed => each(&UnitPick::Speed),
        Measure::Acceleration => {
            let mut all = vec![UnitPick::Acceleration(AccelMode::G, L::M, T::S)];
            all.extend(each(&|l, t| UnitPick::Acceleration(AccelMode::Base, l, t)));
            all
        }
        Measure::Force => forces.map(UnitPick::Force).to_vec(),
        Measure::Torque => {
            forces.iter().flat_map(|&f| lengths.map(|l| UnitPick::Torque(f, l))).collect()
        }
        Measure::Frequency => times.map(UnitPick::Frequency).to_vec(),
        _ => Vec::new(),
    }
}

/// A dropdown of the units of a quantity outside the six; choosing one bakes in the ratio
/// between the series' own unit and it: the pick then behaves like any custom one.
fn catalog_menu(ui: &mut Ui, m: Measure, src: &Unit, conv: &mut UnitConvert) {
    let units = convertible(m, src);
    let own = src.label().to_owned();
    let mut picked = match &conv.pick {
        UnitPick::Custom { label, .. } if !label.is_empty() => label.clone(),
        _ => own,
    };
    let before = picked.clone();
    Dropdown::new("unit catalog", picked.clone()).width(96.0).show(ui, |ui| {
        for (label, _) in &units {
            carbon::option(ui, &mut picked, (*label).to_owned(), *label);
        }
    });
    if picked != before {
        if let Some((label, factor)) = units.iter().find(|(l, _)| *l == picked) {
            conv.pick = UnitPick::Custom { label: (*label).to_owned(), factor: *factor };
        }
    }
}

// --- the unit assignment --------------------------------------------------------------------

/// The unit assignment for a series the file left without one: first the quantity — found
/// by typing — then a unit of it; `unit_for` makes of the pick what the app then keeps. The field
/// of the quantity.
pub fn assign_ui(ui: &mut Ui, draft: &mut AssignDraft) -> egui::Response {
    ui.spacing_mut().item_spacing.y = 6.0;
    // The quantity, as a search-like menu: a field on top of the list it filters.
    let selected =
        draft.measure.map_or_else(|| tr!("tree-quantity").to_owned(), |m| m.label().to_owned());
    let mut picked: Option<QuantityFilter> = None;
    let quantity = Dropdown::new("assign quantity", selected).width(176.0).show(ui, |ui| {
        ui.set_min_width(240.0);
        carbon::search(ui, &mut draft.query, "assign query", tr!("units-search"), 32.0);
        let pat = Pattern::new(&draft.query, false);
        quantity_options(ui, &pat, &mut picked, false);
    });
    if let Some(QuantityFilter::Measure(m)) = picked {
        draft.measure = Some(m);
        draft.pick = UnitPick::default_for(m);
    }

    // A unit of that quantity, once a quantity is picked.
    if let Some(m) = draft.measure {
        if m.is_menu() {
            picker(ui, m, true, &mut draft.pick, None);
        } else if !catalog(m).is_empty() {
            // The label doubles as the spelling the unit is read from; no factor: the
            // assignment only says what the values are in.
            let mut picked = draft.pick.label();
            let before = picked.clone();
            let shown =
                if picked.is_empty() { tr!("info-unit").to_owned() } else { picked.clone() };
            Dropdown::new("assign unit", shown).width(96.0).show(ui, |ui| {
                for (label, _) in catalog(m) {
                    carbon::option(ui, &mut picked, (*label).to_owned(), *label);
                }
            });
            if picked != before {
                draft.pick = UnitPick::Custom { label: picked, factor: 1.0 };
            }
        } else {
            // Other: one writes the unit down as one would spell it in a file.
            if !matches!(draft.pick, UnitPick::Custom { .. }) {
                draft.pick = UnitPick::default();
            }
            if let UnitPick::Custom { label, .. } = &mut draft.pick {
                let width = ui.available_width().clamp(96.0, 150.0);
                carbon::text_field(
                    ui,
                    label,
                    "assign unit",
                    tr!("info-unit"),
                    egui::vec2(width, 24.0),
                );
            }
        }
    }
    quantity
}

// --- tests --------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn u(raw: &str) -> Unit {
        Unit::from_raw(raw)
    }

    #[test]
    fn a_unit_that_somebody_writes_is_one_of_the_menus_or_one_of_their_own() {
        let factor = |from: &str, to: &str| {
            let pick = pick_for(&u(from), to)?;
            match &pick {
                UnitPick::Custom { factor, .. } => Some(*factor),
                pick => convert_factor(u(from).ucum.as_deref()?, pick),
            }
        };
        let is = |from: &str, to: &str, f: f64| {
            let found = factor(from, to);
            assert!(found.is_some_and(|x| (x / f - 1.0).abs() < 1e-9), "{from} {to}: {found:?}");
        };
        is("m/s", "km/h", 3.6);
        is("km/h", " m/s ", 1.0 / 3.6);
        is("m", "mm", 1000.0);
        is("N", "kN", 0.001);
        is("m/s2", "g", 1.0 / 9.80665);
        // Not in the menus, but of the same quantity.
        is("m", "cm", 100.0);
        assert!(!matches!(pick_for(&u("m/s"), "km/h"), Some(UnitPick::Custom { .. })));
        assert!(matches!(pick_for(&u("m"), "cm"), Some(UnitPick::Custom { .. })));
        // The derivative of a speed is an acceleration, and is told to be one.
        is("km/h/s", "m/s2", 1.0 / 3.6);
        assert!(choices_for(&u("km/h/s")).contains(&shown("m/s²")));
        for from in ["km/h/s", "km/h", "N", "deg", "Pa"] {
            let all = choices_for(&u(from));
            assert!(!all.is_empty() && all.iter().all(|to| factor(from, to).is_some()), "{all:?}");
        }
        for (from, to) in [("m", "s"), ("N", "km/h"), ("m", "nonsense"), ("V", "")] {
            assert_eq!(pick_for(&u(from), to), None, "{from} {to}");
        }
    }

    #[test]
    fn a_unit_is_weighed_against_another_and_divided_by_it() {
        let by = |a: &str, b: &str| factor_between(&u(a), &u(b));
        let is = |a: &str, b: &str, f: f64| by(a, b).is_some_and(|x| (x / f - 1.0).abs() < 1e-12);
        assert!(is("km/h", "m/s", 1.0 / 3.6) && is("m/s", "km/h", 3.6) && is("%", "", 0.01));
        assert!(is("laps", "laps", 1.0) && is("Cel", "Cel", 1.0) && is("", "", 1.0));
        assert!(by("km/h", "bar").is_none() && by("laps", "m").is_none() && by("m", "").is_none());
        let over = |a: &str, b: &str| quotient(&u(a), &u(b)).label().to_owned();
        assert_eq!([over("km", "h"), over("km", ""), over("", "h")], ["km/h", "km", "1/h"]);
        assert_eq!(over("km/h", "m/s"), "km/h/(m/s)");
        assert_eq!([over("", ""), over("laps", "h")], ["", "laps/h"]);
    }

    #[test]
    fn the_six_are_found_in_their_spellings() {
        for (raw, m) in [
            ("m", Measure::Displacement),
            ("mm", Measure::Displacement),
            ("km", Measure::Displacement),
            ("[ft_i]", Measure::Displacement),
            ("m/s", Measure::Speed),
            ("km/h", Measure::Speed),
            ("kph", Measure::Speed),
            ("mph", Measure::Speed),
            ("m/s²", Measure::Acceleration),
        ] {
            assert_eq!(classify(&u(raw)), Some(m), "{raw}");
        }
        // "g" alone is a gram; "N" is a newton and "N.m" a torque.
        assert_eq!(classify(&u("g")), Some(Measure::Mass));
    }

    #[test]
    fn what_is_raised_is_shown_after_a_caret() {
        for (raw, text) in [
            ("m/s²", "m/s^2"),
            ("m³/h", "m^3/h"),
            ("m·s\u{207b}²", "m·s^-2"),
            ("m/s^2", "m/s^2"),
            ("kg", "kg"),
            ("", ""),
        ] {
            assert_eq!(shown(raw), text);
            // Only how it is written: it is still the same unit.
            assert_eq!(u(text).ucum, u(raw).ucum, "{raw}");
        }
        assert_eq!(shown("s\u{207b}¹⁰"), "s^-10", "one caret for all of it");
    }

    #[test]
    fn acceleration_is_the_gravity_atom_or_base_units() {
        assert_eq!(classify(&u("G")), Some(Measure::Acceleration));
        assert_eq!(classify(&u("m/s2")), Some(Measure::Acceleration));
        assert_eq!(classify(&u("mm/ms")), Some(Measure::Speed));
    }

    #[test]
    fn forces_torques_and_frequencies() {
        assert_eq!(classify(&u("N")), Some(Measure::Force));
        assert_eq!(classify(&u("kN")), Some(Measure::Force));
        assert_eq!(classify(&u("N.m")), Some(Measure::Torque));
        assert_eq!(classify(&u("Nm")), Some(Measure::Torque)); // mapped to N.m
        assert_eq!(classify(&u("J")), Some(Measure::Energy)); // same dimensions, no newton
        assert_eq!(classify(&u("1/s")), Some(Measure::Frequency));
        assert_eq!(classify(&u("Hz")), Some(Measure::Frequency));
        assert_eq!(classify(&u("rpm")), Some(Measure::Frequency));
        assert_eq!(classify(&u("/min")), Some(Measure::Frequency));
    }

    #[test]
    fn the_extras_and_other() {
        assert_eq!(classify(&u("deg")), Some(Measure::Angle));
        assert_eq!(classify(&u("rad/s")), Some(Measure::AngularVelocity));
        assert_eq!(classify(&u("Pa")), Some(Measure::Pressure));
        assert_eq!(classify(&u("psi")), Some(Measure::Pressure));
        assert_eq!(classify(&u("N/m²")), Some(Measure::Pressure));
        assert_eq!(classify(&u("°C")), Some(Measure::Temperature));
        assert_eq!(classify(&u("V")), Some(Measure::Voltage));
        assert_eq!(classify(&u("kWh")), Some(Measure::Energy));
        assert_eq!(classify(&u("kW")), Some(Measure::Power));
        assert_eq!(classify(&u("%")), Some(Measure::Other));
        assert_eq!(classify(&u("kmol")), Some(Measure::Other)); // mol: not weighed
        assert_eq!(classify(&u("{count}/s")), Some(Measure::Other));
    }

    #[test]
    fn nothing_and_ununderstood_are_unknown() {
        assert_eq!(classify(&Unit::none()), None);
        assert_eq!(classify(&u("Fahrzeugeinheit")), None);
    }

    #[test]
    fn factors_turn_units_into_base_units() {
        assert!((base_factor("m").unwrap() - 1.0).abs() < 1e-12);
        assert!((base_factor("mm").unwrap() - 1e-3).abs() < 1e-12);
        assert!((base_factor("min").unwrap() - 60.0).abs() < 1e-12);
        assert!((base_factor("km/h").unwrap() - 1.0 / 3.6).abs() < 1e-12);
        assert!((base_factor("[g]").unwrap() - STANDARD_G).abs() < 1e-9);
        assert!((base_factor("N.m").unwrap() - 1.0).abs() < 1e-12);
        assert_eq!(base_factor("{foo}"), None);
    }

    /// Every conversion the lists offer must be what it says: the factors of a quantity's
    /// atoms are all in the same base units, or `kg.m/s2` would not be a newton.
    #[test]
    fn mixed_units_of_one_quantity_weigh_the_same() {
        for (code, newton) in [("kg.m/s2", 1.0), ("g.m/s2", 1e-3), ("t.m/s2", 1e3)] {
            let f = convert_factor(code, &UnitPick::Force(ForceUnit::N)).unwrap();
            assert!((f / newton - 1.0).abs() < 1e-12, "{code}: {f}");
        }
        for (code, pascal) in [
            ("mm[Hg]", 133.322_387_415),
            ("m[H2O]", 9806.65),
            ("[psi]", 6894.757),
            ("kg/(m.s2)", 1.0),
        ] {
            let f = base_factor(code).unwrap();
            assert!((f / pascal - 1.0).abs() < 1e-6, "{code}: {f}");
        }
        let kg = convertible(Measure::Mass, &u("[lb_av]"));
        let kg = kg.iter().find(|(l, _)| *l == "kg").unwrap().1;
        assert!((kg - 0.453_592_37).abs() < 1e-12);
    }

    /// 25 °C is not 25 K: without an offset there is nothing to offer.
    #[test]
    fn a_temperature_above_a_zero_of_its_own_converts_to_nothing() {
        assert!(convertible(Measure::Temperature, &u("°C")).is_empty());
        assert!(convertible(Measure::Temperature, &u("°F")).is_empty());
        assert_eq!(convertible(Measure::Temperature, &u("K")), vec![("K", 1.0)]);
        assert_eq!(classify(&u("°C")), Some(Measure::Temperature));
    }

    #[test]
    fn a_unit_of_ones_own_without_a_name_says_what_it_does() {
        assert_eq!(UnitPick::default().label(), "");
        assert_eq!(UnitPick::Custom { label: String::new(), factor: 2.5 }.label(), "×2.5");
        assert_eq!(UnitPick::Custom { label: " bar ".into(), factor: 2.5 }.label(), "bar");
    }

    #[test]
    fn a_percent_is_a_hundredth() {
        let hertz = UnitPick::Frequency(TimeUnit::S);
        assert_eq!(convert_factor("%/s", &hertz), Some(0.01));
        assert_eq!(convert_factor("%/min", &hertz), Some(0.01 / 60.0));
        assert_eq!(base_factor("[ppm]"), Some(1e-6));
    }

    #[test]
    fn converting_meters_into_millimeters_multiplies_by_a_thousand() {
        let pick = UnitPick::Displacement(LengthUnit::Mm);
        assert!((convert_factor("m", &pick).unwrap() - 1e3).abs() < 1e-9);
        let pick = UnitPick::Speed(LengthUnit::Km, TimeUnit::H);
        assert!((convert_factor("m/s", &pick).unwrap() - 3.6).abs() < 1e-9);
        // Minutes: a metre per second is sixty metres a minute; a per-second a minute is sixty.
        let pick = UnitPick::Speed(LengthUnit::M, TimeUnit::Min);
        assert!((convert_factor("m/s", &pick).unwrap() - 60.0).abs() < 1e-9);
        assert!((convert_factor("km/h", &pick).unwrap() - 50.0 / 3.0).abs() < 1e-9);
        let pick = UnitPick::Frequency(TimeUnit::Min);
        assert!((convert_factor("/s", &pick).unwrap() - 60.0).abs() < 1e-9);
        let pick = UnitPick::Acceleration(AccelMode::G, LengthUnit::M, TimeUnit::S);
        assert!((convert_factor("m/s2", &pick).unwrap() - 1.0 / STANDARD_G).abs() < 1e-9);
        let pick = UnitPick::Frequency(TimeUnit::H);
        assert!((convert_factor("/s", &pick).unwrap() - 3600.0).abs() < 1e-9);
        // A speed unit applied to a force: no conversion.
        let pick = UnitPick::Speed(LengthUnit::M, TimeUnit::S);
        assert_eq!(convert_factor("N", &pick), None);
    }

    #[test]
    fn custom_picks_multiply_by_their_factor() {
        let pick = UnitPick::Custom { label: "°API".into(), factor: 0.5 };
        assert_eq!(convert_factor("anything", &pick), Some(0.5));
        let pick = UnitPick::Custom { label: String::new(), factor: 0.0 };
        assert_eq!(convert_factor("m", &pick), None);
    }

    #[test]
    fn picked_units_read_as_the_sketch_writes_them() {
        assert_eq!(UnitPick::Displacement(LengthUnit::Mm).label(), "mm");
        assert_eq!(UnitPick::Speed(LengthUnit::Mm, TimeUnit::S).label(), "mm/s");
        assert_eq!(UnitPick::Speed(LengthUnit::M, TimeUnit::Min).label(), "m/min");
        assert_eq!(
            UnitPick::Acceleration(AccelMode::Base, LengthUnit::M, TimeUnit::Min).label(),
            "m/min^2"
        );
        assert_eq!(
            UnitPick::Acceleration(AccelMode::Base, LengthUnit::M, TimeUnit::H).label(),
            "m/h^2"
        );
        assert_eq!(UnitPick::Acceleration(AccelMode::G, LengthUnit::M, TimeUnit::S).label(), "g");
        assert_eq!(UnitPick::Torque(ForceUnit::kN, LengthUnit::M).label(), "kN·m");
        assert_eq!(UnitPick::Frequency(TimeUnit::H).label(), "1/h");
    }

    #[test]
    fn assigned_units_stay_valid_ucum_and_classify_back() {
        let pick = UnitPick::Speed(LengthUnit::Km, TimeUnit::H);
        let unit = unit_for(&pick);
        assert_eq!(unit.ucum.as_deref(), Some("km/h"));
        assert_eq!(classify(&unit), Some(Measure::Speed));
        let pick = UnitPick::Acceleration(AccelMode::G, LengthUnit::M, TimeUnit::S);
        let unit = unit_for(&pick);
        assert_eq!(unit.ucum.as_deref(), Some("[g]"));
        assert_eq!(classify(&unit), Some(Measure::Acceleration));
        let pick = UnitPick::Custom { label: "bar".into(), factor: 1e5 };
        let unit = unit_for(&pick);
        assert_eq!(classify(&unit), Some(Measure::Pressure));
    }

    #[test]
    fn only_a_unit_with_another_of_its_kind_converts() {
        for raw in ["", "-", "1", "none", "n/a", "dimensionless", "gibberish unit"] {
            assert_eq!(converts(&u(raw)), Converts::NeedsUnit, "{raw:?}");
        }
        for raw in ["km/h", "mm", "m/s²", "Nm", "bar", "V"] {
            assert_eq!(converts(&u(raw)), Converts::Yes, "{raw:?}");
        }
        for raw in ["°C", "%"] {
            assert_eq!(converts(&u(raw)), Converts::NoOther, "{raw:?}");
        }
    }

    #[test]
    fn settings_round_trip_and_fill_in_what_is_missing() {
        let mut s = UnitsSettings::default();
        s.speed.auto = true;
        s.speed.pick = UnitPick::Speed(LengthUnit::Km, TimeUnit::H);
        let text = ron::to_string(&s).unwrap();
        assert_eq!(ron::from_str::<UnitsSettings>(&text).unwrap(), s);
        let empty: UnitsSettings = ron::from_str("()").unwrap();
        assert_eq!(empty, UnitsSettings::default());
        assert!(!empty.speed.auto);
        assert_eq!(empty.speed.pick, UnitPick::default_for(Measure::Speed));
    }
}
