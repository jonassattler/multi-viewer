//! Visible channel rows and tree nodes of the browser.

use std::collections::{HashMap, HashSet};

use super::{
    color_index, color_key, sort_records, tab_values, ChannelRecord, Dimension, Layout, ViewSpec,
};
use crate::files::{FileId, SeriesKey};
use crate::search::Pattern;

/// One visible row: a group header or a channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelRow {
    pub is_group: bool,
    pub key: Option<SeriesKey>,
    pub file: Option<FileId>,
    pub raw_name: String,
    pub unit: String,
    pub file_short_name: String,
    pub show_file: bool,
    pub depth: usize,
    pub color: Option<usize>,
    pub file_value: String,
    pub channel_value: String,
    pub unit_value: String,
    pub dimension: Option<Dimension>,
    /// Unique among groups: the path from the root, so two files can share a unit name.
    pub group_key: String,
}

#[derive(Clone, Debug)]
pub struct ChannelNode {
    pub row: ChannelRow,
    pub children: Vec<ChannelNode>,
}

pub fn collect_records(
    records: Vec<ChannelRecord>,
    spec: &ViewSpec,
    pattern: &Pattern,
    by_alias: bool,
    apply_tab: bool,
) -> Vec<ChannelRecord> {
    let mut kept: Vec<_> = records
        .into_iter()
        .filter(|record| {
            record.matches_query(pattern, spec.search, by_alias)
                && record.matches_filter(&spec.filter)
                && (!apply_tab || spec.accepts_tab(record))
        })
        .collect();
    sort_records(&mut kept, &spec.sort_by, spec.sort_desc);
    kept
}

pub fn visible_tabs(records: &[ChannelRecord], spec: &ViewSpec) -> Vec<String> {
    let Some(dimension) = spec.tab_dimension else {
        return Vec::new();
    };
    tab_values(records, dimension)
}

pub fn visible_tree(records: &[ChannelRecord], spec: &ViewSpec) -> Vec<ChannelNode> {
    visible_tree_in(records, spec, file_count(records))
}

pub fn visible_tree_in(
    records: &[ChannelRecord],
    spec: &ViewSpec,
    files: usize,
) -> Vec<ChannelNode> {
    let group_by = spec.tree_group_by();
    if group_by.is_empty() {
        return records
            .iter()
            .map(|record| ChannelNode {
                row: channel_row(spec, record, files, 0),
                children: Vec::new(),
            })
            .collect();
    }
    group_records(spec, records, files, &group_by, 0, "")
}

pub fn flatten_nodes(
    nodes: &[ChannelNode],
    layout: Layout,
    open: &HashSet<String>,
) -> Vec<ChannelRow> {
    let mut rows = Vec::new();
    flatten_into(nodes, layout, open, &mut rows);
    rows
}

fn flatten_into(
    nodes: &[ChannelNode],
    layout: Layout,
    open: &HashSet<String>,
    rows: &mut Vec<ChannelRow>,
) {
    for node in nodes {
        rows.push(node.row.clone());
        let opened = layout == Layout::List || open.contains(&group_id(&node.row));
        if opened {
            flatten_into(&node.children, layout, open, rows);
        }
    }
}

/// What a group is known by, for opening and closing it.
pub fn group_id(row: &ChannelRow) -> String {
    if row.group_key.is_empty() {
        format!("{}:{}:{}", row.depth, row.dimension.map(|d| d.key()).unwrap_or(""), row.raw_name)
    } else {
        row.group_key.clone()
    }
}

/// What the node of a file at the top of the tree is known by.
pub fn file_root_id(file: FileId) -> String {
    group_key("", 0, Dimension::File, &file_value(file))
}

/// A file is known by its id: two of them can have the same name.
fn file_value(file: FileId) -> String {
    format!("#{file}")
}

fn group_key(path: &str, depth: usize, dimension: Dimension, name: &str) -> String {
    let local = format!("{depth}:{}:{}", dimension.key(), escape_key(name));
    if path.is_empty() {
        local
    } else {
        format!("{path}/{local}")
    }
}

/// `/` in a unit or a file name is part of the name, not a path.
fn escape_key(name: &str) -> String {
    name.replace('%', "%25").replace('/', "%2F")
}

