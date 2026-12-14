package engine_test

import (
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jirikuncar/sqlty/go/engine"
)

func open(t testing.TB) *engine.Project {
	t.Helper()
	root := t.TempDir()
	for name, text := range map[string]string{
		"sqlty.toml": `schema = "schema.sql"`,
		"schema.sql": "CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT);",
	} {
		if err := os.WriteFile(filepath.Join(root, name), []byte(text), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	return engine.Open(root)
}

func TestQueryTypesColumnsAndParams(t *testing.T) {
	q, err := open(t).Query("q.go", "SELECT id, email FROM users WHERE id = $1", engine.Declared{})
	if err != nil {
		t.Fatal(err)
	}
	if !q.ReturnsRows || len(q.Columns) != 2 || *q.Columns[0].SQLType != "BIGINT" || !*q.Columns[1].Nullable {
		t.Fatalf("columns: %+v", q.Columns)
	}
	if len(q.Params) != 1 || q.Params[0].Index != 1 || *q.Params[0].SQLType != "BIGINT" {
		t.Fatalf("params: %+v", q.Params)
	}
}

func TestDiagnosticAndFixOffsetsAreBytes(t *testing.T) {
	sql := "SELECT '\U0001F600', emial FROM users"
	q, err := open(t).Query("q.go", sql, engine.Declared{})
	if err != nil {
		t.Fatal(err)
	}
	if len(q.Diagnostics) != 1 || sql[q.Diagnostics[0].Start:q.Diagnostics[0].End] != "emial" {
		t.Fatalf("diagnostics: %+v", q.Diagnostics)
	}
	if fix := q.Diagnostics[0].Fix; len(fix) != 1 || sql[fix[0].Start:fix[0].End] != "emial" || fix[0].Replacement != "email" {
		t.Fatalf("fix: %+v", fix)
	}
}

func TestTextThatIsNotUTF8IsAnError(t *testing.T) {
	if _, err := open(t).Query("q.go", "\xff", engine.Declared{}); err == nil {
		t.Fatal("no error")
	}
}

func TestSeveritiesAreThoseOfTheFile(t *testing.T) {
	s, _, err := open(t).Severities("q.go")
	if err != nil {
		t.Fatal(err)
	}
	if s["unknown-column"] != "error" || s["redundant-optional"] != "ignore" {
		t.Fatalf("severities: %v", s)
	}
}

func TestSeveritiesOfAPathThatIsNotUTF8AreAnError(t *testing.T) {
	if _, _, err := open(t).Severities("\xff"); err == nil {
		t.Fatal("no error")
	}
}

func BenchmarkQuery(b *testing.B) {
	p := open(b)
	for b.Loop() {
		if _, err := p.Query("q.go", "SELECT id, email FROM users WHERE id = $1", engine.Declared{}); err != nil {
			b.Fatal(err)
		}
	}
}

func fakeSqlty(t *testing.T, script string) string {
	t.Helper()
	dir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dir, "sqlty"), []byte("#!/bin/sh\n"+script), 0o700); err != nil {
		t.Fatal(err)
	}
	return dir
}

func TestASqltyOfAnotherVersionIsRefusedWithHowToInstallThisOne(t *testing.T) {
	t.Setenv("PATH", fakeSqlty(t, "[ \"$1\" = version ] && echo 'sqlty 0.0.1'\nexit 2\n"))
	want := "sqlty-vet " + engine.Version + " needs the sqlty executable " + engine.Version + " on PATH, found 0.0.1 (npm i -g @sqlty/cli@" + engine.Version + ", brew install jirikuncar/sqlty/sqlty, uv tool install sqlty==" + engine.Version + ")"
	if err := engine.Launch(); err == nil || err.Error() != want {
		t.Fatalf("got %v, want %s", err, want)
	}
}

func TestNoSqltyOnPathOrOnlyInARelativeEntryIsNone(t *testing.T) {
	for _, path := range []string{t.TempDir(), "."} {
		t.Chdir(fakeSqlty(t, "exit 0\n"))
		t.Setenv("PATH", path)
		if err := engine.Launch(); err == nil || !strings.Contains(err.Error(), ", found none (") {
			t.Fatalf("PATH=%s: %v", path, err)
		}
	}
}
