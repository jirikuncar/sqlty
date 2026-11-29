//! Random schemas and queries through the editor requests: semantic highlighting,
//! completion, hover, go to definition and signature help. The generator records where it
//! wrote each name and what defines it, so the properties check answers against that, at
//! every offset of the query, of a typed prefix of it, and of the query written in a
//! Python string with escapes, line continuations and implicit concatenation.

use std::collections::BTreeMap;
use std::ops::Range;

use proptest::prelude::*;
use sqlty_python::locate::{self, Queries};
use sqlty_python::rewriter::ImportStyle;
use sqlty_sql::analyzer::{self, CandidateKind, Definition, SqlDialect};
use sqlty_sql::highlight::{highlight, Highlight};
use sqlty_sql::signatures;

use crate::draw::{check, Draw};
use crate::engine;

const MARKER: &str = "--sql\n";

/// Names as a schema may spell them: plain, reserved, mixed case, spaced or not ASCII.
const TABLES: [&str; 8] = [
    "users",
    "orders",
    "t0",
    "\"Order\"",
    "\"line items\"",
    "\"Kunde\"",
    "status",
    "čísla",
];
const COLUMNS: [&str; 10] = [
    "name",
    "total",
    "created_at",
    "status",
    "type",
    "\"Total\"",
    "\"e-mail\"",
    "\"user\"",
    "kód",
    "value",
];
const TYPES: [&str; 9] = [
    "mood",
    "INTEGER",
    "TEXT",
    "BOOLEAN",
    "NUMERIC(10, 2)",
    "TIMESTAMPTZ",
    "JSONB",
    "DATE",
    "TEXT[]",
];
/// Built-in functions and how many arguments a call passes.
#[rustfmt::skip]
const FUNCTIONS: [(&str, usize); 10] = [
    ("lower", 1), ("upper", 1), ("length", 1), ("coalesce", 2), ("concat", 3), ("left", 2),
    ("round", 2), ("greatest", 3), ("abs", 1), ("md5", 1),
];
/// String literals: quotes, escapes, and comment and placeholder lookalikes.
const STRINGS: [&str; 7] = [
    "'a'",
    "'it''s'",
    "'-- no'",
    "'/* no, ( */'",
    "E'\\n'",
    "'$1 ?'",
    "'žluť'",
];
const GAPS: [&str; 6] = [" ", " ", " ", "\n  ", " /* x, (y */ ", " -- z,\n"];

/// What a name of the query is, and what defines it.
#[derive(Clone, Debug)]
enum Role {
    /// A schema table; the bytes of its name in the schema.
    Table(Range<usize>),
    /// An alias where the query declares it.
    Declared,
    /// An alias read by name; the bytes of its declaration.
    Alias(Range<usize>),
    /// A schema column; the bytes of its name in the schema.
    Column(Range<usize>),
    /// A column of a derived table, CTE or table function: the bytes of the select item,
    /// its alias, the alias list entry or the schema column that gives it, any of which
    /// definition may go to.
    Derived(Vec<Range<usize>>),
    /// The schema qualifying a table.
    Schema,
    /// A table function.
    Function,
}

impl Role {
    /// Moves the query bytes at or after `from` by `by`.
    fn shift(&mut self, from: usize, by: usize) {
        match self {
            Role::Alias(at) => *at = shifted(at, from, by),
            Role::Derived(at) => at.iter_mut().for_each(|at| *at = shifted(at, from, by)),
            _ => {}
        }
    }
}

fn shifted(range: &Range<usize>, from: usize, by: usize) -> Range<usize> {
    match range.start >= from {
        true => range.start + by..range.end + by,
        false => range.clone(),
    }
}

#[derive(Clone, Debug)]
struct Name {
    range: Range<usize>,
    role: Role,
    /// Whether completion offers it while it is typed: after `FROM`, `JOIN` or `alias.`.
    completes: bool,
}

#[derive(Clone, Debug)]
struct Call {
    name: Range<usize>,
    arguments: Vec<Range<usize>>,
}

#[derive(Clone, Debug, Default)]
struct Case {
    schema: String,
    /// `MARKER` and the query.
    text: String,
    names: Vec<Name>,
    calls: Vec<Call>,
    /// Strings and comments: a cursor inside one is in no name or call.
    opaque: Vec<Range<usize>>,
    /// Enum values compared with a column of the enum.
    members: Vec<Range<usize>>,
    /// `ORDER BY` aliases and positions, and the bytes definition may go to for each.
    orders: Vec<(Range<usize>, Vec<Definition>)>,
}

/// A schema table: its name, its schema's, and its columns with the bytes of each name.
struct Table {
    name: &'static str,
    at: Range<usize>,
    schema: Option<&'static str>,
    columns: Vec<(&'static str, Range<usize>, &'static str)>,
}

