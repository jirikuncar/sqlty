use std::collections::HashSet;

use proptest::prelude::*;

use crate::draw::{check, Draw};
use crate::engine;

const LEAVES: [&str; 9] = [
    "OrderId",
    "UserId",
    "VipId",
    "int",
    "str",
    "None",
    "float",
    "Literal[1, 2]",
    "Email",
];
const SCHEMA: &str = "CREATE TABLE users (id integer PRIMARY KEY, name text NOT NULL, age integer);
CREATE TABLE orders (id integer PRIMARY KEY, user_id integer NOT NULL REFERENCES users, total double precision);";
const COLUMNS: [&str; 6] = [
    "users.id",
    "users.name",
    "users.age",
    "orders.id",
    "orders.user_id",
    "orders.total",
];
const ENTRIES: [&str; 5] = [
    "\"users.id\" = \"ids.UserId\"\n",
    "\"orders.id\" = \"ids.OrderId\"\n",
    "\"orders.user_id\" = \"ids.VipId\"\n",
    "\"users.age\" = \"ids.UserId | None\"\n",
    "\"users.name\" = \"ids.Email\"\n",
];
const IDS: &str = "from typing import NewType\n\nUserId = NewType(\"UserId\", int)\n\
                   OrderId = NewType(\"OrderId\", int)\nVipId = NewType(\"VipId\", UserId)\n\
                   Email = NewType(\"Email\", str)\n";
const HEADER: &str = "from typing import Annotated, Literal, NamedTuple, Optional, TypeAlias, Union\n\n\
                      import psycopg\n\nfrom ids import Email, OrderId, UserId, VipId\nfrom sqlty import SQL\n\n";

#[derive(Debug, Clone)]
enum Form {
    Leaf(&'static str),
    Alias(usize),
    Or(Vec<Form>),
    Union(Vec<Form>),
    Optional(Box<Form>),
    Annotated(Box<Form>),
    Quoted(Box<Form>),
    List(Box<Form>),
    Tuple(Vec<Form>),
}

fn form(d: &mut Draw<'_>, aliases: usize, depth: usize) -> Form {
    let nested = |d: &mut Draw<'_>| Box::new(form(d, aliases, depth - 1));
    match d.int(0, if depth == 0 { 3 } else { 10 }) {
        1..=3 if aliases > 0 => Form::Alias(d.int(0, aliases - 1)),
        0..=3 => Form::Leaf(d.pick(&LEAVES)),
        4 | 5 => Form::Or(d.list(2, 4, |d| form(d, aliases, depth - 1))),
        6 => Form::Union(d.list(1, 3, |d| form(d, aliases, depth - 1))),
        7 => Form::Optional(nested(d)),
        8 => match d.bool() {
            true => Form::Annotated(nested(d)),
            false => Form::Quoted(nested(d)),
        },
        9 => Form::List(nested(d)),
        _ => Form::Tuple(d.list(1, 3, |d| form(d, aliases, depth - 1))),
    }
}

impl Form {
    fn spell(&self, alias: &dyn Fn(usize) -> String) -> String {
        let all = |forms: &[Form], separator: &str| {
            let forms: Vec<String> = forms.iter().map(|form| form.spell(alias)).collect();
            forms.join(separator)
        };
        match self {
            Form::Leaf(name) => (*name).to_string(),
            Form::Alias(at) => alias(*at),
            Form::Or(forms) => all(forms, " | "),
            Form::Union(forms) => format!("Union[{}]", all(forms, ", ")),
            Form::Optional(form) => format!("Optional[{}]", form.spell(alias)),
            Form::Annotated(form) => format!("Annotated[{}, 1]", form.spell(alias)),
            Form::Quoted(form) => format!("({})", form.spell(alias)),
            Form::List(form) => format!("list[{}]", form.spell(alias)),
            Form::Tuple(forms) => format!("tuple[{}]", all(forms, ", ")),
        }
    }
}

#[derive(Debug)]
struct Case {
    aliases: Vec<(Form, bool)>,
    items: Vec<(Form, &'static str)>,
    entries: Vec<&'static str>,
}

fn case(d: &mut Draw<'_>) -> Case {
    let count = d.int(1, 8);
    Case {
        aliases: (0..count).map(|at| (form(d, at, 2), d.bool())).collect(),
        items: d.list(1, 3, |d| (form(d, count, 1), d.pick(&COLUMNS))),
        entries: d.subset(&ENTRIES, 0, ENTRIES.len()),
    }
}

impl Case {
    fn inlined(&self, at: usize) -> String {
        format!("({})", self.aliases[at].0.spell(&|at| self.inlined(at)))
    }

