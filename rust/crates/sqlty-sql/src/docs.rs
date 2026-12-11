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

fn manual(dialect: SqlDialect) -> Option<&'static Manual> {
    match dialect {
        SqlDialect::Postgres => Some(&POSTGRES),
        SqlDialect::MySql => Some(&MYSQL),
        SqlDialect::Sqlite => Some(&SQLITE),
        SqlDialect::ClickHouse => Some(&CLICKHOUSE),
        SqlDialect::Other("duckdb") => Some(&DUCKDB),
        _ => None,
    }
}

pub(crate) fn link(dialect: SqlDialect, page: &str, since: u32, oldest: u32) -> String {
    match manual(dialect).filter(|_| !page.starts_with("https://")) {
        Some(manual) => {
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
        None => page.to_string(),
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;
    use crate::analyzer::versions::release;
    use crate::signatures::{DUCKDB_DOCS, MYSQL_DOCS, POSTGRES_DOCS, SQLITE_DOCS};

    #[test]
    fn the_newest_version_is_the_one_each_function_catalog_names() {
        for (dialect, catalog) in [
            (SqlDialect::Postgres, POSTGRES_DOCS),
            (SqlDialect::MySql, MYSQL_DOCS),
            (SqlDialect::Sqlite, SQLITE_DOCS),
            (SqlDialect::Other("duckdb"), DUCKDB_DOCS),
        ] {
            assert_eq!(link(dialect, "", 0, 0), catalog);
        }
    }

    #[test]
    fn a_link_names_the_oldest_allowed_version_within_those_published() {
        let pg = |since: &[u32], oldest: &[u32]| {
            link(
                SqlDialect::Postgres,
                "p.html",
                release(since),
                release(oldest),
            )
        };
        assert_eq!(
            pg(&[14], &[16, 2]),
            "https://www.postgresql.org/docs/16/p.html"
        );
        assert_eq!(
            pg(&[18], &[16]),
            "https://www.postgresql.org/docs/18/p.html"
        );
        assert_eq!(
            pg(&[14], &[12]),
            "https://www.postgresql.org/docs/14/p.html"
        );
        assert_eq!(
            pg(&[14], &[25]),
            "https://www.postgresql.org/docs/19/p.html"
        );
        assert_eq!(pg(&[14], &[]), "https://www.postgresql.org/docs/19/p.html");
        let mysql =
            |oldest: &[u32]| link(SqlDialect::MySql, "p.html", release(&[8]), release(oldest));
        assert_eq!(
            mysql(&[8, 0, 35]),
            "https://dev.mysql.com/doc/refman/8.0/en/p.html"
        );
        assert_eq!(
            mysql(&[8, 3]),
            "https://dev.mysql.com/doc/refman/8.0/en/p.html"
        );
        assert_eq!(
            mysql(&[9]),
            "https://dev.mysql.com/doc/refman/8.4/en/p.html"
        );
        assert_eq!(
            link(SqlDialect::Sqlite, "p.html", 0, release(&[3, 40])),
            "https://www.sqlite.org/p.html"
        );
        assert_eq!(
            link(
                SqlDialect::Postgres,
                "https://postgis.net/docs/manual-3.5/ST_X.html",
                0,
                1
            ),
            "https://postgis.net/docs/manual-3.5/ST_X.html"
        );
        assert_eq!(
            link(SqlDialect::ClickHouse, "p", 0, release(&[25])),
            "https://clickhouse.com/docs/sql-reference/functions/p"
        );
        assert_eq!(link(SqlDialect::Other("generic"), "p.html", 0, 0), "p.html");
    }
}
