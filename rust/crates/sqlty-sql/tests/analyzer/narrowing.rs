use crate::support::*;
use sqlty_sql::analyzer::*;

const SCHEMA: &str =
    "CREATE TABLE t (id INTEGER PRIMARY KEY, a INTEGER, b INTEGER, c TEXT, doc JSONB NOT NULL);
    CREATE TABLE u (id INTEGER PRIMARY KEY, t_id INTEGER NOT NULL, n INTEGER);";

fn marks(sql: &str) -> String {
    let schema = Some(load_schema(SCHEMA, "postgres"));
    analyze_select(sql, "postgres", schema.as_deref())
        .unwrap()
        .iter()
        .map(|col| match col.nullability {
            Nullability::Nullable => 'N',
            Nullability::NonNull => '-',
            Nullability::Unknown => '?',
        })
        .collect()
}

fn check(cases: &[(&str, &str)]) {
    for (sql, expected) in cases {
        assert_eq!(marks(sql), *expected, "{sql}");
    }
}

#[test]
#[rustfmt::skip]
fn test_where_narrows_columns() {
    check(&[
        ("SELECT a, b FROM t", "NN"),
        ("SELECT a, b FROM t WHERE a IS NOT NULL", "-N"),
        ("SELECT a, b FROM t WHERE a = 1", "-N"),
        ("SELECT a, b FROM t WHERE 1 < a", "-N"),
        ("SELECT a, b FROM t WHERE a = b", "--"),
        ("SELECT a, b FROM t WHERE a IN (1, 2)", "-N"),
        ("SELECT a, b FROM t WHERE a BETWEEN 1 AND 2", "-N"),
        ("SELECT a, c FROM t WHERE c LIKE 'x%'", "N-"),
        ("SELECT a, b FROM t WHERE a > 1 AND b IS NOT NULL", "--"),
        ("SELECT a, b FROM t WHERE NOT (a IS NULL)", "-N"),
        ("SELECT a FROM t WHERE (a IS NOT NULL)", "-"),
        ("SELECT a, b FROM t WHERE a IS TRUE", "-N"),
        ("SELECT a, b FROM t WHERE a > 1 IS TRUE", "-N"),
        ("SELECT * FROM t WHERE a IS NOT NULL", "--NN-"),
    ]);
}

#[test]
#[rustfmt::skip]
fn test_conditions_that_prove_nothing() {
    check(&[
        ("SELECT a FROM t WHERE a IS NULL", "N"),
        ("SELECT a FROM t WHERE a IS NOT DISTINCT FROM 1", "N"),
        ("SELECT a FROM t WHERE a IS NOT TRUE", "N"),
        ("SELECT a FROM t WHERE NOT (a > 1)", "-"),
        ("SELECT a FROM t WHERE a = ALL (ARRAY[1])", "N"),
        ("SELECT a FROM t WHERE a > 1 OR b > 1", "N"),
        ("SELECT a FROM t WHERE a > 1 OR a IS NOT NULL", "-"),
        ("SELECT a, b FROM t WHERE COALESCE(a, b) > 1", "NN"),
        ("SELECT a FROM t WHERE a IS NULL OR a > 1 AND false", "N"),
    ]);
}

#[test]
#[rustfmt::skip]
fn test_narrowing_through_expressions() {
    check(&[
        ("SELECT a, b FROM t WHERE a + 1 > 1", "-N"),
        ("SELECT a, c FROM t WHERE lower(c) = 'x'", "N-"),
        ("SELECT a FROM t WHERE a::BIGINT = 1", "-"),
        ("SELECT lower(c) FROM t WHERE lower(c) IS NOT NULL", "-"),
        ("SELECT lower(c), upper(c), c FROM t WHERE lower(c) IS NOT NULL", "---"),
    ]);
}

#[test]
#[rustfmt::skip]
fn test_json_key_test_does_not_narrow_the_accessor() {
    check(&[
        ("SELECT doc -> 'k', doc ->> 'k', doc -> 'j' FROM t WHERE doc ? 'k'", "NNN"),
        ("SELECT doc -> 'k', doc ->> 'k' FROM t WHERE doc -> 'k' IS NOT NULL AND doc ->> 'k' IS NOT NULL", "N-"),
        ("SELECT doc -> 'k' FROM t WHERE NOT doc ? 'k'", "N"),
    ]);
}

#[test]
#[rustfmt::skip]
fn test_right_side_of_and_and_or() {
    check(&[
        ("SELECT a IS NOT NULL AND a > 1, a > 1 AND a IS NOT NULL, a IS NULL OR a > 1 FROM t", "-N-"),
        ("SELECT a > 1 AND b > 1, a IS NULL AND b > 1 FROM t", "NN"),
    ]);
}

