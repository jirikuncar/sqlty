//! Inference rules: the result type and nullability of operators, declared in
//! `rules/**/*.inference.toml` and compiled into static data by `build.rs`.
//!
//! A rule applies to an operator in some dialects (all when it lists none) and to operands
//! whose SQL types it lists (any when it lists none). Dialect rules are tried before the
//! ones in `rules/common/`, each in file order, and the first that applies is used. An
//! operator no rule covers is typed by the analyzer's code, as before rules existed.

use sqlparser::ast::{BinaryOperator, UnaryOperator};

use super::dialect::SqlDialect;
use super::functions::Returns;
use super::operators::type_base;

/// The result type of a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RuleType {
    /// A SQL type, such as `TEXT`.
    Sql(&'static str),
    /// Any value: `typing.Any`, with no SQL type.
    Any,
    /// Not known: the expression stays untyped.
    Unknown,
    /// The type of the left operand.
    Left,
    /// The type of the right operand.
    Right,
    /// The common type of both operands, as `CASE` and `UNION` unify them.
    Common,
    /// The wider of two numbers (`SMALLINT` < `INT` < `BIGINT` < `DECIMAL` < `REAL` <
    /// `DOUBLE`).
    Promote,
    /// [`RuleType::Promote`], and at least `DECIMAL`: MySQL's `/`.
    PromoteToDecimal,
    /// The canonical type of the left number's rank: a shift keeps its left operand's type.
    PromoteLeft,
}

/// How a rule's result can be NULL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RuleNullability {
    /// NULL when an operand is.
    Operands,
    /// Can be NULL whatever the operands are, such as a JSON member that is missing.
    Nullable,
    /// Never NULL.
    NonNull,
    /// `AND` and `OR`: [`RuleNullability::Operands`], the right side read under what the
    /// left one proves (true for `AND`, not true for `OR`).
    ShortCircuit,
    /// A division: NULL for a zero divisor, unless the divisor is a number other than zero;
    /// else [`RuleNullability::Operands`].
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
}

impl RuleRef {
    /// The rule with only the documentation of `dialect` as its reference, when the rule
    /// cites it; with every citation otherwise.
    #[must_use]
    pub fn for_dialect(self, dialect: SqlDialect) -> Self {
        let cited = self.references.each.iter().find(|(d, _)| *d == dialect);
        Self {
            reference: cited.map_or(self.references.all, |(_, text)| text),
            ..self
        }
    }
}

/// The documentation a rule cites, per dialect (`reference.postgres` in its file).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct References {
    /// Every citation, joined with `; `.
    pub(crate) all: &'static str,
    pub(crate) each: &'static [(SqlDialect, &'static str)],
}

/// The PostgreSQL extensions a schema creates, as a mask of [`extension_bit`]s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Extensions(pub(crate) u32);

impl Extensions {
    /// Whether a rule requiring the extension `bit` (0 for none) applies.
    fn admit(self, bit: u32) -> bool {
        bit == 0 || self.0 & bit != 0
    }
}

/// The extension of bit `bit`, for a message.
pub(crate) fn extension_name(bit: u32) -> Option<&'static str> {
    EXTENSION_NAMES.get(bit.trailing_zeros() as usize).copied()
}

/// An inference rule for a binary operator.
#[derive(Debug)]
pub(crate) struct BinaryRule {
    /// Unique, such as `postgres.json.long-arrow`.
    pub(crate) id: &'static str,
    pub(crate) references: References,
    /// Why the rule types the operator so, in one sentence.
    pub(crate) reasoning: &'static str,
    /// The dialects the rule applies to; empty for all.
    dialects: &'static [SqlDialect],
    /// The SQL types the left operand may have; `None` for any.
    left: Option<u128>,
    /// The SQL types the right operand may have; `None` for any.
    right: Option<u128>,
    pub(crate) result: RuleType,
    pub(crate) nullability: RuleNullability,
    /// The SQL type a placeholder on the left gets when the right operand matches.
    left_parameter: Option<&'static str>,
    /// The SQL type a placeholder on the right gets when the left operand matches.
    right_parameter: Option<&'static str>,
    /// The bit of the extension the rule requires; 0 for none.
    extension: u32,
}

