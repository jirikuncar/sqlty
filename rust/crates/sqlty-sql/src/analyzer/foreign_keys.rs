use std::borrow::Cow;
use std::cell::LazyCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::rc::Rc;

use rustc_hash::FxHashMap;

use sqlparser::ast::{
    BinaryOperator, Expr, Ident, InTarget, Query, Select, SelectItem, SetExpr, Spanned,
    TableFactor, Value, ValueWithSpan, Visit, Visitor,
};
use sqlparser::tokenizer::Span;

use super::ast::{conjuncts, equal_sides, strip};
use super::context::Analyzer;
use super::entities::Side;
use super::facts::shown;
use super::fanout::{inner_ons, join_conditions};
use super::null_proof::rejecting_null;
use super::outer_ons::{OuterOns, Reach};
use super::sources::{relation_name, Scope};
use crate::catalog::{lowercase, ForeignKey};
use crate::diagnostics::{Diagnostics, Rule};

type Name<'n> = Cow<'n, str>;

#[derive(Clone)]
struct Column<'s, 'n> {
    row: Name<'n>,
    reference: Name<'n>,
    table: &'s str,
    name: &'s str,
    keys: Vec<&'s ForeignKey>,
    outer: bool,
}

impl<'s> Column<'s, '_> {
    fn qualified(&self) -> String {
        format!("{}.{}", short(self.table), self.name)
    }

    fn targets(&self) -> impl Iterator<Item = (&'s str, &'s str)> + Clone + '_ {
        self.keys.iter().filter_map(|fk| {
            let at = fk.columns.iter().position(|c| *c == self.name)?;
            Some((fk.table.as_str(), fk.referred.get(at)?.as_str()))
        })
    }

    fn into_owned(self) -> Column<'s, 'static> {
        Column {
            row: owned(self.row),
            reference: owned(self.reference),
            table: self.table,
            name: self.name,
            keys: self.keys,
            outer: self.outer,
        }
    }
}

fn owned(name: Name<'_>) -> Name<'static> {
    Cow::Owned(name.into_owned())
}

struct Located<'s, 'n> {
    outer: bool,
    row: Name<'n>,
    reference: Name<'n>,
    table: &'s str,
    name: &'s str,
    foreign_key: bool,
}

impl<'s> Located<'s, '_> {
    fn into_owned(self) -> Located<'s, 'static> {
        Located {
            outer: self.outer,
            row: owned(self.row),
            reference: owned(self.reference),
            table: self.table,
            name: self.name,
            foreign_key: self.foreign_key,
        }
    }
}

#[derive(Clone)]
struct Pair<'s, 'n> {
    left: Column<'s, 'n>,
    right: Column<'s, 'n>,
    span: Span,
}

#[derive(Clone)]
struct Compared<'s, 'n> {
    keys: Option<Pair<'s, 'n>>,
    entities: Option<(Side<'s>, Side<'s>)>,
    span: Span,
    on: On,
}

impl<'s> Compared<'s, '_> {
    fn into_owned(self) -> Compared<'s, 'static> {
        Compared {
            keys: self.keys.map(|pair| Pair {
                left: pair.left.into_owned(),
                right: pair.right.into_owned(),
                span: pair.span,
            }),
            entities: self.entities,
            span: self.span,
            on: self.on,
        }
    }
}

type RowColumn<'n> = (Name<'n>, Name<'n>);

type On = Option<usize>;

