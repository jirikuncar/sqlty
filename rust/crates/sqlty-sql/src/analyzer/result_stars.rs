use std::ops::ControlFlow;

use rustc_hash::FxHashMap;
use sqlparser::ast::{
    visit_expressions, Cte, Expr, Ident, Query, Select, SelectFlavor, SelectItem,
    SelectItemQualifiedWildcardKind, SetExpr, Statement, TableFactor, With,
};
use sqlparser::tokenizer::Span;

use super::ast::is_star;
use super::dialect::SqlDialect;
use super::dml::returning;
use super::expr::stars_row;
use super::names::object_name;
use super::sources::{relation_name, relations};
use crate::catalog::{fold, folded};

pub(super) fn result_stars(stmt: &Statement, dialect: SqlDialect) -> Vec<String> {
    let mut walk = Walk {
        dialect,
        ctes: FxHashMap::default(),
        stars: Vec::new(),
    };
    match stmt {
        Statement::Query(query) => {
            walk.query(query, Reader::Client);
        }
        _ => {
            walk.returning(stmt);
        }
    }
    walk.stars
}

#[derive(Clone, Copy)]
enum Reader<'q> {
    Client,
    Query,
    Recursion(&'q Ident),
}

struct Walk {
    dialect: SqlDialect,
    ctes: FxHashMap<String, Vec<bool>>,
    stars: Vec<String>,
}

impl Walk {
    fn query(&mut self, query: &Query, reader: Reader) -> bool {
        let ctes = || query.with.iter().flat_map(|with| &with.cte_tables);
        let recursive = (query.with.as_ref()).is_some_and(|with| recurses(with, self.dialect));
        for cte in ctes() {
            let reader = match recursive {
                true => Reader::Recursion(&cte.alias.name),
                false => Reader::Query,
            };
            let fixed = self.cte(cte, reader);
            self.define(&cte.alias.name, fixed);
        }
        let fixed = self.body(&query.body, reader);
        for cte in ctes() {
            self.forget(&cte.alias.name);
        }
        fixed && query.pipe_operators.is_empty()
    }

    fn cte(&mut self, cte: &Cte, reader: Reader) -> bool {
        let start = self.stars.len();
        let fixed = self.query(&cte.query, reader);
        for star in self.stars.iter_mut().skip(start) {
            *star = format!("WITH {} AS ({star})", cte.alias.name);
        }
        fixed
    }

    fn body(&mut self, body: &SetExpr, reader: Reader) -> bool {
        match body {
            SetExpr::Select(select) => self.select(select, reader),
            SetExpr::Query(query) => self.query(query, reader),
            SetExpr::SetOperation { left, right, .. } => {
                let fixed = self.body(left, reader);
                let Reader::Recursion(name) = reader else {
                    return self.body(right, reader) && fixed;
                };
                self.define(name, fixed);
                let repeated = self.body(right, Reader::Query);
                self.forget(name);
                fixed && repeated
            }
            SetExpr::Insert(stmt)
            | SetExpr::Update(stmt)
            | SetExpr::Delete(stmt)
            | SetExpr::Merge(stmt) => self.returning(stmt),
            SetExpr::Values(_) => true,
            SetExpr::Table(table) => {
                table.schema_name.is_none()
                    && (table.table_name.as_ref()).is_some_and(|name| self.is_fixed(name))
            }
        }
    }

    fn returning(&mut self, stmt: &Statement) -> bool {
        let items = returning(stmt).unwrap_or_default();
        let stars = stars(items);
        self.report("RETURNING", &stars);
        stars.is_empty() && !self.spreads(items)
    }

    fn select(&mut self, select: &Select, reader: Reader) -> bool {
        let sources: Vec<(&TableFactor, bool)> = relations(&select.from)
            .map(|factor| (factor, self.relation(factor)))
            .collect();
        let stars = stars(&select.projection);
        let open = open_stars(&stars, &sources);
        self.report(
            "SELECT",
            match reader {
                Reader::Client => &stars,
                Reader::Query | Reader::Recursion(_) => &open,
            },
        );
        open.is_empty()
            && !self.spreads(&select.projection)
            && select.flavor != SelectFlavor::FromFirstNoSelect
    }