impl BinaryRule {
    /// The rule as `--explain` shows it.
    pub(crate) fn explained(&self) -> RuleRef {
        RuleRef {
            id: self.id,
            reference: self.references.all,
            reasoning: self.reasoning,
            references: self.references,
        }
    }

    /// The SQL type of a placeholder operand (the left one when `left`) whose other
    /// operand has SQL type `other`, when the rule gives one.
    pub(crate) fn parameter(
        &self,
        dialect: SqlDialect,
        extensions: Extensions,
        left: bool,
        other: Option<Operand>,
    ) -> Option<&'static str> {
        let (parameter, other_types) = if left {
            (self.left_parameter, self.right)
        } else {
            (self.right_parameter, self.left)
        };
        parameter.filter(|_| self.in_dialect(dialect, extensions) && admits(other_types, other))
    }

    /// Whether the rule applies in `dialect` with `extensions`, whatever the operands.
    pub(crate) fn in_dialect(&self, dialect: SqlDialect, extensions: Extensions) -> bool {
        (self.dialects.is_empty() || self.dialects.contains(&dialect))
            && extensions.admit(self.extension)
    }

    /// Whether the rule needs the left operand's type to decide whether it applies.
    pub(crate) fn reads_left(&self) -> bool {
        self.left.is_some()
    }

    /// Whether the rule needs the right operand's type to decide whether it applies.
    pub(crate) fn reads_right(&self) -> bool {
        self.right.is_some()
    }

    /// Whether the rule applies in `dialect` with `extensions` to operands of these SQL
    /// types.
    pub(crate) fn applies(
        &self,
        dialect: SqlDialect,
        extensions: Extensions,
        left: Option<Operand>,
        right: Option<Operand>,
    ) -> bool {
        self.in_dialect(dialect, extensions) && admits(self.left, left) && admits(self.right, right)
    }
}

/// The result type of a function rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FunctionType {
    /// A SQL type, such as `BIGINT`.
    Sql(&'static str),
    /// Any value, `typing.Any`: SQLite's `json_extract` returns the element's own type.
    Any,
    /// Not known: the call stays untyped.
    Unknown,
    /// Typed by the analyzer's code: the rule gives the nullability only.
    Code,
    /// The type of the argument at this position, values included: `MIN` and `MAX` return
    /// one of them.
    Argument(usize),
    /// The first argument's Python type and values under another SQL type.
    ArgumentAs(&'static str),
    /// A type that follows from the arguments as the analyzer's code computes it.
    Returns(Returns),
}

/// How a function rule's result can be NULL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FunctionNullability {
    /// Never NULL, such as `COUNT`.
    NonNull,
    /// NULL for any arguments, such as a JSON path that matches nothing.
    Nullable,
    /// An aggregate's: NULL over no rows, unless the group is known to hold one (a plain
    /// `GROUP BY`), and as its argument is over the rows (`analyzer/nullability.rs`).
    Aggregate,
    /// NULL when an argument is, such as `lower`.
    Strict,
    /// NULL only when every argument is: `COALESCE` skips NULLs.
    AllArguments,
    /// NULL when one of the first k arguments is: `CONCAT_WS` skips NULLs after its separator.
    Leading(usize),
    /// As `analyzer/nullability.rs` decides from the call: `LAG`'s default, `IF`'s branches.
    Code,
}

/// An inference rule for a function call, by its first two arguments.
#[derive(Debug)]
pub(crate) struct FunctionRule {
    pub(crate) id: &'static str,
    pub(crate) references: References,
    pub(crate) reasoning: &'static str,
    dialects: &'static [SqlDialect],
    /// The SQL types the first argument may have; `None` for any.
    argument: Option<u128>,
    /// The SQL types the second argument may have; `None` for any.
    second: Option<u128>,
    /// The SQL types one argument at least must have; `None` for any arguments.
    any: Option<u128>,
    /// The positions `any` reads, from `any_from` up to before `any_to`.
    any_from: usize,
    any_to: usize,
    pub(crate) result: FunctionType,
    pub(crate) nullability: FunctionNullability,
    /// The bit of the extension the rule requires; 0 for none.
    pub(crate) extension: u32,
}

