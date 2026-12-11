package dynamic

import (
	"database/sql"

	"github.com/jirikuncar/sqlty/go"
)

func Delete(q string) sqlty.SQL[sqlty.NoRows, sqlty.NoParams] {
	return sqlty.SQL[sqlty.NoRows, sqlty.NoParams](q) // want "sqlty: .*absent\\.sql" "\\[dynamic-query\\]"
}

func Plain(db *sql.DB, q string) {
	_, _ = db.Exec(q) // want "\\[dynamic-query\\] query is not a constant string, so it is not checked"
}