#[derive(Default)]
struct Group<'s, 'r> {
    pairs: Vec<Compared<'s, 'r>>,
    seeded: usize,
    pinned: Vec<(On, RowColumn<'r>, String)>,
    nulls: Vec<(On, RowColumn<'r>)>,
    equal: Vec<(On, [RowColumn<'r>; 2])>,
    present: Vec<(On, Name<'r>)>,
    unread: Vec<Vec<Name<'r>>>,
    split: bool,
    on: On,
}

impl<'s, 'r> Group<'s, 'r> {
    fn alternative(&self) -> Group<'s, 'r> {
        Group {
            pairs: self.pairs.clone(),
            seeded: self.pairs.len(),
            pinned: self.pinned.clone(),
            nulls: self.nulls.clone(),
            equal: self.equal.clone(),
            present: self.present.clone(),
            unread: self.unread.clone(),
            split: false,
            on: self.on,
        }
    }

    fn into_owned(self) -> Group<'s, 'static> {
        let pair = |(row, column): RowColumn<'_>| (owned(row), owned(column));
        Group {
            pairs: self.pairs.into_iter().map(Compared::into_owned).collect(),
            seeded: self.seeded,
            pinned: self
                .pinned
                .into_iter()
                .map(|(on, column, value)| (on, pair(column), value))
                .collect(),
            nulls: (self.nulls.into_iter())
                .map(|(on, column)| (on, pair(column)))
                .collect(),
            equal: self
                .equal
                .into_iter()
                .map(|(on, [a, b])| (on, [pair(a), pair(b)]))
                .collect(),
            present: Vec::new(),
            unread: self
                .unread
                .into_iter()
                .map(|rows| rows.into_iter().map(owned).collect())
                .collect(),
            split: self.split,
            on: self.on,
        }
    }

    fn compare(&mut self, compared: Option<Compared<'s, 'r>>) {
        let on = self.on;
        self.pairs
            .extend(compared.map(|compared| Compared { on, ..compared }));
    }

    fn equalities<'g>(
        &'g self,
        node: impl Fn(&'g str, &'g str) -> Node<'g>,
    ) -> Vec<(On, [Node<'g>; 2])> {
        let node = |(row, column): &'g RowColumn<'r>| node(row, column);
        let equal = self.equal.iter();
        let pinned = self.pinned.iter();
        equal
            .map(|(on, [a, b])| (*on, [node(a), node(b)]))
            .chain(pinned.map(|(on, column, value)| (*on, [node(column), Node::Value(value)])))
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Node<'g> {
    Column(&'g str, &'g str),
    Source(Span, &'g str),
    Value(&'g str),
}

#[derive(Default)]
struct Classes<'g> {
    parent: FxHashMap<Node<'g>, Node<'g>>,
}

impl<'g> Classes<'g> {
    fn root(&self, mut node: Node<'g>) -> Node<'g> {
        while let Some(&parent) = self.parent.get(&node) {
            node = parent;
        }
        node
    }

    fn union(&mut self, a: Node<'g>, b: Node<'g>) {
        let (a, b) = (self.root(a), self.root(b));
        if a != b {
            self.parent.insert(a, b);
        }
    }

    fn find<'x>(&'x self, mut node: Node<'x>) -> Node<'x> {
        let parent: &'x FxHashMap<Node<'x>, Node<'x>> = &self.parent;
        while let Some(&next) = parent.get(&node) {
            node = next;
        }
        node
    }
}

#[derive(Default)]
struct Held<'g> {
    everywhere: Classes<'g>,
    joined: FxHashMap<usize, Vec<[Node<'g>; 2]>>,
}

impl<'g> Held<'g> {
    fn of(equalities: Vec<(On, [Node<'g>; 2])>, reach: &Reach) -> Self {
        let mut held = Self::default();
        for (on, [a, b]) in equalities {
            match on.filter(|on| !reach.everywhere(*on)) {
                Some(on) => held.joined.entry(on).or_default().push([a, b]),
                None => held.everywhere.union(a, b),
            }
        }
        held
    }

    fn with<'h>(&'h self, ons: &BTreeSet<usize>) -> impl Fn(Node<'h>, Node<'h>) -> bool + 'h {
        let mut joined = Classes::default();
        for [a, b] in ons.iter().filter_map(|on| self.joined.get(on)).flatten() {
            joined.union(self.everywhere.root(*a), self.everywhere.root(*b));
        }
        move |a, b| joined.find(self.everywhere.find(a)) == joined.find(self.everywhere.find(b))
    }
}

impl<'s> Analyzer<'s> {
    pub(super) fn check_comparisons(&self, select: &Select, scope: &Scope) {
        if !self.diag.enabled() || !self.judges_names() {
            return;
        }
        let outer = OuterOns::of(&select.from);
        let mut conditions = Vec::new();
        let mut usings = Vec::new();
        join_conditions(&select.from, &mut conditions, &mut |using, right| {
            usings.push((using.to_vec(), right.clone(), outer.using(right)));
        });
        conditions.extend(&select.selection);
        conditions.extend(&select.having);
        let mut reader = Reader {
            analyzer: self,
            scope,
            outer: &outer,
            subqueries: 0,
            groups: Vec::new(),
            spans: FxHashMap::default(),
        };
        let projected = LazyCell::new(|| {
            select
                .projection
                .iter()
                .filter_map(|item| match item {
                    SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. } => {
                        let column = self.locate(expr, scope, "")?;
                        Some((column.row, Cow::Borrowed(column.name)))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        });
        let mut all = Group::default();
        for (using, right, on) in &usings {
            all.on = *on;
            self.using_comparisons(using, right, scope, &mut all);
        }
        let terms = (conditions.into_iter())
            .flat_map(|condition| {
                let on = outer.position(condition);
                conjuncts(condition).into_iter().map(move |term| (on, term))
            })
            .collect();
        reader.conjunction(terms, &mut all);
        reader.groups.push(all);
        for group in &reader.groups {
            for compared in &group.pairs[group.seeded..] {
                let keys = compared
                    .keys
                    .as_ref()
                    .is_some_and(|pair| self.judge_pair(pair));
                if let Some((a, b)) = &compared.entities {
                    let _at = self.diag.at(compared.span);
                    self.report_entities(a, b, keys);
                }
            }
            if !group.split {
                self.judge_composites(group, scope, &outer, &projected);
            }
        }
    }

    fn using_comparisons<'r>(
        &'r self,
        using: &[Ident],
        right: &TableFactor,
        scope: &'r Scope,
        into: &mut Group<'s, 'r>,
    ) {
        let Some(at) = relation_name(right).and_then(|name| scope.position(&name)) else {
            return;
        };
        let qualified = |reference: &str, ident: &Ident| {
            Expr::CompoundIdentifier(vec![Ident::new(reference), ident.clone()])
        };
        for ident in using {
            let right = self
                .locate(&qualified(&scope[at].reference, ident), scope, "")
                .map(Located::into_owned);
            let left = scope[..at]
                .iter()
                .rev()
                .map(|source| qualified(&source.reference, ident))
                .find(|column| self.resolves(column, scope))
                .and_then(|column| self.locate(&column, scope, "").map(Located::into_owned));
            if let (Some(left), Some(right)) = (left, right) {
                let rows = [left.row.clone(), right.row.clone()];
                into.present.extend(rows.map(|row| (into.on, row)));
                into.compare(self.compared(left, right, ident.span));
            }
        }
    }

    fn locate<'r>(
        &'r self,
        expr: &'r Expr,
        scope: &'r Scope,
        subquery: &str,
    ) -> Option<Located<'s, 'r>> {
        let expr = match strip(expr) {
            Expr::Cast { expr, .. } => strip(expr),
            expr => expr,
        };
        if !matches!(expr, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) {
            return None;
        }
        let (found, column) = self.locate_table_column(expr, scope)?;
        let table = self.schema.catalog().table_id(&found.table)?;
        let inner = scope.reads(&found.reference);
        Some(Located {
            outer: !inner,
            row: if inner && !subquery.is_empty() {
                Cow::Owned(format!("{subquery}{}", found.reference))
            } else {
                found.reference.clone()
            },
            reference: found.reference,
            table,
            name: &column.name,
            foreign_key: column.foreign_key,
        })
    }

    fn row_of<'r>(&'r self, column: &'r Expr, scope: &'r Scope) -> Option<Name<'r>> {
        match column {
            Expr::CompoundIdentifier(parts) => {
                let (_, qualifiers) = parts.split_last()?;
                let source = scope.find(&lowercase(&qualifiers.last()?.value))?;
                Some(Cow::Borrowed(&source.reference))
            }
            column => Some(self.resolve_reference(column, scope)?.reference),
        }
    }

    fn compared<'n>(
        &self,
        left: Located<'s, 'n>,
        right: Located<'s, 'n>,
        span: Span,
    ) -> Option<Compared<'s, 'n>> {
        let entities = self
            .entity_side(left.table, left.name)
            .zip(self.entity_side(right.table, right.name));
        let keys = self.pair(left, right, span);
        (keys.is_some() || entities.is_some()).then_some(Compared {
            keys,
            entities,
            span,
            on: None,
        })
    }

    fn pair<'n>(
        &self,
        left: Located<'s, 'n>,
        right: Located<'s, 'n>,
        span: Span,
    ) -> Option<Pair<'s, 'n>> {
        if !left.foreign_key && !right.foreign_key {
            return None;
        }
        let column = |located: Located<'s, 'n>| {
            let (table, keys) = self.schema.catalog().declared_foreign_keys(located.table)?;
            Some(Column {
                row: located.row,
                reference: located.reference,
                table,
                name: located.name,
                keys,
                outer: located.outer,
            })
        };
        Some(Pair {
            left: column(left)?,
            right: column(right)?,
            span,
        })
    }

    fn judge_pair(&self, pair: &Pair<'s, '_>) -> bool {
        let (left, right) = (&pair.left, &pair.right);
        let (to_left, to_right) = (left.targets(), right.targets());
        let (left_empty, right_empty) = (
            to_left.clone().next().is_none(),
            to_right.clone().next().is_none(),
        );
        let is = |column: &Column, (table, name): (&str, &str)| {
            column.table == table && column.name == name
        };
        let catalog = self.schema.catalog();
        let entity = |column: &Column<'s, '_>| catalog.entity(column.table, column.name);
        let unkeyed = |column: &Column<'s, '_>| match column.name.eq_ignore_ascii_case("id") {
            true => entity(column).is_none(),
            false => !catalog.identifies_a_row(column.table, column.name),
        };
        let allowed = (left.table == right.table && left.name == right.name)
            || to_left.clone().any(|target| is(right, target))
            || to_right.clone().any(|target| is(left, target))
            || to_left
                .clone()
                .any(|target| to_right.clone().any(|other| other == target))
            || entity(left).is_some_and(|root| Some(root) == entity(right))
            || left.name == right.name && (unkeyed(left) || unkeyed(right));
        if allowed || left_empty && right_empty {
            return false;
        }
        let (column, targets, other) = if left_empty {
            (right, to_right, left)
        } else {
            (left, to_left, right)
        };
        let targets: Vec<String> = targets
            .map(|(table, name)| format!("{}.{name}", short(table)))
            .collect();
        let _at = self.diag.at(pair.span);
        self.diag.record(
            Rule::ForeignKeyMismatch,
            format!(
                "{} references {}, not {}",
                column.qualified(),
                targets.join(" or "),
                other.qualified()
            ),
        );
        true
    }

    fn judge_composites<'r>(
        &self,
        group: &Group<'s, 'r>,
        scope: &Scope,
        outer: &OuterOns,
        projected: &LazyCell<Vec<RowColumn<'r>>, impl FnOnce() -> Vec<RowColumn<'r>>>,
    ) {
        let mut matches: Vec<Match> = Vec::new();
        let pairs = group.pairs.iter().enumerate();
        for (index, pair) in pairs.filter_map(|(i, c)| Some((i, c.keys.as_ref()?))) {
            for (column, other) in [(&pair.left, &pair.right), (&pair.right, &pair.left)] {
                for &fk in &column.keys {
                    let Some(at) = fk.columns.iter().position(|c| *c == column.name) else {
                        continue;
                    };
                    if fk.columns.len() < 2
                        || other.table != fk.table
                        || fk.referred.get(at).map(String::as_str) != Some(other.name)
                    {
                        continue;
                    }
                    let found = matches
                        .iter()
                        .position(|m| *m.row == *column.row && std::ptr::eq(m.fk, fk));
                    let at_match = found.unwrap_or_else(|| {
                        matches.push(Match {
                            row: column.row.clone(),
                            table: column.table,
                            siblings: &column.keys,
                            outer: false,
                            fk,
                            columns: Vec::new(),
                            span: pair.span,
                        });
                        matches.len() - 1
                    });
                    matches[at_match].outer |= column.outer || other.outer;
                    matches[at_match].columns.push((at, other, index));
                }
            }
        }
        if matches.is_empty() {
            return;
        }
        let present = group.present.iter().map(|(on, row)| (*on, &**row));
        let reach = Reach::of(outer, present);
        let held = Held::of(group.equalities(Node::Column), &reach);
        let enclosed = LazyCell::new(|| self.enclosed(group, scope, &reach));
        let (matches, complete): (Vec<Match>, Vec<bool>) = (matches.iter())
            .flat_map(|m| {
                m.whole_or_all(|m| {
                    m.judged(group, &reach, |m, ons| {
                        let holds = |on: On| reach.holds(on, ons);
                        let equal = held.with(ons);
                        m.complete(group, holds, |(row, column), (other, referred)| {
                            equal(Node::Column(row, column), Node::Column(other, referred))
                        }) || m.outer
                            && self.enclosing.is_some()
                            && m.complete(group, holds, enclosed.with(ons))
                    })
                })
            })
            .unzip();
        let partial: Vec<&Match> =
            matches
                .iter()
                .zip(&complete)
                .filter(|(m, complete)| !self.across_rows(m) && !**complete)
                .map(|(m, _)| m)
                .filter(|m| {
                    let other = &*m.columns[0].1.row;
                    let within = matches.iter().zip(&complete).any(|(whole, complete)| {
                        !std::ptr::eq(*m, whole)
                            && *complete
                            && (m.columns.iter().all(|(_, _, index)| {
                                whole.columns.iter().any(|(_, _, i)| i == index)
                            }) || *whole.columns[0].1.row == *other)
                    });
                    !within
                        && !m.shared()
                        && !(m.outer && m.selects_rest(projected))
                        && !group.unread.iter().any(|rows| {
                            rows.contains(&m.row) && rows.iter().any(|row| *row == *other)
                        })
                })
                .collect();
        let mut reported = vec![false; partial.len()];
        for (i, m) in partial.iter().enumerate() {
            if reported[i] {
                continue;
            }
            let mut mixed: Vec<usize> = (i..partial.len())
                .filter(|&j| {
                    let other = partial[j];
                    other.row == m.row && other.fk.table == m.fk.table && other.rows() == m.rows()
                })
                .collect();
            for &j in &mixed {
                reported[j] = true;
            }
            mixed.dedup_by_key(|j| partial.get(*j).map(|m| std::ptr::from_ref(m.fk)));
            let _at = self.diag.at(m.span);
            if mixed.len() > 1 {
                let keys: Vec<String> = mixed
                    .iter()
                    .map(|&j| list(&partial[j].fk.columns))
                    .collect();
                let compared: Vec<String> = mixed
                    .iter()
                    .flat_map(|&j| {
                        let m = partial[j];
                        m.columns.iter().map(move |(at, other, _)| {
                            format!(
                                "{} = {}.{}",
                                m.fk.columns[*at],
                                shown(&other.reference),
                                other.name
                            )
                        })
                    })
                    .collect();
                self.diag.record(
                    Rule::ForeignKeyMismatch,
                    format!(
                        "{} {} mixed: {}",
                        short(m.table),
                        keys.join(" and "),
                        compared.join(", ")
                    ),
                );
                continue;
            }
            let mut compared: Vec<&str> = m
                .columns
                .iter()
                .map(|(at, _, _)| m.fk.columns[*at].as_str())
                .collect();
            compared.sort_unstable();
            compared.dedup();
            self.diag.record(
                Rule::ForeignKeyMismatch,
                format!(
                    "{} {} references {} {}, compared with {} on {} only",
                    short(m.table),
                    list(&m.fk.columns),
                    short(&m.fk.table),
                    list(&m.fk.referred),
                    shown(&m.columns[0].1.reference),
                    compared.join(", ")
                ),
            );
        }
    }

    fn across_rows(&self, m: &Match) -> bool {
        if m.rows().len() < 2 || m.shared() && !m.covers_the_key() {
            return false;
        }
        let compared: Vec<String> = m
            .columns
            .iter()
            .map(|(_, other, _)| format!("{}.{}", shown(&other.reference), other.name))
            .collect();
        let _at = self.diag.at(m.span);
        self.diag.record(
            Rule::ForeignKeyMismatch,
            format!(
                "{} {} references one {} row, compared with {}",
                short(m.table),
                list(&m.fk.columns),
                short(&m.fk.table),
                compared.join(" and ")
            ),
        );
        true
    }
}

pub(super) struct Enclosing<'a> {
    parent: Option<Rc<Enclosing<'a>>>,
    equal: Vec<[(Span, &'a str); 2]>,
    pinned: Vec<(Span, &'a str, String)>,
}

const ENCLOSED: usize = 64;

struct Enclosed<'g> {
    held: Held<'g>,
    scope: Rc<Scope>,
}

impl Enclosed<'_> {
    fn with<'h>(
        &'h self,
        ons: &BTreeSet<usize>,
    ) -> impl Fn((&'h str, &'h str), (&'h str, &'h str)) -> bool + 'h {
        let equal = self.held.with(ons);
        move |a, b| equal(node(&self.scope, a), node(&self.scope, b))
    }
}

fn node<'x>(scope: &Scope, (row, column): (&'x str, &'x str)) -> Node<'x> {
    source(scope, row).map_or(Node::Column(row, column), |span| Node::Source(span, column))
}

fn source(scope: &Scope, row: &str) -> Option<Span> {
    let span = scope.get(scope.position(row)?)?.span;
    (span != Span::empty()).then_some(span)
}

impl<'s> Analyzer<'s> {
    pub(super) fn enclose(&mut self, select: &Select, scope: &Scope) {
        let mut terms: Vec<&Expr> = inner_ons(&select.from)
            .into_iter()
            .map(|(_, on)| on)
            .collect();
        terms.extend(&select.selection);
        terms.extend(&select.having);
        self.enclosing = self.enclosed_by(self.enclosing.clone(), terms, scope);
    }