pub fn visible_keys(nodes: &[ChannelNode]) -> Vec<SeriesKey> {
    let mut keys = Vec::new();
    collect_keys(nodes, &mut keys);
    keys
}

fn collect_keys(nodes: &[ChannelNode], keys: &mut Vec<SeriesKey>) {
    for node in nodes {
        if let Some(key) = node.row.key {
            keys.push(key);
        }
        collect_keys(&node.children, keys);
    }
}

fn group_records(
    spec: &ViewSpec,
    records: &[ChannelRecord],
    files: usize,
    dims: &[Dimension],
    depth: usize,
    path: &str,
) -> Vec<ChannelNode> {
    let Some((dimension, rest)) = dims.split_first() else {
        return records
            .iter()
            .map(|record| ChannelNode {
                row: channel_row(spec, record, files, depth),
                children: Vec::new(),
            })
            .collect();
    };
    // Under a group, Channel as the last dimension is the leaf, not another channel node.
    if *dimension == Dimension::Channel && rest.is_empty() && depth > 0 {
        return records
            .iter()
            .map(|record| ChannelNode {
                row: channel_row(spec, record, files, depth),
                children: Vec::new(),
            })
            .collect();
    }
    let mut order = Vec::new();
    let mut buckets: HashMap<(String, Option<FileId>), Vec<ChannelRecord>> = HashMap::new();
    for record in records {
        let file = (*dimension == Dimension::File).then_some(record.key.file);
        let key = (record.value(*dimension).to_owned(), file);
        if !buckets.contains_key(&key) {
            order.push(key.clone());
        }
        buckets.entry(key).or_default().push(record.clone());
    }
    if spec.sort_by.is_empty() && *dimension != Dimension::File {
        order.sort_by(|(left, _), (right, _)| {
            left.to_lowercase().cmp(&right.to_lowercase()).then(left.cmp(right))
        });
    }
    order
        .into_iter()
        .filter_map(|bucket| {
            let group = buckets.remove(&bucket)?;
            let (key, file) = bucket;
            let known_by = file.map_or_else(|| key.clone(), file_value);
            let id = group_key(path, depth, *dimension, &known_by);
            let children = if *dimension == Dimension::Channel && rest == [Dimension::File] {
                file_leaves(spec, &group, depth + 1)
            } else {
                group_records(spec, &group, files, rest, depth + 1, &id)
            };
            Some(ChannelNode {
                row: group_row(spec, *dimension, &key, &group, depth, id),
                children,
            })
        })
        .collect()
}

/// Under a channel group, File is the leaf: one series of that channel, named by its file.
fn file_leaves(spec: &ViewSpec, records: &[ChannelRecord], depth: usize) -> Vec<ChannelNode> {
    records
        .iter()
        .map(|record| ChannelNode { row: file_leaf(spec, record, depth), children: Vec::new() })
        .collect()
}

fn file_leaf(spec: &ViewSpec, record: &ChannelRecord, depth: usize) -> ChannelRow {
    ChannelRow {
        is_group: false,
        key: Some(record.key),
        file: Some(record.key.file),
        raw_name: record.file_name.clone(),
        unit: record.unit.clone(),
        file_short_name: record.file_name.clone(),
        show_file: false,
        depth,
        color: color_of(spec, record),
        file_value: record.file_name.clone(),
        channel_value: record.raw_name.clone(),
        unit_value: record.unit.clone(),
        dimension: Some(Dimension::File),
        group_key: String::new(),
    }
}

fn channel_row(spec: &ViewSpec, record: &ChannelRecord, files: usize, depth: usize) -> ChannelRow {
    let file_in_structure = spec.tree_group_by().contains(&Dimension::File)
        || spec.tab_dimension == Some(Dimension::File);
    ChannelRow {
        is_group: false,
        key: Some(record.key),
        file: Some(record.key.file),
        raw_name: record.raw_name.clone(),
        unit: record.unit.clone(),
        file_short_name: record.file_name.clone(),
        show_file: files > 1 && !file_in_structure,
        depth,
        color: color_of(spec, record),
        file_value: record.file_name.clone(),
        channel_value: record.raw_name.clone(),
        unit_value: record.unit.clone(),
        dimension: None,
        group_key: String::new(),
    }
}

