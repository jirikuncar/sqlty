package duckdb

import "github.com/jirikuncar/sqlty/go"

var Visits = sqlty.SQL[int32, sqlty.NoParams](`SELECT id FROM visits`) // want "sqlty: Table and column names are not checked for duckdb" "column `id` is BIGINT in duckdb, but R is int32: use int64 or int in Go"
