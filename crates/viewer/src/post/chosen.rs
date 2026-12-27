//! Several series as the value of a setting: which they are, in their order, what each is called from
//! where the script runs, and an alias for it if it has one. `Channels()` in `host.py` declares such
//! a setting, and `Chosen` is what the script gets.

use serde_json::{json, Value};
use tsmodel::{SeriesId, SeriesInfo};

use super::asked::is_in;
use super::{Changed, Kind, MadeOf, Order, Script, Setting};
use crate::app::{groups_to, App};
use crate::files::{FileId, SeriesKey};
use crate::names::{Name, Named};

/// One of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// Which of the file's; None for the one that the script is run on.
    pub series: Option<SeriesId>,
    /// Its name with the groups it is in, as [`App::qualified`] has it.
    pub name: String,
    /// Another name for it in the script; empty if it has none.
    pub alias: String,
}

impl Listed {
    fn from_json(value: &Value) -> Option<Listed> {
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        let own = value.get("source").and_then(Value::as_bool) == Some(true);
        let series = super::channel_of(value);
        (own != series.is_some()).then_some(())?;
        Some(Listed { series, name: text("name")?, alias: text("alias").unwrap_or_default() })
    }

    fn to_json(&self) -> Value {
        let Listed { series, name, alias } = self;
        match series {
            Some(id) => json!({"series": id.0, "name": name, "alias": alias}),
            None => json!({"source": true, "name": name, "alias": alias}),
        }
    }

    /// What it is called in a few words: its alias, or its name.
    pub fn called(&self) -> &str {
        match self.alias.as_str() {
            "" => &self.name,
            alias => alias,
        }
    }

    /// The same for a list to choose from: `alias : name`.
    pub fn shown(&self) -> Name {
        match self.alias.as_str() {
            "" => Name::plain(self.name.clone()),
            alias => Name::alias(alias).with(&format!(" : {}", self.name)),
        }
    }
}

/// An entry of a list while it is put together. It may have no series yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Of(Listed),
    Empty { alias: String },
}

impl Default for Entry {
    fn default() -> Entry {
        Entry::Empty { alias: String::new() }
    }
}

impl Entry {
    /// Its series, if it has one.
    pub fn listed(&self) -> Option<&Listed> {
        match self {
            Entry::Of(one) => Some(one),
            Entry::Empty { .. } => None,
        }
    }

    pub fn alias(&self) -> &str {
        match self {
            Entry::Of(Listed { alias, .. }) | Entry::Empty { alias } => alias,
        }
    }

    /// Give it this alias, or none.
    pub fn call(&mut self, name: &str) {
        match self {
            Entry::Of(Listed { alias, .. }) | Entry::Empty { alias } => name.clone_into(alias),
        }
    }

    /// Have this series, whatever it had. The alias of that one comes with it. Where it has none, what
    /// the entry was called stays.
    pub fn choose(&mut self, mut one: Listed) {
        if one.alias.is_empty() {
            self.alias().clone_into(&mut one.alias);
        }
        *self = Entry::Of(one);
    }
}

/// The entries of a setting that lists series.
pub fn entries(value: &Value) -> Vec<Entry> {
    let one = |value: &Value| match Listed::from_json(value) {
        Some(one) => Entry::Of(one),
        None => {
            let alias = value.get("alias").and_then(Value::as_str).unwrap_or_default();
            Entry::Empty { alias: alias.to_owned() }
        }
    };
    value.as_array().into_iter().flatten().map(one).collect()
}

/// The same as the value of the setting. No script takes it while one of them has no series.
pub fn of_entries(all: &[Entry]) -> Value {
    let one = |one: &Entry| match one {
        Entry::Of(one) => one.to_json(),
        Entry::Empty { alias } => json!({"alias": alias}),
    };
    all.iter().map(one).collect()
}

/// Whether another entry has the alias of this one, so that neither is found by it.
pub fn twice(all: &[Entry], i: usize) -> bool {
    let alias = all[i].alias();
    !alias.is_empty() && all.iter().filter(|one| one.alias() == alias).count() > 1
}

