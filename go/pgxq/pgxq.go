// Package pgxq runs sqlty.SQL queries with pgx v5, scanning rows by name into a struct R,
// or the one column of each row into any other R, time.Time or a sql.Scanner.
package pgxq

import (
	"context"
	"database/sql"
	"iter"
	"reflect"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgconn"

	"github.com/jirikuncar/sqlty/go"
)

// Querier is what pgx.Conn, pgxpool.Pool and pgx.Tx have in common.
type Querier interface {
	Query(ctx context.Context, sql string, args ...any) (pgx.Rows, error)
	Exec(ctx context.Context, sql string, args ...any) (pgconn.CommandTag, error)
}

func scan[R any]() pgx.RowToFunc[R] {
	t := reflect.TypeFor[R]()
	whole := t == reflect.TypeFor[time.Time]() || reflect.PointerTo(t).Implements(reflect.TypeFor[sql.Scanner]())
	if t.Kind() == reflect.Struct && !whole {
		return pgx.RowToStructByName[R]
	}
	return pgx.RowTo[R]
}

// All runs q and scans every row into R.
func All[R, P any](ctx context.Context, db Querier, q sqlty.SQL[R, P], args ...any) ([]R, error) {
	rows, err := db.Query(ctx, string(q), args...)
	if err != nil {
		return nil, err
	}
	return pgx.CollectRows(rows, scan[R]())
}

// One runs q and scans its one row into R; no row or more than one is an error.
func One[R, P any](ctx context.Context, db Querier, q sqlty.SQL[R, P], args ...any) (R, error) {
	rows, err := db.Query(ctx, string(q), args...)
	if err != nil {
		var zero R
		return zero, err
	}
	return pgx.CollectExactlyOneRow(rows, scan[R]())
}

// Exec runs q, a statement without rows.
func Exec[P any](ctx context.Context, db Querier, q sqlty.SQL[sqlty.NoRows, P], args ...any) (pgconn.CommandTag, error) {
	return db.Exec(ctx, string(q), args...)
}

// Each runs q and yields its rows one at a time, scanned into R; a failed query or scan is
// yielded once, last.
func Each[R, P any](ctx context.Context, db Querier, q sqlty.SQL[R, P], args ...any) iter.Seq2[R, error] {
	return func(yield func(R, error) bool) {
		var zero R
		rows, err := db.Query(ctx, string(q), args...)
		if err != nil {
			yield(zero, err)
			return
		}
		defer rows.Close()
		row := scan[R]()
		for rows.Next() {
			r, err := row(rows)
			if !yield(r, err) || err != nil {
				return
			}
		}
		if err := rows.Err(); err != nil {
			yield(zero, err)
		}
	}
}

// QueueAll queues q in b; when b's results are read, every row is scanned into *into.
func QueueAll[R, P any](b *pgx.Batch, into *[]R, q sqlty.SQL[R, P], args ...any) *pgx.QueuedQuery {
	qq := b.Queue(string(q), args...)
	qq.Query(func(rows pgx.Rows) (err error) {
		*into, err = pgx.CollectRows(rows, scan[R]())
		return err
	})
	return qq
}

// QueueOne queues q in b; when b's results are read, its one row is scanned into *into.
func QueueOne[R, P any](b *pgx.Batch, into *R, q sqlty.SQL[R, P], args ...any) *pgx.QueuedQuery {
	qq := b.Queue(string(q), args...)
	qq.Query(func(rows pgx.Rows) (err error) {
		*into, err = pgx.CollectExactlyOneRow(rows, scan[R]())
		return err
	})
	return qq
}

// QueueExec queues q, a statement without rows, in b.
func QueueExec[P any](b *pgx.Batch, q sqlty.SQL[sqlty.NoRows, P], args ...any) *pgx.QueuedQuery {
	return b.Queue(string(q), args...)
}