impl FunctionRule {
    /// The rule as `--explain` shows it.
    pub(crate) fn explained(&self) -> RuleRef {
        RuleRef {
            id: self.id,
            reference: self.references.all,
            reasoning: self.reasoning,
            references: self.references,
        }
    }

    /// Whether the rule needs the type of the argument at `position` (0 or 1) to decide
    /// whether it applies, or to give its result.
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

    /// Whether the rule needs the type of every argument to decide whether it applies.
    pub(crate) fn reads_all(&self) -> bool {
        self.any.is_some()
    }

    /// Whether the rule applies in `dialect` to arguments of these SQL types: the first,
    /// the second, and all of them where [`FunctionRule::reads_all`].
    pub(crate) fn applies(
        &self,
        dialect: SqlDialect,
        extensions: Extensions,
        argument: Option<Operand>,
        second: Option<Operand>,
        all: &[Option<Operand>],
    ) -> bool {
        self.available(dialect, extensions)
            && admits(self.argument, argument)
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
    /// Whether the rule applies in `dialect` with `extensions`, whatever the arguments.
    pub(crate) fn available(&self, dialect: SqlDialect, extensions: Extensions) -> bool {
        (self.dialects.is_empty() || self.dialects.contains(&dialect))
            && extensions.admit(self.extension)
    }
}

/// Whether a rule types every call of the function `name` (upper case) in `dialect` with
/// `extensions`, whatever its arguments.
pub(crate) fn typed_by_rule(name: &str, dialect: SqlDialect, extensions: Extensions) -> bool {
    function_rules(name).iter().any(|rule| {
        rule.argument.is_none()
            && rule.second.is_none()
            && rule.any.is_none()
            && rule.available(dialect, extensions)
    })
}

/// An operand's SQL type as rules match it: one bit of the types they can name, from
/// [`operand`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Operand(u128);

/// The [`Operand`] of SQL type `sql`; `None` for an untyped operand. An element-typed array
/// such as `ARRAY<INT>` matches both `ARRAY` and itself.
pub(crate) fn operand(sql: Option<&str>) -> Option<Operand> {
    sql.map(|sql| Operand(type_bit(type_base(sql)) | type_bit(sql)))
}

/// Whether `operand` satisfies the predicate `types`, a mask of the SQL types it admits;
/// `@known` admits any typed operand.
fn admits(types: Option<u128>, operand: Option<Operand>) -> bool {
    types.is_none_or(|types| operand.is_some_and(|Operand(bit)| types & (bit | KNOWN) != 0))
}

include!(concat!(env!("OUT_DIR"), "/inference_rules.rs"));

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
pub(super) mod tests {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    use super::*;

    #[test]
    fn for_dialect_keeps_the_dialects_reference() {
        let rule = RuleRef {
            id: "test",
            reference: "PostgreSQL 17 documentation, 9.3; MySQL 8.4 Reference Manual, 14.6.1",
            reasoning: "test",
            references: References {
                all: "PostgreSQL 17 documentation, 9.3; MySQL 8.4 Reference Manual, 14.6.1",
                each: &[
                    (SqlDialect::Postgres, "PostgreSQL 17 documentation, 9.3"),
                    (SqlDialect::MySql, "MySQL 8.4 Reference Manual, 14.6.1"),
                ],
            },
        };
        let reference = |dialect| rule.for_dialect(dialect).reference;
        assert_eq!(
            reference(SqlDialect::Postgres),
            "PostgreSQL 17 documentation, 9.3"
        );
        assert_eq!(
            reference(SqlDialect::MySql),
            "MySQL 8.4 Reference Manual, 14.6.1"
        );
        assert_eq!(reference(SqlDialect::Sqlite), rule.reference);
        assert_eq!(reference(SqlDialect::Other("generic")), rule.reference);
    }

    #[test]
    fn extending_dialects_are_sqlparser_dialects() {
        for &name in EXTENDING_DIALECTS {
            assert_eq!(
                SqlDialect::from_name(name),
                SqlDialect::Other(name),
                "{name}"
            );
        }
    }