fn group_row(
    spec: &ViewSpec,
    dimension: Dimension,
    key: &str,
    group: &[ChannelRecord],
    depth: usize,
    group_key: String,
) -> ChannelRow {
    let file = if dimension == Dimension::File {
        group.first().map(|record| record.key.file)
    } else {
        None
    };
    ChannelRow {
        is_group: true,
        key: None,
        file,
        raw_name: key.to_owned(),
        unit: String::new(),
        file_short_name: if dimension == Dimension::File { key.to_owned() } else { String::new() },
        show_file: false,
        depth,
        color: group_color(spec, dimension, key),
        file_value: if dimension == Dimension::File { key.to_owned() } else { String::new() },
        channel_value: if dimension == Dimension::Channel { key.to_owned() } else { String::new() },
        unit_value: if dimension == Dimension::Unit { key.to_owned() } else { String::new() },
        dimension: Some(dimension),
        group_key,
    }
}

fn color_of(spec: &ViewSpec, record: &ChannelRecord) -> Option<usize> {
    if spec.color_by.is_empty() {
        None
    } else {
        Some(color_index(&color_key(record, &spec.color_by)))
    }
}

fn group_color(spec: &ViewSpec, dimension: Dimension, key: &str) -> Option<usize> {
    spec.color_by.contains(&dimension).then(|| color_index(key))
}

