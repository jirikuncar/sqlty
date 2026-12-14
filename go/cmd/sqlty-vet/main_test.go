package main

import (
	"os"
	"os/exec"
	"strings"
	"testing"

	"golang.org/x/tools/go/analysis"

	"github.com/jirikuncar/sqlty/go/analyzer"
	"github.com/jirikuncar/sqlty/go/engine"
)

func TestMain(m *testing.M) {
	if os.Getenv("SQLTY_VET_MAIN") == "1" {
		os.Args = append(os.Args[:1], "-V=full")
		main()
	}
	os.Exit(m.Run())
}

func TestPrintsItsVersionForGoVet(t *testing.T) {
	cmd := exec.Command(os.Args[0])
	cmd.Env = append(os.Environ(), "SQLTY_VET_MAIN=1")
	out, err := cmd.Output()
	if err != nil || !strings.Contains(string(out), " version ") || !strings.Contains(string(out), "sqlty") {
		t.Fatalf("%s, %v", out, err)
	}
}

func TestWithoutSqltyEveryPackageFailsWithHowToInstallIt(t *testing.T) {
	t.Setenv("PATH", t.TempDir())
	_, err := analyzer.Analyzer.Run(&analysis.Pass{})
	if err == nil || !strings.Contains(err.Error(), "found none (npm i -g @sqlty/cli@") {
		t.Fatalf("analyzer: %v", err)
	}
	if _, _, err := engine.Open(t.TempDir()).Severities("q.go"); err == nil {
		t.Fatal("engine: no error")
	}
}