    #[test]
    fn every_rule_is_documented() {
        let binary = BINARY_RULES.iter().map(BinaryRule::explained);
        let functions = FUNCTION_RULES.iter().map(FunctionRule::explained);
        for rule in binary.chain(functions) {
            assert!(
                !rule.reference.trim().is_empty(),
                "{} has no reference",
                rule.id
            );
            assert!(
                !rule.reasoning.trim().is_empty(),
                "{} has no reasoning",
                rule.id
            );
        }
    }

    #[test]
    fn every_result_type_has_a_python_type() {
        use crate::analyzer::expr::from_sql_type;
        let binary = BINARY_RULES.iter().filter_map(|rule| match rule.result {
            RuleType::Sql(name) => Some((rule.id, rule.dialects, name)),
            _ => None,
        });
        let functions = FUNCTION_RULES.iter().filter_map(|rule| match rule.result {
            FunctionType::Sql(name) => Some((rule.id, rule.dialects, name)),
            _ => None,
        });
        for (id, dialects, name) in binary.chain(functions) {
            let dialect = dialects.first().copied().unwrap_or(SqlDialect::Postgres);
            assert!(
                name.ends_with("RANGE") || from_sql_type(name, dialect).python.is_some(),
                "{id} returns {name}, which has no Python type"
            );
        }
    }

    /// Counts the heap allocations of the current thread while `COUNTING` is set.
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

    /// The heap allocations of the current thread while `run` runs.
    pub(crate) fn allocations(run: impl FnOnce()) -> usize {
        let before = ALLOCATIONS.with(Cell::get);
        COUNTING.with(|counting| counting.set(true));
        run();
        COUNTING.with(|counting| counting.set(false));
        ALLOCATIONS.with(Cell::get) - before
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
        let dialects = [SqlDialect::Postgres, SqlDialect::MySql, SqlDialect::Sqlite];
        COUNTING.with(|counting| counting.set(true));
        let mut matched = 0;
        for op in &operators {
            for &dialect in &dialects {
                for rule in binary_rules(op) {
                    matched += usize::from(rule.applies(
                        dialect,
                        Extensions(1),
                        operand(Some("INT")),
                        operand(Some("JSONB")),
                    ));
                    matched += usize::from(
                        rule.parameter(dialect, Extensions(1), false, operand(Some("JSONB")))
                            .is_some(),
                    );
                }
            }
        }
        for name in ["COUNT", "SUM", "AVG", "MIN", "UNKNOWN"] {
            for rule in function_rules(name) {
                matched += usize::from(rule.applies(
                    SqlDialect::Postgres,
                    Extensions(1),
                    operand(Some("SMALLINT")),
                    operand(Some("TEXT")),
                    &[],
                ));
            }
        }
        COUNTING.with(|counting| counting.set(false));
        assert_eq!(ALLOCATIONS.with(Cell::get), 0);
        assert!(matched > 0);

        // The counter sees an allocation when there is one.
        COUNTING.with(|counting| counting.set(true));
        drop(std::hint::black_box(vec![matched]));
        COUNTING.with(|counting| counting.set(false));
        assert_eq!(ALLOCATIONS.with(Cell::get), 1);
    }

    #[test]
    fn operand_predicates_are_masks() {
        let jsonb = Some(type_bit("JSONB"));
        let (typed, named) = (operand(Some("app.mood")), operand(Some("JSONB")));
        assert!(admits(jsonb, named));
        assert!(!admits(jsonb, typed));
        assert!(!admits(jsonb, None));
        assert!(admits(Some(KNOWN), typed));
        assert!(!admits(Some(KNOWN), None));
        assert!(admits(None, None));
    }

    #[test]
    fn dialect_rules_come_first() {
        let first = |dialect: SqlDialect| {
            binary_rules(&BinaryOperator::LongArrow)
                .iter()
                .find(|rule| rule.applies(dialect, Extensions::default(), None, None))
                .map(|rule| rule.id)
        };
        assert_eq!(first(SqlDialect::Sqlite), Some("sqlite.json.long-arrow"));
        assert_eq!(first(SqlDialect::Postgres), Some("common.json.long-arrow"));
    }
}