/// The values of the enum type `mood` the schema creates.
const MOODS: [&str; 3] = ["'sad'", "'ok'", "'very happy'"];

fn push(out: &mut String, text: &str) -> Range<usize> {
    out.push_str(text);
    out.len() - text.len()..out.len()
}

fn schema(d: &mut Draw<'_>, out: &mut String) -> Vec<Table> {
    out.push_str(&format!(
        "CREATE TYPE mood AS ENUM ({});\nCREATE SCHEMA app;\n",
        MOODS.join(", ")
    ));
    d.subset(&TABLES, 1, 3)
        .into_iter()
        .map(|name| {
            out.push_str("CREATE TABLE ");
            let schema = d.bool().then_some("app");
            if let Some(schema) = schema {
                out.push_str(schema);
                out.push('.');
            }
            let at = push(out, name);
            out.push_str(" (id INTEGER PRIMARY KEY");
            let columns = d
                .subset(&COLUMNS, 1, 4)
                .into_iter()
                .map(|column| {
                    out.push_str(", ");
                    let at = push(out, column);
                    let kind = d.pick(&TYPES);
                    out.push(' ');
                    out.push_str(kind);
                    (column, at, kind)
                })
                .collect();
            out.push_str(");\n");
            if d.int(0, 3) == 0 {
                let qualified = schema.map_or(name.to_string(), |s| format!("{s}.{name}"));
                out.push_str(&format!("COMMENT ON TABLE {qualified} IS 'rows of it';\n"));
            }
            Table {
                name,
                at,
                schema,
                columns,
            }
        })
        .collect()
}

/// A relation of `FROM` as the rest of the query reads it.
#[derive(Clone)]
struct Source {
    name: String,
    qualifier: Range<usize>,
    /// What the qualifier is when read: its alias, or the table it names.
    role: Role,
    /// Each column's name, what gives it, and its schema type.
    columns: Vec<(String, Role, Option<&'static str>)>,
}

impl Source {
    fn shift(&mut self, from: usize, by: usize) {
        self.qualifier = shifted(&self.qualifier, from, by);
        self.role.shift(from, by);
        self.columns
            .iter_mut()
            .for_each(|(_, role, _)| role.shift(from, by));
    }
}

/// A select item: its bytes, its alias, and the schema column it is when it is one.
#[derive(Clone)]
struct Item {
    range: Range<usize>,
    alias: Option<Range<usize>>,
    column: Vec<Definition>,
}

struct Query<'d, 'a> {
    d: &'d mut Draw<'a>,
    case: Case,
}

impl Query<'_, '_> {
    fn push(&mut self, text: &str) -> Range<usize> {
        push(&mut self.case.text, text)
    }

    fn name(&mut self, text: &str, role: Role, completes: bool) -> Range<usize> {
        let range = self.push(text);
        self.case.names.push(Name {
            range: range.clone(),
            role,
            completes,
        });
        range
    }

    fn opaque(&mut self, text: &str) {
        let range = self.push(text);
        self.case.opaque.push(range);
    }

    fn gap(&mut self) {
        let gap = self.d.pick(&GAPS);
        match gap.trim() {
            "" => {
                self.push(gap);
            }
            comment => {
                let start = self.case.text.len() + gap.find(comment).unwrap_or(0);
                self.push(gap);
                let end = start + comment.len() + usize::from(gap.ends_with('\n'));
                self.case.opaque.push(start..end);
            }
        }
    }

