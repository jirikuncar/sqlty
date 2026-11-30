//! The query shape rules added since 0.8.0 against a model of the one defect each case holds,
//! and with `SQLTY_PG_DSN` against PostgreSQL rejecting exactly the queries with a defect.

use std::collections::BTreeSet;
use std::sync::{LazyLock, Mutex};

use proptest::prelude::*;

use crate::draw::{check, Draw};
use crate::engine;

/// The rules this property models, each with the SQLSTATEs and message parts PostgreSQL
/// rejects its defect with; `unused-cte` it accepts.
const RULES: [(&str, &[(&str, &str)]); 5] = [
    (
        "position-out-of-range",
        &[("42P10", "is not in select list")],
    ),
    ("set-column-count", &[("42601", "same number of columns")]),
    (
        "column-alias-count",
        &[
            ("42P10", "columns available but"),
            ("42804", "too many column aliases"),
        ],
    ),
    ("argument-count-mismatch", &[("42883", "does not exist")]),
    ("unused-cte", &[]),
];

/// Built-ins with one overload count each: their argument literals and the counts they take,
/// `None` for no most.
const FUNCTIONS: [(&str, [&str; 3], usize, Option<usize>); 7] = [
    ("lower", ["'a'", "'b'", "'c'"], 1, Some(1)),
    ("md5", ["'a'", "'b'", "'c'"], 1, Some(1)),
    ("left", ["'a'", "1", "1"], 2, Some(2)),
    ("repeat", ["'a'", "2", "2"], 2, Some(2)),
    ("substr", ["'abc'", "1", "2"], 2, Some(3)),
    ("lpad", ["'a'", "3", "'b'"], 2, Some(3)),
    ("concat", ["'a'", "'b'", "'c'"], 1, None),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Defect {
    OrderBy,
    GroupBy,
    SetCount,
    AliasCount,
    ArgumentCount,
    UnusedCte,
}

impl Defect {
    fn rule(self) -> &'static str {
        match self {
            Defect::OrderBy | Defect::GroupBy => RULES[0].0,
            Defect::SetCount => RULES[1].0,
            Defect::AliasCount => RULES[2].0,
            Defect::ArgumentCount => RULES[3].0,
            Defect::UnusedCte => RULES[4].0,
        }
    }
}

#[derive(Debug)]
struct Case {
    schema: String,
    query: String,
    defect: Option<Defect>,
}

/// A relation the select reads: how the query names it and its column names.
struct Source {
    text: String,
    name: String,
    columns: Vec<String>,
}

struct Query<'d, 'b> {
    d: &'d mut Draw<'b>,
    tables: Vec<(String, usize)>,
    defect: Option<Defect>,
    /// The defect is written once, at the first place that can hold it.
    placed: bool,
}

impl Query<'_, '_> {
    fn place(&mut self, defect: Defect) -> bool {
        let here = self.defect == Some(defect) && !self.placed && self.d.bool();
        self.placed |= here;
        here
    }

    /// Whether the defect still has to go here, at its last chance.
    fn force(&mut self, defect: Defect) -> bool {
        let here = self.defect == Some(defect) && !self.placed;
        self.placed |= here;
        here
    }

    fn columns(width: usize) -> Vec<String> {
        (0..width).map(|i| format!("c{i}")).collect()
    }