#[test]
#[rustfmt::skip]
fn test_case_branches_see_their_condition() {
    check(&[
        ("SELECT CASE WHEN a IS NOT NULL THEN a ELSE 0 END, CASE WHEN a IS NULL THEN 0 ELSE a END FROM t", "--"),
        ("SELECT CASE WHEN a IS NULL THEN a ELSE 0 END, CASE WHEN a > 1 THEN a ELSE 0 END FROM t", "N-"),
        ("SELECT CASE a WHEN 1 THEN a ELSE 0 END, CASE WHEN a IS NULL THEN 1 WHEN b IS NULL THEN 2 ELSE a + b END FROM t", "--"),
        ("SELECT CASE WHEN a IS NULL THEN 1 END FROM t", "N"),
    ]);
}

#[test]
#[rustfmt::skip]
fn test_inner_join_conditions_narrow() {
    check(&[
        ("SELECT t.id, u.id, u.n FROM t LEFT JOIN u ON u.t_id = t.id WHERE u.id IS NOT NULL", "--N"),
        ("SELECT t.id, u.id FROM t LEFT JOIN u ON u.t_id = t.id WHERE u.n > 1", "--"),
        ("SELECT t.id, u.id FROM t LEFT JOIN u ON u.t_id = t.id WHERE u.id IS NULL", "-N"),
        ("SELECT t.id, u.id FROM t LEFT JOIN u ON u.t_id = t.id WHERE t.id = 1 OR u.id = 1", "-N"),
        ("SELECT t.id, u.id FROM t RIGHT JOIN u ON u.t_id = t.id WHERE t.id = 1", "--"),
        ("SELECT t.id, u.id FROM t FULL JOIN u ON u.t_id = t.id WHERE t.id = 1", "-N"),
        ("SELECT t.id, u.id FROM t LEFT JOIN u ON u.t_id = t.id AND u.n IS NOT NULL", "-N"),
        ("SELECT t.id, u.id, v.id FROM t LEFT JOIN u ON u.t_id = t.id JOIN t v ON v.id = u.n", "---"),
        ("SELECT t.id, u.id FROM t LEFT JOIN u ON u.t_id = t.id WHERE u.id IS NOT NULL AND u.n IS NULL", "--"),
        ("SELECT t.id, u.id, v.id FROM t JOIN u ON u.t_id = t.id RIGHT JOIN t v ON v.id = u.n", "NN-"),
        ("SELECT t.id, u.id, v.id FROM t LEFT JOIN (u JOIN t v ON v.id = u.n) ON u.t_id = t.id", "-NN"),
        ("SELECT t.id, u.id, v.id FROM t JOIN (u JOIN t v ON v.id = u.n) ON u.t_id = t.id", "---"),
    ]);
}

#[test]
#[rustfmt::skip]
fn test_narrowing_stays_inside_the_select() {
    check(&[
        ("SELECT d.a FROM (SELECT a FROM t) d WHERE d.a IS NOT NULL", "-"),
        ("SELECT a, (SELECT a FROM t t2 WHERE t2.id = t.id) FROM t WHERE a IS NOT NULL", "-N"),
        ("SELECT a, (SELECT max(a) FROM t t2) FROM t WHERE a IS NOT NULL", "-N"),
        ("SELECT (SELECT t.a) FROM t WHERE t.a IS NOT NULL", "-"),
        ("SELECT (SELECT t.a) FROM t", "N"),
    ]);
}

#[test]
fn test_having_narrows_groups() {
    assert_eq!(
        marks("SELECT a, max(b) FROM t GROUP BY a HAVING a IS NOT NULL AND max(b) IS NOT NULL"),
        "--"
    );
}

#[test]
fn a_long_or_nested_case_keeps_what_each_when_proved() {
    let columns: Vec<String> = (0..25).map(|i| format!("c{i}")).collect();
    let ddl = format!("CREATE TABLE w ({} INT)", columns.join(" INT, "));
    let schema = load_schema(&ddl, "postgres");
    for proved in 1..25 {
        let each = |part: &str| -> String {
            (columns[..proved].iter())
                .map(|column| part.replace('#', column))
                .collect()
        };
        let long = format!("CASE {} ELSE", each("WHEN # IS NULL THEN 0 "));
        let nested = each("CASE WHEN # IS NOT NULL THEN ");
        for (whens, end) in [(long, "END".into()), (nested, each("ELSE 0 END "))] {
            let nullability = |read: usize| {
                let sql = format!(
                    "SELECT {whens} {} {end} FROM w",
                    columns[..read].join(" + ")
                );
                analyze_select(&sql, "postgres", Some(&schema)).unwrap()[0].nullability
            };
            assert_eq!(nullability(proved), Nullability::NonNull, "{whens}");
            assert_eq!(nullability(proved + 1), Nullability::Nullable, "{whens}");
        }
    }
}
