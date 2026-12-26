use crate::analyzer::SqlDialect;

struct Manual {
    base: &'static str,
    published: &'static [(&'static str, u32)],
}

const POSTGRES: Manual = Manual {
    base: "https://www.postgresql.org/docs/{}/",
    published: &[
        ("14", 14_000_000),
        ("15", 15_000_000),
        ("16", 16_000_000),
        ("17", 17_000_000),
        ("18", 18_000_000),
        ("19", 19_000_000),
    ],
};

const MYSQL: Manual = Manual {
    base: "https://dev.mysql.com/doc/refman/{}/en/",
    published: &[("8.0", 8_000_000), ("8.4", 8_004_000)],
};

const MARIADB: Manual = Manual {
    base: "https://mariadb.com/docs/server/reference/",
    published: &[],
};

const COCKROACHDB: Manual = Manual {
    base: "https://docs.cockroachlabs.com/docs/v26.4/",
    published: &[],
};

const DUCKDB: Manual = Manual {
    base: "https://duckdb.org/docs/{}/sql/functions/",
    published: &[("2.0", 2_000_000)],
};

const SQLITE: Manual = Manual {
    base: "https://www.sqlite.org/",
    published: &[],
};

const CLICKHOUSE: Manual = Manual {
    base: "https://clickhouse.com/docs/sql-reference/functions/",
    published: &[],
};

fn manual(dialect: SqlDialect) -> &'static Manual {
    match dialect {
        SqlDialect::POSTGRES => &POSTGRES,
        SqlDialect::COCKROACHDB => &COCKROACHDB,
        SqlDialect::MYSQL => &MYSQL,
        SqlDialect::MARIADB => &MARIADB,
        SqlDialect::Sqlite => &SQLITE,
        SqlDialect::ClickHouse => &CLICKHOUSE,
        SqlDialect::Other(_) => &DUCKDB,
    }
}

pub(crate) fn link(dialect: SqlDialect, page: &str, since: u32, oldest: u32) -> String {
    if page.starts_with("https://") {
        return page.to_string();
    }
    let manual = manual(dialect);
    let wanted = if oldest == 0 {
        u32::MAX
    } else {
        oldest.max(since)
    };
    let version = manual
        .published
        .iter()
        .rev()
        .find(|(_, release)| *release <= wanted)
        .or(manual.published.first())
        .map_or("", |(version, _)| version);
    format!("{}{page}", manual.base.replacen("{}", version, 1))
}
