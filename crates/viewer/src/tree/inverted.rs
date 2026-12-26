//! The tree the other way round (Invert Tree, under Additional Options): at the top all that series
//! are called in any of the files, under that the groups they are in, the innermost first, and at the
//! bottom the files, each with the checkbox of the one series that the way there leads to. What two
//! files have under the same name in the same groups is together there, to be compared.
//!
//! Only what is seen of the tree changes. A series still has what was made of it under it, there is
//! only its file's name in its row; and what was made of a whole group or of a file is one more name
//! in that, which is at the top like the others. As there is no row of a file any more, a script is
//! added to one by any name that is in it, and to a group by any name in that.

use std::borrow::Cow;

use super::*;

/// What a row is called under which there are the series of several files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Called {
    /// As this series or result is, and all under it.
    Series(SeriesKey),
    /// As a group is that they are in.
    Group(FileId, GroupId),
}

/// Such a row where it is the one that is selected.
#[derive(Clone, Debug)]
pub struct Picked {
    pub node: u64,
    pub called: Called,
    /// How many groups there are on the way to it.
    pub depth: usize,
    /// The series under it.
    pub below: Vec<SeriesKey>,
}

/// A series or a result on its way up through the groups it is in.
struct Leaf<'a> {
    key: SeriesKey,
    ds: &'a Dataset,
    file: FileId,
    /// The next of them.
    group: Option<GroupId>,
}

/// Those that are called the same.
struct Same<'a> {
    name: Cow<'a, str>,
    made: bool,
    leaves: Vec<Leaf<'a>>,
}

/// What the list goes by.
pub(super) struct Inverting<'a> {
    pub state: &'a TreeState,
    pub results: &'a [Derived],
    /// Whether a text is searched for, and whether all that was found is shown at once.
    pub searching: bool,
    pub auto_open: bool,
    /// The rows, and the series under those of [`Row::Named`], which have a part of these each.
    pub rows: Vec<Row>,
    pub leaves: Vec<SeriesKey>,
}

/// What a row is known by for as long as there is one that is called that in the same place.
fn node_of(of: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    of.hash(&mut h);
    h.finish()
}

