use std::fmt::Write as _;

use super::{applies_to, versions, Extension, Rule, Types, DIALECTS, RELATIONS, TYPES};

fn states() -> usize {
    TYPES.names.len() + 2
}

struct Production<'r> {
    index: usize,
    rule: &'r Rule,
    dialects: String,
}

impl Production<'_> {
    fn is_read_in(&self, dialect: &str) -> bool {
        self.dialects.is_empty() || self.dialects.split(", ").any(|known| known == dialect)
    }

    fn is_gated(&self, dialect: &str) -> bool {
        let spec = DIALECTS
            .iter()
            .find(|(_, path)| *path == dialect)
            .and_then(|(name, _)| self.rule.def.versions.get(*name));
        let limited = spec
            .and_then(|spec| versions(spec))
            .is_some_and(|(since, before)| since.iter().any(|part| *part != 0) || before.is_some());
        self.rule.extension != 0 || limited
    }

    fn is_total(&self, dialect: &str) -> bool {
        self.rule.shape.left.is_none() && self.rule.shape.right.is_none() && !self.is_gated(dialect)
    }
}

fn admits(types: &Types, state: usize) -> bool {
    let Some(types) = types else { return true };
    match TYPES.names.get(state) {
        None => types.known && state == TYPES.names.len(),
        Some(name) => {
            types.known
                || types.types.contains(name.as_str())
                || (name == "ARRAY<INT>" && types.types.contains("ARRAY"))
        }
    }
}

struct Classes {
    of: Vec<usize>,
    members: Vec<usize>,
}

fn classes(live: &[&Production<'_>], side: fn(&Rule) -> &Types) -> Classes {
    let mut signatures: Vec<Vec<bool>> = Vec::new();
    let mut members = Vec::new();
    let of = (0..states())
        .map(|state| {
            let signature = live.iter().map(|p| admits(side(p.rule), state)).collect();
            let class = intern(&mut signatures, signature);
            if class == members.len() {
                members.push(state);
            }
            class
        })
        .collect();
    Classes { of, members }
}

fn intern<T: PartialEq>(pool: &mut Vec<T>, item: T) -> usize {
    pool.iter()
        .position(|known| *known == item)
        .unwrap_or_else(|| {
            pool.push(item);
            pool.len() - 1
        })
}

#[derive(Default)]
struct Pool {
    chains: Vec<usize>,
    starts: Vec<(Vec<usize>, usize)>,
    maps: Vec<Vec<usize>>,
    cells: Vec<Vec<usize>>,
    automata: Vec<String>,
}

const END: usize = u16::MAX as usize;

impl Pool {
    fn chain<'p, 'r: 'p>(
        &mut self,
        dialect: &str,
        tried: impl Iterator<Item = &'p Production<'r>>,
    ) -> usize {
        let mut chain = Vec::new();
        for production in tried {
            chain.push(production.index);
            if !production.is_gated(dialect) {
                break;
            }
        }
        if let Some((_, start)) = self.starts.iter().find(|(known, _)| *known == chain) {
            return *start;
        }
        let start = self.chains.len();
        self.chains.extend(chain.iter().copied().chain([END]));
        self.starts.push((chain, start));
        start
    }

    fn automaton(&mut self, dialect: &str, productions: &[Production<'_>]) -> usize {
        let live: Vec<&Production<'_>> =
            (productions.iter().filter(|p| p.is_read_in(dialect))).collect();
        let left = classes(&live, |rule| &rule.shape.left);
        let right = classes(&live, |rule| &rule.shape.right);
        let mut cells = Vec::new();
        for &l in &left.members {
            for &r in &right.members {
                let fits = |p: &&&Production<'_>| {
                    admits(&p.rule.shape.left, l) && admits(&p.rule.shape.right, r)
                };
                cells.push(self.chain(dialect, live.iter().filter(fits).copied()));
            }
        }
        let given = |side: usize, state: usize| {
            live.iter().copied().filter(move |p| match side {
                0 => p.rule.shape.parameter(0).is_some() && admits(&p.rule.shape.right, state),
                _ => p.rule.shape.parameter(1).is_some() && admits(&p.rule.shape.left, state),
            })
        };
        let lefts: Vec<usize> = (right.members.iter())
            .map(|&state| self.chain(dialect, given(0, state)))
            .collect();
        let rights: Vec<usize> = (left.members.iter())
            .map(|&state| self.chain(dialect, given(1, state)))
            .collect();
        let text = format!(
            "Automaton {{ left: &MAP_{}, right: &MAP_{}, width: {}, cells: CELLS_{}, \
             left_parameters: CELLS_{}, right_parameters: CELLS_{}, agreed: {} }}",
            intern(&mut self.maps, left.of),
            intern(&mut self.maps, right.of),
            right.members.len(),
            intern(&mut self.cells, cells),
            intern(&mut self.cells, lefts),
            intern(&mut self.cells, rights),
            agreed(dialect, &live),
        );
        intern(&mut self.automata, text)
    }

    fn tables(&self) -> String {
        let mut out = String::new();
        for (at, map) in self.maps.iter().enumerate() {
            let _ = writeln!(out, "static MAP_{at}: [u8; STATES] = {map:?};");
        }
        for (at, cells) in self.cells.iter().enumerate() {
            let _ = writeln!(out, "static CELLS_{at}: &[u16] = &{cells:?};");
        }
        let _ = writeln!(out, "static CHAINS: &[u16] = &{:?};", self.chains);
        let _ = writeln!(
            out,
            "static AUTOMATA: &[Automaton] = &[\n{}];",
            self.automata.join(",\n")
        );
        out
    }
}