    pub(super) fn enclosed_by<'e>(
        &self,
        parent: Option<Rc<Enclosing<'s>>>,
        terms: impl IntoIterator<Item = &'e Expr>,
        scope: &Scope,
    ) -> Option<Rc<Enclosing<'s>>> {
        if !self.diag.enabled() || !self.judges_names() {
            return parent;
        }
        let located = |expr: &Expr| {
            let column = self.locate(expr, scope, "")?;
            let home = match scope.reads(&column.row) {
                true => scope,
                false => &self.outer,
            };
            Some((source(home, &column.row)?, column.name))
        };
        let (mut equal, mut pinned) = (Vec::new(), Vec::new());
        for term in terms.into_iter().flat_map(conjuncts) {
            match equality(term, located) {
                Some(Equality::Columns(a, b)) => equal.push([a, b]),
                Some(Equality::Pinned((span, column), value)) => pinned.push((span, column, value)),
                None => {}
            }
        }
        if equal.is_empty() && pinned.is_empty() {
            return parent;
        }
        Some(Rc::new(Enclosing {
            parent,
            equal,
            pinned,
        }))
    }

    fn enclosed<'g>(
        &'g self,
        group: &'g Group<'s, '_>,
        scope: &Scope,
        reach: &Reach,
    ) -> Enclosed<'g> {
        let scope = scope.with_outer(&self.outer);
        let node = |row: &'g str, column: &'g str| node(&scope, (row, column));
        let mut held = Held::of(group.equalities(node), reach);
        let classes = &mut held.everywhere;
        let mut budget = ENCLOSED;
        let mut level = self.enclosing.as_deref();
        while let Some(enclosing) = level {
            let size = enclosing.equal.len() + enclosing.pinned.len();
            if size > budget {
                break;
            }
            budget -= size;
            for &[(a, column), (b, other)] in &enclosing.equal {
                classes.union(Node::Source(a, column), Node::Source(b, other));
            }
            for (span, column, value) in &enclosing.pinned {
                classes.union(Node::Source(*span, column), Node::Value(value));
            }
            level = enclosing.parent.as_deref();
        }
        Enclosed { held, scope }
    }
}

