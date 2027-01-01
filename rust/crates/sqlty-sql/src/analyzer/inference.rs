use sqlparser::ast::{BinaryOperator, UnaryOperator};

use super::dialect::SqlDialect;
use super::sql_type::type_base;
use super::versions::release;
use crate::catalog::Server;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RuleType {
    Sql(&'static str),
    Any,
    Unknown,
    Left,
    Right,
    Common,
    Appended,
    Promote,
    PromoteToDecimal,
    PromoteLeft,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RuleNullability {
    Operands,
    Nullable,
    NonNull,
    ShortCircuit,
    NonzeroDivisor,
}

/// An inference rule as `sqlty check --explain` reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuleRef {
    /// Unique, such as `postgres.json.arrow-jsonb`.
    pub id: &'static str,
    /// The documentation the rule follows: name, version and section.
    pub reference: &'static str,
    /// Why the rule types the operator or function so, in one sentence.
    pub reasoning: &'static str,
    references: References,
    server: Option<(SqlDialect, u32)>,
}

impl RuleRef {
    fn new(id: &'static str, reasoning: &'static str, references: References) -> Self {
        Self {
            id,
            reference: references.all,
            reasoning,
            references,
            server: None,
        }
    }

    pub(crate) fn for_server(self, dialect: SqlDialect, oldest: u32) -> Self {
        Self {
            reference: self
                .references
                .of(dialect)
                .map_or(self.references.all, |cited| cited.text),
            server: Some((dialect, oldest)),
            ..self
        }
    }

    /// The URL of the documentation page the rule follows, for the dialect it was read in
    /// and the oldest server version its database allows (`r[sql.docs-version]`); `None`
    /// when the rule does not cite that dialect.
    #[must_use]
    pub fn docs(&self) -> Option<String> {
        let (dialect, oldest) = self.server?;
        let cited = self.references.of(dialect)?;
        Some(crate::docs::link(dialect, cited.docs, cited.since, oldest))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct References {
    pub(crate) all: &'static str,
    pub(crate) each: &'static [Cited],
}

impl References {
    fn of(&self, dialect: SqlDialect) -> Option<&'static Cited> {
        self.each.iter().find(|cited| cited.dialect == dialect)
    }

    fn hold(&self, dialect: SqlDialect, oldest: u32) -> bool {
        oldest == 0
            || self
                .of(dialect)
                .is_none_or(|cited| cited.since <= oldest && oldest < cited.before)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cited {
    pub(crate) dialect: SqlDialect,
    pub(crate) text: &'static str,
    pub(crate) docs: &'static str,
    pub(crate) since: u32,
    pub(crate) before: u32,
}

pub(crate) fn extension_name(bit: u32) -> Option<&'static str> {
    EXTENSION_NAMES.get(bit.trailing_zeros() as usize).copied()
}

#[derive(Debug)]
pub(crate) struct BinaryRule {
    pub(crate) id: &'static str,
    pub(crate) references: References,
    pub(crate) reasoning: &'static str,
    pub(crate) result: RuleType,
    pub(crate) nullability: RuleNullability,
    left_parameter: Option<Parameter>,
    right_parameter: Option<Parameter>,
    extension: u32,
}

impl BinaryRule {
    fn holds(&self, dialect: SqlDialect, server: Server) -> bool {
        server.extensions.admit(self.extension) && self.references.hold(dialect, server.oldest)
    }

    pub(crate) fn explained(&self) -> RuleRef {
        RuleRef::new(self.id, self.reasoning, self.references)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Returns {
    Void,
    Arg(usize),
    Same(usize),
    Compared,
    Common,
    Elem(usize),
    ArrayOf(usize),
    FirstKnown,
    Branches(Guard),
    StrToDate(usize),
    DatePart(usize),
    Bound,
    Mean,
    Real,
    Scaled,
    Trunc(usize),
    DateAdd,
    TimestampAdd,
    Integral,
    Series,
    Text(usize),
    Random,
    Range(usize),
    Multirange(usize),
    Sequence(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Guard {
    Holds,
    Present,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FunctionType {
    Sql(&'static str),
    Any,
    Unknown,
    Code,
    Ordered,
    OrderedMean,
    OrderedMedian,
    Argument(usize),
    ArgumentAs(&'static str),
    Returns(Returns),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Aggregate {
    Values,
    Valued,
    Nullable,
    NonNull,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FunctionNullability {
    NonNull,
    Nullable,
    Aggregate(Aggregate),
    Strict,
    AllArguments,
    Fallback,
    Leading(usize),
    Branches,
    Code,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Parameter {
    Type(&'static str),
    Common,
}

#[derive(Debug)]
pub(crate) struct FunctionRule {
    pub(crate) id: &'static str,
    pub(crate) references: References,
    pub(crate) reasoning: &'static str,
    dialects: &'static [SqlDialect],
    argument: Option<u128>,
    second: Option<u128>,
    any: Option<u128>,
    any_from: usize,
    any_to: usize,
    parameters: &'static [Option<Parameter>],
    rest: Option<Parameter>,
    pub(crate) result: FunctionType,
    pub(crate) nullability: FunctionNullability,
    pub(crate) extension: u32,
}

impl FunctionRule {
    pub(crate) fn explained(&self) -> RuleRef {
        RuleRef::new(self.id, self.reasoning, self.references)
    }

    pub(crate) fn reads(&self, position: usize) -> bool {
        let predicate = if position == 0 {
            self.argument
        } else {
            self.second
        };
        let typed_by_first = matches!(
            self.result,
            FunctionType::ArgumentAs(_) | FunctionType::Code
        );
        predicate.is_some()
            || self.result == FunctionType::Argument(position)
            || (position == 0 && typed_by_first)
    }

    pub(crate) fn reads_all(&self) -> bool {
        self.any.is_some()
    }

    pub(crate) fn applies(
        &self,
        argument: Option<Operand>,
        second: Option<Operand>,
        all: &[Option<Operand>],
    ) -> bool {
        admits(self.argument, argument)
            && admits(self.second, second)
            && self.any.is_none_or(|_| {
                all.iter()
                    .take(self.any_to)
                    .skip(self.any_from)
                    .any(|&operand| admits(self.any, operand))
            })
    }
}

impl FunctionRule {
    pub(crate) fn parameter(&self, position: usize) -> Option<Parameter> {
        self.parameters.get(position).copied().unwrap_or(self.rest)
    }

    pub(crate) fn gives_parameters(&self) -> bool {
        self.rest.is_some() || self.parameters.iter().any(Option::is_some)
    }

    pub(crate) fn admits_others(
        &self,
        position: usize,
        operand: impl Fn(usize) -> Option<Operand>,
    ) -> bool {
        let admitted = |at: usize, types: Option<u128>| {
            at == position || types.is_none() || admits(types, operand(at))
        };
        admitted(0, self.argument) && admitted(1, self.second)
    }

    pub(crate) fn ignores_others(&self, position: usize) -> bool {
        (position == 0 || self.argument.is_none()) && (position == 1 || self.second.is_none())
    }

    pub(crate) fn flavored(&self) -> bool {
        let flavor = |dialect| matches!(dialect, &SqlDialect::MARIADB | &SqlDialect::COCKROACHDB);
        !self.dialects.is_empty() && self.dialects.iter().all(flavor)
    }

    fn covers(&self, dialect: SqlDialect) -> bool {
        self.dialects.is_empty() || self.dialects.contains(&dialect)
    }

    pub(crate) fn available(&self, dialect: SqlDialect, server: Server) -> bool {
        self.covers(dialect)
            && server.extensions.admit(self.extension)
            && self.references.hold(dialect, server.oldest)
    }
}

#[derive(Debug)]
pub(crate) struct RowsRule {
    dialects: &'static [SqlDialect],
    argument: Option<u128>,
    pub(crate) set: bool,
    pub(crate) shape: RowShape,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum RowShape {
    Columns(&'static [RowColumn]),
    Scalar { nullable: bool },
}

#[derive(Debug)]
pub(crate) struct RowColumn {
    pub(crate) name: &'static str,
    pub(crate) sql: Option<&'static str>,
    pub(crate) nullable: bool,
}

impl RowsRule {
    pub(crate) fn reads(&self) -> bool {
        self.argument.is_some()
    }

    pub(crate) fn applies(&self, argument: Option<Operand>) -> bool {
        admits(self.argument, argument)
    }
}

pub(crate) fn rows_rules(
    name: &str,
    dialect: SqlDialect,
) -> impl Iterator<Item = &'static RowsRule> + Clone {
    let found = ROWS.binary_search_by(|(known, _)| (*known).cmp(name)).ok();
    { found.and_then(|at| ROWS.get(at)).into_iter() }
        .flat_map(|(_, rules)| *rules)
        .filter(move |rule| rule.dialects.contains(&dialect))
}

pub(crate) fn agreed<T: PartialEq>(
    rules: &'static [FunctionRule],
    (dialect, server): (SqlDialect, Server),
    read: impl Fn(&FunctionRule) -> T,
) -> Option<&'static FunctionRule> {
    let available = || rules.iter().filter(|rule| rule.available(dialect, server));
    let first = available().next()?;
    available()
        .all(|rule| read(rule) == read(first))
        .then_some(first)
}

pub(crate) fn aggregate(name: &str, dialect: SqlDialect) -> Option<Aggregate> {
    function_rules(name)
        .iter()
        .filter(|rule| rule.covers(dialect))
        .find_map(|rule| match rule.nullability {
            FunctionNullability::Aggregate(aggregate) => Some(aggregate),
            _ => None,
        })
}

pub(crate) fn typed_by_rule(name: &str, dialect: SqlDialect, server: Server) -> bool {
    function_rules(name).iter().any(|rule| {
        rule.argument.is_none()
            && rule.second.is_none()
            && rule.any.is_none()
            && rule.available(dialect, server)
    }) || agreed(function_rules(name), (dialect, server), |rule| {
        rule.nullability
    })
    .is_some_and(|rule| rule.nullability == FunctionNullability::Strict)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Operand(u128);

impl Operand {
    pub(crate) const ABSENT: Self = Self(ABSENT);

    pub(crate) fn untyped(literal: Option<Self>) -> Self {
        Self(UNTYPED | literal.map_or(0, |Self(bits)| bits))
    }

    fn admitted(self) -> u128 {
        match self.0 {
            state @ (UNTYPED | ABSENT) => state,
            types => types | KNOWN,
        }
    }
}

impl TypeName {
    fn named(sql: &str) -> TypeName {
        let at = TYPE_NAMES.binary_search_by_key(&sql, |(name, _)| name);
        at.ok()
            .and_then(|at| TYPE_NAMES.get(at))
            .map_or(TypeName::Other, |(_, name)| *name)
    }

    pub(crate) fn text(self) -> Option<&'static str> {
        TYPE_NAMES.get(self as usize).map(|(text, _)| *text)
    }

    pub(crate) fn of(sql: &str) -> TypeName {
        TypeName::named(type_base(sql))
    }

    pub(crate) fn operand(self) -> Operand {
        Operand(match self {
            TypeName::Other => 0,
            name => 1 << name as u32,
        })
    }
}

impl Operand {
    pub(crate) fn of(sql: &str) -> Operand {
        Operand(TypeName::of(sql).operand().0 | TypeName::named(sql).operand().0)
    }
}

const END: u16 = u16::MAX;

#[derive(Debug)]
struct Automaton {
    left: &'static [u8; STATES],
    right: &'static [u8; STATES],
    width: usize,
    cells: &'static [u16],
    left_parameters: &'static [u16],
    right_parameters: &'static [u16],
    agreed: u16,
}

#[derive(Debug)]
pub(crate) struct Symbol {
    pub(crate) reads_left: bool,
    pub(crate) reads_right: bool,
    by_dialect: [u8; DIALECTS],
}

fn state(operand: Option<Operand>) -> usize {
    match operand {
        None => STATES - 1,
        Some(Operand(bits)) => bits.checked_ilog2().map_or(STATES - 2, |bit| bit as usize),
    }
}

fn chained(
    start: Option<&u16>,
    dialect: SqlDialect,
    server: Server,
) -> Option<&'static BinaryRule> {
    CHAINS
        .get(usize::from(*start?)..)?
        .iter()
        .take_while(|at| **at != END)
        .filter_map(|at| BINARY_RULES.get(usize::from(*at)))
        .find(|rule| rule.holds(dialect, server))
}

impl Symbol {
    fn automaton(&self, dialect: SqlDialect) -> Option<&'static Automaton> {
        AUTOMATA.get(usize::from(*self.by_dialect.get(dialect_index(dialect))?))
    }

    pub(crate) fn rule(
        &self,
        (dialect, server): (SqlDialect, Server),
        left: Option<Operand>,
        right: Option<Operand>,
    ) -> Option<&'static BinaryRule> {
        let automaton = self.automaton(dialect)?;
        let row = usize::from(*automaton.left.get(state(left))?);
        let column = usize::from(*automaton.right.get(state(right))?);
        let cell = automaton.cells.get(row * automaton.width + column);
        chained(cell, dialect, server)
    }

    pub(crate) fn related(
        &self,
        dialect: SqlDialect,
        left: Option<Operand>,
        right: Option<Operand>,
    ) -> Option<RuleType> {
        let rule = self.rule((dialect, Server::default()), left, right)?;
        Some(rule.result)
    }

    pub(crate) fn left_parameter(
        &self,
        (dialect, server): (SqlDialect, Server),
        right: Option<Operand>,
    ) -> Option<Parameter> {
        let automaton = self.automaton(dialect)?;
        let class = usize::from(*automaton.right.get(state(right))?);
        chained(automaton.left_parameters.get(class), dialect, server)?.left_parameter
    }

    pub(crate) fn right_parameter(
        &self,
        (dialect, server): (SqlDialect, Server),
        left: Option<Operand>,
    ) -> Option<Parameter> {
        let automaton = self.automaton(dialect)?;
        let class = usize::from(*automaton.left.get(state(left))?);
        chained(automaton.right_parameters.get(class), dialect, server)?.right_parameter
    }

    pub(crate) fn agreed(&self, dialect: SqlDialect) -> Option<&'static BinaryRule> {
        BINARY_RULES.get(usize::from(self.automaton(dialect)?.agreed))
    }
}

fn admits(types: Option<u128>, operand: Option<Operand>) -> bool {
    types.is_none_or(|types| operand.is_some_and(|operand| types & operand.admitted() != 0))
}

include!(concat!(env!("OUT_DIR"), "/inference_rules.rs"));

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
pub(super) mod tests {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    use super::*;
    use crate::catalog::Extensions;

    struct CountingAllocator;

    thread_local! {
        static COUNTING: Cell<bool> = const { Cell::new(false) };
        static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    }

    // SAFETY: every call is forwarded to the system allocator unchanged.
    unsafe impl GlobalAlloc for CountingAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            if COUNTING.with(Cell::get) {
                ALLOCATIONS.with(|count| count.set(count.get() + 1));
            }
            unsafe { System.alloc(layout) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: CountingAllocator = CountingAllocator;

    pub(crate) fn allocations(run: impl FnOnce()) -> usize {
        let before = ALLOCATIONS.with(Cell::get);
        COUNTING.with(|counting| counting.set(true));
        run();
        COUNTING.with(|counting| counting.set(false));
        ALLOCATIONS.with(Cell::get) - before
    }

    #[test]
    fn a_join_allocates_only_for_its_own_columns() {
        let tables: String = (0..=16)
            .map(|n| format!("CREATE TABLE t{n} (id INT PRIMARY KEY, next_id INT NOT NULL);"))
            .collect();
        let (schema, _) = crate::analyzer::load_schema_with_skipped(&tables, "postgres");
        let joined = |count: usize| {
            let joins: String = (1..=count)
                .map(|n| format!(" JOIN t{n} ON t{n}.id = t{}.next_id", n - 1))
                .collect();
            let sql = format!("SELECT t0.id FROM t0{joins}");
            let analyze =
                || drop(crate::analyzer::analyze_select(&sql, "postgres", Some(&schema)).unwrap());
            analyze();
            allocations(analyze)
        };
        let per_join = (joined(16) - joined(4)) / 12;
        assert!(per_join < 90, "{per_join} allocations per join");
    }

    #[test]
    fn rule_dispatch_does_not_allocate() {
        use BinaryOperator::*;
        let operators = [
            Plus,
            Minus,
            Divide,
            LongArrow,
            Arrow,
            StringConcat,
            Eq,
            AtArrow,
            Custom("<<=".to_string()),
        ];
        let dialects = [SqlDialect::POSTGRES, SqlDialect::MYSQL, SqlDialect::Sqlite];
        COUNTING.with(|counting| counting.set(true));
        let mut matched = 0;
        let jsonb = Some(Operand::of("JSONB"));
        for symbol in operators.iter().filter_map(symbol) {
            for dialect in dialects {
                let server = Server {
                    extensions: Extensions(1),
                    oldest: 0,
                };
                let at = (dialect, server);
                matched += usize::from(symbol.rule(at, Some(Operand::of("INT")), jsonb).is_some());
                matched += usize::from(symbol.left_parameter(at, jsonb).is_some());
                matched += usize::from(symbol.right_parameter(at, jsonb).is_some());
            }
        }
        for name in ["COUNT", "SUM", "AVG", "MIN", "UNKNOWN"] {
            for rule in function_rules(name) {
                matched += usize::from(rule.applies(
                    Some(Operand::of("SMALLINT")),
                    Some(Operand::of("TEXT")),
                    &[],
                ));
            }
        }
        COUNTING.with(|counting| counting.set(false));
        assert_eq!(ALLOCATIONS.with(Cell::get), 0);
        assert!(matched > 0);

        COUNTING.with(|counting| counting.set(true));
        drop(std::hint::black_box(vec![matched]));
        COUNTING.with(|counting| counting.set(false));
        assert_eq!(ALLOCATIONS.with(Cell::get), 1);
    }
}
