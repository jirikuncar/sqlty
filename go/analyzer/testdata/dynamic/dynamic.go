package dynamic

import "github.com/jirikuncar/sqlty/go"

func Delete(q string) sqlty.SQL[sqlty.NoRows, sqlty.NoParams] {
	return sqlty.SQL[sqlty.NoRows, sqlty.NoParams](q) // want "sqlty: .*absent\\.sql" "\\[dynamic-query\\]"
}