    fn relation(&mut self, factor: &TableFactor) -> bool {
        match factor {
            TableFactor::Derived {
                subquery, alias, ..
            } => {
                let start = self.stars.len();
                let fixed = self.query(subquery, Reader::Query);
                let name = alias.as_ref().map(|alias| format!(" {}", alias.name));
                let name = name.unwrap_or_default();
                for star in self.stars.iter_mut().skip(start) {
                    *star = format!("FROM ({star}){name}");
                }
                fixed
            }
            TableFactor::Table {
                name, args: None, ..
            } => match name.0.as_slice() {
                [part] => part.as_ident().is_some_and(|name| self.is_fixed(name)),
                _ => false,
            },
            TableFactor::Pivot { table, .. } | TableFactor::Unpivot { table, .. } => {
                self.relation(table);
                false
            }
            TableFactor::Table { args: Some(_), .. }
            | TableFactor::TableFunction { .. }
            | TableFactor::Function { .. }
            | TableFactor::UNNEST { .. }
            | TableFactor::JsonTable { .. }
            | TableFactor::OpenJsonTable { .. }
            | TableFactor::NestedJoin { .. }
            | TableFactor::UnpivotExpr { .. }
            | TableFactor::MatchRecognize { .. }
            | TableFactor::XmlTable { .. }
            | TableFactor::SemanticView { .. } => false,
        }
    }

    fn spreads(&self, items: &[SelectItem]) -> bool {
        let own = matches!(
            self.dialect,
            SqlDialect::Postgres(_) | SqlDialect::MySql(_) | SqlDialect::Sqlite
        );
        items
            .iter()
            .any(|item| stars_row(item) || (!own && calls_spread(item)))
    }

    fn is_fixed(&self, name: &Ident) -> bool {
        let known = |ctes: &FxHashMap<String, Vec<bool>>| {
            ctes.get(folded(name, self.dialect).as_ref())?
                .last()
                .copied()
        };
        !self.ctes.is_empty() && known(&self.ctes).unwrap_or(false)
    }

    fn define(&mut self, name: &Ident, fixed: bool) {
        let name = fold(name, self.dialect);
        self.ctes.entry(name).or_default().push(fixed);
    }

    fn forget(&mut self, name: &Ident) {
        let known = self.ctes.get_mut(folded(name, self.dialect).as_ref());
        known.and_then(Vec::pop);
    }

    fn report(&mut self, clause: &str, stars: &[&SelectItem]) {
        let stars = stars.iter().filter(|star| is_written(star));
        let stars: Vec<String> = stars.map(ToString::to_string).collect();
        if !stars.is_empty() {
            self.stars.push(format!("{clause} {}", stars.join(", ")));
        }
    }
}

fn stars(items: &[SelectItem]) -> Vec<&SelectItem> {
    items.iter().filter(|item| is_star(item)).collect()
}

fn open_stars<'q>(
    stars: &[&'q SelectItem],
    sources: &[(&TableFactor, bool)],
) -> Vec<&'q SelectItem> {
    if stars.is_empty() {
        return Vec::new();
    }
    let every = sources.iter().all(|(_, fixed)| *fixed);
    let mut names = FxHashMap::default();
    for (factor, fixed) in sources {
        if let Some(name) = relation_name(factor) {
            *names.entry(name).or_insert(true) &= fixed;
        }
    }
    let open = |star: &&&SelectItem| match star {
        SelectItem::QualifiedWildcard(SelectItemQualifiedWildcardKind::ObjectName(name), _) => {
            name.0.len() > 1 || !names.get(&object_name(name)).is_some_and(|fixed| *fixed)
        }
        SelectItem::QualifiedWildcard(SelectItemQualifiedWildcardKind::Expr(_), _) => true,
        _ => !every,
    };
    stars.iter().filter(open).copied().collect()
}

fn is_written(star: &SelectItem) -> bool {
    match star {
        SelectItem::Wildcard(options) => options.wildcard_token.0.span != Span::empty(),
        _ => true,
    }
}

const SPREADS: [&str; 4] = ["columns", "inline", "unnest", "untuple"];

fn calls_spread(item: &SelectItem) -> bool {
    let mut found = false;
    let _: ControlFlow<()> = visit_expressions(item, |expr| {
        found |= matches!(expr, Expr::Function(call)
            if SPREADS.contains(&object_name(&call.name).as_str()));
        ControlFlow::Continue(())
    });
    found
}

fn recurses(with: &With, dialect: SqlDialect) -> bool {
    let keyword_optional = matches!(
        dialect,
        SqlDialect::Sqlite | SqlDialect::Other("mssql" | "oracle")
    );
    with.recursive || keyword_optional
}