#[derive(Clone)]
struct Match<'s, 'n, 'g> {
    row: Name<'n>,
    table: &'s str,
    siblings: &'g [&'s ForeignKey],
    outer: bool,
    fk: &'s ForeignKey,
    columns: Vec<(usize, &'g Column<'s, 'n>, usize)>,
    span: Span,
}

impl<'s, 'n, 'g> Match<'s, 'n, 'g> {
    fn rows(&self) -> Vec<&str> {
        let mut rows: Vec<&str> = self.columns.iter().map(|(_, c, _)| &*c.row).collect();
        rows.sort_unstable();
        rows.dedup();
        rows
    }

    fn by_row(&self) -> Vec<Self> {
        let mut rows = BTreeMap::<&str, Vec<_>>::new();
        for column in &self.columns {
            rows.entry(&column.1.row).or_default().push(*column);
        }
        rows.into_values()
            .map(|columns| Self {
                row: self.row.clone(),
                columns,
                ..*self
            })
            .collect()
    }

    fn whole_or_all(&self, judged: impl Fn(&Self) -> Vec<(Self, bool)>) -> Vec<(Self, bool)> {
        let rows = self.by_row();
        if rows.len() > 1 {
            let whole: Vec<_> = (rows.iter().map(&judged))
                .filter(|judged| judged.iter().all(|(_, whole)| *whole))
                .flatten()
                .collect();
            if !whole.is_empty() {
                return whole;
            }
        }
        judged(self)
    }

