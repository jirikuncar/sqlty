from tests._core_views import NAME_RULES, RULES

DEFAULTS = {
    "missing-where": "warn",
    "nullable-not-in": "warn",
    "cross-join": "warn",
    "unknown-table": "error",
    "unknown-column": "error",
    "deprecated-column": "warn",
    "tenant-scope": "error",
    "ambiguous-column": "error",
    "duplicate-alias": "error",
    "insert-missing-column": "error",
    "insert-value-count": "error",
    "set-column-count": "error",
    "position-out-of-range": "error",
    "unused-cte": "warn",
    "column-alias-count": "error",
    "literal-write": "error",
    "unmatched-literal": "warn",
    "null-write": "error",
    "nullable-write": "warn",
    "ungrouped-column": "error",
    "unknown-function": "warn",
    "argument-count-mismatch": "error",
    "unknown-type": "warn",
    "unsupported-syntax": "warn",
    "fanout-aggregate": "warn",
    "chasm-join": "warn",
    "unproven-join": "ignore",
    "entity-mismatch": "ignore",
    "foreign-key-mismatch": "warn",
    "server-access": "ignore",
    "set-role": "ignore",
    "weak-credential-hash": "ignore",
    "rejected-query": "error",
    "leading-wildcard-like": "ignore",
    "unindexed-or-join": "ignore",
}


def test_name_rules_are_registered_and_on_by_default() -> None:
    assert {name: RULES[name].default_severity for name in NAME_RULES} == DEFAULTS