    /// `SELECT ... FROM ...`. The `FROM` is written first, so the select list knows the
    /// relations, then moved after it.
    fn select(&mut self, from: &From<'_>, depth: usize, count: usize) -> Vec<Item> {
        self.push("SELECT ");
        let (from_at, names_at, calls_at, opaque_at, members_at) = (
            self.case.text.len(),
            self.case.names.len(),
            self.case.calls.len(),
            self.case.opaque.len(),
            self.case.members.len(),
        );
        self.push("FROM ");
        let mut sources: Vec<Source> = Vec::new();
        for i in 0..self.d.int(1, 2) {
            if i > 0 {
                let join = self.d.pick(&[" JOIN ", " LEFT JOIN "]);
                self.push(join);
            }
            sources.push(self.relation(from, depth, i));
            if i > 0 {
                self.push(" ON ");
                for (j, source) in [i, 0].into_iter().enumerate() {
                    let Source {
                        name,
                        role,
                        columns,
                        ..
                    } = sources[source].clone();
                    self.name(&name, role, false);
                    self.push(".");
                    let (column, role, _) = columns[0].clone();
                    self.name(&column, role, true);
                    if j == 0 {
                        self.push(" = ");
                    }
                }
            }
        }
        let tail = self.case.text.split_off(from_at);
        let mut from_names = self.case.names.split_off(names_at);
        let mut from_calls = self.case.calls.split_off(calls_at);
        let mut from_opaque = self.case.opaque.split_off(opaque_at);
        let mut from_members = self.case.members.split_off(members_at);
        let mut items = Vec::new();
        for i in 0..count {
            if i > 0 {
                self.push(",");
                self.gap();
            }
            let start = self.case.text.len();
            let column = self.item(&sources, 2);
            let alias = (depth > 0 || self.d.bool()).then(|| {
                self.push(" AS ");
                self.push(&format!("x{i}"))
            });
            items.push(Item {
                range: start..self.case.text.len(),
                alias,
                column,
            });
        }
        self.push(" ");
        let by = self.case.text.len() - from_at;
        for name in &mut self.case.names[names_at..] {
            name.role.shift(from_at, by);
        }
        for name in &mut from_names {
            name.range = shifted(&name.range, from_at, by);
            name.role.shift(from_at, by);
        }
        for call in &mut from_calls {
            call.name = shifted(&call.name, from_at, by);
            call.arguments
                .iter_mut()
                .for_each(|a| *a = shifted(a, from_at, by));
        }
        from_opaque
            .iter_mut()
            .chain(&mut from_members)
            .for_each(|r| *r = shifted(r, from_at, by));
        sources
            .iter_mut()
            .for_each(|source| source.shift(from_at, by));
        for item in &mut items {
            for found in &mut item.column {
                if let Definition::Query(at) = found {
                    *at = shifted(at, from_at, by);
                }
            }
        }
        self.case.text.push_str(&tail);
        self.case.names.extend(from_names);
        self.case.calls.extend(from_calls);
        self.case.opaque.extend(from_opaque);
        self.case.members.extend(from_members);
        if self.d.bool() {
            self.push(" WHERE ");
            let source = sources[self.d.int(0, sources.len() - 1)].clone();
            let moods: Vec<_> = source
                .columns
                .iter()
                .filter(|(_, _, kind)| *kind == Some("mood"))
                .cloned()
                .collect();
            match moods.first() {
                Some((column, role, _)) if self.d.bool() => {
                    self.name(&source.name, source.role.clone(), false);
                    self.push(".");
                    self.name(column, role.clone(), true);
                    self.push(" = ");
                    let mood = self.d.pick(&MOODS);
                    let at = self.push(mood);
                    self.case.opaque.push(at.clone());
                    self.case.members.push(at);
                }
                _ => {
                    self.column(&sources);
                    self.push(" IS NOT NULL");
                }
            }
        }
        if depth == 0 && self.d.bool() {
            self.push(" ORDER BY ");
            let i = self.d.int(0, items.len() - 1);
            let item = items[i].clone();
            let mut gives = vec![Definition::Query(item.range.clone())];
            gives.extend(item.alias.clone().map(Definition::Query));
            gives.extend(item.column.clone());
            let named = |item: &Item| {
                let text = &self.case.text[item.alias.clone().unwrap_or(item.range.clone())];
                text.rsplit('.').next().unwrap_or(text).to_lowercase()
            };
            let unique = items
                .iter()
                .filter(|other| named(other) == named(&item))
                .count()
                == 1;
            match (&item.alias, unique && self.d.bool()) {
                (Some(alias), true) => {
                    let alias = self.case.text[alias.clone()].to_string();
                    let at = self.push(&alias);
                    self.case.orders.push((at, gives));
                }
                _ => {
                    let at = self.push(&(i + 1).to_string());
                    self.case.orders.push((at, gives));
                }
            }
        }
        items
    }

    /// `WITH c0 [(y0, ...)] AS (SELECT ...), ...`: the CTEs `FROM` may read.
    fn ctes(&mut self, tables: &[Table]) -> Vec<Cte> {
        if self.d.int(0, 2) != 0 {
            return Vec::new();
        }
        self.push("WITH ");
        let mut ctes = Vec::new();
        for i in 0..self.d.int(1, 2) {
            if i > 0 {
                self.push(", ");
            }
            let name = format!("c{i}");
            let at = self.push(&name);
            let count = self.d.int(1, 3);
            let listed: Option<Vec<Range<usize>>> = self.d.bool().then(|| {
                self.push(" (");
                let list = (0..count)
                    .map(|j| {
                        if j > 0 {
                            self.push(", ");
                        }
                        self.push(&format!("y{j}"))
                    })
                    .collect();
                self.push(")");
                list
            });
            self.push(" AS (");
            let from = From {
                tables,
                ctes: &ctes,
            };
            let items = self.select(&from, 1, count);
            self.push(")");
            let columns = items
                .into_iter()
                .enumerate()
                .map(|(j, item)| {
                    let mut gives = vec![item.range];
                    gives.extend(item.alias);
                    match &listed {
                        Some(list) => {
                            gives.push(list[j].clone());
                            (format!("y{j}"), Role::Derived(gives), None)
                        }
                        None => (format!("x{j}"), Role::Derived(gives), None),
                    }
                })
                .collect();
            ctes.push(Cte { name, at, columns });
        }
        self.push(" ");
        ctes
    }

