use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Behavior {
    #[default]
    Scalar,
    Aggregate,
    NullOnFewRows,
    AlwaysValued,
}

#[derive(Clone, Copy, Default)]
pub(super) struct FunctionInfo {
    pub(super) behavior: Behavior,
    pub(super) same_type: bool,
    pub(super) signature: Option<&'static [&'static str]>,
}

impl FunctionInfo {
    pub(super) fn is_aggregate(&self) -> bool {
        self.behavior != Behavior::Scalar
    }
}

pub(super) fn lookup(name: &str) -> Option<&'static FunctionInfo> {
    REGISTRY.get(name)
}

pub(super) fn scalar_form(name: &str, args: usize) -> bool {
    args >= 2
        && matches!(
            name,
            "MIN" | "MAX" | "ST_UNION" | "ST_COLLECT" | "ST_MAKELINE"
        )
}

static REGISTRY: LazyLock<HashMap<&'static str, FunctionInfo>> = LazyLock::new(|| {
    let mut registry: HashMap<&'static str, FunctionInfo> = HashMap::new();
    fn entry<'m>(
        registry: &'m mut HashMap<&'static str, FunctionInfo>,
        name: &'static str,
    ) -> &'m mut FunctionInfo {
        registry.entry(name).or_default()
    }
    for name in AGGREGATES {
        entry(&mut registry, name).behavior = Behavior::Aggregate;
    }
    for name in NULL_ON_FEW_ROWS {
        entry(&mut registry, name).behavior = Behavior::NullOnFewRows;
    }
    for name in ALWAYS_VALUED_AGGREGATES {
        entry(&mut registry, name).behavior = Behavior::AlwaysValued;
    }
    for name in SAME_TYPE {
        entry(&mut registry, name).same_type = true;
    }
    for (names, types) in SIGNATURES {
        for name in *names {
            entry(&mut registry, name).signature.get_or_insert(types);
        }
    }
    registry
});

const AGGREGATES: &[&str] = &[
    "SUM",
    "RANGE_INTERSECT_AGG",
    "RANGE_AGG",
    "AVG",
    "MIN",
    "MAX",
    "STDDEV",
    "STDDEV_POP",
    "STDDEV_SAMP",
    "STD",
    "VARIANCE",
    "VAR_POP",
    "VAR_SAMP",
    "BOOL_AND",
    "BOOL_OR",
    "EVERY",
    "BIT_AND",
    "BIT_OR",
    "BIT_XOR",
    "ANY_VALUE",
    "STRING_AGG",
    "GROUP_CONCAT",
    "ST_COLLECT",
    "ST_UNION",
    "ST_MAKELINE",
    "ST_EXTENT",
    "ST_3DEXTENT",
    "ST_MEMUNION",
    "ARRAY_AGG",
    "JSON_AGG",
    "JSONB_AGG",
    "JSON_OBJECT_AGG",
    "JSONB_OBJECT_AGG",
    "JSON_AGG_STRICT",
    "JSONB_AGG_STRICT",
    "JSON_OBJECT_AGG_STRICT",
    "JSONB_OBJECT_AGG_STRICT",
    "JSON_OBJECT_AGG_UNIQUE",
    "JSONB_OBJECT_AGG_UNIQUE",
    "JSON_OBJECT_AGG_UNIQUE_STRICT",
    "JSONB_OBJECT_AGG_UNIQUE_STRICT",
    "JSON_ARRAYAGG",
    "JSON_OBJECTAGG",
    "XMLAGG",
    "PERCENTILE_CONT",
    "PERCENTILE_DISC",
    "MODE",
    "CORR",
    "COVAR_POP",
    "COVAR_SAMP",
    "REGR_SLOPE",
    "REGR_INTERCEPT",
    "REGR_R2",
    "REGR_AVGX",
    "REGR_AVGY",
    "REGR_SXX",
    "REGR_SXY",
    "REGR_SYY",
    "TOTAL",
    "JSON_GROUP_ARRAY",
    "JSON_GROUP_OBJECT",
    "MEDIAN",
    "PERCENTILE",
    "JSONB_GROUP_ARRAY",
    "JSONB_GROUP_OBJECT",
];

