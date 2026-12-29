use std::fmt::Write;

use proptest::prelude::*;
use sqlty_sql::analyzer::{analyze_select, load_schema_with_overrides, TypeOverrides};

use crate::draw::{check, Draw};

const WIDTH: usize = 3;

#[derive(Debug)]
struct Case {
    keys: Vec<usize>,
    references: Vec<Option<usize>>,
    entries: Vec<usize>,
    views: bool,
}

fn case(d: &mut Draw<'_>) -> Case {
    let tables = d.int(1, 6);
    let columns = tables * WIDTH;
    let all: Vec<usize> = (0..columns).collect();
    Case {
        keys: (0..tables).map(|_| d.int(0, 2)).collect(),
        references: (0..columns)
            .map(|_| (d.int(0, 2) > 0).then(|| d.int(0, columns - 1)))
            .collect(),
        entries: {
            let some = d.subset(&all, 0, 4.min(columns));
            d.shuffle(some)
        },
        views: d.bool(),
    }
}

impl Case {
    fn schema(&self) -> String {
        let mut sql = String::new();
        for (table, key) in self.keys.iter().enumerate() {
            let key = ["", ", PRIMARY KEY (c0)", ", PRIMARY KEY (c0, c1)"][*key];
            writeln!(sql, "CREATE TABLE t{table} (c0 INT, c1 INT, c2 INT{key});").unwrap();
            if self.views {
                writeln!(sql, "CREATE VIEW v{table} AS SELECT * FROM t{table};").unwrap();
            }
        }
        for (column, referred) in self.references.iter().enumerate() {
            let Some(referred) = referred else { continue };
            writeln!(
                sql,
                "ALTER TABLE t{} ADD FOREIGN KEY (c{}) REFERENCES t{} (c{});",
                column / WIDTH,
                column % WIDTH,
                referred / WIDTH,
                referred % WIDTH
            )
            .unwrap();
        }
        sql
    }

    fn nearest(&self, typed: &[Option<usize>], column: usize) -> Option<usize> {
        std::iter::successors(Some(column), |column| self.references[*column])
            .take(typed.len() + 1)
            .find_map(|column| typed[column])
    }

    fn spread(&self, typed: &[Option<usize>]) -> Vec<Option<usize>> {
        (0..typed.len())
            .map(|column| self.nearest(typed, column))
            .collect()
    }

    fn oracle(&self) -> Vec<Option<usize>> {
        let mut typed = vec![None; self.references.len()];
        for &entry in &self.entries {
            typed[entry] = Some(entry);
        }
        typed = self.spread(&typed);
        for &entry in &self.entries {
            let mut column = entry;
            while !(column % WIDTH == 0 && self.keys[column / WIDTH] == 1) {
                match self.references[column] {
                    Some(referred) if typed[referred].is_none() => {
                        typed[referred] = Some(entry);
                        column = referred;
                    }
                    _ => break,
                }
            }
            typed = self.spread(&typed);
        }
        typed
    }
}

#[test]
fn a_mapped_column_types_both_ends_of_its_foreign_keys() {
    check(case, |case| {
        let entries: Vec<(String, String)> = case
            .entries
            .iter()
            .map(|entry| {
                let key = format!("t{}.c{}", entry / WIDTH, entry % WIDTH);
                (key, format!("app.T{entry}"))
            })
            .collect();
        let overrides = TypeOverrides::new(&entries, "postgres").unwrap();
        let schema = load_schema_with_overrides(&case.schema(), "postgres", overrides).0;
        let relations: &[&str] = if case.views { &["t", "v"] } else { &["t"] };
        for relation in relations {
            let found: Vec<Option<usize>> = (0..case.keys.len())
                .flat_map(|table| {
                    let sql = format!("SELECT c0, c1, c2 FROM {relation}{table}");
                    analyze_select(&sql, "postgres", Some(&schema)).unwrap()
                })
                .map(|column| {
                    let python = column.python_type.unwrap();
                    python
                        .strip_prefix("app.T")
                        .map(|entry| entry.parse().unwrap())
                })
                .collect();
            prop_assert_eq!(&found, &case.oracle(), "{}", case.schema());
        }
        Ok(())
    });
}