    fn relation(&mut self, from: &From<'_>, depth: usize, i: usize) -> Source {
        let alias = format!("a{depth}{i}");
        let declared = |query: &mut Self, alias: String| {
            let as_ = query.d.pick(&[" ", " AS "]);
            query.push(as_);
            let qualifier = query.name(&alias, Role::Declared, false);
            (alias, qualifier)
        };
        match self.d.int(0, 7) {
            0 if depth == 0 => {
                self.push("(");
                let count = self.d.int(1, 4);
                let items = self.select(from, depth + 1, count);
                self.push(") AS ");
                let qualifier = self.name(&alias, Role::Declared, false);
                let columns = self.alias_list(items);
                return Source {
                    name: alias,
                    role: Role::Alias(qualifier.clone()),
                    qualifier,
                    columns,
                };
            }
            1 => {
                let name = self.push("generate_series");
                self.push("(");
                let first = self.push("1");
                self.push(", ");
                let second = self.push("3");
                self.push(")");
                self.case.calls.push(Call {
                    name: name.clone(),
                    arguments: vec![first, second],
                });
                self.case.names.push(Name {
                    range: name,
                    role: Role::Function,
                    completes: false,
                });
                self.push(" AS ");
                let qualifier = self.name(&alias, Role::Declared, false);
                self.push(" (");
                let n = self.push("n");
                self.push(")");
                return Source {
                    name: alias,
                    role: Role::Alias(qualifier.clone()),
                    qualifier,
                    columns: vec![("n".into(), Role::Derived(vec![n]), Some("INTEGER"))],
                };
            }
            2 | 3 if !from.ctes.is_empty() => {
                let cte = &from.ctes[self.d.int(0, from.ctes.len() - 1)];
                self.name(&cte.name, Role::Alias(cte.at.clone()), true);
                let columns = cte.columns.clone();
                let (name, qualifier) = declared(self, alias);
                return Source {
                    name,
                    role: Role::Alias(qualifier.clone()),
                    qualifier,
                    columns,
                };
            }
            _ => {}
        }
        let table = &from.tables[self.d.int(0, from.tables.len() - 1)];
        if let Some(schema) = table.schema {
            self.name(schema, Role::Schema, false);
            self.push(".");
        }
        let at = self.name(table.name, Role::Table(table.at.clone()), true);
        let columns = table
            .columns
            .iter()
            .map(|(name, at, kind)| ((*name).to_string(), Role::Column(at.clone()), Some(*kind)))
            .collect();
        if i == 0 && table.schema.is_none() && self.d.int(0, 3) == 0 {
            return Source {
                name: table.name.to_string(),
                qualifier: at,
                role: Role::Table(table.at.clone()),
                columns,
            };
        }
        let (name, qualifier) = declared(self, alias);
        Source {
            name,
            role: Role::Alias(qualifier.clone()),
            qualifier,
            columns,
        }
    }

    /// The columns of a derived table: an alias list (` (y0, y1)`) or its items' aliases.
    fn alias_list(&mut self, items: Vec<Item>) -> Vec<(String, Role, Option<&'static str>)> {
        let listed = self.d.bool();
        if listed {
            self.push(" (");
        }
        let columns = items
            .into_iter()
            .enumerate()
            .map(|(i, item)| {
                let alias = item.alias.expect("a subquery aliases its items");
                let mut gives = vec![item.range, alias];
                if !listed {
                    return (format!("x{i}"), Role::Derived(gives), None);
                }
                if i > 0 {
                    self.push(", ");
                }
                let name = format!("y{i}");
                gives.push(self.push(&name));
                (name, Role::Derived(gives), None)
            })
            .collect();
        if listed {
            self.push(")");
        }
        columns
    }

    /// A column of one of `sources`: qualified, or bare when only one has its name.
    /// Returns what definition may go to for it.
    fn column(&mut self, sources: &[Source]) -> Vec<Definition> {
        let Source {
            name,
            role,
            columns,
            ..
        } = sources[self.d.int(0, sources.len() - 1)].clone();
        let (column, column_role, _) = self.d.pick(&columns);
        let unique = sources
            .iter()
            .flat_map(|source| &source.columns)
            .filter(|(other, ..)| fold(other) == fold(&column))
            .count()
            == 1;
        if !(unique && self.d.int(0, 2) == 0) {
            self.name(&name, role, false);
            self.push(".");
        }
        self.name(&column, column_role.clone(), true);
        match column_role {
            Role::Column(at) => vec![Definition::Schema(at)],
            Role::Derived(gives) => gives.into_iter().map(Definition::Query).collect(),
            _ => Vec::new(),
        }
    }