    fn judged(
        &self,
        group: &'g Group<'s, 'n>,
        reach: &Reach<'g>,
        complete: impl Fn(&Self, &BTreeSet<usize>) -> bool,
    ) -> Vec<(Self, bool)> {
        let mut homes = BTreeMap::<On, Vec<_>>::new();
        let compared =
            (self.columns.iter()).filter_map(|column| Some((column, group.pairs.get(column.2)?)));
        for (column, pair) in compared {
            let home = pair.on.filter(|on| !reach.everywhere(*on));
            homes.entry(home).or_default().push((column, pair));
        }
        let mut judged = Vec::new();
        for (home, compared) in &homes {
            let rows = (compared.iter().filter_map(|(_, pair)| pair.keys.as_ref()))
                .flat_map(|pair| [&*pair.left.row, &*pair.right.row])
                .collect();
            let Some(ons) = reach.ons(rows, *home) else {
                continue;
            };
            let held = std::iter::once(None).chain(ons.iter().copied().map(Some));
            let held: Vec<_> = held.filter_map(|on| homes.get(&on)).flatten().collect();
            let mut found = self.clone();
            found.columns = held.iter().map(|(column, _)| **column).collect();
            found.columns.sort_by_key(|(_, _, index)| *index);
            let first = found.columns.first().and_then(|c| group.pairs.get(c.2));
            found.span = first.map_or(found.span, |first| first.span);
            let whole = complete(&found, &ons);
            let faulty = !whole || found.rows().len() > 1;
            judged.push((*home, ons, faulty, (found, whole)));
            if home.is_none() && faulty {
                break;
            }
        }
        let faulty: BTreeSet<usize> = (judged.iter())
            .filter_map(|(home, _, faulty, _)| home.filter(|_| *faulty))
            .collect();
        judged
            .into_iter()
            .filter(|(home, ons, ..)| {
                ons.iter()
                    .all(|on| Some(*on) == *home || !faulty.contains(on))
            })
            .map(|(.., judged)| judged)
            .collect()
    }