/// The series a value of a setting lists, if it is a list of some.
pub fn list_of(value: &Value) -> Option<Vec<Listed>> {
    value.as_array()?.iter().map(Listed::from_json).collect()
}

/// Series as the value of a setting.
pub fn list(all: &[Listed]) -> Value {
    all.iter().map(Listed::to_json).collect()
}

impl App {
    /// What a series of the file is called from where a script runs: its name after the groups that it
    /// is in below that one, with a / between them. One outside of the group has all of its groups
    /// after a /, and so has every one where `whole` says so.
    pub fn qualified(&self, source: MadeOf, id: SeriesId, whole: bool) -> Option<String> {
        let root = self.root_of(source);
        let ds = self.dataset(root.file())?;
        let s = ds.series(id)?;
        let mut path = groups_to(ds, s.group);
        path.push(&s.name);
        let below = match root {
            MadeOf::Group(_, group) if is_in(ds, s, group) => {
                Some(groups_to(ds, Some(group)).len())
            }
            MadeOf::Group(..) => None,
            MadeOf::File(_) | MadeOf::Series(_) => Some(0),
        };
        Some(match below {
            Some(n) if !whole => path[n..].join("/"),
            _ => format!("/{}", path.join("/")),
        })
    }

    /// A series as one of those that a setting of a script on `source` lists: None is that itself.
    pub(crate) fn listed(&self, source: MadeOf, series: Option<SeriesId>) -> Option<Listed> {
        let file = self.root(source.file());
        // The one it is run on is that, by whichever way it was found.
        let series = series.filter(|&series| source != SeriesKey { file, series }.into());
        let (key, name) = match (series, source) {
            (Some(series), _) => {
                (SeriesKey { file, series }, self.qualified(source, series, false)?)
            }
            (None, MadeOf::Series(key)) if key.file == file => {
                (key, self.qualified(source, key.series, false)?)
            }
            (None, MadeOf::Series(key)) => (key, self.info(key)?.name.clone()),
            (None, _) => return None,
        };
        let alias = self.aliases.of(Named::Series(key)).unwrap_or_default().to_owned();
        Some(Listed { series, name, alias })
    }

    /// What a setting that lists series is at first: the one that the script is run on, if it is run
    /// on one.
    pub(crate) fn first_listed(&self, source: MadeOf, setting: &Setting) -> Option<Value> {
        let key = source.series()?;
        self.info(key).filter(|s| setting.fits(s))?;
        Some(list(&[self.listed(source, None)?]))
    }

    /// Whether there is nothing a script could make before the user has chosen series for it.
    pub fn has_to_choose(&self, source: MadeOf, script: &Script) -> bool {
        let lists = |s: &&Setting| s.kind == Kind::Channels;
        script.settings.iter().filter(lists).any(|s| self.first_listed(source, s).is_none())
    }

    /// The same list for something else that a script is run on just as on what `order` is of: the
    /// series that are called the same from there, or else the nearest to it of that name. None where
    /// one of them has no such series: in a shorter list the others would have another number.
    pub(crate) fn list_beside(
        &self,
        order: &Order,
        all: &[Listed],
        other: MadeOf,
    ) -> Option<Value> {
        let from = self.root(order.source.file());
        let ds = self.dataset(self.root(other.file()))?;
        let one = |of: &Listed| -> Option<Listed> {
            let Some(series) = of.series else {
                return Some(Listed { alias: of.alias.clone(), ..self.listed(other, None)? });
            };
            let is = self.info(SeriesKey { file: from, series })?;
            let same = || ds.series.iter().filter(|s| crate::kpi::alike(s, is)).map(|s| s.id);
            let so =
                |id: &SeriesId| self.qualified(other, *id, false).is_some_and(|n| n == of.name);
            let found = same().find(so).or_else(|| self.nearest(other, same()))?;
            Some(Listed { alias: of.alias.clone(), ..self.listed(other, Some(found))? })
        };
        all.iter().map(one).collect::<Option<Vec<_>>>().map(|all| list(&all))
    }

