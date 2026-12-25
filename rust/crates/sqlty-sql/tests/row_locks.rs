//! The row locks PostgreSQL rejects.

use sqlty_sql::analyzer;
use sqlty_sql::diagnostics::Rule;

type Case = (&'static str, &'static [&'static str]);

const SCHEMA_0: &str = r#"
CREATE TABLE jobs (id INT PRIMARY KEY, queue TEXT, owner INT);
CREATE TABLE owners (id INT PRIMARY KEY, name TEXT);
CREATE VIEW numbers AS SELECT 1 AS id;
"#;

#[rustfmt::skip]
const GROUPS: &[(&str, &str, &[Case])] = &[
    ("postgres", SCHEMA_0, &[
        ("SELECT queue FROM jobs GROUP BY queue FOR UPDATE", &["PostgreSQL rejects row locks with GROUP BY"]),
        ("SELECT DISTINCT queue FROM jobs FOR SHARE", &["PostgreSQL rejects row locks with DISTINCT"]),
        ("SELECT 1 AS n FROM jobs HAVING true FOR UPDATE", &["PostgreSQL rejects row locks with HAVING"]),
        ("SELECT count(*) FROM jobs FOR UPDATE", &["PostgreSQL rejects row locks with aggregate functions"]),
        ("SELECT id FROM jobs ORDER BY row_number() OVER (ORDER BY id) FOR UPDATE", &["PostgreSQL rejects row locks with window functions"]),
        ("SELECT generate_series(1, 2) AS n FROM jobs FOR UPDATE", &["PostgreSQL rejects row locks with set-returning functions in the select list"]),
        ("SELECT id FROM jobs UNION ALL SELECT id FROM owners FOR NO KEY UPDATE", &["PostgreSQL rejects row locks with UNION, INTERSECT or EXCEPT"]),
        ("(SELECT id FROM jobs FOR UPDATE) UNION ALL SELECT id FROM owners UNION ALL SELECT 1 AS id", &["PostgreSQL rejects row locks with UNION, INTERSECT or EXCEPT"]),
        ("VALUES (1) FOR UPDATE", &["PostgreSQL rejects row locks on VALUES"]),
        ("SELECT q.queue FROM (SELECT queue FROM jobs GROUP BY queue) q FOR UPDATE", &["PostgreSQL rejects row locks with GROUP BY"]),
        ("SELECT id FROM (SELECT id FROM (SELECT max(id) AS id FROM jobs) a) b FOR UPDATE", &["PostgreSQL rejects row locks with aggregate functions"]),
        ("DELETE FROM jobs WHERE queue IN (SELECT queue FROM jobs GROUP BY queue FOR UPDATE)", &["PostgreSQL rejects row locks with GROUP BY"]),
        ("(VALUES (1)) FOR UPDATE", &["PostgreSQL rejects row locks on VALUES"]),
        ("SELECT percentile_cont(0.5) WITHIN GROUP (ORDER BY id) AS n FROM jobs FOR UPDATE", &["PostgreSQL rejects row locks with aggregate functions"]),
        ("SELECT ARRAY[generate_series(1, 2)] AS a FROM jobs FOR UPDATE", &["PostgreSQL rejects row locks with set-returning functions in the select list"]),
        ("(SELECT id FROM jobs) ORDER BY row_number() OVER () FOR UPDATE", &["PostgreSQL rejects row locks with window functions"]),
        ("((SELECT id FROM jobs FOR UPDATE)) UNION ALL SELECT 1 AS id", &["PostgreSQL rejects row locks with UNION, INTERSECT or EXCEPT"]),
        ("SELECT id FROM jobs WHERE queue IN (SELECT queue FROM jobs GROUP BY queue) LIMIT 1 FOR UPDATE SKIP LOCKED", &[]),
        ("SELECT count(*) FROM (SELECT id FROM jobs FOR UPDATE) locked", &[]),
        ("WITH busy AS (SELECT count(*) AS n FROM jobs) SELECT o.id FROM owners o, busy FOR UPDATE", &[]),
        ("SELECT o.id FROM owners o, (SELECT count(*) AS n FROM jobs) busy FOR UPDATE OF o", &[]),
        ("(SELECT id FROM jobs) FOR UPDATE", &[]),
    ]),
    ("postgres", SCHEMA_0, &[
        ("SELECT id FROM jobs FOR UPDATE OF owners", &["PostgreSQL rejects row locks of `owners`, which is not in FROM"]),
        ("SELECT j.id FROM jobs j FOR UPDATE OF jobs", &["PostgreSQL rejects row locks of `jobs`, which is not in FROM"]),
        ("SELECT j.id FROM jobs j JOIN owners o ON o.id = j.owner FOR UPDATE OF j, o, k NOWAIT", &["PostgreSQL rejects row locks of `k`, which is not in FROM"]),
        ("SELECT id FROM jobs FOR UPDATE OF public.jobs", &["PostgreSQL rejects row locks of `public.jobs`: name the table without its schema"]),
        ("SELECT n FROM generate_series(1, 2) AS n FOR UPDATE OF n", &["PostgreSQL rejects row locks of `n`, a function"]),
        ("SELECT j.id FROM jobs j JOIN owners o ON o.id = j.owner FOR UPDATE OF J, o FOR SHARE OF o", &[]),
    ]),
    ("postgres", SCHEMA_0, &[
        ("SELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner WHERE j.id = 1 FOR UPDATE", &["PostgreSQL rejects row locks of `o`, on the nullable side of an outer join"]),
        ("SELECT o.id FROM jobs j RIGHT JOIN owners o ON o.id = j.owner FOR UPDATE", &["PostgreSQL rejects row locks of `j`, on the nullable side of an outer join"]),
        ("SELECT o.id FROM jobs j FULL JOIN owners o ON o.id = j.owner FOR UPDATE OF j", &["PostgreSQL rejects row locks of `j`, on the nullable side of an outer join"]),
        ("SELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner WHERE queue = 'a' AND o.id IS NULL FOR UPDATE", &["PostgreSQL rejects row locks of `o`, on the nullable side of an outer join"]),
        ("SELECT q.id FROM (SELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner) q FOR UPDATE", &["PostgreSQL rejects row locks of `o`, on the nullable side of an outer join"]),
        ("SELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner FOR UPDATE OF j", &[]),
        ("SELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner WHERE o.name = 'a' FOR UPDATE", &[]),
        ("SELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner WHERE name = 'a' FOR UPDATE", &[]),
        ("SELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner JOIN owners p ON p.id = o.id FOR UPDATE", &[]),
        ("SELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner JOIN owners p USING (name) FOR UPDATE", &[]),
        ("SELECT j.id FROM jobs j LEFT JOIN generate_series(1, 2) AS n ON n = j.id FOR UPDATE", &[]),
        ("SELECT j.id FROM jobs j LEFT JOIN owners o(k, m) ON k = j.owner WHERE m = 'a' FOR UPDATE", &[]),
        ("SELECT j.id FROM jobs j LEFT JOIN numbers n ON n.id = j.owner FOR UPDATE", &[]),
        ("SELECT q.id FROM (SELECT j.id, o.name FROM jobs j LEFT JOIN owners o ON o.id = j.owner) q WHERE q.name = 'a' FOR UPDATE", &[]),
        ("SELECT q.id FROM (SELECT j.id, o.name FROM jobs j LEFT JOIN owners o ON o.id = j.owner FOR UPDATE) q WHERE q.name = 'a'", &[]),
        ("SELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner WHERE to_jsonb(o.*) ->> 'name' = 'a' FOR UPDATE", &[]),
        ("SELECT j.id FROM jobs j LEFT JOIN owners o ON o.id = j.owner WHERE o.* = ROW(1, 'a')::owners FOR UPDATE", &[]),
        ("SELECT j.id FROM jobs j CROSS JOIN owners p LEFT JOIN owners o ON o.id = j.owner FOR UPDATE", &["PostgreSQL rejects row locks of `o`, on the nullable side of an outer join"]),
        ("SELECT o.id FROM generate_series(1, 2) g LEFT JOIN owners o ON o.id = g WHERE name = 'a' FOR UPDATE", &[]),
        ("TABLE jobs FOR UPDATE", &[]),
        ("SELECT o.id FROM (SELECT 1 AS x) g LEFT JOIN owners o ON o.id = g.x WHERE name = 'a' FOR UPDATE", &[]),
        ("SELECT v.x FROM jobs j, (VALUES (1)) v(x) FOR UPDATE", &[]),
    ]),
];

#[test]
fn each_lock_is_judged_as_postgres_does() {
    for &(dialect, ddl, cases) in GROUPS {
        let schema = analyzer::load_schema_with_skipped(ddl, dialect).0;
        for &(sql, expected) in cases {
            let (_, found) = analyzer::analyze_with_diagnostics(sql, dialect, Some(&schema));
            let rejected = found.iter().filter(|d| d.rule == Rule::RejectedQuery);
            let messages: Vec<&str> = rejected.map(|d| d.message.as_ref()).collect();
            assert_eq!(messages, expected, "{dialect}: {sql}");
        }
    }
}
