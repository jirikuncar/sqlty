use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Clone, Copy, Default)]
pub(super) struct FunctionInfo {
    pub(super) same_type: bool,
    pub(super) signature: Option<&'static [&'static str]>,
}

pub(super) fn lookup(name: &str) -> Option<&'static FunctionInfo> {
    REGISTRY.get(name)
}

static REGISTRY: LazyLock<HashMap<&'static str, FunctionInfo>> = LazyLock::new(|| {
    let mut registry: HashMap<&'static str, FunctionInfo> = HashMap::new();
    fn entry<'m>(
        registry: &'m mut HashMap<&'static str, FunctionInfo>,
        name: &'static str,
    ) -> &'m mut FunctionInfo {
        registry.entry(name).or_default()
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