impl Inverting<'_> {
    /// List what was found in some files.
    pub fn list<'f>(&mut self, found: &'f [(Listing<'f>, Hits)]) {
        let flat = self.state.filters.flat;
        let mut names: Vec<Same<'f>> = Vec::new();
        let mut known: HashMap<(bool, Cow<'f, str>), usize> = HashMap::new();
        let mut add = |made: bool, name: Cow<'f, str>, leaf: Leaf<'f>| {
            let at = *known.entry((made, name.clone())).or_insert(names.len());
            if at == names.len() {
                names.push(Same { name, made, leaves: Vec::new() });
            }
            names[at].leaves.push(leaf);
        };
        // What was made of files and of groups comes first, as it does in a file and in a group.
        for (list, _) in found {
            let of_groups = list.ds.groups.iter().map(|g| MadeOf::Group(list.file, g.id));
            for of in std::iter::once(MadeOf::File(list.file)).chain(of_groups) {
                for (key, _) in list.made.get(&of).map(Vec::as_slice).unwrap_or_default() {
                    let Some(d) = self.results.iter().find(|d| d.id == key.file) else { continue };
                    let group = match of {
                        MadeOf::Group(_, group) if !flat => Some(group),
                        _ => None,
                    };
                    let leaf = Leaf { key: *key, ds: list.ds, file: list.file, group };
                    add(true, listed_as(d, &self.state.elsewhere).into(), leaf);
                }
            }
        }
        for (list, hits) in found {
            for hit in hits {
                let Some(s) = list.ds.series(hit.series) else { continue };
                let key = SeriesKey { file: list.file, series: hit.series };
                let group = s.group.filter(|_| !flat);
                let leaf = Leaf { key, ds: list.ds, file: list.file, group };
                add(false, s.name.as_str().into(), leaf);
            }
        }
        if self.state.filters.sort_by_name {
            names.sort_by_cached_key(|of| (!of.made, of.name.to_lowercase()));
        }

        // The names are what one looks through at first: they open by themselves where they are few,
        // and so does what was made of files and groups, which is to be seen once it is there. But who
        // opens one wants to get to its files, so that what is in it is open, unless that is more than
        // one sees.
        let all: usize = names.iter().map(|of| of.leaves.len()).sum();
        let few = names.len() <= AUTO_OPEN_GROUPS && all <= AUTO_OPEN_BELOW;
        let lists: HashMap<FileId, &Listing<'_>> =
            found.iter().map(|(list, _)| (list.file, list)).collect();
        for Same { name, made, leaves } in names {
            let inside = leaves.len() <= AUTO_OPEN_BELOW;
            let open = match self.searching {
                true => [self.auto_open; 2],
                false => [few || (made && inside), inside],
            };
            let called = Called::Series(leaves[0].key);
            self.named(&lists, called, node_of((made, name)), leaves, 0, open);
        }
    }

    /// The row of a name, or of a group on the way from there, and those under it if it is open:
    /// what is in no other group by its files, and then the groups. `open`, whether it is by itself,
    /// and whether these are.
    fn named(
        &mut self,
        lists: &HashMap<FileId, &Listing<'_>>,
        called: Called,
        node: u64,
        leaves: Vec<Leaf<'_>>,
        depth: usize,
        [open, inside]: [bool; 2],
    ) {
        let open = self.state.expanded.get(&Node::Named(node)).copied().unwrap_or(open);
        let from = self.leaves.len();
        let below = from..from + leaves.len();
        self.rows.push(Row::Named { called, node, depth, below, open });
        if !open {
            self.leaves.extend(leaves.iter().map(|leaf| leaf.key));
            return;
        }
        let mut groups: Vec<(&str, Called, Vec<Leaf<'_>>)> = Vec::new();
        let mut known: HashMap<&str, usize> = HashMap::new();
        for leaf in leaves {
            // No more than there are: a file that is wrong could have them in one another.
            let group = leaf.group.filter(|_| depth < leaf.ds.groups.len());
            let Some(group) = group.and_then(|group| leaf.ds.group(group)) else {
                self.leaves.push(leaf.key);
                self.leaf(lists[&leaf.file], leaf.key, depth + 1);
                continue;
            };
            let at = *known.entry(&group.name).or_insert(groups.len());
            if at == groups.len() {
                groups.push((&group.name, Called::Group(leaf.file, group.id), Vec::new()));
            }
            groups[at].2.push(Leaf { group: group.parent, ..leaf });
        }
        for (name, called, leaves) in groups {
            self.named(lists, called, node_of((node, name)), leaves, depth + 1, [inside; 2]);
        }
    }

    /// The row of a series that is called by its file, and those of what was made from it.
    fn leaf(&mut self, list: &Listing<'_>, key: SeriesKey, depth: usize) {
        // The search does not look at what files are called, but at the alias of the series, which is
        // in this row; its name is at the top.
        let alias = list.aliases.of(Named::Series(key));
        let hits = match alias.filter(|_| list.by_alias && !list.pattern.is_empty()) {
            Some(alias) => {
                let name = list.ds.series(key.series).filter(|_| key.file == list.file);
                let name = name.map_or("", |s| s.name.as_str());
                let all = Name::find(list.pattern, Some(alias), name, true).unwrap_or_default();
                let in_alias = all.into_iter().filter(|r| r.start < alias.len());
                in_alias.map(|r| r.start..r.end.min(alias.len())).collect()
            }
            None => Vec::new(),
        };
        self.rows.push(Row::Series { key, depth, hits, by_file: true });
        list.results(&mut self.rows, depth + 1, key.into());
    }
}

impl App {
    /// The row that is selected in the list: that of what the right panel shows, or one of the
    /// inverted tree, which stands for several.
    pub fn picked_row(&self) -> Option<RowOf> {
        let picked = || self.tree.picked.as_ref().map(|picked| RowOf::Named(picked.node));
        self.selection.of().map(RowOf::Source).or_else(picked)
    }

    /// What a series is called where its row is that of its file.
    pub(super) fn named_by_file(&self, key: SeriesKey) -> Name {
        let mut name = self.file_name(self.root(key.file));
        if let Some(alias) = self.aliases.of(Named::Series(key)) {
            name = Name::after(Some(alias), "").and(&name);
        }
        if self.tree.filters.flat {
            // Without the groups above it, it has to say itself which of the file's it is.
            for group in self.groups_of(key.into()) {
                name = name.with(crate::names::WITHIN).with(group);
            }
        }
        name
    }

    /// What such a row is called, and what kind of result, if it is one.
    pub fn called(&self, called: Called) -> (String, Option<ScriptKind>) {
        match called {
            Called::Series(key) => match self.result(key.file) {
                Some(d) => (listed_as(d, &self.tree.elsewhere), Some(d.kind)),
                None => (self.plain_name(key.into()), None),
            },
            Called::Group(file, group) => (self.plain_name(MadeOf::Group(file, group)), None),
        }
    }

    /// What a script that is added to such a row is run on: where it is a name, the files that have
    /// it, and below that the groups the series are in. Nothing for what a script made.
    pub(crate) fn sources_of<'a>(
        &'a self,
        below: &'a [SeriesKey],
        depth: usize,
    ) -> impl Iterator<Item = MadeOf> + 'a {
        let mut seen = HashSet::new();
        let series = below.iter().filter(|key| self.result(key.file).is_none());
        let of = move |key: &SeriesKey| match depth {
            0 => Some(MadeOf::File(key.file)),
            _ => Some(MadeOf::Group(key.file, self.info(*key)?.group?)),
        };
        let once = series.filter_map(of).filter(move |of| seen.insert(*of));
        once.filter(|of| self.can_process(*of))
    }
}