    /// A table, a subquery, `VALUES`, a table function or a CTE, as
    /// `name AS a{at} [(y0, ...)]`.
    fn source(&mut self, at: usize, cte: Option<&(String, Vec<String>)>, last: bool) -> Source {
        let (text, mut columns) = match self.d.int(0, 5) {
            _ if cte.is_some() => cte
                .map(|(name, columns)| (name.clone(), columns.clone()))
                .unwrap_or_default(),
            1 => {
                let (body, width) = self.select(&[], false, 0);
                (format!("({body})"), Self::columns(width))
            }
            2 => {
                let width = self.d.int(1, 3);
                let row = vec!["1"; width].join(", ");
                let rows = vec![format!("({row})"); self.d.int(1, 2)].join(", ");
                let columns = (1..=width).map(|i| format!("column{i}")).collect();
                (format!("(VALUES {rows})"), columns)
            }
            3 => match self.d.bool() {
                true => ("generate_series(1, 2)".to_string(), vec![format!("a{at}")]),
                false => ("unnest(ARRAY[1])".to_string(), vec![format!("a{at}")]),
            },
            _ => {
                let (name, width) = self.d.pick(&self.tables);
                (name, Self::columns(width))
            }
        };
        let name = format!("a{at}");
        let mut text = format!("{text} AS {name}");
        let wide = self.place(Defect::AliasCount) || (last && self.force(Defect::AliasCount));
        let renamed = match wide {
            true => columns.len() + self.d.int(1, 2),
            false if self.d.bool() => self.d.int(1, columns.len()),
            false => 0,
        };
        if renamed > 0 {
            let aliases: Vec<String> = (0..renamed).map(|i| format!("y{i}")).collect();
            text.push_str(&format!(" ({})", aliases.join(", ")));
            for (column, alias) in columns.iter_mut().zip(&aliases) {
                column.clone_from(alias);
            }
        }
        Source {
            text,
            name,
            columns,
        }
    }

    /// `SELECT ... FROM ...` with `width` items `c0, ...`, or a number of its own when `width`
    /// is 0, reading each of `ctes`.
    fn select(
        &mut self,
        ctes: &[(String, Vec<String>)],
        top: bool,
        width: usize,
    ) -> (String, usize) {
        let count = ctes.len().max(1) + self.d.int(0, 1);
        let sources: Vec<Source> = (0..count)
            .map(|at| self.source(at, ctes.get(at), top && at + 1 == count))
            .collect();
        let width = match width {
            0 => self.d.int(1, 4),
            width => width,
        };
        let mut items: Vec<String> = (0..width)
            .map(|_| match self.d.int(0, 4) {
                0 => "1".to_string(),
                1 => self.call(false),
                _ => {
                    let source = self.d.int(0, sources.len() - 1);
                    let column = self.d.pick(&sources[source].columns);
                    format!("{}.{column}", sources[source].name)
                }
            })
            .collect();
        if self.place(Defect::ArgumentCount) || (top && self.force(Defect::ArgumentCount)) {
            let at = self.d.int(0, items.len() - 1);
            items[at] = self.call(true);
        }
        let items: Vec<String> = items
            .iter()
            .enumerate()
            .map(|(i, item)| format!("{item} AS c{i}"))
            .collect();
        let from: Vec<&str> = sources.iter().map(|s| s.text.as_str()).collect();
        let mut text = format!("SELECT {} FROM {}", items.join(", "), from.join(", "));
        let wrong = self.place(Defect::GroupBy) || (top && self.force(Defect::GroupBy));
        if wrong || self.d.int(0, 3) == 0 {
            // An input column of the same name would win over an output name.
            let mut positions: Vec<String> = self
                .d
                .shuffle((1..=width).collect())
                .into_iter()
                .map(|at| self.position(at, false))
                .collect();
            if wrong {
                positions.push(self.out_of_range(width));
                positions = self.d.shuffle(positions);
            }
            text.push_str(&format!(" GROUP BY {}", positions.join(", ")));
        }
        (text, width)
    }

    /// `length(f(...))` of a built-in, with an argument count it takes unless `wrong`.
    fn call(&mut self, wrong: bool) -> String {
        let (name, arguments, low, high) = self.d.pick(&FUNCTIONS);
        let count = match (wrong, high) {
            (true, Some(high)) if low == 0 || self.d.bool() => high + 1,
            (true, _) => low - 1,
            (false, high) => self.d.int(low, high.unwrap_or(3)),
        };
        let passed: Vec<&str> = (0..count).map(|i| arguments[i.min(2)]).collect();
        format!("length({name}({}))", passed.join(", "))
    }