    /// Returns what definition may go to for the column the item is, when it is one.
    fn item(&mut self, sources: &[Source], depth: usize) -> Vec<Definition> {
        match self.d.int(0, if depth == 0 { 3 } else { 5 }) {
            0 | 1 => return self.column(sources),
            2 => {
                let string = self.d.pick(&STRINGS);
                self.opaque(string);
            }
            3 => {
                let n = self.d.int(1, 3);
                self.push(&format!("${n}::int"));
            }
            _ => {
                let (function, count) = self.d.pick(&FUNCTIONS);
                let name = self.push(function);
                self.push("(");
                let mut arguments = Vec::new();
                for i in 0..count {
                    if i > 0 {
                        self.push(",");
                        self.gap();
                    }
                    let start = self.case.text.len();
                    self.item(sources, depth - 1);
                    arguments.push(start..self.case.text.len());
                }
                self.push(")");
                self.case.calls.push(Call { name, arguments });
            }
        }
        Vec::new()
    }
}

/// What `FROM` may read.
struct From<'a> {
    tables: &'a [Table],
    ctes: &'a [Cte],
}

#[derive(Clone)]
struct Cte {
    name: String,
    at: Range<usize>,
    columns: Vec<(String, Role, Option<&'static str>)>,
}

fn cases(d: &mut Draw<'_>) -> Case {
    let mut schema_sql = String::new();
    let tables = schema(d, &mut schema_sql);
    let mut query = Query {
        d,
        case: Case::default(),
    };
    query.push(MARKER);
    let ctes = query.ctes(&tables);
    let count = query.d.int(1, 4);
    query.select(
        &From {
            tables: &tables,
            ctes: &ctes,
        },
        0,
        count,
    );
    for name in &query.case.names {
        assert!(
            query.case.text.get(name.range.clone()).is_some(),
            "{name:?} in {:?}",
            query.case.text
        );
    }
    Case {
        schema: schema_sql,
        ..query.case
    }
}

/// Without quotes and in lower case: how a name matches a typed prefix.
fn fold(name: &str) -> String {
    name.trim_matches('"').to_lowercase()
}

fn boundaries(text: &str) -> Vec<usize> {
    (MARKER.len()..=text.len())
        .filter(|&at| text.is_char_boundary(at))
        .collect()
}

fn inside(ranges: &[Range<usize>], at: usize) -> bool {
    ranges.iter().any(|r| r.start < at && at < r.end)
}

/// Ranges in order, apart, within the text, on character boundaries, and shaped as their
/// kind of token is.
fn well_formed(text: &str, ranges: &[(Range<usize>, Highlight)]) -> Result<(), TestCaseError> {
    let mut last = 0;
    for (range, kind) in ranges {
        prop_assert!(
            last <= range.start && range.start < range.end && range.end <= text.len(),
            "{:?} {:?} after {} in {:?}",
            range,
            kind,
            last,
            text
        );
        prop_assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
        let token = &text[range.clone()];
        let shaped = match kind {
            Highlight::Comment => token.starts_with("--") || token.starts_with("/*"),
            Highlight::Number => token.bytes().all(|b| b.is_ascii_digit() || b == b'.'),
            Highlight::Parameter => token.starts_with(['$', '?', ':', '%']),
            Highlight::Keyword => token.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_'),
            _ => true,
        };
        prop_assert!(shaped, "{:?} colors {:?} in {:?}", kind, token, text);
        last = range.end;
    }
    Ok(())
}

fn parses(case: &Case) -> bool {
    analyzer::parse_error(&case.text, "postgres").is_none()
}

#[test]
fn highlights_are_ordered_and_color_what_the_query_names() {
    check(
        |d| (cases(d), d.int(0, 1000)),
        |(case, cut)| {
            let schema = engine::schema(&case.schema, "postgres");
            let found = highlight(&case.text, "postgres", Some(&schema));
            well_formed(&case.text, &found)?;
            let ends = boundaries(&case.text);
            let prefix = &case.text[..ends[cut % ends.len()]];
            well_formed(prefix, &highlight(prefix, "postgres", Some(&schema)))?;
            prop_assert!(parses(&case), "{}\n{}", case.schema, case.text);
            for name in &case.names {
                let colored = found.iter().find(|(range, _)| *range == name.range);
                let expected = match name.role {
                    Role::Table(_) => Highlight::Table,
                    Role::Schema => Highlight::Schema,
                    Role::Function => Highlight::Function { builtin: true },
                    Role::Declared => Highlight::Variable { declaration: true },
                    Role::Alias(_) => Highlight::Variable { declaration: false },
                    Role::Column(_) | Role::Derived(_) => Highlight::Column { deprecated: false },
                };
                prop_assert_eq!(
                    colored.map(|(_, kind)| *kind),
                    Some(expected),
                    "{:?} at {:?} in\n{}\n{}",
                    &case.text[name.range.clone()],
                    name.range,
                    case.schema,
                    case.text
                );
            }
            for member in &case.members {
                let colored = found.iter().find(|(range, _)| range == member);
                prop_assert_eq!(
                    colored.map(|(_, kind)| *kind),
                    Some(Highlight::EnumMember),
                    "{:?} in {}",
                    &case.text[member.clone()],
                    case.text
                );
            }
            for call in &case.calls {
                let colored = found.iter().find(|(range, _)| *range == call.name);
                prop_assert_eq!(
                    colored.map(|(_, kind)| *kind),
                    Some(Highlight::Function { builtin: true }),
                    "{}",
                    case.text
                );
            }
            Ok(())
        },
    );
}

const LIMIT: usize = 500;

/// Whether `label` has the letters of `typed` in order, the first at the start of a word.
fn spells(label: &str, typed: &str) -> bool {
    let mut letters = typed.chars();
    let Some(first) = letters.next() else {
        return true;
    };
    let chars: Vec<char> = label.chars().collect();
    (0..chars.len())
        .filter(|&i| chars[i] == first && (i == 0 || !chars[i - 1].is_alphanumeric()))
        .any(|i| {
            let mut rest = chars[i + 1..].iter();
            letters.clone().all(|c| rest.any(|&l| l == c))
        })
}

#[test]
fn completion_offers_the_name_being_typed() {
    check(cases, |case| {
        let schema = engine::schema(&case.schema, "postgres");
        for at in boundaries(&case.text) {
            let found = analyzer::complete(&case.text, at, "postgres", Some(&schema), LIMIT);
            if found.candidates.is_empty() {
                continue;
            }
            prop_assert!(found.candidates.len() <= LIMIT);
            prop_assert!(
                found.replace.start <= at && found.replace.end == at,
                "replaces {:?} at {}",
                found.replace,
                at
            );
            let typed = fold(&case.text[found.replace.clone()]);
            for candidate in &found.candidates {
                prop_assert!(
                    candidate.kind == CandidateKind::Join
                        || spells(&fold(&candidate.label), &typed),
                    "{:?} for {:?} at {} in {}",
                    candidate.label,
                    typed,
                    at,
                    case.text
                );
            }
        }
        for name in case.names.iter().filter(|name| name.completes) {
            let written = &case.text[name.range.clone()];
            for at in
                (name.range.start..=name.range.end).filter(|&at| case.text.is_char_boundary(at))
            {
                let found = analyzer::complete(&case.text, at, "postgres", Some(&schema), LIMIT);
                let labels: Vec<&str> = found.candidates.iter().map(|c| c.label.as_str()).collect();
                // Quoting a name that need not be is the same name: `"čísla"` for `čísla`.
                // With nothing typed and several relations in scope, the label is `alias.name`.
                let quoted = format!("\"{written}\"");
                let offered = labels.iter().any(|label| {
                    let bare = match at == name.range.start {
                        true => label.rsplit_once('.').map_or(*label, |(_, bare)| bare),
                        false => label,
                    };
                    bare == written || bare == quoted
                });
                prop_assert!(
                    offered,
                    "{:?} not offered at {} of it in\n{}\n{}\noffered {:?}",
                    written,
                    at - name.range.start,
                    case.schema,
                    case.text,
                    labels
                );
            }
        }
        Ok(())
    });
}

#[test]
fn hover_and_definition_find_what_defines_a_name() {
    check(cases, |case| {
        let schema = engine::schema(&case.schema, "postgres");
        for at in boundaries(&case.text) {
            if let Some(found) = analyzer::hover(&case.text, at, "postgres", Some(&schema)) {
                prop_assert!(
                    found.range.start <= at && at <= found.range.end && !found.contents.is_empty(),
                    "hover {:?} at {}",
                    found,
                    at
                );
            }
            let found = analyzer::definition(
                &case.text,
                at,
                "postgres",
                Some(&schema),
                Some(&case.schema),
            );
            let in_bounds = match &found {
                Some(Definition::Query(range)) => case.text.get(range.clone()).is_some(),
                Some(Definition::Schema(range)) => case.schema.get(range.clone()).is_some(),
                None => true,
            };
            prop_assert!(in_bounds, "{:?} at {}", found, at);
        }
        for (at, gives) in &case.orders {
            let found = analyzer::definition(
                &case.text,
                at.start,
                "postgres",
                Some(&schema),
                Some(&case.schema),
            );
            let ok = found.as_ref().is_some_and(|found| gives.contains(found));
            prop_assert!(
                ok,
                "ORDER BY {:?} goes to {:?}, not {:?}, in\n{}\n{}",
                &case.text[at.clone()],
                found,
                gives,
                case.schema,
                case.text
            );
        }
        for name in &case.names {
            let expected: Vec<Definition> = match &name.role {
                Role::Table(at) | Role::Column(at) => vec![Definition::Schema(at.clone())],
                Role::Alias(at) => vec![Definition::Query(at.clone())],
                Role::Derived(at) => at.iter().cloned().map(Definition::Query).collect(),
                Role::Declared | Role::Schema | Role::Function => continue,
            };
            for at in [name.range.start, name.range.end] {
                let found = analyzer::definition(
                    &case.text,
                    at,
                    "postgres",
                    Some(&schema),
                    Some(&case.schema),
                );
                prop_assert!(
                    found.as_ref().is_some_and(|found| expected.contains(found)),
                    "{:?} at {} of it goes to {:?}, not {:?}, in\n{}\n{}",
                    &case.text[name.range.clone()],
                    at - name.range.start,
                    found,
                    expected,
                    case.schema,
                    case.text
                );
                let hover = analyzer::hover(&case.text, at, "postgres", Some(&schema));
                prop_assert_eq!(
                    hover.map(|found| found.range),
                    Some(name.range.clone()),
                    "hover on {:?} in {}",
                    &case.text[name.range.clone()],
                    case.text
                );
            }
        }
        Ok(())
    });
}

#[test]
fn signature_help_names_the_innermost_call_and_its_argument() {
    check(cases, |case| {
        let schema = engine::schema(&case.schema, "postgres");
        for at in boundaries(&case.text) {
            let found = analyzer::signature_help(&case.text, at, "postgres", Some(&schema));
            let call = case
                .calls
                .iter()
                .filter(|call| {
                    call.name.end < at && call.arguments.last().is_some_and(|last| at <= last.end)
                })
                .min_by_key(|call| {
                    call.arguments.last().map_or(0, |last| last.end) - call.name.start
                });
            let Some(call) = call.filter(|_| !inside(&case.opaque, at)) else {
                continue;
            };
            let Some(found) = found else {
                return Err(TestCaseError::fail(format!(
                    "no help at {at} in {}",
                    case.text
                )));
            };
            prop_assert_eq!(
                found.name.clone(),
                call.name.clone(),
                "at {} in {}",
                at,
                case.text
            );
            let index = call
                .arguments
                .iter()
                .position(|argument| at <= argument.end)
                .unwrap_or(0);
            let name = &case.text[call.name.clone()];
            prop_assert_eq!(
                found.signatures,
                signatures::signatures(SqlDialect::Postgres, name)
            );
            let signature = &found.signatures[found.active_signature];
            prop_assert_eq!(
                found.active_parameter,
                signature.parameter(index),
                "argument {} of {} at {} in {}",
                index,
                signature.label,
                at,
                case.text
            );
        }
        Ok(())
    });
}

/// The query written in a Python string, and the source bytes that write each character.
#[derive(Debug)]
struct Written {
    source: String,
    /// Text byte offset of each character, and the source bytes that write it.
    chars: BTreeMap<usize, Range<usize>>,
    /// Where the value of the last string ends.
    end: usize,
}

/// `\N{...}` names of characters the generator writes.
#[rustfmt::skip]
const NAMED: [(char, &str); 9] = [
    (' ', "SPACE"), ('(', "LEFT PARENTHESIS"), (')', "RIGHT PARENTHESIS"), (',', "COMMA"),
    ('.', "FULL STOP"), ('a', "LATIN SMALL LETTER A"), ('\'', "APOSTROPHE"), ('1', "DIGIT ONE"),
    ('é', "LATIN SMALL LETTER E WITH ACUTE"),
];

fn written(d: &mut Draw<'_>, text: &str) -> Written {
    let mut source = String::from("q = \"");
    let mut chars = BTreeMap::new();
    for (i, c) in text.char_indices() {
        if i >= MARKER.len() {
            match d.int(0, 12) {
                0 => source.push_str("\" \""),
                1 => source.push_str("\\\n"),
                _ => {}
            }
        }
        let start = source.len();
        let named = NAMED.iter().find(|(n, _)| *n == c);
        let plain = i < MARKER.len() - 1;
        match (if plain { 9 } else { d.int(0, 5) }, named) {
            (0, Some((_, name))) => source.push_str(&format!("\\N{{{name}}}")),
            (1, _) if c.is_ascii() => source.push_str(&format!("\\x{:02x}", c as u32)),
            (2, _) => source.push_str(&format!("\\u{:04x}", c as u32)),
            _ => match c {
                '"' => source.push_str("\\\""),
                '\\' => source.push_str("\\\\"),
                '\n' => source.push_str("\\n"),
                c => source.push(c),
            },
        }
        chars.insert(i, start..source.len());
    }
    let end = source.len();
    source.push_str("\"\n");
    Written { source, chars, end }
}

impl Written {
    /// The text's characters whose source bytes `range` holds, as text; an error when it
    /// cuts through the bytes of one.
    fn held(&self, text: &str, range: &Range<usize>) -> Result<String, TestCaseError> {
        let mut found = String::new();
        for (&i, bytes) in &self.chars {
            if range.start <= bytes.start && bytes.end <= range.end {
                found.extend(text[i..].chars().next());
            } else if bytes.start < range.end && range.start < bytes.end {
                return Err(TestCaseError::fail(format!(
                    "{range:?} cuts {bytes:?} of {:?}",
                    self.source
                )));
            }
        }
        Ok(found)
    }