/// Such a row: a caret, what it is called, and how many there are under it, which are `below` among
/// the [`TreeState::leaves`].
#[allow(clippy::too_many_arguments)]
pub(super) fn named_row(
    ui: &mut Ui,
    app: &mut App,
    rect: Rect,
    (response, twice): (&egui::Response, bool),
    called: Called,
    node: u64,
    depth: usize,
    below: &Range<usize>,
    open: bool,
) {
    let t = carbon::of(ui);
    let is = RowOf::Named(node);
    let lit = response.hovered() || app.tree.lit == Some(is);
    row_background(ui, rect, app.picked_row() == Some(is), lit);
    let icon_rect = icon_rect(rect, depth);
    let mut x = icon_rect.left();
    if let Called::Group(file, group) = called {
        let kind = app.dataset(file).and_then(|ds| ds.group(group)).map(|g| g.kind);
        if let Some(icon) = kind.and_then(|kind| group_icon(kind)) {
            carbon::paint_icon(ui.painter(), icon_rect, icon, t.icon_secondary);
            x = after(icon_rect);
        }
    }
    let right = count_of(ui, rect, below.len());
    let (name, made) = app.called(called);
    let ink = made.map_or(t.text_primary, |kind| kind.colour(t));
    let font = carbon::sans(carbon::BODY);
    let room = (right - x - 8.0).max(10.0);
    // What the search finds of a name is made out here, for the few that are in sight.
    let pattern = match called {
        Called::Series(_) => app.tree.search.as_str(),
        Called::Group(..) => "",
    };
    let pattern = Pattern::new(pattern, app.tree.filters.case_sensitive);
    let hits = match pattern.is_empty() {
        true => Vec::new(),
        false => pattern.find(&name).unwrap_or_default(),
    };
    let (shown, hits) = Name::plain(name.as_str()).fitted_marked(ui.ctx(), &hits, &font, room);
    let mark = |found: &mut TextFormat| (found.color, found.background) = (ink, t.highlight);
    let job = shown.marked(&hits, TextFormat::simple(font, ink), mark);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let at = egui::pos2(x, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(at, galley, ink);
    let whole = shown.text() == name;
    app.tree.drawn.named.push((name.clone(), depth, rect));

    let caret = arrow(ui, arrow_rect(icon_rect, rect), open, ui.scope_id().with(("named", node)));
    if caret || twice {
        app.tree.toggle(Node::Named(node), open);
    } else if response.clicked() {
        app.act(Action::Select(Selection::None));
        let below = app.tree.leaves[below.clone()].to_vec();
        app.tree.picked = Some(Picked { node, called, depth, below });
    }
    if !caret {
        menu(app, response, node, depth, below);
    }
    if !whole {
        response.clone().hint(name);
    }
}

/// The menu a right click on such a row opens.
fn menu(app: &mut App, response: &egui::Response, node: u64, depth: usize, below: &Range<usize>) {
    let menu = carbon::context_menu(response);
    menu.id(egui::Id::unique(("named menu", node))).show(|ui| {
        let below = app.tree.leaves[below.clone()].to_vec();
        select_item(ui, app, below.iter().copied());
        let sources: Vec<MadeOf> = app.sources_of(&below, depth).collect();
        if !sources.is_empty() {
            let item = carbon::menu_item(ui, tr!("post-start"));
            app.tree.drawn.menu.push((tr!("post-start").to_owned(), item.rect));
            if item.hint(tr!("post-start.hint")).clicked() {
                app.act(Action::DeriveDialogFor(sources, None));
                ui.close();
            }
        }
    });
}
