//! The clauses PostgreSQL and SQLite reject for what they hold.

use sqlty_sql::analyzer;
use sqlty_sql::diagnostics::Rule;

type Case = (&'static str, &'static [&'static str]);

const SCHEMA_0: &str = r#"
CREATE TABLE posts (id INT PRIMARY KEY, n INT, title TEXT, tags TEXT[], nums INT[], day DATE);
CREATE TABLE votes (id INT PRIMARY KEY, post_id INT);
CREATE FUNCTION several(INT) RETURNS SETOF INT LANGUAGE sql AS 'SELECT 1';
"#;

const SCHEMA_1: &str = r#"
CREATE TABLE posts (id INTEGER PRIMARY KEY, n INTEGER);
"#;

#[rustfmt::skip]
const GROUPS: &[(&str, &str, &[Case])] = &[
    ("postgres", SCHEMA_0, &[
        ("SELECT id FROM posts ORDER BY 'id'", &["PostgreSQL rejects a constant in ORDER BY"]),
        ("SELECT id FROM posts ORDER BY (1.5), NULL", &["PostgreSQL rejects a constant in ORDER BY"]),
        ("SELECT count(*) AS n FROM posts GROUP BY 'x'", &["PostgreSQL rejects a constant in GROUP BY"]),
        ("SELECT count(*) AS n FROM posts GROUP BY ROLLUP (NULL)", &["PostgreSQL rejects a constant in GROUP BY"]),
        ("SELECT DISTINCT ON ('x') id FROM posts", &["PostgreSQL rejects a constant in DISTINCT ON"]),
        ("SELECT id FROM posts UNION SELECT 2 ORDER BY 'x'", &["PostgreSQL rejects a constant in ORDER BY"]),
        ("SELECT id FROM posts WHERE id IN (SELECT id FROM votes ORDER BY 'x')", &["PostgreSQL rejects a constant in ORDER BY"]),
        ("SELECT id FROM posts ORDER BY 1, 'x'::text, NULL::int, lower('x'), true", &[]),
        ("SELECT count(*) AS n FROM posts GROUP BY 'x'::text", &[]),
        ("SELECT row_number() OVER (PARTITION BY 1.5 ORDER BY 'x') AS r, array_agg(id) OVER (ORDER BY 'x') AS a FROM posts", &[]),
        ("SELECT string_agg(title, ',' ORDER BY 'x') AS s FROM posts", &[]),
        ("SELECT id FROM posts ORDER BY N'x'", &[]),
        ("SELECT id FROM posts ORDER BY -(1.5)", &["PostgreSQL rejects a constant in ORDER BY"]),
        ("SELECT id FROM posts ORDER BY -n", &[]),
        ("SELECT json_object('a': 1 RETURNING nope) AS a", &[]),
    ]),
    ("postgres", SCHEMA_0, &[
        ("SELECT id FROM posts LIMIT n", &["PostgreSQL rejects column `n` in LIMIT"]),
        ("SELECT id FROM posts LIMIT posts.n + 1 OFFSET length(title)", &["PostgreSQL rejects column `posts.n` in LIMIT", "PostgreSQL rejects column `title` in OFFSET"]),
        ("SELECT id AS x FROM posts LIMIT x", &["PostgreSQL rejects column `x` in LIMIT"]),
        ("SELECT (SELECT v.id FROM votes v LIMIT v.id) AS a FROM posts", &["PostgreSQL rejects column `v.id` in LIMIT"]),
        ("SELECT id FROM posts LIMIT (SELECT max(n) FROM posts)", &[]),
        ("SELECT s.id FROM posts p, LATERAL (SELECT id FROM votes LIMIT p.n) s", &[]),
        ("SELECT s.id FROM posts p, LATERAL (SELECT id FROM votes LIMIT n) s", &[]),
        ("SELECT (SELECT id FROM votes ORDER BY id LIMIT 1 OFFSET posts.n) AS a FROM posts", &[]),
        ("SELECT id FROM posts LIMIT ALL OFFSET 1 + 1", &[]),
        ("SELECT id FROM posts LIMIT %s OFFSET %s", &[]),
        ("SELECT id FROM posts LIMIT date_part('day', make_interval(days => 3))::int", &[]),
    ]),
    ("postgres", SCHEMA_0, &[
        ("SELECT id FROM posts WHERE generate_series(1, 2) = 1", &["PostgreSQL rejects set-returning functions in WHERE"]),
        ("SELECT id FROM posts WHERE several(id) = 1", &["PostgreSQL rejects set-returning functions in WHERE"]),
        ("SELECT p.id FROM posts p JOIN votes v ON unnest(p.nums) = v.id", &["PostgreSQL rejects set-returning functions in JOIN conditions"]),
        ("SELECT n FROM posts GROUP BY n HAVING generate_series(1, 2) > 1", &["PostgreSQL rejects set-returning functions in HAVING"]),
        ("SELECT count(*) FILTER (WHERE generate_series(1, 2) > 1) AS n FROM posts", &["PostgreSQL rejects set-returning functions in FILTER"]),
        ("SELECT sum(unnest(nums)) AS n FROM posts", &["PostgreSQL rejects set-returning functions in aggregate arguments"]),
        ("UPDATE posts SET n = 1 WHERE generate_series(1, 2) = 1", &["PostgreSQL rejects set-returning functions in WHERE"]),
        ("DELETE FROM posts WHERE unnest(nums) = 1", &["PostgreSQL rejects set-returning functions in WHERE"]),
        ("SELECT unnest(nums) AS n FROM posts GROUP BY id, generate_series(1, 2) ORDER BY generate_series(1, 2)", &[]),
        ("SELECT id FROM posts WHERE id IN (SELECT unnest(nums)) AND n = ANY(ARRAY(SELECT unnest(nums)))", &[]),
        ("SELECT id FROM posts WHERE EXISTS (SELECT 1 FROM unnest(nums) u WHERE u = 1)", &[]),
        ("SELECT id FROM posts WHERE public.several(id) = 1", &["PostgreSQL rejects set-returning functions in WHERE"]),
        ("UPDATE posts SET n = 1 WHERE count(*) > 1", &["PostgreSQL rejects aggregate functions in WHERE"]),
        ("DELETE FROM posts WHERE row_number() OVER () = 1", &["PostgreSQL rejects window functions in WHERE"]),
        ("DELETE FROM posts WHERE n > (SELECT avg(n) FROM posts)", &[]),
    ]),
    ("postgres", SCHEMA_0, &[
        ("SELECT array_append(tags, 1) AS a FROM posts", &["no PostgreSQL `array_append` takes (ARRAY<TEXT>, INT)"]),
        ("SELECT array_prepend(day, nums) AS a FROM posts", &["no PostgreSQL `array_prepend` takes (DATE, ARRAY<INT>)"]),
        ("SELECT array_remove(tags, id) AS a FROM posts", &["no PostgreSQL `array_remove` takes (ARRAY<TEXT>, INT)"]),
        ("SELECT array_position(nums, title) AS a FROM posts", &["no PostgreSQL `array_position` takes (ARRAY<INT>, TEXT)"]),
        ("SELECT array_cat(nums, tags) AS a FROM posts", &["no PostgreSQL `array_cat` takes (ARRAY<INT>, ARRAY<TEXT>)"]),
        ("SELECT array_append(nums, 1.5) AS a, array_append(tags, 'x') AS b, array_append(nums, NULL) AS c FROM posts", &[]),
        ("SELECT array_append(nums, title::int) AS a, array_prepend('1', nums) AS b, array_cat(nums, NULL) AS c FROM posts", &[]),
        ("SELECT array_append(tags, %s) AS a FROM posts", &[]),
        ("SELECT array_cat(ARRAY[[1, 2]], ARRAY[3, 4]) AS a, array_replace(ARRAY[[1, 2]], 1, 5) AS b", &[]),
    ]),
    ("postgres", SCHEMA_0, &[
        ("SELECT json_object('a': 1 RETURNING int) AS a", &["PostgreSQL cannot return JSON from `json_object` as INT"]),
        ("SELECT json_array(1 RETURNING date) AS a", &["PostgreSQL cannot return JSON from `json_array` as DATE"]),
        ("SELECT json_arrayagg(id RETURNING int) AS a FROM posts", &["PostgreSQL cannot return JSON from `json_arrayagg` as INT"]),
        ("SELECT json_object('a': 1 RETURNING jsonb) AS a, json_array(1 RETURNING text) AS b", &[]),
        ("SELECT json_object('a': 1 RETURNING varchar(20)) AS a, json_object('a': 1 RETURNING bytea) AS b", &[]),
        ("SELECT json_value('[1]', '$[0]' RETURNING int) AS a", &[]),
    ]),
    ("postgres", SCHEMA_0, &[
        ("VALUES (1), (1, 2)", &["PostgreSQL rejects VALUES rows of different lengths"]),
        ("SELECT v.a FROM (VALUES (1, 2), (3)) AS v(a, b)", &["PostgreSQL rejects VALUES rows of different lengths"]),
        ("SELECT id FROM posts WHERE id IN (VALUES (1), (1, 2))", &["PostgreSQL rejects VALUES rows of different lengths"]),
        ("WITH v AS (VALUES (1), (1, 2)) SELECT 1 AS a FROM v", &["PostgreSQL rejects VALUES rows of different lengths"]),
        ("INSERT INTO posts VALUES (1), (1, 2)", &["PostgreSQL rejects VALUES rows of different lengths"]),
        ("INSERT INTO posts (id, n) VALUES (1, 2), (1)", &["PostgreSQL rejects VALUES rows of different lengths"]),
        ("VALUES (1, 2), (3, 4)", &[]),
        ("SELECT 1 AS a FROM votes v, LATERAL (VALUES (v.*), (1, 2)) x", &[]),
    ]),
    ("postgres", SCHEMA_0, &[
        ("INSERT INTO posts (id, n) VALUES (1, 2), (1)", &["PostgreSQL rejects VALUES rows of different lengths"]),
    ]),
    ("sqlite", SCHEMA_1, &[
        ("VALUES (1), (1, 2)", &["SQLite rejects VALUES rows of different lengths"]),
        ("DELETE FROM posts WHERE count(*) > 1", &["SQLite rejects aggregate functions in WHERE"]),
        ("SELECT id FROM posts ORDER BY 'x'", &[]),
        ("DELETE FROM posts WHERE max(n, 2) > 2", &[]),
    ]),
];

#[test]
fn each_clause_is_judged_as_the_database_does() {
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
