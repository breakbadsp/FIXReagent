//! Compare occurrences inside one scope at a time. Positions always refer to the original input.
use crate::{Analysis, Entry, Field};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

#[derive(Default)]
pub struct CompareOptions {
    pub ignore: BTreeSet<u32>,
    pub keys: BTreeMap<u32, Vec<u32>>,
}
#[derive(Debug, Serialize, Eq, PartialEq)]
pub enum Change {
    Added,
    Removed,
    Changed,
    Reordered,
    Ambiguous,
    Inconclusive,
}
#[derive(Debug, Serialize)]
pub struct Location {
    pub path: Vec<Entry>,
    pub span: Range<usize>,
}
impl From<&Field<'_>> for Location {
    fn from(field: &Field<'_>) -> Self {
        Self {
            path: field.path.clone(),
            span: field.span.clone(),
        }
    }
}
#[derive(Debug, Serialize)]
pub struct Difference {
    pub tag: Option<u32>,
    pub kind: Change,
    pub left: Option<Location>,
    pub right: Option<Location>,
}

pub fn compare(
    left: &Analysis<'_>,
    right: &Analysis<'_>,
    options: &CompareOptions,
) -> Vec<Difference> {
    let mut differences = vec![];
    let uncertain = left.uncertain.is_some() || right.uncertain.is_some();
    if uncertain {
        differences.push(Difference {
            tag: None,
            kind: Change::Inconclusive,
            left: None,
            right: None,
        })
    }
    compare_scope(&left.fields, &right.fields, 0, options, &mut differences);
    for change in &mut differences {
        if (left.uncertain.is_some() && change.kind == Change::Added)
            || (right.uncertain.is_some() && change.kind == Change::Removed)
        {
            change.kind = Change::Inconclusive;
        }
    }
    differences
}

type Occurrence = (u32, usize);
struct Scope<'a> {
    fields: BTreeMap<Occurrence, &'a Field<'a>>,
    groups: BTreeMap<u32, Vec<&'a [Field<'a>]>>,
}

fn scope<'a>(mut fields: &'a [Field<'a>], depth: usize, options: &CompareOptions) -> Scope<'a> {
    let mut result = Scope {
        fields: BTreeMap::new(),
        groups: BTreeMap::new(),
    };
    let mut counts = BTreeMap::new();
    while let Some((field, rest)) = fields.split_first() {
        if let Some(entry) = field.path.get(depth) {
            let size = fields
                .iter()
                .take_while(|f| f.path.get(depth) == Some(entry))
                .count();
            result
                .groups
                .entry(entry.group)
                .or_default()
                .push(&fields[..size]);
            fields = &fields[size..];
        } else {
            if !options.ignore.contains(&field.tag) {
                let count = counts.entry(field.tag).or_insert(0);
                *count += 1;
                result.fields.insert((field.tag, *count), field);
            }
            fields = rest;
        }
    }
    result
}

fn compare_scope(
    left: &[Field<'_>],
    right: &[Field<'_>],
    depth: usize,
    options: &CompareOptions,
    out: &mut Vec<Difference>,
) {
    let left = scope(left, depth, options);
    let right = scope(right, depth, options);
    compare_fields(&left, &right, out);
    for &group in left
        .groups
        .keys()
        .chain(right.groups.keys())
        .collect::<BTreeSet<_>>()
    {
        let a = left
            .groups
            .get(&group)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let b = right
            .groups
            .get(&group)
            .map(Vec::as_slice)
            .unwrap_or_default();
        compare_entries(group, a, b, depth + 1, options, out);
    }
}

fn compare_fields(left: &Scope<'_>, right: &Scope<'_>, out: &mut Vec<Difference>) {
    let mut common = vec![];
    for key in left
        .fields
        .keys()
        .chain(right.fields.keys())
        .collect::<BTreeSet<_>>()
    {
        let a = left.fields.get(key).copied();
        let b = right.fields.get(key).copied();
        let kind = match (a, b) {
            (Some(a), Some(b)) => {
                common.push((a, b));
                if a.masked || b.masked {
                    Change::Inconclusive
                } else if a.value != b.value {
                    Change::Changed
                } else {
                    continue;
                }
            }
            (Some(_), None) => Change::Removed,
            _ => Change::Added,
        };
        out.push(Difference {
            tag: Some(key.0),
            kind,
            left: a.map(Location::from),
            right: b.map(Location::from),
        });
    }
    common.sort_by_key(|(a, _)| a.span.start);
    if let Some(pair) = common
        .windows(2)
        .find(|w| w[0].1.span.start > w[1].1.span.start)
    {
        let (a, b) = pair[1];
        out.push(Difference {
            tag: Some(a.tag),
            kind: Change::Reordered,
            left: Some(a.into()),
            right: Some(b.into()),
        });
    }
}

fn compare_entries(
    group: u32,
    left: &[&[Field<'_>]],
    right: &[&[Field<'_>]],
    depth: usize,
    options: &CompareOptions,
    out: &mut Vec<Difference>,
) {
    if let Some(keys) = options.keys.get(&group) {
        let mut report = |kind| {
            out.push(Difference {
                tag: Some(group),
                kind,
                left: left.first().map(|f| (&f[0]).into()),
                right: right.first().map(|f| (&f[0]).into()),
            })
        };
        if let (Some(left_keys), Some(right_keys)) =
            (keyed(left, depth, keys), keyed(right, depth, keys))
        {
            let mut indices: Vec<_> = left_keys
                .iter()
                .filter_map(|(k, &i)| Some((i, *right_keys.get(k)?)))
                .collect();
            indices.sort();
            if indices.windows(2).any(|w| w[0].1 > w[1].1) {
                report(Change::Reordered)
            }
            for k in left_keys
                .keys()
                .chain(right_keys.keys())
                .collect::<BTreeSet<_>>()
            {
                compare_scope(
                    left_keys.get(k).map_or(&[], |&i| left[i]),
                    right_keys.get(k).map_or(&[], |&i| right[i]),
                    depth,
                    options,
                    out,
                )
            }
            return;
        }
        report(Change::Ambiguous);
    }
    for i in 0..left.len().max(right.len()) {
        compare_scope(
            left.get(i).copied().unwrap_or_default(),
            right.get(i).copied().unwrap_or_default(),
            depth,
            options,
            out,
        );
    }
}

type Keys<'left> = BTreeMap<Vec<&'left [u8]>, usize>;
fn keyed<'left>(entries: &[&[Field<'left>]], depth: usize, tags: &[u32]) -> Option<Keys<'left>> {
    if tags.is_empty() {
        return None;
    }
    let mut result = BTreeMap::new();
    for (index, entry) in entries.iter().enumerate() {
        let mut key = vec![];
        for &tag in tags {
            let mut matches = entry
                .iter()
                .filter(|f| f.path.len() == depth && f.tag == tag);
            let field = matches.next()?;
            if field.masked || field.value.is_empty() || matches.next().is_some() {
                return None;
            }
            key.push(field.value);
        }
        if result.insert(key, index).is_some() {
            return None;
        }
    }
    Some(result)
}