fn file_count(records: &[ChannelRecord]) -> usize {
    records.iter().map(|record| record.key.file).collect::<HashSet<_>>().len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channels::{SearchScope, ViewSpec};
    use tsmodel::SeriesId;

    fn rec(file: FileId, series: u32, file_name: &str, name: &str, unit: &str) -> ChannelRecord {
        ChannelRecord {
            key: SeriesKey { file, series: SeriesId(series) },
            file_order: file as usize,
            channel_order: series as usize,
            file_name: file_name.to_owned(),
            file_alias: None,
            raw_name: name.to_owned(),
            alias: None,
            comment: None,
            unit: ChannelRecord::unit_label(unit, "(no unit)"),
            unit_ucum: None,
        }
    }

    fn two_files() -> Vec<ChannelRecord> {
        vec![
            rec(1, 0, "lauf_a.rsp", "FX", "N"),
            rec(1, 1, "lauf_a.rsp", "FY", "N"),
            rec(2, 0, "lauf_b.mf4", "FX", "kN"),
            rec(2, 1, "lauf_b.mf4", "MZ", "Nm"),
        ]
    }

    fn shown(spec: &ViewSpec, query: &str) -> Vec<ChannelRow> {
        let pattern = Pattern::new(query, false);
        let records = collect_records(two_files(), spec, &pattern, false, true);
        let tree = visible_tree(&records, spec);
        let open: HashSet<String> = tree.iter().map(|n| group_id(&n.row)).collect();
        flatten_nodes(&tree, spec.layout, &open)
    }

    #[test]
    fn default_search_matches_channel_only() {
        let mut spec = ViewSpec { layout: Layout::List, ..ViewSpec::default() };
        let rows = shown(&spec, "lauf_a");
        assert!(rows.is_empty());
        spec.search = SearchScope::only(Dimension::File);
        let rows = shown(&spec, "lauf_a");
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|row| row.file == Some(1)));
    }

    #[test]
    fn search_filters_by_wildcard_name() {
        let spec = ViewSpec { layout: Layout::List, ..ViewSpec::default() };
        let rows = shown(&spec, "f?");
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|row| row.raw_name.starts_with('F')));
    }

    #[test]
    fn ungrouped_shows_file_when_several_files_are_open() {
        let spec = ViewSpec { layout: Layout::List, ..ViewSpec::default() };
        let rows = shown(&spec, "");
        assert!(rows.iter().all(|row| row.show_file));
        let one = ViewSpec { layout: Layout::List, ..ViewSpec::default() };
        let pattern = Pattern::new("", false);
        let records: Vec<_> =
            two_files().into_iter().filter(|record| record.key.file == 1).collect();
        let kept = collect_records(records, &one, &pattern, false, true);
        let tree = visible_tree(&kept, &one);
        assert!(tree.iter().all(|node| !node.row.show_file));
        let still_two = visible_tree_in(&kept, &one, 2);
        assert!(still_two.iter().all(|node| node.row.show_file));
    }

    #[test]
    fn group_by_channel_then_file_makes_file_leaves() {
        let mut spec = ViewSpec { layout: Layout::List, ..ViewSpec::default() };
        spec.group_by = vec![Dimension::Channel, Dimension::File];
        let rows = shown(&spec, "fx");
        let headers: Vec<_> = rows
            .iter()
            .filter(|row| row.is_group)
            .map(|row| (row.depth, row.dimension, row.raw_name.as_str()))
            .collect();
        assert_eq!(headers, vec![(0, Some(Dimension::Channel), "FX")]);
        let leaves: Vec<_> = rows.iter().filter(|row| !row.is_group).collect();
        assert_eq!(leaves.len(), 2);
        assert!(leaves.iter().all(|row| {
            row.depth == 1
                && row.dimension == Some(Dimension::File)
                && row.key.is_some()
                && !row.show_file
        }));
        let names: Vec<_> = leaves.iter().map(|row| row.raw_name.as_str()).collect();
        assert_eq!(names, vec!["lauf_a.rsp", "lauf_b.mf4"]);
    }

    #[test]
    fn group_by_file_inserts_header_rows() {
        let mut spec = ViewSpec { layout: Layout::List, ..ViewSpec::default() };
        spec.group_by = vec![Dimension::File];
        let rows = shown(&spec, "fx");
        assert_eq!(rows.len(), 4);
        assert!(rows[0].is_group);
        assert_eq!(rows[0].raw_name, "lauf_a.rsp");
        assert_eq!(rows[1].raw_name, "FX");
        assert!(!rows[1].show_file);
    }

    #[test]
    fn same_unit_under_two_files_keeps_distinct_group_keys() {
        let mut spec = ViewSpec { layout: Layout::Tree, ..ViewSpec::default() };
        spec.group_by = vec![Dimension::File, Dimension::Unit];
        let records = vec![rec(1, 0, "lauf_a.rsp", "FX", "N"), rec(2, 0, "lauf_b.mf4", "FY", "N")];
        let tree = visible_tree(&records, &spec);
        let keys: Vec<_> = tree
            .iter()
            .flat_map(|file| file.children.iter().map(|unit| group_id(&unit.row)))
            .collect();
        assert_eq!(keys.len(), 2);
        assert_ne!(keys[0], keys[1]);
    }

    #[test]
    fn group_by_file_then_unit_nests_units_under_files() {
        let mut spec = ViewSpec { layout: Layout::List, ..ViewSpec::default() };
        spec.group_by = vec![Dimension::File, Dimension::Unit];
        let rows = shown(&spec, "");
        let headers: Vec<_> = rows
            .iter()
            .filter(|row| row.is_group)
            .map(|row| (row.depth, row.raw_name.as_str()))
            .collect();
        assert_eq!(
            headers,
            vec![(0, "lauf_a.rsp"), (1, "N"), (0, "lauf_b.mf4"), (1, "kN"), (1, "Nm"),]
        );
        let fx_a = rows.iter().position(|row| row.raw_name == "FX" && row.file == Some(1)).unwrap();
        assert_eq!(rows[fx_a - 1].raw_name, "N");
    }

    #[test]
    fn context_filter_keeps_one_unit() {
        let mut spec = ViewSpec { layout: Layout::List, ..ViewSpec::default() };
        spec.filter.allow_only(Dimension::Unit, "N".to_owned());
        let rows = shown(&spec, "");
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|row| row.unit == "N"));
    }

    #[test]
    fn hide_filter_drops_one_channel_name() {
        let mut spec = ViewSpec { layout: Layout::List, ..ViewSpec::default() };
        spec.filter.hide(Dimension::Channel, "FX".to_owned());
        let rows = shown(&spec, "");
        assert!(rows.iter().all(|row| row.raw_name != "FX"));
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn sort_alphabetically_by_channel() {
        let mut spec = ViewSpec { layout: Layout::List, ..ViewSpec::default() };
        spec.sort_by = vec![Dimension::Channel];
        let rows = shown(&spec, "");
        let names: Vec<_> = rows.iter().map(|row| row.raw_name.as_str()).collect();
        assert_eq!(names, vec!["FX", "FX", "FY", "MZ"]);
        spec.sort_desc = true;
        let rows = shown(&spec, "");
        let names: Vec<_> = rows.iter().map(|row| row.raw_name.as_str()).collect();
        assert_eq!(names, vec!["MZ", "FY", "FX", "FX"]);
    }

    #[test]
    fn tabs_split_by_unit() {
        let mut spec = ViewSpec { layout: Layout::List, ..ViewSpec::default() };
        spec.tab_dimension = Some(Dimension::Unit);
        let pattern = Pattern::new("", false);
        let records = collect_records(two_files(), &spec, &pattern, false, false);
        let tabs = visible_tabs(&records, &spec);
        assert_eq!(tabs, vec!["kN", "N", "Nm"]);
        spec.tab_selection = vec!["N".to_owned()];
        let rows = shown(&spec, "");
        assert_eq!(rows.len(), 2);
        spec.tab_selection = vec!["N".to_owned(), "Nm".to_owned()];
        let rows = shown(&spec, "");
        assert_eq!(rows.len(), 3);
    }

    #[test]
    fn unit_with_slash_stays_one_group() {
        let mut spec = ViewSpec { layout: Layout::List, ..ViewSpec::default() };
        spec.group_by = vec![Dimension::Unit];
        let records =
            vec![rec(1, 0, "lauf_a.rsp", "n", "1/min"), rec(1, 1, "lauf_a.rsp", "a", "m/s²")];
        let pattern = Pattern::new("", false);
        let kept = collect_records(records, &spec, &pattern, false, true);
        let tree = visible_tree(&kept, &spec);
        let names: Vec<_> = tree.iter().map(|node| node.row.raw_name.as_str()).collect();
        assert_eq!(names, vec!["1/min", "m/s²"]);
        assert!(tree.iter().all(|node| node.row.is_group && node.children.len() == 1));
        assert_ne!(group_id(&tree[0].row), group_id(&tree[1].row));
        assert!(group_id(&tree[0].row).contains("%2F"));
        assert!(!group_id(&tree[0].row).contains("1/min"));
    }

    #[test]
    fn group_by_unit_then_channel_makes_channel_leaves() {
        let mut spec = ViewSpec { layout: Layout::List, ..ViewSpec::default() };
        spec.group_by = vec![Dimension::Unit, Dimension::Channel];
        let records =
            vec![rec(1, 0, "lauf_a.rsp", "__CFPW", "%"), rec(2, 0, "lauf_b.mf4", "__CFPW", "%")];
        let pattern = Pattern::new("", false);
        let kept = collect_records(records, &spec, &pattern, false, true);
        let tree = visible_tree_in(&kept, &spec, 2);
        assert_eq!(tree.len(), 1);
        assert_eq!(tree[0].row.raw_name, "%");
        assert!(tree[0].row.is_group);
        assert_eq!(tree[0].children.len(), 2);
        assert!(tree[0].children.iter().all(|node| {
            !node.row.is_group
                && node.row.raw_name == "__CFPW"
                && node.row.key.is_some()
                && node.row.show_file
                && node.children.is_empty()
        }));
        let open: HashSet<String> = tree.iter().map(|n| group_id(&n.row)).collect();
        let rows = flatten_nodes(&tree, spec.layout, &open);
        assert_eq!(rows.iter().filter(|row| row.is_group).count(), 1);
        assert!(rows.iter().skip(1).all(|row| !row.is_group && row.raw_name == "__CFPW"));
    }

    #[test]
    fn tree_groups_by_file() {
        let spec = ViewSpec::default();
        let pattern = Pattern::new("", false);
        let records = collect_records(two_files(), &spec, &pattern, false, true);
        let tree = visible_tree(&records, &spec);
        assert_eq!(tree.len(), 2);
        assert_eq!(tree[0].row.raw_name, "lauf_a.rsp");
        assert_eq!(tree[0].children.len(), 2);
    }

    #[test]
    fn color_follows_file_dimension() {
        let mut spec = ViewSpec { layout: Layout::List, ..ViewSpec::default() };
        spec.color_by = vec![Dimension::File];
        let rows = shown(&spec, "");
        let first = rows.iter().find(|row| row.file == Some(1)).unwrap();
        let second = rows.iter().find(|row| row.file == Some(2)).unwrap();
        assert!(first.color.is_some());
        assert_ne!(first.color, second.color);
    }
}