    fn module(&self, alias: &dyn Fn(usize) -> String) -> String {
        let aliases: Vec<String> = (self.aliases.iter().enumerate())
            .map(|(at, (form, keyword))| {
                let value = form.spell(alias);
                match keyword {
                    true => format!("type A{at} = {value}\n"),
                    false => format!("A{at}: TypeAlias = {value}\n"),
                }
            })
            .collect();
        let items: Vec<String> = self
            .items
            .iter()
            .map(|(form, _)| form.spell(alias))
            .collect();
        let columns: Vec<String> = (self.items.iter().enumerate())
            .map(|(at, (_, column))| format!("{column} AS c{at}"))
            .collect();
        let query = format!(
            "\"--sql\\nSELECT {} FROM orders JOIN users ON users.id = orders.user_id\"",
            columns.join(", ")
        );
        let fields: String = (items.iter().enumerate())
            .map(|(at, item)| format!("    c{at}: {item}\n"))
            .collect();
        let (_, column) = self.items[0];
        format!(
            "{HEADER}{}type Pair = tuple[{}]\n\n\nclass Row(NamedTuple):\n{fields}\n\n\
             pair = SQL[Pair]({query})\nrow = SQL[Row]({query})\n\n\n\
             def run(conn: psycopg.Connection, value: {}) -> None:\n    \
             conn.execute(SQL[tuple[int]](\"--sql\\nSELECT 1 FROM orders, users WHERE {column} = %(value)s\"), {{\"value\": value}})\n",
            aliases.concat(),
            items.join(", "),
            items[0],
        )
    }
}

fn found(texts: &[String], entries: &[&str]) -> Vec<HashSet<(&'static str, usize)>> {
    let config = format!(
        "dialect = \"postgres\"\nschema = \"schema.sql\"\n\n[types]\n{}",
        entries.concat()
    );
    let files = [
        ("sqlty.toml", config),
        ("schema.sql", SCHEMA.to_string()),
        ("ids.py", IDS.to_string()),
    ];
    (engine::check_project(&files, "app.py", texts).into_iter())
        .map(|found| {
            found
                .into_iter()
                .map(|(rule, _, line)| (rule, line))
                .collect()
        })
        .collect()
}

#[test]
fn an_alias_checks_as_the_type_it_names() {
    check(case, |case| {
        let texts = [
            case.module(&|at| format!("A{at}")),
            case.module(&|at| case.inlined(at)),
        ];
        let [named, inlined] =
            <[_; 2]>::try_from(found(&texts, &case.entries)).expect("two checks");
        let binds = |(_, line): &&(&str, usize)| *line == texts[0].lines().count();
        let missed: Vec<_> = inlined.difference(&named).collect();
        let added: Vec<_> = (named.difference(&inlined))
            .filter(|found| !binds(found))
            .collect();
        prop_assert!(
            missed.is_empty() && added.is_empty(),
            "missed {missed:?}, added {added:?}\n{}\n{}",
            texts[0],
            texts[1]
        );
        Ok(())
    });
}

#[derive(Debug)]
struct Graph {
    aliases: Vec<Form>,
    queries: Vec<(Form, &'static str)>,
}

fn graph(d: &mut Draw<'_>) -> Graph {
    let count = d.int(1, 6);
    Graph {
        aliases: (0..count).map(|_| form(d, count, 2)).collect(),
        queries: d.list(2, 5, |d| (form(d, count, 1), d.pick(&COLUMNS))),
    }
}

impl Graph {
    fn module(&self, asked: impl Fn(usize) -> bool) -> String {
        let named = |at: usize| format!("A{at}");
        let aliases: String = (self.aliases.iter().enumerate())
            .map(|(at, form)| format!("type A{at} = {}\n", form.spell(&named)))
            .collect();
        let queries: String = (self.queries.iter().enumerate())
            .map(|(at, (form, column))| {
                let (item, (table, name)) = (form.spell(&named), column.split_once('.').expect("a table"));
                let query = format!("\"--sql\\nSELECT {name} FROM {table}\"");
                let rows = if at % 2 == 0 { "Pair" } else { "Row" };
                match asked(at) {
                    true => format!(
                        "type Pair{at} = tuple[{item}]\nclass Row{at}(NamedTuple):\n    {name}: {item}\nq{at} = SQL[{rows}{at}]({query})\n"
                    ),
                    false => "\n\n\n\n".to_string(),
                }
            })
            .collect();
        format!("{HEADER}{aliases}{queries}")
    }
}

#[test]
fn a_query_checks_the_same_whatever_was_checked_before() {
    check(graph, |graph| {
        let alone = (0..graph.queries.len()).map(|only| graph.module(|at| at == only));
        let texts: Vec<String> = std::iter::once(graph.module(|_| true))
            .chain(alone)
            .collect();
        let mut checked = found(&texts, &ENTRIES).into_iter();
        let together = checked.next().expect("the whole module");
        let apart: HashSet<_> = checked.flatten().collect();
        prop_assert_eq!(together, apart, "{}", texts[0]);
        Ok(())
    });
}