    fn complete<'m>(
        &'m self,
        group: &Group,
        holds: impl Fn(On) -> bool,
        equal: impl Fn((&'m str, &'m str), (&'m str, &'m str)) -> bool,
    ) -> bool {
        let other = &*self.columns[0].1.row;
        let null = |column: &String| {
            group
                .nulls
                .iter()
                .any(|(on, (r, c))| *r == self.row && **c == **column && holds(*on))
        };
        self.fk.columns.iter().any(null)
            || self.fk.columns.iter().enumerate().all(|(at, column)| {
                self.columns.iter().any(|(i, _, _)| *i == at)
                    || self
                        .fk
                        .referred
                        .get(at)
                        .is_some_and(|referred| equal((&self.row, column), (other, referred)))
            })
    }

    fn selects_rest(&self, projected: &[RowColumn]) -> bool {
        let other = &self.columns[0].1.row;
        self.fk.referred.iter().enumerate().all(|(at, referred)| {
            self.columns.iter().any(|(i, _, _)| *i == at)
                || projected
                    .iter()
                    .any(|(row, column)| row == other && **column == **referred)
        })
    }

    fn covers_the_key(&self) -> bool {
        let compared: BTreeSet<usize> = self.columns.iter().map(|(at, _, _)| *at).collect();
        compared.len() == self.fk.columns.len()
    }

    fn shared(&self) -> bool {
        self.columns.iter().all(|(at, _, _)| {
            let column = &self.fk.columns[*at];
            self.siblings
                .iter()
                .any(|fk| !std::ptr::eq(*fk, self.fk) && fk.columns.contains(column))
        })
    }
}

fn short(table: &str) -> &str {
    table.rsplit('.').next().unwrap_or(table)
}

fn list(columns: &[String]) -> String {
    format!("({})", columns.join(", "))
}

struct Reader<'r, 's> {
    analyzer: &'r Analyzer<'s>,
    scope: &'r Scope,
    outer: &'r OuterOns,
    subqueries: usize,
    groups: Vec<Group<'s, 'r>>,
    spans: FxHashMap<*const Expr, Span>,
}

impl<'r, 's> Reader<'r, 's> {
    fn span(&mut self, expr: &Expr) -> Span {
        if let Some(span) = self.spans.get(&std::ptr::from_ref(expr)) {
            return *span;
        }
        let mut chain = Vec::new();
        let mut first = expr;
        while let Some((left, rest)) = chained(first) {
            chain.push((std::ptr::from_ref(first), rest));
            first = left;
        }
        let keep = chain.len() > 1;
        let mut span = first.span();
        for (node, rest) in chain.into_iter().rev() {
            span = span.union(&rest);
            if keep {
                self.spans.insert(node, span);
            }
        }
        span
    }

