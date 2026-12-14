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

func TestBuildsWithoutCgoForEveryPlatform(t *testing.T) {
	for _, platform := range []string{"linux/amd64", "linux/arm64", "darwin/amd64", "darwin/arm64", "windows/amd64", "windows/arm64"} {
		goos, goarch, _ := strings.Cut(platform, "/")
		cmd := exec.Command("go", "build", "-o", os.DevNull, ".", "../../golangci")
		cmd.Env = append(os.Environ(), "CGO_ENABLED=0", "GOOS="+goos, "GOARCH="+goarch)
		if out, err := cmd.CombinedOutput(); err != nil {
			t.Fatalf("%s: %s %v", platform, out, err)
		}
	}
}