    /// Settings as Python gets them: every series that is listed with all the groups it is in, too.
    pub(super) fn with_paths(&self, source: MadeOf, settings: &Changed) -> Changed {
        let mut settings = settings.clone();
        for value in settings.values_mut() {
            let Some(all) = list_of(value) else { continue };
            for (value, of) in value.as_array_mut().into_iter().flatten().zip(all) {
                let id = of.series.or_else(|| {
                    let key = source.series().filter(|key| self.result(key.file).is_none())?;
                    Some(key.series)
                });
                if let Some(path) = id.and_then(|id| self.qualified(source, id, true)) {
                    value["path"] = json!(path);
                }
            }
        }
        settings
    }

    /// Whether a series of the file is in the group that a script is run on, or that what it is run on
    /// is in.
    pub(super) fn is_near(&self, source: MadeOf, id: SeriesId) -> bool {
        let root = self.root_of(source);
        let Some(ds) = self.dataset(root.file()) else { return false };
        let group = match root {
            MadeOf::File(_) => return true,
            MadeOf::Group(_, group) => Some(group),
            MadeOf::Series(key) => ds.series(key.series).and_then(|s| s.group),
        };
        group.is_none_or(|group| ds.series(id).is_some_and(|s| is_in(ds, s, group)))
    }

    /// The series that an entry of a list can have, but for `others`, which are in it already: the one
    /// that the script is run on first, then those of the group it is or is in, and then the others of
    /// its file, all in their order.
    pub(super) fn to_list(
        &self,
        source: MadeOf,
        setting: &Setting,
        others: &[Option<SeriesId>],
        found: impl Fn(&Listed) -> bool,
    ) -> Vec<Listed> {
        let file: FileId = self.root(source.file());
        let fits = |key: SeriesKey| self.info(key).is_some_and(|s: &SeriesInfo| setting.fits(s));
        let own = source.series().filter(|&key| key.file != file && fits(key)).map(|_| None);
        let of_file = self.dataset(file).into_iter().flat_map(|ds| &ds.series);
        let mut of_file: Vec<_> = of_file.filter(|s| setting.fits(s)).map(|s| Some(s.id)).collect();
        of_file.sort_by_key(|id| !id.is_some_and(|id| self.is_near(source, id)));
        own.into_iter()
            .chain(of_file)
            .filter_map(|series| self.listed(source, series))
            .filter(|one| !others.contains(&one.series) && found(one))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(name: &str, alias: &str) -> Listed {
        Listed { series: Some(SeriesId(7)), name: name.into(), alias: alias.into() }
    }

    #[test]
    fn a_series_brings_its_alias_and_leaves_that_of_the_entry_if_it_has_none() {
        let mut entry = Entry::default();
        entry.choose(one("Speed", ""));
        assert_eq!(entry.alias(), "");
        entry.call("v");
        entry.choose(one("Torque", ""));
        assert_eq!((entry.alias(), &*entry.listed().unwrap().name), ("v", "Torque"));
        entry.choose(one("Force", "f"));
        assert_eq!(entry.alias(), "f");
        // One that was written before there was a series is kept as well.
        let mut entry = Entry::default();
        entry.call("m");
        entry.choose(one("Torque", ""));
        assert_eq!(entry.alias(), "m");
    }

    #[test]
    fn a_list_with_an_empty_entry_is_not_one_of_series() {
        let mut all = vec![Entry::Of(one("Speed", "v")), Entry::Empty { alias: "v".into() }];
        let value = of_entries(&all);
        assert_eq!((entries(&value), list_of(&value)), (all.clone(), None));
        assert!(twice(&all, 0) && twice(&all, 1));
        all[1].choose(one("Torque", ""));
        all[1].call("");
        let value = of_entries(&all);
        assert_eq!(list_of(&value).map(|all| all.len()), Some(2));
        assert!(!twice(&all, 0) && !twice(&all, 1), "no alias is not the same alias");
    }
}