    fn conjunction(&mut self, terms: Vec<(On, &'r Expr)>, group: &mut Group<'s, 'r>) {
        let (mut branches, mut lists) = (Vec::new(), Vec::new());
        let mut alternatives = Vec::new();
        let sole = terms.len() == 1;
        for (on, term) in terms {
            group.on = on;
            let split = matches!(term, Expr::BinaryOp { op, .. } if *op == BinaryOperator::Or);
            if !self.outer.is_empty() && !(sole && split) {
                let (analyzer, scope) = (self.analyzer, self.scope);
                let present = rejecting_null(term, &|column| analyzer.row_of(column, scope));
                group
                    .present
                    .extend(present.into_iter().map(|row| (on, row)));
            }
            match term {
                Expr::BinaryOp {
                    left,
                    op: BinaryOperator::Or,
                    right,
                } => branches.extend([(on, left), (on, right)]),
                Expr::In {
                    expr,
                    target: InTarget::List(list),
                    ..
                } if list.len() != 1 => lists.push((on, (expr, list, term.span()))),
                _ if self.comparison(term, group, &mut alternatives) => {
                    self.groups.append(&mut alternatives);
                }
                _ => {
                    group.unread.push(self.rows(&[term]));
                    let _ = term.visit(&mut Nested {
                        reader: self,
                        queries: 0,
                    });
                }
            }
        }
        group.split |=
            !branches.is_empty() || lists.iter().any(|(_, (_, list, _))| !list.is_empty());
        for (on, branch) in branches {
            group.on = on;
            let _at = self.analyzer.diag.at(self.span(branch));
            let mut alternative = group.alternative();
            let terms = conjuncts(branch).into_iter().map(|term| (on, term));
            self.conjunction(terms.collect(), &mut alternative);
            self.groups.push(alternative);
        }
        for (on, (expr, list, span)) in lists {
            group.on = on;
            let _at = self.analyzer.diag.at(span);
            self.in_list(expr, list, group, &mut alternatives);
            self.groups.append(&mut alternatives);
        }
    }

    fn comparison<'g>(
        &mut self,
        expr: &'g Expr,
        group: &mut Group<'s, 'g>,
        alternatives: &mut Vec<Group<'s, 'g>>,
    ) -> bool
    where
        'r: 'g,
    {
        let span = self.span(expr);
        let _at = self.analyzer.diag.at(span);
        match expr {
            Expr::BinaryOp {
                left,
                op: op @ (BinaryOperator::Eq | BinaryOperator::NotEq),
                right,
            } => self.compare(left, right, *op == BinaryOperator::Eq, span, group),
            Expr::IsNotDistinctFrom(left, right) => {
                self.compare(left, right, true, span, group);
            }
            Expr::IsDistinctFrom(left, right) => {
                self.compare(left, right, false, span, group);
            }
            Expr::In {
                expr: left,
                target: InTarget::List(list),
                negated,
                ..
            } => match list.as_slice() {
                [item] => self.compare(left, item, !negated, span, group),
                _ => self.in_list(left, list, group, alternatives),
            },
            Expr::In {
                expr: left,
                target: InTarget::Subquery(subquery),
                ..
            } => self.subquery(left, subquery, group),
            Expr::IsNull(column) => {
                if let Some(column) = self.analyzer.locate(column, self.scope, "") {
                    group
                        .nulls
                        .push((group.on, (column.row, Cow::Borrowed(column.name))));
                }
            }
            _ => return false,
        }
        true
    }

