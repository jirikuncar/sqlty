//! Which values sent with a type a query accepts.

use sqlty_sql::analyzer::{parse, sent_value};

fn accepted(sql: &str) -> Vec<usize> {
    let sql = sql
        .replace("{day}", &sent_value(1, "DATE"))
        .replace("{id}", &sent_value(2, "UUID"))
        .replace("{length}", &sent_value(3, "INTERVAL"));
    let parsed = parse(&sql, "postgres");
    parsed.accepted_values(None).into_iter().collect()
}

#[test]
fn a_value_is_accepted_when_each_use_takes_its_type() {
    let cases: [(&str, &[usize]); 19] = [
        ("SELECT {day} - 7 AS before, {id}", &[1, 2]),
        ("SELECT 'a', {id}", &[2]),
        ("SELECT 1 WHERE {id}::text = 'a' OR ({id}) IS NULL", &[2]),
        ("SELECT 1 WHERE {id} IS NOT NULL", &[2]),
        ("SELECT 1 WHERE DATE '2024-01-01' > ({day} - 7)", &[1]),
        ("SELECT 1 WHERE {id} = 5 OR {id}::text = 'a'", &[]),
        ("SELECT 1 WHERE {day}::int = 5", &[]),
        ("SELECT 1 WHERE CAST('a' AS date) = {day}", &[1]),
        ("SELECT 1 WHERE CAST(5 AS int) = 5", &[]),
        ("SELECT 1 WHERE ({day} - 7) IS NULL", &[]),
        ("SELECT 1 WHERE TIMETZ '01:00Z' = {length}", &[]),
        ("SELECT 1 WHERE INTERVAL '1 day' = {length}", &[3]),
        ("SELECT length({id})", &[]),
        ("SELECT *, {id} FROM events", &[]),
        ("SELECT {id} UNION SELECT {id}", &[]),
        ("INSERT INTO events (id) VALUES ({id})", &[]),
        ("SELECT {id}; SELECT {id}", &[]),
        ("SELECT", &[]),
        ("SELECT FROM WHERE", &[]),
    ];
    for (sql, expected) in cases {
        assert_eq!(accepted(sql), expected, "{sql}");
    }
}
