package pgxq_test

import (
	"context"
	"errors"
	"reflect"
	"testing"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgconn"

	"github.com/jirikuncar/sqlty/go"
	"github.com/jirikuncar/sqlty/go/pgxq"
)

type user struct {
	ID    int64
	Email string
}

var (
	listUsers = sqlty.SQL[user, sqlty.NoParams]("SELECT id, email FROM users")
	getUser   = sqlty.SQL[user, func(id int64)]("SELECT id, email FROM users WHERE id = $1")
	delUser   = sqlty.SQL[sqlty.NoRows, func(id int64)]("DELETE FROM users WHERE id = $1")
	countIDs  = sqlty.SQL[int64, sqlty.NoParams]("SELECT count(*) FROM users")
)

// db answers every query with its rows, or with err.
type db struct {
	rows [][]any
	err  error
	sql  string
	args []any
}

func (d *db) Query(_ context.Context, sql string, args ...any) (pgx.Rows, error) {
	d.sql, d.args = sql, args
	return &rows{values: d.rows}, d.err
}

func (d *db) Exec(_ context.Context, sql string, args ...any) (pgconn.CommandTag, error) {
	d.sql, d.args = sql, args
	return pgconn.NewCommandTag("DELETE 1"), d.err
}

type rows struct {
	pgx.Rows
	values [][]any
	at     int
}

func (r *rows) FieldDescriptions() []pgconn.FieldDescription {
	return []pgconn.FieldDescription{{Name: "id"}, {Name: "email"}}
}

func (r *rows) Next() bool {
	r.at++
	return r.at <= len(r.values)
}

func (r *rows) Scan(dest ...any) error {
	for i, d := range dest {
		reflect.ValueOf(d).Elem().Set(reflect.ValueOf(r.values[r.at-1][i]))
	}
	return nil
}

func (r *rows) Err() error                    { return nil }
func (r *rows) Close()                        {}
func (r *rows) CommandTag() pgconn.CommandTag { return pgconn.NewCommandTag("SELECT") }

var errDown = errors.New("down")

func TestAllScansEveryRowByName(t *testing.T) {
	d := &db{rows: [][]any{{int64(1), "ada"}, {int64(2), "bob"}}}
	got, err := pgxq.All(context.Background(), d, listUsers)
	if err != nil || !reflect.DeepEqual(got, []user{{1, "ada"}, {2, "bob"}}) || d.sql != string(listUsers) {
		t.Fatalf("%v, %v, %q", got, err, d.sql)
	}
}

func TestOneScansTheRowAndPassesTheArguments(t *testing.T) {
	d := &db{rows: [][]any{{int64(1), "ada"}}}
	got, err := pgxq.One(context.Background(), d, getUser, int64(1))
	if err != nil || got != (user{1, "ada"}) || !reflect.DeepEqual(d.args, []any{int64(1)}) {
		t.Fatalf("%v, %v, %v", got, err, d.args)
	}
}

func TestARowTypeThatIsNotAStructIsTheOneColumn(t *testing.T) {
	got, err := pgxq.One(context.Background(), &db{rows: [][]any{{int64(2)}}}, countIDs)
	if err != nil || got != 2 {
		t.Fatal(got, err)
	}
}

func TestOneWithoutARowIsAnError(t *testing.T) {
	if _, err := pgxq.One(context.Background(), &db{}, getUser, int64(1)); !errors.Is(err, pgx.ErrNoRows) {
		t.Fatal(err)
	}
}

func TestAFailedQueryIsItsError(t *testing.T) {
	d := &db{err: errDown}
	if _, err := pgxq.All(context.Background(), d, listUsers); err != errDown {
		t.Fatal(err)
	}
	if got, err := pgxq.One(context.Background(), d, getUser, int64(1)); err != errDown || got != (user{}) {
		t.Fatal(got, err)
	}
}

func TestExecRunsTheStatement(t *testing.T) {
	d := &db{}
	tag, err := pgxq.Exec(context.Background(), d, delUser, int64(1))
	if err != nil || tag.RowsAffected() != 1 || d.sql != string(delUser) {
		t.Fatal(tag, err, d.sql)
	}
}