    /// Position `at` of the select list, as itself or in parentheses, or, where an expression
    /// may stand, as one of it or the name of its column.
    fn position(&mut self, at: usize, expression: bool) -> String {
        match self.d.int(0, 5) {
            0 => format!("({at})"),
            1 if expression => format!("{at} + 0"),
            2 if expression => format!("c{}", at - 1),
            _ => at.to_string(),
        }
    }

    /// A position that names no column, in the forms PostgreSQL reads as one.
    fn out_of_range(&mut self, width: usize) -> String {
        match self.d.int(0, 3) {
            0 => "0".to_string(),
            1 => "-1".to_string(),
            2 => format!("({})", width + 1),
            _ => (width + self.d.int(1, 2)).to_string(),
        }
    }

    fn query(&mut self) -> String {
        let mut text = String::new();
        let mut ctes = Vec::new();
        let count = match self.defect {
            Some(Defect::UnusedCte) => self.d.int(1, 2),
            _ => self.d.int(0, 2),
        };
        // The unused CTE is read by no later one and not by the statement; the others by the
        // statement and some later ones.
        let unused = (self.defect == Some(Defect::UnusedCte)).then(|| self.d.int(0, count - 1));
        for i in 0..count {
            text.push_str(if i == 0 { "WITH " } else { ", " });
            let earlier: Vec<(String, Vec<String>)> = ctes
                .iter()
                .enumerate()
                .filter(|(at, _)| Some(*at) != unused)
                .map(|(_, cte): (usize, &(String, Vec<String>))| cte.clone())
                .collect();
            let earlier = self.d.subset(&earlier, 0, 1);
            let (body, width) = self.select(&earlier, false, 0);
            let name = format!("w{i}");
            let mut columns = Self::columns(width);
            let wide = self.place(Defect::AliasCount);
            let renamed = match wide {
                true => width + self.d.int(1, 2),
                false if self.d.int(0, 2) == 0 => self.d.int(1, width),
                false => 0,
            };
            text.push_str(&name);
            if renamed > 0 {
                let aliases: Vec<String> = (0..renamed).map(|i| format!("z{i}")).collect();
                text.push_str(&format!(" ({})", aliases.join(", ")));
                for (column, alias) in columns.iter_mut().zip(&aliases) {
                    column.clone_from(alias);
                }
            }
            text.push_str(&format!(" AS ({body})"));
            ctes.push((name, columns));
        }
        if count > 0 {
            text.push(' ');
        }
        let read: Vec<(String, Vec<String>)> = ctes
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != unused)
            .map(|(_, cte)| cte.clone())
            .collect();
        let mut bodies = Vec::new();
        let (first, width) = self.select(&read, true, 0);
        bodies.push(first);
        let wrong = self.defect == Some(Defect::SetCount);
        for i in 0..self.d.int(usize::from(wrong), 2) {
            let other = match wrong && i == 0 {
                true if width == 1 => width + 1,
                true => self.d.pick(&[width - 1, width + 1]),
                false => width,
            };
            let (body, _) = self.select(&read, false, other);
            let op = self.d.pick(&["UNION", "UNION ALL", "INTERSECT", "EXCEPT"]);
            bodies.push(format!("{op} {body}"));
        }
        text.push_str(&bodies.join(" "));
        let wrong = self.defect == Some(Defect::OrderBy);
        if wrong || self.d.int(0, 3) == 0 {
            // A set operation orders by output columns only.
            let expression = bodies.len() == 1;
            let mut positions: Vec<String> = self
                .d
                .subset(&(1..=width).collect::<Vec<_>>(), 1, width)
                .into_iter()
                .map(|at| self.position(at, expression))
                .collect();
            if wrong {
                positions.push(self.out_of_range(width));
                positions = self.d.shuffle(positions);
            }
            text.push_str(&format!(" ORDER BY {}", positions.join(", ")));
        }
        text
    }
}

