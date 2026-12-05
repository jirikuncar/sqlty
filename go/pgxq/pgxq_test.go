package pgxq_test

import (
	"context"
	"database/sql"
	"errors"
	"reflect"
	"testing"
	"time"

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

type db struct {
	rows    [][]any
	err     error
	rowsErr error
	sql     string
	args    []any
}

func (d *db) Query(_ context.Context, sql string, args ...any) (pgx.Rows, error) {
	d.sql, d.args = sql, args
	return &rows{values: d.rows, err: d.rowsErr}, d.err
}

func (d *db) Exec(_ context.Context, sql string, args ...any) (pgconn.CommandTag, error) {
	d.sql, d.args = sql, args
	return pgconn.NewCommandTag("DELETE 1"), d.err
}

type rows struct {
	pgx.Rows
	values [][]any
	at     int
	err    error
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
		if scanner, ok := d.(sql.Scanner); ok {
			_ = scanner.Scan(r.values[r.at-1][i])
			continue
		}
		v, into := reflect.ValueOf(r.values[r.at-1][i]), reflect.ValueOf(d).Elem()
		if !v.Type().AssignableTo(into.Type()) {
			return errBadScan
		}
		into.Set(v)
	}
	return nil
}

func (r *rows) Err() error                    { return r.err }
func (r *rows) Close()                        {}
func (r *rows) CommandTag() pgconn.CommandTag { return pgconn.NewCommandTag("SELECT") }

var (
	errDown    = errors.New("down")
	errBadScan = errors.New("bad scan")
)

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

type cents struct{ value int64 }

func (c *cents) Scan(src any) error {
	c.value = src.(int64)
	return nil
}

func TestAStructPgxScansWholeIsTheOneColumn(t *testing.T) {
	at := time.Date(2026, 1, 2, 3, 4, 5, 0, time.UTC)
	newest := sqlty.SQL[time.Time, sqlty.NoParams]("SELECT max(created_at) FROM users")
	got, err := pgxq.One(context.Background(), &db{rows: [][]any{{at}}}, newest)
	if err != nil || !got.Equal(at) {
		t.Fatal(got, err)
	}
	total := sqlty.SQL[cents, sqlty.NoParams]("SELECT sum(cost) FROM extras")
	money, err := pgxq.One(context.Background(), &db{rows: [][]any{{int64(7)}}}, total)
	if err != nil || money.value != 7 {
		t.Fatal(money, err)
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

func each(d *db, stopAfter int) ([]user, []error) {
	var got []user
	var errs []error
	for u, err := range pgxq.Each(context.Background(), d, listUsers) {
		if err != nil {
			errs = append(errs, err)
			continue
		}
		got = append(got, u)
		if len(got) == stopAfter {
			break
		}
	}
	return got, errs
}

func TestEachYieldsTheRowsInTurn(t *testing.T) {
	d := &db{rows: [][]any{{int64(1), "ada"}, {int64(2), "bob"}}}
	if got, errs := each(d, 0); !reflect.DeepEqual(got, []user{{1, "ada"}, {2, "bob"}}) || errs != nil {
		t.Fatal(got, errs)
	}
	if got, _ := each(d, 1); len(got) != 1 {
		t.Fatal(got)
	}
}

func TestEachYieldsAFailureLast(t *testing.T) {
	for _, d := range []*db{
		{err: errDown},
		{rowsErr: errDown},
		{rows: [][]any{{"not an id", "ada"}, {int64(2), "bob"}}},
	} {
		if got, errs := each(d, 0); got != nil || len(errs) != 1 {
			t.Fatal(got, errs)
		}
	}
}

type results struct {
	pgx.BatchResults
	rows [][]any
}

func (r results) Query() (pgx.Rows, error) { return &rows{values: r.rows}, nil }

func TestQueuedQueriesScanTheirRowsWhenTheResultsAreRead(t *testing.T) {
	var b pgx.Batch
	var all []user
	var one user
	qa := pgxq.QueueAll(&b, &all, listUsers)
	qo := pgxq.QueueOne(&b, &one, getUser, int64(1))
	qe := pgxq.QueueExec(&b, delUser, int64(1))
	if b.Len() != 3 || qe.SQL != string(delUser) || !reflect.DeepEqual(qo.Arguments, []any{int64(1)}) {
		t.Fatal(b.QueuedQueries)
	}
	if err := qa.Fn(results{rows: [][]any{{int64(1), "ada"}, {int64(2), "bob"}}}); err != nil || len(all) != 2 {
		t.Fatal(all, err)
	}
	if err := qo.Fn(results{rows: [][]any{{int64(1), "ada"}}}); err != nil || one != (user{1, "ada"}) {
		t.Fatal(one, err)
	}
}
