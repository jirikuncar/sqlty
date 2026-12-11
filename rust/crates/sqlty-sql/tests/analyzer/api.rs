use sqlty_sql::analyzer::*;
#[test]
fn parsed_columns_equal_analyze_select() {
    for sql in ["SELECT 1 AS a, 'x'", "DELETE FROM t", "SELEC 1", ""] {
        assert_eq!(
            parse(sql, "postgres").columns(None),
            analyze_select(sql, "postgres", None),
            "{sql}"
        );
    }
}
