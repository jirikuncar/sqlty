package functions

import (
	"database/sql"

	"github.com/jirikuncar/sqlty/go"
)

type Store struct{ db *sql.DB }

func (s *Store) Run(query string, args ...any) { _, _ = s.db.Exec(query, args...) }

func exec(db *sql.DB, q string, args ...any) {
	_, _ = db.Exec(q, args...)
	where := q
	_, _ = db.Exec(where) // want "\\[dynamic-query\\]"
}

func traced(query string) string { return query }

type Box[T any] struct{ v T }

func (b Box[T]) Get(query string) T { return b.v }

func Typed[R, P any](q sqlty.SQL[R, P], args ...any) {}

func count(query int, args ...any) {}

func other(db *sql.DB, query string, args ...any) { _, _ = db.Exec(query, args...) } // want "\\[dynamic-query\\]"

var Del = sqlty.SQL[sqlty.NoRows, func(id int64)]("DELETE FROM users WHERE id = $1")

func Use(s *Store, db *sql.DB, b Box[int], where string) {
	s.Run("DELETE FROM userz WHERE id = $1", 1)  // want "\\[unknown-table\\]"
	s.Run("DELETE FROM users WHERE id = $1")     // want "\\[param-count-mismatch\\] query takes 1 parameters, 0 given"
	s.Run("SELECT id FROM users WHERE " + where) // want "\\[dynamic-query\\]"
	s.Run("SELECT id FROM users WHERE id = $1", 1)
	(*Store).Run(s, "SELECT oops FROM users")          // want "\\[unknown-column\\]"
	(*Store).Run(s, "DELETE FROM users WHERE id = $1") // want "query takes 1 parameters, 0 given"
	(*Store).Run(s, "DELETE FROM users WHERE id = $1", 1)
	exec(db, "SELECT oops FROM users")  // want "\\[unknown-column\\]"
	_ = b.Get("SELECT oops FROM users") // want "\\[unknown-column\\]"
	Typed(Del, "x")                     // want "argument `id` is string"
	count(1)
	other(db, "SELECT oops FROM users")
	_, _ = db.Exec(traced("SELECT oops FROM users")) // want "\\[unknown-column\\]" "\\[dynamic-query\\]"
	var anon interface {
		Run(query string, args ...any)
	} = s
	anon.Run("SELECT oops FROM users")
}