fn agreed(dialect: &str, live: &[&Production<'_>]) -> usize {
    let nullability = |p: &&Production<'_>| p.rule.shape.nullability.clone();
    let all = live.first().map(nullability);
    match (live.first(), live.last()) {
        (Some(first), Some(last))
            if last.is_total(dialect) && live.iter().all(|p| Some(nullability(p)) == all) =>
        {
            first.index
        }
        _ => END,
    }
}

fn dialect_paths(extensions: &[Extension]) -> Vec<&str> {
    let mut paths: Vec<&str> = DIALECTS.iter().map(|(_, path)| *path).collect();
    for (path, _) in extensions {
        intern(&mut paths, path);
    }
    paths
}

pub(super) fn symbols(
    entries: &[(&str, &Rule)],
    rules: &[&Rule],
    extensions: &[Extension],
) -> String {
    let dialects = dialect_paths(extensions);
    let mut pool = Pool::default();
    let (mut binary, mut custom, mut prefix) = (String::new(), String::new(), String::new());
    let mut relations = String::new();
    let mut at = 0;
    for named in entries.chunk_by(|(a, _), (b, _)| a == b) {
        let Some((name, _)) = named.first() else {
            continue;
        };
        let productions: Vec<Production<'_>> = (named.iter().zip(at..))
            .map(|((name, rule), index)| Production {
                index,
                rule,
                dialects: applies_to(name, rule, rules, extensions),
            })
            .collect();
        at += named.len();
        let by_dialect: Vec<usize> = (dialects.iter().chain(&[""]))
            .map(|dialect| pool.automaton(dialect, &productions))
            .collect();
        let symbol = format!(
            "Symbol {{ reads_left: {}, reads_right: {}, by_dialect: {by_dialect:?} }}",
            named.iter().any(|(_, rule)| rule.shape.left.is_some()),
            named.iter().any(|(_, rule)| rule.shape.right.is_some()),
        );
        if let Some((_, relation)) = RELATIONS.iter().find(|(known, _)| known == name) {
            let _ = writeln!(
                relations,
                "\npub(crate) static {relation}: Symbol = {symbol};"
            );
            continue;
        }
        let symbol = format!("Some(&{symbol})");
        let _ = match (name.strip_prefix("Prefix:"), name.strip_prefix("Custom:")) {
            (Some(op), _) => writeln!(prefix, "        UnaryOperator::{op} => {symbol},"),
            (_, Some(op)) => writeln!(custom, "        {op:?} => {symbol},"),
            _ => writeln!(binary, "        BinaryOperator::{name} => {symbol},"),
        };
    }
    let indexes: String = (dialects.iter().enumerate())
        .map(|(at, path)| format!("        {path} => {at},\n"))
        .collect();
    format!(
        "pub(crate) fn symbol(op: &BinaryOperator) -> Option<&'static Symbol> {{\n    match op {{\n{binary}        \
         BinaryOperator::Custom(name) => custom_symbol(name),\n        \
         BinaryOperator::PGCustomBinaryOperator(parts) => custom_symbol(parts.last()?.trim_matches('\"')),\n        \
         _ => None,\n    }}\n}}\n\n\
         fn custom_symbol(name: &str) -> Option<&'static Symbol> {{\n    match name {{\n{custom}        _ => None,\n    }}\n}}\n\n\
         pub(crate) fn prefix_symbol(op: &UnaryOperator) -> Option<&'static Symbol> {{\n    match op {{\n{prefix}        _ => None,\n    }}\n}}\n\n\
         const STATES: usize = {};\nconst DIALECTS: usize = {};\n\n\
         fn dialect_index(dialect: SqlDialect) -> usize {{\n    match dialect {{\n{indexes}        _ => {},\n    }}\n}}\n{relations}\n{}",
        states(),
        dialects.len() + 1,
        dialects.len(),
        pool.tables(),
    )
}