fn cases(d: &mut Draw<'_>) -> Case {
    let tables: Vec<(String, usize)> = (0..d.int(1, 3))
        .map(|i| (format!("t{i}"), d.int(1, 4)))
        .collect();
    let schema: String = tables
        .iter()
        .map(|(name, width)| {
            let columns: Vec<String> = (0..*width).map(|i| format!("c{i} INTEGER")).collect();
            format!("CREATE TABLE {name} ({});\n", columns.join(", "))
        })
        .collect();
    let defect = d.pick(&[
        None,
        None,
        Some(Defect::OrderBy),
        Some(Defect::GroupBy),
        Some(Defect::SetCount),
        Some(Defect::AliasCount),
        Some(Defect::ArgumentCount),
        Some(Defect::UnusedCte),
    ]);
    let mut query = Query {
        d,
        tables,
        defect,
        placed: false,
    };
    let text = query.query();
    Case {
        schema,
        query: text,
        defect,
    }
}

/// The modeled rules `sqlty check` reports for the query.
fn found(case: &Case) -> (BTreeSet<&'static str>, Vec<(&'static str, String)>) {
    let schema = engine::schema(&case.schema, "postgres");
    let source = format!("q = \"\"\"--sql\n{}\"\"\"\n", case.query);
    let all = engine::check(&source, "postgres", &schema, None);
    let modeled = all
        .iter()
        .map(|(rule, _)| *rule)
        .filter(|rule| RULES.iter().any(|(name, _)| name == rule))
        .collect();
    (modeled, all)
}

#[test]
fn query_shape_rules_report_the_defect_a_query_has() {
    check(cases, |case| {
        let (modeled, all) = found(&case);
        let expected: BTreeSet<&str> = case.defect.map(Defect::rule).into_iter().collect();
        prop_assert_eq!(modeled, expected, "{:?} in\n{}", all, case.query);
        Ok(())
    });
}

static SERVER: LazyLock<Option<Mutex<postgres::Client>>> = LazyLock::new(|| {
    let dsn = std::env::var("SQLTY_PG_DSN").ok()?;
    let client =
        postgres::Client::connect(&dsn, postgres::NoTls).expect("connects to SQLTY_PG_DSN");
    Some(Mutex::new(client))
});

/// With `SQLTY_PG_DSN`, PostgreSQL prepares each query: it accepts the queries without a
/// defect and those with an unused CTE, and rejects the others as the rule page says.
#[test]
fn server_rejects_the_query_shapes_the_rules_report() {
    let Some(server) = SERVER.as_ref() else {
        return eprintln!(
            "server_rejects_the_query_shapes_the_rules_report: set SQLTY_PG_DSN to compare with a server"
        );
    };
    check(cases, |case| {
        let mut client = server
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        client
            .batch_execute(&format!(
                "DROP SCHEMA IF EXISTS rules CASCADE; CREATE SCHEMA rules; SET search_path TO rules;
                 {}",
                case.schema
            ))
            .expect("the schema loads");
        let error = client.prepare(&case.query).err().map(|error| {
            let db = error.as_db_error();
            (
                db.map(|e| e.code().code().to_string()).unwrap_or_default(),
                db.map(|e| e.message().to_string())
                    .unwrap_or_else(|| error.to_string()),
            )
        });
        let rejects: &[(&str, &str)] = case
            .defect
            .and_then(|defect| RULES.iter().find(|(name, _)| *name == defect.rule()))
            .map_or(&[], |(_, rejects)| rejects);
        let agrees = match &error {
            None => rejects.is_empty(),
            Some((got, said)) => rejects
                .iter()
                .any(|(code, message)| code == got && said.contains(message)),
        };
        prop_assert!(
            agrees,
            "{:?}: PostgreSQL said {:?} to\n{}",
            case.defect,
            error,
            case.query
        );
        Ok(())
    });
}