    fn offset(&self, at: usize) -> usize {
        self.chars.get(&at).map_or(self.end, |bytes| bytes.start)
    }
}

#[test]
fn a_query_in_python_answers_as_its_text_does() {
    check(
        |d| {
            let case = cases(d);
            let written = written(d, &case.text);
            (case, written)
        },
        |(case, written)| {
            let schema = engine::schema(&case.schema, "postgres");
            let schema = Some(&*schema);
            let text = case.text.as_str();
            let queries = Queries::new(&written.source, &ImportStyle::default(), &[]);
            // Each character takes the color of its token, wherever its bytes are written.
            let mut ours = BTreeMap::new();
            for (range, kind) in highlight(text, "postgres", schema) {
                for (at, _) in text[range.clone()].char_indices() {
                    ours.insert(range.start + at, kind);
                }
            }
            ours.retain(|&at, _| at >= MARKER.len());
            let mut theirs = BTreeMap::new();
            for (range, kind) in queries.highlights("postgres", schema) {
                let held = written.held(text, &range)?;
                prop_assert!(!held.is_empty(), "{:?} colors no character", range);
                for (&at, bytes) in written.chars.range(MARKER.len()..) {
                    if range.start <= bytes.start && bytes.end <= range.end {
                        theirs.insert(at, kind);
                    }
                }
            }
            prop_assert_eq!(&theirs, &ours, "{}", written.source);
            for at in boundaries(text) {
                let offset = written.offset(at);
                let found = locate::complete(&queries, offset, "postgres", schema, LIMIT);
                let expected = analyzer::complete(text, at, "postgres", schema, LIMIT);
                prop_assert!(
                    found.is_some(),
                    "no query at {} of {:?}",
                    offset,
                    written.source
                );
                let found = found.unwrap_or_default();
                prop_assert_eq!(&found.candidates, &expected.candidates, "at {}", at);
                if !found.candidates.is_empty() {
                    prop_assert_eq!(
                        written.held(text, &found.replace)?,
                        &text[expected.replace.clone()],
                        "replaced at {} of {:?}",
                        offset,
                        written.source
                    );
                }
                let found = locate::hover(&queries, offset, "postgres", schema);
                let expected = analyzer::hover(text, at, "postgres", schema);
                prop_assert_eq!(found.is_some(), expected.is_some(), "hover at {}", at);
                if let (Some(found), Some(expected)) = (found, expected) {
                    prop_assert_eq!(&found.contents, &expected.contents);
                    prop_assert_eq!(written.held(text, &found.range)?, &text[expected.range]);
                }
                let found =
                    locate::definition(&queries, offset, "postgres", schema, Some(&case.schema));
                let expected =
                    analyzer::definition(text, at, "postgres", schema, Some(&case.schema));
                match (found, expected) {
                    (Some(Definition::Query(found)), Some(Definition::Query(expected))) => {
                        prop_assert_eq!(written.held(text, &found)?, &text[expected]);
                    }
                    (found, expected) => prop_assert_eq!(found, expected, "definition at {}", at),
                }
                let found = locate::signature_help(&queries, offset, "postgres", schema);
                let expected = analyzer::signature_help(text, at, "postgres", schema);
                prop_assert_eq!(found.is_some(), expected.is_some(), "signature at {}", at);
                if let (Some(found), Some(expected)) = (found, expected) {
                    prop_assert_eq!(found.signatures, expected.signatures);
                    prop_assert_eq!(found.active_parameter, expected.active_parameter);
                    prop_assert_eq!(written.held(text, &found.name)?, &text[expected.name]);
                }
            }
            Ok(())
        },
    );
}
