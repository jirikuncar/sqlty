// Package pgxq runs sqlty.SQL queries with pgx v5, scanning rows by name into R.
package pgxq

import (
	"context"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgconn"

	"github.com/jirikuncar/sqlty/go"
)

// Querier is what pgx.Conn, pgxpool.Pool and pgx.Tx have in common.
type Querier interface {
	Query(ctx context.Context, sql string, args ...any) (pgx.Rows, error)
	Exec(ctx context.Context, sql string, args ...any) (pgconn.CommandTag, error)
}

// All runs q and scans every row into R.
func All[R, P any](ctx context.Context, db Querier, q sqlty.SQL[R, P], args ...any) ([]R, error) {
	rows, err := db.Query(ctx, string(q), args...)
	if err != nil {
		return nil, err
	}
	return pgx.CollectRows(rows, pgx.RowToStructByName[R])
}

// One runs q and scans its one row into R; no row or more than one is an error.
func One[R, P any](ctx context.Context, db Querier, q sqlty.SQL[R, P], args ...any) (R, error) {
	rows, err := db.Query(ctx, string(q), args...)
	if err != nil {
		var zero R
		return zero, err
	}
	return pgx.CollectExactlyOneRow(rows, pgx.RowToStructByName[R])
}

// Exec runs q, a statement without rows.
func Exec[P any](ctx context.Context, db Querier, q sqlty.SQL[sqlty.NoRows, P], args ...any) (pgconn.CommandTag, error) {
	return db.Exec(ctx, string(q), args...)
}