const NULL_ON_FEW_ROWS: &[&str] = &[
    "STDDEV",
    "STDDEV_SAMP",
    "VARIANCE",
    "VAR_SAMP",
    "PERCENTILE_CONT",
    "PERCENTILE_DISC",
    "MODE",
    "CORR",
    "COVAR_POP",
    "COVAR_SAMP",
    "REGR_SLOPE",
    "REGR_INTERCEPT",
    "REGR_R2",
    "REGR_AVGX",
    "REGR_AVGY",
    "REGR_SXX",
    "REGR_SXY",
    "REGR_SYY",
    "MEDIAN",
    "PERCENTILE",
];

const ALWAYS_VALUED_AGGREGATES: &[&str] = &[
    "ARRAY_AGG",
    "JSON_AGG",
    "JSONB_AGG",
    "JSON_OBJECT_AGG",
    "JSONB_OBJECT_AGG",
    "JSON_AGG_STRICT",
    "JSONB_AGG_STRICT",
    "JSON_OBJECT_AGG_STRICT",
    "JSONB_OBJECT_AGG_STRICT",
    "JSON_OBJECT_AGG_UNIQUE",
    "JSONB_OBJECT_AGG_UNIQUE",
    "JSON_OBJECT_AGG_UNIQUE_STRICT",
    "JSONB_OBJECT_AGG_UNIQUE_STRICT",
    "JSON_ARRAYAGG",
    "JSON_OBJECTAGG",
    "TOTAL",
    "JSON_GROUP_ARRAY",
    "JSON_GROUP_OBJECT",
    "JSONB_GROUP_ARRAY",
    "JSONB_GROUP_OBJECT",
];

const SIGNATURES: &[(&[&str], &[&str])] = &[
    (
        &[
            "LOWER",
            "UPPER",
            "TRIM",
            "LTRIM",
            "RTRIM",
            "BTRIM",
            "INITCAP",
            "LENGTH",
            "CHAR_LENGTH",
            "REVERSE",
            "MD5",
            "ASCII",
        ],
        &["TEXT"],
    ),
    (&["REPLACE", "TRANSLATE"], &["TEXT", "TEXT", "TEXT"]),
    (&["STRPOS", "STARTS_WITH"], &["TEXT", "TEXT"]),
    (&["SPLIT_PART"], &["TEXT", "TEXT", "INT"]),
    (&["LEFT", "RIGHT", "REPEAT"], &["TEXT", "INT"]),
    (&["LPAD", "RPAD"], &["TEXT", "INT", "TEXT"]),
    (&["SUBSTR"], &["TEXT", "INT", "INT"]),
    (&["DATE_TRUNC"], &["TEXT"]),
    (&["TO_CHAR"], &["", "TEXT"]),
    (&["PG_NOTIFY"], &["TEXT", "TEXT"]),
    (
        &[
            "PG_ADVISORY_LOCK",
            "PG_ADVISORY_LOCK_SHARED",
            "PG_ADVISORY_UNLOCK",
            "PG_ADVISORY_UNLOCK_SHARED",
            "PG_ADVISORY_XACT_LOCK",
            "PG_ADVISORY_XACT_LOCK_SHARED",
            "PG_TRY_ADVISORY_LOCK",
            "PG_TRY_ADVISORY_LOCK_SHARED",
            "PG_TRY_ADVISORY_XACT_LOCK",
            "PG_TRY_ADVISORY_XACT_LOCK_SHARED",
        ],
        &["BIGINT"],
    ),
];

const SAME_TYPE: &[&str] = &["COALESCE", "NULLIF", "GREATEST", "LEAST", "IFNULL"];

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;

    #[test]
    fn aggregate_refinements_are_aggregates() {
        for name in NULL_ON_FEW_ROWS.iter().chain(ALWAYS_VALUED_AGGREGATES) {
            assert!(AGGREGATES.contains(name), "{name} is not in AGGREGATES");
        }
    }

    #[test]
    fn a_name_has_one_aggregate_behavior() {
        for name in ALWAYS_VALUED_AGGREGATES {
            assert!(!NULL_ON_FEW_ROWS.contains(name), "{name} is in both lists");
        }
    }

    #[test]
    fn the_first_signature_of_a_name_wins() {
        assert_eq!(
            lookup("SPLIT_PART").and_then(|f| f.signature),
            Some(&["TEXT", "TEXT", "INT"][..])
        );
        assert!(lookup("COALESCE").is_some_and(|f| f.same_type));
        assert!(lookup("NOT_A_FUNCTION").is_none());
    }
}
