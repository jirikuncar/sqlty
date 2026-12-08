//! The SQL lint rules the analyzer reports.

use sqlty_sql::diagnostics::Rule;

#[test]
fn sql_rules_list_every_name() {
    let names: Vec<_> = Rule::SQL.iter().map(|rule| rule.name()).collect();
    assert_eq!(
        names,
        [
            "unindexed-or-join",
            "missing-where",
            "leading-wildcard-like",
            "nullable-not-in",
            "cross-join",
            "unknown-table",
            "unknown-column",
            "deprecated-column",
            "ambiguous-column",
            "duplicate-alias",
            "unknown-function",
            "argument-count-mismatch",
            "unknown-type",
            "unsupported-syntax",
            "insert-missing-column",
            "insert-value-count",
            "set-column-count",
            "position-out-of-range",
            "unused-cte",
            "column-alias-count",
            "literal-write",
            "unmatched-literal",
            "null-write",
            "nullable-write",
            "ungrouped-column",
            "fanout-aggregate",
            "chasm-join",
            "unproven-join",
            "entity-mismatch",
            "foreign-key-mismatch",
            "tenant-scope",
            "rejected-query",
            "server-access",
            "set-role",
            "weak-credential-hash",
        ]
    );
}
