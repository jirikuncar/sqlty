package engine_test

import (
	"testing"
	"unicode/utf8"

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
	f.Fuzz(func(t *testing.T, sql string, args uint8, named, typed bool, driver uint8) {
		if !utf8.ValidString(sql) {
			return
		}
		call := &engine.Call{Named: named, Typed: typed, Driver: drivers[int(driver)%len(drivers)].Name}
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
