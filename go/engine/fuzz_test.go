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
		lists := &engine.Call{Lists: true, Spread: named, Styled: prepared, Driver: call.Driver, Given: []engine.Given{{Type: "[]int64", Expands: "list"}}}
		row := &engine.Row{Name: "R", Fields: []engine.Type{{Name: "ID", Type: "int64", Base: "int64", Names: []string{"int64"}, Path: []engine.Part{{Name: "ID"}}}}, Library: &engine.Library{Name: "sqlx", Mapper: "lower", Depth: 1, Judged: true}}
		for _, declared := range []engine.Declared{{}, {Call: call}, {Call: lists, Row: row}} {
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

var listPieces = []string{
	"SELECT id FROM users WHERE id IN (?)", "SELECT id FROM users WHERE (id, email) IN ((?))",
	"SELECT id FROM users WHERE (id, email) IN (VALUES (?))", "INSERT INTO users (id, email) VALUES (?)",
	"INSERT INTO users VALUES (?)", "INSERT INTO users (id, email) VALUES (?), (?)", "INSERT INTO users (id, email) SELECT * FROM (VALUES (?)) v",
	"WITH v(a, b) AS (VALUES (?)) SELECT a, b FROM v", "SELECT v.b FROM (VALUES (?)) AS v(a, b)",
	"SELECT coalesce(?)", "SELECT greatest(?), concat(?)", "SELECT round(?)", "SELECT left(?)", "SELECT ROW(?) = ROW(1, 2)", "UPDATE users SET (id, email) = (?) WHERE id = 1",
	"UPDATE users SET (id, email) = ROW(?) WHERE id = 1", "SELECT ARRAY[?]", "SELECT id FROM users WHERE id = ANY(ARRAY[?])", "VALUES (?)", "VALUES (1, 2), (?)",
	"SELECT 1, 2 UNION VALUES (?)", "SELECT 1, 2 UNION SELECT * FROM (VALUES (?)) v", "SELECT id FROM users WHERE id IN (?::bigint)", "SELECT count(*) FROM users WHERE id NOT IN (1, ?)",
	"SELECT id FROM users WHERE id BETWEEN (?) AND 3", "SELECT id FROM users WHERE id = (?)", "SELECT id FROM users LIMIT (?)", "SELECT (?) AS a", "SELECT id FROM users ORDER BY (?)",
	"SELECT id FROM users WHERE (id, email) = (?)", "SELECT id FROM users WHERE (id, email) IN (?)", "SELECT id FROM users WHERE email LIKE (?)", "SELECT id FROM users GROUP BY (?)",
	"SELECT id FROM users WHERE EXISTS (SELECT 1 FROM (VALUES (?)) AS v(a, b) WHERE v.b = users.email)", "MERGE INTO users USING (VALUES (?)) AS v(a, b) ON v.a = id WHEN MATCHED THEN DELETE",
	"DELETE FROM users USING (VALUES (?)) AS v(a, b) WHERE v.b = email", "SELECT substring(?)", "SELECT max(?)", "SELECT now(?)", "SELECT row_number() OVER (PARTITION BY (?)) FROM users",
	"INSERT INTO users (id, email) VALUES (?) ON CONFLICT (id) DO UPDATE SET (id, email) = (?)", "SELECT nope FROM users WHERE id IN (?)", "SELECT id FROM users WHERE (id, email, name) IN (VALUES (?))",
}

func TestListsAreReportedOnlyWhereEveryLengthIs(t *testing.T) {
	p := open(t)
	for _, sql := range listPieces {
		given := make([]engine.Given, strings.Count(sql, "?"))
		for i := range given {
			given[i] = engine.Given{Type: "[]any", Expands: "list"}
		}
		q, err := p.Query("q.go", sql, engine.Declared{Call: &engine.Call{Lists: true, Given: given}})
		if err != nil {
			t.Fatal(err)
		}
		accepted := map[string]bool{}
		for n := 1; n <= 4; n++ {
			expanded := strings.ReplaceAll(sql, "?", "?"+strings.Repeat(", ?", n-1))
			plain, err := p.Query("q.go", expanded, engine.Declared{})
			if err != nil {
				t.Fatal(err)
			}
			rules := map[string]bool{}
			for _, d := range plain.Diagnostics {
				rules[d.Rule] = true
			}
			for _, d := range q.Diagnostics {
				accepted[d.Rule] = accepted[d.Rule] || !rules[d.Rule]
			}
		}
		for _, d := range q.Diagnostics {
			if accepted[d.Rule] && d.Rule != "unsupported-syntax" {
				t.Errorf("%s: %s: %s, which a longer list does not give", sql, d.Rule, d.Message)
			}
		}
	}
}
