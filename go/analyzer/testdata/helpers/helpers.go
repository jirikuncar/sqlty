package helpers

import (
	"database/sql"

	"github.com/jirikuncar/sqlty/go"
)

var Del = sqlty.SQL[sqlty.NoRows, func(id int64)]("DELETE FROM users WHERE id = $1")

func run[R, P any](db *sql.DB, q sqlty.SQL[R, P], args ...any) {
	_, _ = db.Exec(string(q), args...)
}

type Store struct{ db *sql.DB }

func (s *Store) Exec(q sqlty.SQL[sqlty.NoRows, func(id int64)], args ...any) {
	_, _ = s.db.Exec(string(q), args...)
}

func first(q sqlty.SQL[sqlty.NoRows, func(id int64)], other sqlty.SQL[sqlty.NoRows, func(id int64)], args ...any) {
	_, _ = q, other
}

func trailing(args []any, q sqlty.SQL[sqlty.NoRows, func(id int64)]) {
	_, _ = args, q
}

type Opt func(*Store)

func withOpts(q sqlty.SQL[sqlty.NoRows, func(id int64)], opts ...Opt) {
	_, _ = q, opts
}

func parts() (*sql.DB, sqlty.SQL[sqlty.NoRows, func(id int64)]) {
	return nil, Del
}

func Use(db *sql.DB, s *Store) {
	run(db, Del, "not an int", 2) // want "\\[param-count-mismatch\\] func\\(id int64\\) takes 1 arguments, 2 given"
	run(db, Del, "not an int")    // want "\\[param-type-mismatch\\] argument `id` is string, but func\\(id int64\\) expects int64"
	run(db, Del, 1)
	run(db, Del, []any{1}...)
	s.Exec(Del, "x")         // want "argument `id` is string"
	(*Store).Exec(s, Del)    // want "takes 1 arguments, 0 given"
	first(Del, Del, int64(1))
	first(Del, Del) // want "takes 1 arguments, 0 given"
	trailing(nil, Del)
	withOpts(Del, nil, nil)
	run(parts())
}