    fn in_list<'g>(
        &self,
        left: &'g Expr,
        list: &'g [Expr],
        group: &Group<'s, 'g>,
        alternatives: &mut Vec<Group<'s, 'g>>,
    ) where
        'r: 'g,
    {
        let paired = matches!(strip(left), Expr::Tuple(_))
            || self.analyzer.locate(left, self.scope, "").is_some();
        if group.pairs.is_empty() && !paired {
            return;
        }
        let first = left.span();
        for item in list {
            let mut alternative = group.alternative();
            let span = first.union(&item.span());
            self.compare(left, item, false, span, &mut alternative);
            alternatives.push(alternative);
        }
    }

    fn compare<'g>(
        &self,
        left: &'g Expr,
        right: &'g Expr,
        pin: bool,
        span: Span,
        group: &mut Group<'s, 'g>,
    ) where
        'r: 'g,
    {
        match (strip(left), strip(right)) {
            (Expr::Tuple(lefts), Expr::Tuple(rights)) if lefts.len() == rights.len() => {
                for (left, right) in lefts.iter().zip(rights) {
                    let span = left.span().union(&right.span());
                    self.compare(left, right, pin, span, group);
                }
                return;
            }
            (Expr::Tuple(_), _) | (_, Expr::Tuple(_)) => return,
            _ => {}
        }
        let (analyzer, scope) = (self.analyzer, self.scope);
        match (
            analyzer.locate(left, scope, ""),
            analyzer.locate(right, scope, ""),
        ) {
            (Some(left), Some(right)) => {
                if pin {
                    let left = (left.row.clone(), Cow::Borrowed(left.name));
                    let right = (right.row.clone(), Cow::Borrowed(right.name));
                    group.equal.push((group.on, [left, right]));
                }
                group.compare(analyzer.compared(left, right, span));
            }
            (a, b) => match constant_of(a, right).or_else(|| constant_of(b, left)) {
                Some((column, value)) => group.pinned.extend(
                    pinned(pin, value)
                        .map(|v| (group.on, (column.row, Cow::Borrowed(column.name)), v)),
                ),
                None if group.split => {}
                None => group.unread.push(self.rows(&[left, right])),
            },
        }
    }

    fn rows<'g>(&self, exprs: &[&Expr]) -> Vec<Name<'g>> {
        let mut rows = Rows {
            reader: self,
            queries: 0,
            rows: Vec::new(),
        };
        for expr in exprs {
            let _ = expr.visit(&mut rows);
        }
        rows.rows
    }

    fn subquery<'g>(&mut self, expr: &'g Expr, subquery: &Query, group: &mut Group<'s, 'g>)
    where
        'r: 'g,
    {
        let SetExpr::Select(inner) = subquery.body.as_ref() else {
            return;
        };
        let Some(selected) = inner
            .projection
            .iter()
            .map(|item| match item {
                SelectItem::UnnamedExpr(column)
                | SelectItem::ExprWithAlias { expr: column, .. } => Some(column),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
        else {
            return;
        };
        let outer: Vec<&Expr> = match strip(expr) {
            Expr::Tuple(columns) => columns.iter().collect(),
            column => vec![column],
        };
        if outer.len() != selected.len() {
            return;
        }
        let mut quiet = self.analyzer.correlated(self.scope);
        quiet.diag = Diagnostics::default();
        let Ok((analyzer, inner_scope)) = quiet.scope_of(&inner.from);
        self.subqueries += 1;
        let row = format!("{}#", self.subqueries);
        for (left, right) in outer.into_iter().zip(selected) {
            let span = left.span().union(&right.span());
            if let (Some(left), Some(right)) = (
                self.analyzer.locate(left, self.scope, ""),
                analyzer
                    .locate(right, &inner_scope, &row)
                    .map(Located::into_owned),
            ) {
                group.compare(self.analyzer.compared(left, right, span));
            }
        }
        let located = |expr: &Expr| {
            let column = analyzer.locate(expr, &inner_scope, &row)?.into_owned();
            Some((column.row, Cow::Borrowed(column.name)))
        };
        for term in inner.selection.iter().flat_map(conjuncts) {
            match equality(term, located) {
                Some(Equality::Columns(a, b)) => group.equal.push((group.on, [a, b])),
                Some(Equality::Pinned(column, value)) => {
                    group.pinned.push((group.on, column, value));
                }
                None => {}
            }
        }
    }
}

fn chained(expr: &Expr) -> Option<(&Expr, Span)> {
    match expr {
        Expr::Like {
            expr: left,
            pattern: right,
            ..
        }
        | Expr::ILike {
            expr: left,
            pattern: right,
            ..
        }
        | Expr::SimilarTo {
            expr: left,
            pattern: right,
            ..
        }
        | Expr::AtTimeZone {
            timestamp: left,
            time_zone: right,
        }
        | Expr::AllOp { left, right, .. }
        | Expr::AnyOp { left, right, .. }
        | Expr::IsNotDistinctFrom(left, right)
        | Expr::IsDistinctFrom(left, right)
        | Expr::BinaryOp { left, right, .. } => Some((left, right.span())),
        Expr::Between {
            expr: left,
            low,
            high,
            ..
        } => Some((left, low.span().union(&high.span()))),
        Expr::IsNull(left)
        | Expr::IsNotNull(left)
        | Expr::IsTrue(left)
        | Expr::IsNotTrue(left)
        | Expr::IsFalse(left)
        | Expr::IsNotFalse(left)
        | Expr::IsUnknown(left)
        | Expr::IsNotUnknown(left)
        | Expr::Cast { expr: left, .. } => Some((left, Span::empty())),
        Expr::In {
            expr: left,
            target: InTarget::List(list),
            ..
        } => Some((left, Span::union_iter(list.iter().map(Spanned::span)))),
        _ => None,
    }
}

enum Equality<T> {
    Columns(T, T),
    Pinned(T, String),
}

fn equality<'e, T>(term: &'e Expr, located: impl Fn(&'e Expr) -> Option<T>) -> Option<Equality<T>> {
    let (left, right) = equal_sides(term)?;
    match (located(left), located(right)) {
        (Some(a), Some(b)) => Some(Equality::Columns(a, b)),
        (a, b) => {
            let (column, value) = constant_of(a, right).or_else(|| constant_of(b, left))?;
            Some(Equality::Pinned(column, pinned(true, value)?))
        }
    }
}

fn constant_of<T>(column: Option<T>, expr: &Expr) -> Option<(T, &ValueWithSpan)> {
    match strip(expr) {
        Expr::Value(value) => Some((column?, value)),
        _ => None,
    }
}

fn pinned(pin: bool, value: &ValueWithSpan) -> Option<String> {
    match &value.value {
        Value::Null => None,
        Value::Placeholder(p) if p == "?" || p == "%s" => None,
        _ => pin.then(|| value.to_string()),
    }
}

struct Nested<'r, 'a, 's> {
    reader: &'r mut Reader<'a, 's>,
    queries: usize,
}

impl Visitor for Nested<'_, '_, '_> {
    type Break = ();

    fn pre_visit_query(&mut self, _query: &Query) -> ControlFlow<()> {
        self.queries += 1;
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _query: &Query) -> ControlFlow<()> {
        self.queries -= 1;
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        if self.queries == 0 {
            let mut group = Group {
                split: true,
                ..Group::default()
            };
            let mut alternatives = Vec::new();
            if self.reader.comparison(expr, &mut group, &mut alternatives) {
                for group in alternatives.into_iter().chain([group]) {
                    self.reader.groups.push(group.into_owned());
                }
            }
        }
        ControlFlow::Continue(())
    }
}

struct Rows<'r, 'a, 's, 'g> {
    reader: &'r Reader<'a, 's>,
    queries: usize,
    rows: Vec<Name<'g>>,
}

impl Visitor for Rows<'_, '_, '_, '_> {
    type Break = ();

    fn pre_visit_query(&mut self, _query: &Query) -> ControlFlow<()> {
        self.queries += 1;
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _query: &Query) -> ControlFlow<()> {
        self.queries -= 1;
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        if self.queries == 0 {
            if let Expr::Identifier(_) | Expr::CompoundIdentifier(_) = expr {
                let (analyzer, scope) = (self.reader.analyzer, self.reader.scope);
                self.rows.extend(
                    analyzer
                        .locate(expr, scope, "")
                        .map(|column| Cow::Owned(column.row.into_owned())),
                );
            }
        }
        ControlFlow::Continue(())
    }
}
