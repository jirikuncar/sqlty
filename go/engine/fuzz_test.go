package engine_test

import (
	"context"
	"strings"
	"testing"
	"unicode/utf8"

	"github.com/jackc/pgx/v5"

	"github.com/jirikuncar/sqlty/go/engine"
)

func FuzzQuery(f *testing.F) {
	for _, sql := range []string{
		"SELECT id, email FROM users WHERE id = $1",
		"SELECT * FROM users WHERE email = @email AND id = @id",
		"UPDATE users SET email = :email WHERE id = ?",
		"INSERT INTO users (id, email) VALUES ($1, $2) RETURNING *",
		"SELECT '\U0001F600', emial FROM users -- $1",
		"SELECT $$ @x $$, '@y', \"@z\" FROM users",
	} {
		f.Add(sql, uint8(1), false, false, uint8(0))
		f.Add(sql, uint8(255), true, true, uint8(1))
	}
	p := open(f)
	drivers := engine.LoadDrivers().Drivers
	f.Fuzz(func(t *testing.T, sql string, args uint8, named, prepared bool, driver uint8) {
		if !utf8.ValidString(sql) {
			return
		}
		call := &engine.Call{Named: named, Prepared: prepared, Driver: drivers[int(driver)%len(drivers)].Name}
		if args != 255 {
			call.Args = new(int(args))
		}
		for _, declared := range []engine.Declared{{}, {Call: call}} {
			q, err := p.Query("q.go", sql, declared)
			if err != nil {
				t.Fatalf("%q: %v", sql, err)
			}
			for _, d := range q.Diagnostics {
				if d.Start > d.End || d.End > len(sql) || d.Rule == "internal-error" {
					t.Fatalf("%q: %+v", sql, d)
				}
			}
		}
	})
}

var pgxPieces = []string{
	"@id", "@email", "@_a1", "@Id", "@id::text", "$1", "x.id", "id", "email", "1", "'@id'", "'it''s @email'",
	`E'\'@id'`, `e'\\' || @email`, `"@id"`, `"a""@b"`, "$$@id$$", "$t$ @email $t$", "$t$@id$$x$t$", "/* @id */ 1",
	"/* /* @id */ @email */ 1", "1 -- @id\n", "1 -- @id\r", "@@id", "1@id", "a$1", "@ id", "@1", "id@>'{}'",
	"'\U0001F600' || @email", "'\uFFFD' || @id",
}

func FuzzPgxNames(f *testing.F) {
	f.Add([]byte{0, 1, 2, 0}, uint8(3), false)
	f.Add([]byte{10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 0}, uint8(1), true)
	f.Add([]byte{5, 22, 23, 24, 25, 26, 27, 28, 29, 30, 1}, uint8(255), true)
	p := open(f)
	f.Fuzz(func(t *testing.T, choices []byte, keys uint8, strict bool) {
		pieces := make([]string, 0, len(choices))
		for _, c := range choices {
			pieces = append(pieces, pgxPieces[int(c)%len(pgxPieces)])
		}
		sql := "SELECT " + strings.Join(pieces, ", ") + " FROM users"
		all := pgx.NamedArgs{}
		for _, name := range []string{"id", "email", "_a1", "Id"} {
			all[name] = name
		}
		rewritten, ordered, err := all.RewriteQuery(context.Background(), nil, sql, nil)
		if err != nil {
			t.Fatal(err)
		}
		given := pgx.NamedArgs{}
		names := []string{}
		for i, name := range []string{"id", "email", "_a1", "Id", "x"} {
			if keys&(1<<i) != 0 {
				given[name] = name
				names = append(names, name)
			}
		}
		var rewriter pgx.QueryRewriter = given
		of := "pgx.NamedArgs"
		if strict {
			rewriter, of = pgx.StrictNamedArgs(given), "pgx.StrictNamedArgs"
		}
		_, _, failed := rewriter.RewriteQuery(context.Background(), nil, sql, nil)
		bound := &engine.Bound{By: "pgx", Of: of, Strict: strict, Names: names}
		q, err := p.Query("q.go", sql, engine.Declared{Call: &engine.Call{Bound: bound}})
		if err != nil {
			t.Fatal(err)
		}
		plain, err := p.Query("q.go", rewritten, engine.Declared{})
		if err != nil {
			t.Fatal(err)
		}
		if !unparsed(plain) && (unparsed(q) || !sameParams(q.Params, plain.Params)) {
			t.Fatalf("%q read as %q: engine %+v %+v, rewritten %+v", sql, rewritten, q.Params, q.Diagnostics, plain.Params)
		}
		for _, param := range q.Params {
			if param.Name != nil && (param.Index > len(ordered) || ordered[param.Index-1] != *param.Name) {
				t.Fatalf("%q: engine names $%d %q, pgx binds %v", sql, param.Index, *param.Name, ordered)
			}
		}
		missing := 0
		for _, j := range q.Judged {
			if strings.Contains(j.Message, "has no value in") || strings.Contains(j.Message, "is not a placeholder of the query") {
				missing++
			}
		}
		if strict && !unparsed(q) && (failed != nil) != (missing > 0) {
			t.Fatalf("%q: pgx %v, engine %+v", sql, failed, q.Judged)
		}
	})
}

func sameParams(a, b []engine.Param) bool {
	if len(a) != len(b) {
		return false
	}
	for i := range a {
		if a[i].Index != b[i].Index || (a[i].SQLType == nil) != (b[i].SQLType == nil) || a[i].SQLType != nil && *a[i].SQLType != *b[i].SQLType {
			return false
		}
	}
	return true
}

func unparsed(q *engine.Query) bool {
	for _, d := range q.Diagnostics {
		if d.Rule == "unparsed-query" {
			return true
		}
	}
	return false
}
